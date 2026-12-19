use crate::blueprint::{BeltSegment, Blueprint, PipeSegment, PlacedBuilding, Rotation};
use crate::game_data::{
    default_recipe_for_item, power_at_clock, power_shards_for_clock, recipe_by_id, BeltTier,
    BuildingKind, ItemId, NodePurity, PipeTier, PortKind, PortMedium, RecipeId, FOUNDATION_SIZE_M,
};
use crate::router::{
    compute_port_stub_cells, find_conduit_collinear_overlaps, find_conduit_crossings,
    route_belt_with_reservations, route_conduit_with_reservations, PortAnchor,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_OPTIMIZER_MACHINES: usize = 4_000;
const MAX_PARALLEL_TREE_MACHINES_COMPACT: usize = 120;
const MAX_PARALLEL_TREE_MACHINES_NO_OVERLAP: usize = 3_600;

#[derive(Debug, Clone)]
pub struct OptimizerProgress {
    pub fraction: f32,
    pub stage: String,
    pub detail: String,
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Factory generation cancelled.".to_string())
    } else {
        Ok(())
    }
}

fn paint_foundations_smart(bp: &mut Blueprint) {
    let Some((min_x, min_y, max_x, max_y)) = bp.bounding_box_m() else {
        return;
    };
    let fx0 = (min_x / FOUNDATION_SIZE_M).floor() as i32;
    let fy0 = (min_y / FOUNDATION_SIZE_M).floor() as i32;
    let fx1 = ((max_x - 0.01) / FOUNDATION_SIZE_M).floor() as i32;
    let fy1 = ((max_y - 0.01) / FOUNDATION_SIZE_M).floor() as i32;
    let span_x = (fx1 - fx0).max(0) as u64 + 1;
    let span_y = (fy1 - fy0).max(0) as u64 + 1;
    if span_x.saturating_mul(span_y) <= 120_000 {
        for fx in fx0..=fx1 {
            for fy in fy0..=fy1 {
                bp.foundations.insert((fx, fy));
            }
        }
        return;
    }

    // For very wide/sprawling mega-factories, paint foundations around actual buildings & conduits
    // instead of filling hundreds of thousands of empty tiles.
    for b in &bp.buildings {
        let (x0, y0, x1, y1) = b.bounds();
        let bx0 = (x0 / FOUNDATION_SIZE_M).floor() as i32 - 1;
        let by0 = (y0 / FOUNDATION_SIZE_M).floor() as i32 - 1;
        let bx1 = ((x1 - 0.01) / FOUNDATION_SIZE_M).floor() as i32 + 1;
        let by1 = ((y1 - 0.01) / FOUNDATION_SIZE_M).floor() as i32 + 1;
        for fx in bx0..=bx1 {
            for fy in by0..=by1 {
                bp.foundations.insert((fx, fy));
            }
        }
    }
    let paint_path = |foundations: &mut HashSet<(i32, i32)>, pts: &[[f32; 2]]| {
        for win in pts.windows(2) {
            let a = win[0];
            let b = win[1];
            let px0 = (a[0].min(b[0]) / FOUNDATION_SIZE_M).floor() as i32;
            let py0 = (a[1].min(b[1]) / FOUNDATION_SIZE_M).floor() as i32;
            let px1 = (a[0].max(b[0]) / FOUNDATION_SIZE_M).floor() as i32;
            let py1 = (a[1].max(b[1]) / FOUNDATION_SIZE_M).floor() as i32;
            for fx in px0..=px1 {
                for fy in py0..=py1 {
                    foundations.insert((fx, fy));
                }
            }
        }
    };
    for belt in &bp.belts {
        paint_path(&mut bp.foundations, &belt.points);
    }
    for pipe in &bp.pipes {
        paint_path(&mut bp.foundations, &pipe.points);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutMode {
    Horizontal,
    Square,
    Vertical,
}

impl LayoutMode {
    pub const ALL: [LayoutMode; 3] = [
        LayoutMode::Horizontal,
        LayoutMode::Square,
        LayoutMode::Vertical,
    ];

    pub fn label(self) -> &'static str {
        match self {
            LayoutMode::Horizontal => "Horizontal (Wide)",
            LayoutMode::Square => "Square (Compact Grid)",
            LayoutMode::Vertical => "Vertical (Tall)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            LayoutMode::Horizontal => "Horizontal",
            LayoutMode::Square => "Square",
            LayoutMode::Vertical => "Vertical",
        }
    }
}

#[derive(Debug, Clone)]
pub struct OptimizerConfig {
    pub name: String,
    pub targets: Vec<(ItemId, f32)>,
    pub allowed_buildings: HashSet<BuildingKind>,
    pub node_purity: NodePurity,
    pub max_belt: BeltTier,
    pub max_pipe: PipeTier,
    pub underclock_symmetric: bool,
    pub use_overclock: bool,
    pub max_power_shards: Option<u32>,
    pub allow_belt_overlap: bool,
    pub layout_mode: LayoutMode,
    pub use_cast_screw: bool,
    pub include_miners: bool,
    pub include_containers: bool,
}

impl Default for OptimizerConfig {
    fn default() -> Self {
        let mut allowed = HashSet::new();
        for b in BuildingKind::OPTIMIZER_MACHINES {
            // Default to Miner Mk.1 for starter factories; users enable Miner Mk.2 / Mk.3 as unlocked.
            if matches!(b, BuildingKind::MinerMk2 | BuildingKind::MinerMk3) {
                continue;
            }
            allowed.insert(b);
        }
        Self {
            name: "Limestone -> Concrete (20/m)".to_string(),
            targets: vec![(ItemId::Concrete, 20.0)],
            allowed_buildings: allowed,
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            max_pipe: PipeTier::Mk1,
            underclock_symmetric: true,
            use_overclock: false,
            max_power_shards: None,
            allow_belt_overlap: true,
            layout_mode: LayoutMode::Square,
            use_cast_screw: false,
            include_miners: true,
            include_containers: true,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct StageNodeSummary {
    pub recipe_id: RecipeId,
    pub item: ItemId,
    pub building: BuildingKind,
    pub required_rate: f32,
    pub machine_count: usize,
    pub clock_pct: f32,
    pub machine_clocks: Vec<f32>,
    pub power_shards: u32,
    pub power_mw: f32,
    pub power_100_mw: f32,
}

#[derive(Debug, Clone)]
pub struct OptimizationResult {
    pub blueprint: Blueprint,
    pub stages: Vec<StageNodeSummary>,
    pub raw_inputs: BTreeMap<ItemId, f32>,
    pub total_power_mw: f32,
    pub total_power_100_mw: f32,
    pub total_power_shards: u32,
    pub warnings: Vec<String>,
}

#[allow(clippy::too_many_arguments)]
pub fn preset_configs(
    allowed: &HashSet<BuildingKind>,
    purity: NodePurity,
    max_belt: BeltTier,
    max_pipe: PipeTier,
    underclock_symmetric: bool,
    use_overclock: bool,
    max_power_shards: Option<u32>,
    allow_belt_overlap: bool,
    layout_mode: LayoutMode,
) -> Vec<(&'static str, OptimizerConfig)> {
    vec![
        (
            "Limestone -> Concrete (20/m)",
            OptimizerConfig {
                name: "Limestone -> Concrete (20/m)".to_string(),
                targets: vec![(ItemId::Concrete, 20.0)],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                max_pipe,
                underclock_symmetric,
                use_overclock,
                max_power_shards,
                allow_belt_overlap,
                layout_mode,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
        (
            "Starter Iron (Plates+Rods+Screws)",
            OptimizerConfig {
                name: "Starter Iron".to_string(),
                targets: vec![
                    (ItemId::IronPlate, 20.0),
                    (ItemId::IronRod, 20.0),
                    (ItemId::Screw, 40.0),
                ],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                max_pipe,
                underclock_symmetric,
                use_overclock,
                max_power_shards,
                allow_belt_overlap,
                layout_mode,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
        (
            "Reinforced Iron Plates (5/m)",
            OptimizerConfig {
                name: "Reinforced Iron Plates (5/m)".to_string(),
                targets: vec![(ItemId::ReinforcedIronPlate, 5.0)],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                max_pipe,
                underclock_symmetric,
                use_overclock,
                max_power_shards,
                allow_belt_overlap,
                layout_mode,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
        (
            "Rotors (4/m)",
            OptimizerConfig {
                name: "Rotors (4/m)".to_string(),
                targets: vec![(ItemId::Rotor, 4.0)],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                max_pipe,
                underclock_symmetric,
                use_overclock,
                max_power_shards,
                allow_belt_overlap,
                layout_mode,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
        (
            "Plastic (40/m · Refinery + Pipes)",
            OptimizerConfig {
                name: "Plastic (40/m)".to_string(),
                targets: vec![(ItemId::Plastic, 40.0)],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                max_pipe,
                underclock_symmetric,
                use_overclock,
                max_power_shards,
                allow_belt_overlap,
                layout_mode,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
        (
            "Computer (2.5/m · Manufacturer)",
            OptimizerConfig {
                name: "Computer (2.5/m)".to_string(),
                targets: vec![(ItemId::Computer, 2.5)],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                max_pipe,
                underclock_symmetric,
                use_overclock,
                max_power_shards,
                allow_belt_overlap,
                layout_mode,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
        (
            "Cooling System (6/m · Blender)",
            OptimizerConfig {
                name: "Cooling System (6/m)".to_string(),
                targets: vec![(ItemId::CoolingSystem, 6.0)],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                max_pipe,
                underclock_symmetric,
                use_overclock,
                max_power_shards,
                allow_belt_overlap,
                layout_mode,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
    ]
}

/// Picks the highest enabled Miner tier (`Miner Mk.3` > `Miner Mk.2` > `Miner Mk.1`).
pub fn best_allowed_miner(allowed: &HashSet<BuildingKind>) -> Option<BuildingKind> {
    for kind in [
        BuildingKind::MinerMk3,
        BuildingKind::MinerMk2,
        BuildingKind::MinerMk1,
    ] {
        if allowed.contains(&kind) {
            return Some(kind);
        }
    }
    None
}

fn push_miner_belt_cap_warning(
    building: BuildingKind,
    base_out: f32,
    cfg: &OptimizerConfig,
    warnings: &mut Vec<String>,
) {
    if !building.is_miner() {
        return;
    }
    let belt_cap = cfg.max_belt.capacity_per_min();
    if base_out > belt_cap + 0.01 {
        let needed = BeltTier::min_for_rate(base_out);
        let msg = format!(
            "{} outputs {:.0}/m on {}, capped to {:.0}/m by Max Belt ({}). Raise Max Belt to {} for full speed.",
            building.label(),
            base_out,
            cfg.node_purity.label(),
            belt_cap,
            cfg.max_belt.short_label(),
            needed.short_label(),
        );
        if !warnings.contains(&msg) {
            warnings.push(msg);
        }
    }
}

/// Warns when the Max Belt limit prevents merging several miners into fewer overclocked ones
/// (a single miner has one output belt, so its overclocked output can never exceed Max Belt).
fn push_miner_oc_belt_warning(
    building: BuildingKind,
    base_out: f32,
    total_rate: f32,
    count: usize,
    cfg: &OptimizerConfig,
    warnings: &mut Vec<String>,
) {
    if !cfg.use_overclock || !building.is_miner() || count < 2 || base_out <= 0.0 {
        return;
    }
    let belt_cap = cfg.max_belt.capacity_per_min();
    let max_clock = ((belt_cap / base_out) * 100.0).clamp(1.0, 250.0);
    if max_clock >= 249.99 {
        return;
    }
    let ideal_count = (total_rate / (base_out * 2.5)).ceil().max(1.0) as usize;
    if ideal_count >= count {
        return;
    }
    let per_miner = total_rate / ideal_count as f32;
    let needed = BeltTier::min_for_rate(per_miner);
    let msg = format!(
        "{} overclock is capped at {:.0}% by Max Belt {} ({:.0}/m): using {} miners instead of {} at {:.0}%. Raise Max Belt to {} to merge them.",
        building.label(),
        max_clock,
        cfg.max_belt.short_label(),
        belt_cap,
        count,
        ideal_count,
        (per_miner / base_out) * 100.0,
        needed.short_label(),
    );
    if !warnings.contains(&msg) {
        warnings.push(msg);
    }
}

fn miner_recipe_for_ore(ore: ItemId) -> Option<RecipeId> {
    match ore {
        ItemId::IronOre => Some(RecipeId::MineIron),
        ItemId::CopperOre => Some(RecipeId::MineCopper),
        ItemId::Limestone => Some(RecipeId::MineLimestone),
        ItemId::Coal => Some(RecipeId::MineCoal),
        ItemId::CateriumOre => Some(RecipeId::MineCaterium),
        ItemId::RawQuartz => Some(RecipeId::MineQuartz),
        ItemId::Sulfur => Some(RecipeId::MineSulfur),
        ItemId::Bauxite => Some(RecipeId::MineBauxite),
        ItemId::Uranium => Some(RecipeId::MineUranium),
        ItemId::SAM => Some(RecipeId::MineSAM),
        ItemId::Water => Some(RecipeId::ExtractWater),
        ItemId::CrudeOil => Some(RecipeId::ExtractCrudeOil),
        ItemId::NitrogenGas => Some(RecipeId::ExtractNitrogenGas),
        _ => None,
    }
}

fn extractor_for_raw_resource(
    item: ItemId,
    _rate: f32,
    cfg: &OptimizerConfig,
) -> Result<(RecipeId, BuildingKind, f32, Option<NodePurity>), String> {
    let rid = miner_recipe_for_ore(item)
        .ok_or_else(|| format!("No extractor recipe configured for {}.", item.label()))?;
    if item.is_raw_ore() {
        let miner = best_allowed_miner(&cfg.allowed_buildings).ok_or_else(|| {
            "This chain requires a Miner (Mk.1/Mk.2/Mk.3), which is disabled in Allowed Buildings."
                .to_string()
        })?;
        let base_out = cfg.node_purity.extractor_rate(miner);
        Ok((rid, miner, base_out, Some(cfg.node_purity)))
    } else if item == ItemId::Water {
        if !cfg.allowed_buildings.contains(&BuildingKind::WaterExtractor) {
            return Err(
                "This chain requires Water Extractor (enable it in Allowed Buildings).".to_string(),
            );
        }
        Ok((
            rid,
            BuildingKind::WaterExtractor,
            cfg.node_purity.extractor_rate(BuildingKind::WaterExtractor),
            None,
        ))
    } else if item == ItemId::CrudeOil {
        if !cfg.allowed_buildings.contains(&BuildingKind::OilExtractor) {
            return Err(
                "This chain requires Oil Extractor (enable it in Allowed Buildings).".to_string(),
            );
        }
        Ok((
            rid,
            BuildingKind::OilExtractor,
            cfg.node_purity.extractor_rate(BuildingKind::OilExtractor),
            Some(cfg.node_purity),
        ))
    } else if item == ItemId::NitrogenGas {
        if !cfg
            .allowed_buildings
            .contains(&BuildingKind::ResourceWellExtractor)
        {
            return Err(
                "This chain requires Resource Well Extractor (enable it in Allowed Buildings)."
                    .to_string(),
            );
        }
        Ok((
            rid,
            BuildingKind::ResourceWellExtractor,
            cfg.node_purity
                .extractor_rate(BuildingKind::ResourceWellExtractor),
            Some(cfg.node_purity),
        ))
    } else {
        Err(format!("Unsupported raw resource {}.", item.label()))
    }
}

fn collect_demand(
    item: ItemId,
    rate: f32,
    cfg: &OptimizerConfig,
    demand: &mut BTreeMap<ItemId, f32>,
    depth_map: &mut HashMap<ItemId, usize>,
    current_depth: usize,
) -> Result<(), String> {
    if rate <= 0.0001 {
        return Ok(());
    }
    *demand.entry(item).or_insert(0.0) += rate;
    let entry = depth_map.entry(item).or_insert(current_depth);
    if current_depth > *entry {
        *entry = current_depth;
    }

    if item.is_raw_resource() {
        if cfg.include_miners {
            extractor_for_raw_resource(item, rate, cfg)?;
        }
        return Ok(());
    }

    let recipe = default_recipe_for_item(item, cfg.use_cast_screw)
        .ok_or_else(|| format!("No recipe configured for {}.", item.label()))?;

    if !cfg.allowed_buildings.contains(&recipe.building) {
        return Err(format!(
            "Crafting {} requires '{}' (enable it in Allowed Buildings).",
            item.label(),
            recipe.building.label()
        ));
    }

    let scale = rate / recipe.output.1;
    for &(in_item, in_rate) in recipe.inputs {
        collect_demand(
            in_item,
            in_rate * scale,
            cfg,
            demand,
            depth_map,
            current_depth + 1,
        )?;
    }

    Ok(())
}

#[derive(Clone, Copy)]
struct PortRef {
    building_id: u64,
    anchor: PortAnchor,
}

struct GroupPlacement {
    rate: f32,
    group_cx: f32,
    input_ports: Vec<(ItemId, f32, PortRef)>,
    output_port: PortRef,
}

struct PendingBelt {
    tier: BeltTier,
    start: PortRef,
    end: PortRef,
    rate_per_min: f32,
    item: ItemId,
    is_intra_group: bool,
}

pub fn solve_and_generate(cfg: &OptimizerConfig) -> Result<OptimizationResult, String> {
    let cancel = AtomicBool::new(false);
    solve_and_generate_with_progress(cfg, &cancel, &mut |_| {})
}

pub fn solve_and_generate_with_progress(
    cfg: &OptimizerConfig,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(OptimizerProgress),
) -> Result<OptimizationResult, String> {
    check_cancel(cancel)?;
    on_progress(OptimizerProgress {
        fraction: 0.04,
        stage: "Calculating production chain...".to_string(),
        detail: "Resolving recipes & raw inputs".to_string(),
    });

    let valid_targets: Vec<(ItemId, f32)> = cfg
        .targets
        .iter()
        .copied()
        .filter(|(_, r)| *r > 0.001)
        .collect();

    if valid_targets.is_empty() {
        return Err("Add at least 1 target output greater than 0/min.".to_string());
    }

    let mut demand: BTreeMap<ItemId, f32> = BTreeMap::new();
    let mut depth_from_target: HashMap<ItemId, usize> = HashMap::new();

    for &(item, rate) in &valid_targets {
        collect_demand(item, rate, cfg, &mut demand, &mut depth_from_target, 0)?;
    }

    let max_depth = depth_from_target.values().copied().max().unwrap_or(0);
    let mut layers: Vec<Vec<(ItemId, f32)>> = vec![Vec::new(); max_depth + 1];
    let mut raw_inputs: BTreeMap<ItemId, f32> = BTreeMap::new();

    for (&item, &rate) in &demand {
        if item.is_raw_resource() {
            raw_inputs.insert(item, rate);
            if !cfg.include_miners {
                continue;
            }
        }
        let d = max_depth - depth_from_target[&item];
        layers[d].push((item, rate));
    }

    // Use the modular planar engine directly for fluid/pipe chains and >2-input machines
    // (Manufacturer, Refinery, Packager, Blender, Particle Accelerator, Converter, Quantum Encoder).
    let needs_modular_engine = demand.keys().any(|it| it.is_fluid())
        || demand.keys().any(|&it| {
            !it.is_raw_resource()
                && default_recipe_for_item(it, cfg.use_cast_screw).map_or(false, |r| {
                    r.inputs.len() > 2
                        || matches!(
                            r.building,
                            BuildingKind::Manufacturer
                                | BuildingKind::Packager
                                | BuildingKind::Refinery
                                | BuildingKind::Blender
                                | BuildingKind::ParticleAccelerator
                                | BuildingKind::Converter
                                | BuildingKind::QuantumEncoder
                        )
                })
        });
    // Also go straight to the 0-crossing planar engine when no-overlap mode is active
    // and any 2-input stage has >= 2 machines (which mathematically requires bridges in a
    // shared 2-rail layered manifold), avoiding a wasted layered pass.
    let no_overlap_needs_planar = !cfg.allow_belt_overlap
        && demand.iter().any(|(&it, &rate)| {
            !it.is_raw_resource()
                && default_recipe_for_item(it, cfg.use_cast_screw).map_or(false, |r| {
                    let per = if cfg.use_overclock {
                        r.output.1 * 2.5
                    } else {
                        r.output.1
                    };
                    r.inputs.len() >= 2 && (rate / per.max(0.01)).ceil() as usize >= 2
                })
        });
    if needs_modular_engine || no_overlap_needs_planar {
        return solve_planar_modular(
            cfg,
            &valid_targets,
            &demand,
            &raw_inputs,
            cancel,
            on_progress,
        );
    }

    // Estimate total machines upfront so absurdly huge requests fail cleanly instead of OOMing.
    let mut est_machines: usize = 0;
    for (&item, &rate) in &demand {
        if item.is_raw_resource() {
            if cfg.include_miners {
                if let Ok((_, _, base_out, _)) = extractor_for_raw_resource(item, rate, cfg) {
                    let cap = if item.is_fluid() {
                        base_out.min(cfg.max_pipe.capacity_per_min())
                    } else {
                        base_out.min(cfg.max_belt.capacity_per_min())
                    };
                    let denom = if cfg.use_overclock {
                        (base_out * 2.5).min(if item.is_fluid() {
                            cfg.max_pipe.capacity_per_min()
                        } else {
                            cfg.max_belt.capacity_per_min()
                        })
                    } else {
                        cap
                    };
                    est_machines = est_machines.saturating_add((rate / denom.max(0.01)).ceil() as usize);
                }
            }
        } else if let Some(rec) = default_recipe_for_item(item, cfg.use_cast_screw) {
            let denom = if cfg.use_overclock {
                rec.output.1 * 2.5
            } else {
                rec.output.1
            };
            est_machines = est_machines.saturating_add((rate / denom.max(0.01)).ceil() as usize);
        }
    }
    if est_machines > MAX_OPTIMIZER_MACHINES {
        return Err(format!(
            "This factory requires ~{} machines (limit is {}). Lower target rates, enable Overclocking, or use higher Miner/Belt tiers.",
            est_machines, MAX_OPTIMIZER_MACHINES
        ));
    }

    on_progress(OptimizerProgress {
        fraction: 0.14,
        stage: "Planning machine stages & overclocking...".to_string(),
        detail: format!("~{} production/extraction machines", est_machines),
    });

    let mut stages: Vec<StageNodeSummary> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut bp = Blueprint::empty(if cfg.name.trim().is_empty() {
        "Optimal Factory".to_string()
    } else {
        cfg.name.clone()
    });

    let mut stage_placements: BTreeMap<ItemId, GroupPlacement> = BTreeMap::new();
    let mut pending_belts: Vec<PendingBelt> = Vec::new();
    let mut current_y: f32 = 4.0;
    let mut total_power_mw = 0.0_f32;
    let mut total_power_100_mw = 0.0_f32;
    let mut max_layer_width = 24.0_f32;

    struct PlannedGroup {
        item: ItemId,
        recipe_id: RecipeId,
        building: BuildingKind,
        rate: f32,
        exact: f32,
        max_clock_pct: f32,
        count: usize,
        clocks: Vec<f32>,
        shards: u32,
        slot_w: f32,
        machine_h: f32,
        group_w: f32,
        has_two_inputs: bool,
        purity: Option<NodePurity>,
    }

    let mut planned_layers: Vec<Vec<PlannedGroup>> = Vec::new();

    for layer in &layers {
        let mut pg_list = Vec::new();
        for &(item, rate) in layer {
            let (recipe_id, building, base_out, purity) = if item.is_raw_resource() {
                let res = extractor_for_raw_resource(item, rate, cfg)?;
                push_miner_belt_cap_warning(res.1, res.2, cfg, &mut warnings);
                res
            } else {
                let rec = default_recipe_for_item(item, cfg.use_cast_screw).expect("recipe exists");
                (rec.id, rec.building, rec.output.1, None)
            };

            let max_clock_pct = if building.is_miner() {
                ((cfg.max_belt.capacity_per_min() / base_out) * 100.0).clamp(1.0, 250.0)
            } else if building.is_extractor() {
                ((cfg.max_pipe.capacity_per_min() / base_out) * 100.0).clamp(1.0, 250.0)
            } else {
                250.0
            };
            let cap_clock_100 = max_clock_pct.clamp(1.0, 100.0);
            let eff_cap_100 = base_out * (cap_clock_100 / 100.0);
            let exact = rate / base_out;
            let count = (rate / eff_cap_100.max(0.01)).ceil().max(1.0) as usize;
            let clock_pct = if cfg.underclock_symmetric {
                ((exact / count as f32) * 100.0).clamp(1.0, cap_clock_100)
            } else {
                cap_clock_100
            };

            let (mw, mh) = building.size_m();
            let slot_w = (((mw + 2.0) / 2.0).ceil() * 2.0).max(8.0);
            let group_w = count as f32 * slot_w;
            let rec = recipe_by_id(recipe_id);
            pg_list.push(PlannedGroup {
                item,
                recipe_id,
                building,
                rate,
                exact,
                max_clock_pct,
                count,
                clocks: vec![clock_pct; count],
                shards: 0,
                slot_w,
                machine_h: mh,
                group_w,
                has_two_inputs: rec.inputs.len() >= 2,
                purity,
            });
        }

        if !pg_list.is_empty() {
            planned_layers.push(pg_list);
        }
    }

    // 0. Prioritized overclocking: Phase 1 = resource extraction (Miners), Phase 2 = production machines
    if cfg.use_overclock {
        let mut rem_shards = cfg.max_power_shards;
        let mut order: Vec<(usize, usize)> = Vec::new();
        for (li, layer) in planned_layers.iter().enumerate() {
            for (gi, _) in layer.iter().enumerate() {
                order.push((li, gi));
            }
        }
        order.sort_by(|&(l1, g1), &(l2, g2)| {
            let a = &planned_layers[l1][g1];
            let b = &planned_layers[l2][g2];
            b.building
                .is_miner()
                .cmp(&a.building.is_miner())
                .then_with(|| b.building.is_extractor().cmp(&a.building.is_extractor()))
                .then_with(|| production_priority(b.building).cmp(&production_priority(a.building)))
                .then_with(|| b.rate.total_cmp(&a.rate))
        });

        for (li, gi) in order {
            let pg = &mut planned_layers[li][gi];
            if pg.max_clock_pct > 100.01 {
                if let Some((new_count, new_clocks, spent)) =
                    allocate_overclock_for_group(pg.exact, pg.max_clock_pct, rem_shards)
                {
                    pg.count = new_count;
                    pg.clocks = new_clocks;
                    pg.shards = spent;
                    pg.group_w = new_count as f32 * pg.slot_w;
                    if let Some(ref mut rem) = rem_shards {
                        *rem = rem.saturating_sub(spent);
                    }
                }
            }
            if pg.building.is_miner() {
                let base_out = cfg.node_purity.extractor_rate(pg.building);
                push_miner_oc_belt_warning(
                    pg.building,
                    base_out,
                    pg.rate,
                    pg.count,
                    cfg,
                    &mut warnings,
                );
            }
        }
    }

    // 0b. Compute horizontal side_bias (left = -1, right = +1) bottom-up so two-input
    // machines receive input 0 on the left and input 1 on the right without crossing.
    let mut bias_accum: HashMap<ItemId, (f32, f32)> = HashMap::new();
    let mut side_bias: HashMap<ItemId, f32> = HashMap::new();
    for layer in planned_layers.iter().rev() {
        for pg in layer {
            let my_bias = bias_accum
                .get(&pg.item)
                .map(|&(sum, cnt)| if cnt > 0.0 { sum / cnt } else { 0.0 })
                .unwrap_or(0.0);
            side_bias.insert(pg.item, my_bias);
            let rec = recipe_by_id(pg.recipe_id);
            if rec.inputs.len() >= 2 {
                let e0 = bias_accum.entry(rec.inputs[0].0).or_insert((0.0, 0.0));
                e0.0 += -1.0 + my_bias * 0.25;
                e0.1 += 1.0;
                let e1 = bias_accum.entry(rec.inputs[1].0).or_insert((0.0, 0.0));
                e1.0 += 1.0 + my_bias * 0.25;
                e1.1 += 1.0;
            } else if rec.inputs.len() == 1 {
                let e0 = bias_accum.entry(rec.inputs[0].0).or_insert((0.0, 0.0));
                e0.0 += my_bias;
                e0.1 += 1.0;
            }
        }
    }
    for layer in &mut planned_layers {
        layer.sort_by(|a, b| {
            let ba = side_bias.get(&a.item).copied().unwrap_or(0.0);
            let bb = side_bias.get(&b.item).copied().unwrap_or(0.0);
            ba.total_cmp(&bb).then_with(|| a.item.cmp(&b.item))
        });
    }

    // Compute final layer widths and stage summaries after overclocking
    let group_gap = if cfg.allow_belt_overlap { 8.0_f32 } else { 12.0_f32 };
    let mut total_power_shards: u32 = 0;
    for pg_list in &planned_layers {
        let total_w: f32 = pg_list.iter().map(|g| g.group_w).sum::<f32>()
            + group_gap * (pg_list.len().saturating_sub(1) as f32);
        if total_w > max_layer_width {
            max_layer_width = total_w;
        }
        for pg in pg_list {
            let power_mw: f32 = pg
                .clocks
                .iter()
                .map(|&clk| power_at_clock(pg.building, clk))
                .sum();
            let power_100_mw = pg.count as f32 * pg.building.base_power_mw();
            let avg_clock = pg.clocks.iter().sum::<f32>() / pg.clocks.len().max(1) as f32;
            total_power_mw += power_mw;
            total_power_100_mw += power_100_mw;
            total_power_shards += pg.shards;

            stages.push(StageNodeSummary {
                recipe_id: pg.recipe_id,
                item: pg.item,
                building: pg.building,
                required_rate: pg.rate,
                machine_count: pg.count,
                clock_pct: avg_clock,
                machine_clocks: pg.clocks.clone(),
                power_shards: pg.shards,
                power_mw,
                power_100_mw,
            });
        }
    }

    let center_x = ((max_layer_width * 0.5) / FOUNDATION_SIZE_M).ceil() * FOUNDATION_SIZE_M + 8.0;

    // 1. Place all production stages and their local Splitters/Mergers
    for (layer_idx, pg_list) in planned_layers.iter().enumerate() {
        let any_two_inputs = pg_list.iter().any(|g| g.has_two_inputs);
        let any_multi_or_inputs = layer_idx > 0 || pg_list.iter().any(|g| !g.item.is_raw_ore());

        if any_two_inputs {
            current_y += if cfg.allow_belt_overlap { 20.0 } else { 26.0 };
        } else if any_multi_or_inputs {
            current_y += if cfg.allow_belt_overlap { 14.0 } else { 20.0 };
        }

        let max_mh = pg_list.iter().map(|g| g.machine_h).fold(8.0_f32, f32::max);
        let gap = group_gap;
        let total_w: f32 = pg_list.iter().map(|g| g.group_w).sum::<f32>()
            + gap * (pg_list.len().saturating_sub(1) as f32);
        let mut cursor_x = ((center_x - total_w * 0.5) / 2.0).round() * 2.0;

        let machine_center_y = current_y + max_mh * 0.5;

        for pg in pg_list {
            let group_left = cursor_x;
            let group_cx = group_left + pg.group_w * 0.5;
            let m_top = machine_center_y - pg.machine_h * 0.5;
            let m_bot = machine_center_y + pg.machine_h * 0.5;
            let rec = recipe_by_id(pg.recipe_id);

            let mut machine_ids = Vec::with_capacity(pg.count);
            let mut machine_xs = Vec::with_capacity(pg.count);

            for i in 0..pg.count {
                let mx = group_left + (i as f32 + 0.5) * pg.slot_w;
                let id = bp.alloc_id();
                bp.buildings.push(PlacedBuilding {
                    id,
                    kind: pg.building,
                    x: mx,
                    y: machine_center_y,
                    rotation: Rotation::Deg0,
                    recipe: Some(pg.recipe_id),
                    clock_pct: pg.clocks[i],
                    node_purity: pg.purity,
                });
                machine_ids.push(id);
                machine_xs.push(mx);
            }

            // Group output
            let output_port = if pg.count == 1 {
                PortRef {
                    building_id: machine_ids[0],
                    anchor: PortAnchor::directed([machine_xs[0], m_bot], [0.0, 1.0]),
                }
            } else if pg.count <= 3 {
                let merger_y = m_bot + 6.0;
                let merger_id = bp.alloc_id();
                bp.buildings.push(PlacedBuilding {
                    id: merger_id,
                    kind: BuildingKind::Merger,
                    x: group_cx,
                    y: merger_y,
                    rotation: Rotation::Deg0,
                    recipe: None,
                    clock_pct: 100.0,
                    node_purity: None,
                });

                let per_machine_out = pg.rate / pg.count as f32;
                let in_tier = choose_belt_tier(per_machine_out, cfg.max_belt, &mut warnings, pg.item);

                for (idx, &mx) in machine_xs.iter().enumerate() {
                    let (end_pos, end_dir) = if (mx - group_cx).abs() < 0.2 {
                        ([group_cx, merger_y - 2.0], [0.0, -1.0])
                    } else if mx < group_cx {
                        ([group_cx - 2.0, merger_y], [-1.0, 0.0])
                    } else {
                        ([group_cx + 2.0, merger_y], [1.0, 0.0])
                    };
                    pending_belts.push(PendingBelt {
                        tier: in_tier,
                        start: PortRef {
                            building_id: machine_ids[idx],
                            anchor: PortAnchor::directed([mx, m_bot], [0.0, 1.0]),
                        },
                        end: PortRef {
                            building_id: merger_id,
                            anchor: PortAnchor::directed(end_pos, end_dir),
                        },
                        rate_per_min: per_machine_out,
                        item: pg.item,
                        is_intra_group: true,
                    });
                }

                PortRef {
                    building_id: merger_id,
                    anchor: PortAnchor::directed([group_cx, merger_y + 2.0], [0.0, 1.0]),
                }
            } else {
                // Output manifold (N >= 4): left-half groups exit West (Deg90), right/center exit East (Deg270)
                let merger_y = m_bot + 6.0;
                let per_machine_out = pg.rate / pg.count as f32;
                let exit_west = group_cx < center_x - 1.0;
                let mut prev_merger: Option<(u64, f32)> = None;
                let mut last_out = PortRef {
                    building_id: machine_ids[0],
                    anchor: PortAnchor::directed([machine_xs[0], m_bot], [0.0, 1.0]),
                };

                if exit_west {
                    for step in 0..(pg.count - 1) {
                        let idx = pg.count - 2 - step;
                        let mx = machine_xs[idx];
                        let merger_id = bp.alloc_id();
                        bp.buildings.push(PlacedBuilding {
                            id: merger_id,
                            kind: BuildingKind::Merger,
                            x: mx,
                            y: merger_y,
                            rotation: Rotation::Deg90,
                            recipe: None,
                            clock_pct: 100.0,
                            node_purity: None,
                        });

                        let t_single =
                            choose_belt_tier(per_machine_out, cfg.max_belt, &mut warnings, pg.item);
                        pending_belts.push(PendingBelt {
                            tier: t_single,
                            start: PortRef {
                                building_id: machine_ids[idx],
                                anchor: PortAnchor::directed([mx, m_bot], [0.0, 1.0]),
                            },
                            end: PortRef {
                                building_id: merger_id,
                                anchor: PortAnchor::directed([mx, merger_y - 2.0], [0.0, -1.0]),
                            },
                            rate_per_min: per_machine_out,
                            item: pg.item,
                            is_intra_group: true,
                        });

                        let accum_rate = per_machine_out * (step + 1) as f32;
                        let t_accum =
                            choose_belt_tier(accum_rate, cfg.max_belt, &mut warnings, pg.item);
                        if let Some((pm_id, pm_x)) = prev_merger {
                            pending_belts.push(PendingBelt {
                                tier: t_accum,
                                start: PortRef {
                                    building_id: pm_id,
                                    anchor: PortAnchor::directed([pm_x - 2.0, merger_y], [-1.0, 0.0]),
                                },
                                end: PortRef {
                                    building_id: merger_id,
                                    anchor: PortAnchor::directed([mx + 2.0, merger_y], [1.0, 0.0]),
                                },
                                rate_per_min: accum_rate,
                                item: pg.item,
                                is_intra_group: true,
                            });
                        } else {
                            let right_idx = pg.count - 1;
                            pending_belts.push(PendingBelt {
                                tier: t_accum,
                                start: PortRef {
                                    building_id: machine_ids[right_idx],
                                    anchor: PortAnchor::directed(
                                        [machine_xs[right_idx], m_bot],
                                        [0.0, 1.0],
                                    ),
                                },
                                end: PortRef {
                                    building_id: merger_id,
                                    anchor: PortAnchor::directed([mx + 2.0, merger_y], [1.0, 0.0]),
                                },
                                rate_per_min: accum_rate,
                                item: pg.item,
                                is_intra_group: true,
                            });
                        }

                        prev_merger = Some((merger_id, mx));
                        last_out = PortRef {
                            building_id: merger_id,
                            anchor: PortAnchor::directed([mx - 2.0, merger_y], [-1.0, 0.0]),
                        };
                    }
                } else {
                    for idx in 1..pg.count {
                        let mx = machine_xs[idx];
                        let merger_id = bp.alloc_id();
                        bp.buildings.push(PlacedBuilding {
                            id: merger_id,
                            kind: BuildingKind::Merger,
                            x: mx,
                            y: merger_y,
                            rotation: Rotation::Deg270,
                            recipe: None,
                            clock_pct: 100.0,
                            node_purity: None,
                        });

                        let t_single =
                            choose_belt_tier(per_machine_out, cfg.max_belt, &mut warnings, pg.item);
                        pending_belts.push(PendingBelt {
                            tier: t_single,
                            start: PortRef {
                                building_id: machine_ids[idx],
                                anchor: PortAnchor::directed([mx, m_bot], [0.0, 1.0]),
                            },
                            end: PortRef {
                                building_id: merger_id,
                                anchor: PortAnchor::directed([mx, merger_y - 2.0], [0.0, -1.0]),
                            },
                            rate_per_min: per_machine_out,
                            item: pg.item,
                            is_intra_group: true,
                        });

                        let accum_rate = per_machine_out * idx as f32;
                        let t_accum =
                            choose_belt_tier(accum_rate, cfg.max_belt, &mut warnings, pg.item);
                        if let Some((pm_id, pm_x)) = prev_merger {
                            pending_belts.push(PendingBelt {
                                tier: t_accum,
                                start: PortRef {
                                    building_id: pm_id,
                                    anchor: PortAnchor::directed([pm_x + 2.0, merger_y], [1.0, 0.0]),
                                },
                                end: PortRef {
                                    building_id: merger_id,
                                    anchor: PortAnchor::directed([mx - 2.0, merger_y], [-1.0, 0.0]),
                                },
                                rate_per_min: accum_rate,
                                item: pg.item,
                                is_intra_group: true,
                            });
                        } else {
                            pending_belts.push(PendingBelt {
                                tier: t_accum,
                                start: PortRef {
                                    building_id: machine_ids[0],
                                    anchor: PortAnchor::directed([machine_xs[0], m_bot], [0.0, 1.0]),
                                },
                                end: PortRef {
                                    building_id: merger_id,
                                    anchor: PortAnchor::directed([mx - 2.0, merger_y], [-1.0, 0.0]),
                                },
                                rate_per_min: accum_rate,
                                item: pg.item,
                                is_intra_group: true,
                            });
                        }

                        prev_merger = Some((merger_id, mx));
                        last_out = PortRef {
                            building_id: merger_id,
                            anchor: PortAnchor::directed([mx + 2.0, merger_y], [1.0, 0.0]),
                        };
                    }
                }
                last_out
            };

            // Group inputs
            let mut input_ports = Vec::new();
            let scale = pg.rate / rec.output.1;
            for (in_idx, &(in_item, in_base_rate)) in rec.inputs.iter().enumerate() {
                let total_in_rate = in_base_rate * scale;
                let port_offset_x = if rec.inputs.len() >= 2 {
                    if in_idx == 0 {
                        -2.0
                    } else {
                        2.0
                    }
                } else {
                    0.0
                };

                if pg.count == 1 {
                    input_ports.push((
                        in_item,
                        total_in_rate,
                        PortRef {
                            building_id: machine_ids[0],
                            anchor: PortAnchor::directed(
                                [machine_xs[0] + port_offset_x, m_top],
                                [0.0, -1.0],
                            ),
                        },
                    ));
                } else if pg.count <= 3 {
                    let split_y = m_top - if in_idx == 0 { 6.0 } else { 12.0 };
                    let split_cx = group_cx + port_offset_x;
                    let split_id = bp.alloc_id();
                    bp.buildings.push(PlacedBuilding {
                        id: split_id,
                        kind: BuildingKind::Splitter,
                        x: split_cx,
                        y: split_y,
                        rotation: Rotation::Deg0,
                        recipe: None,
                        clock_pct: 100.0,
                        node_purity: None,
                    });

                    let per_machine_in = total_in_rate / pg.count as f32;
                    let out_tier =
                        choose_belt_tier(per_machine_in, cfg.max_belt, &mut warnings, in_item);

                    for (m_idx, &mx) in machine_xs.iter().enumerate() {
                        let target_x = mx + port_offset_x;
                        let (start_pos, start_dir) = if (target_x - split_cx).abs() < 0.2 {
                            ([split_cx, split_y + 2.0], [0.0, 1.0])
                        } else if target_x < split_cx {
                            ([split_cx - 2.0, split_y], [-1.0, 0.0])
                        } else {
                            ([split_cx + 2.0, split_y], [1.0, 0.0])
                        };
                        pending_belts.push(PendingBelt {
                            tier: out_tier,
                            start: PortRef {
                                building_id: split_id,
                                anchor: PortAnchor::directed(start_pos, start_dir),
                            },
                            end: PortRef {
                                building_id: machine_ids[m_idx],
                                anchor: PortAnchor::directed([target_x, m_top], [0.0, -1.0]),
                            },
                            rate_per_min: per_machine_in,
                            item: in_item,
                            is_intra_group: true,
                        });
                    }

                    input_ports.push((
                        in_item,
                        total_in_rate,
                        PortRef {
                            building_id: split_id,
                            anchor: PortAnchor::directed([split_cx, split_y - 2.0], [0.0, -1.0]),
                        },
                    ));
                } else {
                    // Input manifold (N >= 4): input 0 enters from West (Deg270), input 1 enters from East (Deg90)
                    let split_y = m_top - if in_idx == 0 { 6.0 } else { 12.0 };
                    let per_machine_in = total_in_rate / pg.count as f32;
                    let enter_from_east = in_idx >= 1;
                    let mut prev_split: Option<(u64, f32)> = None;
                    let mut entry_port = PortRef {
                        building_id: machine_ids[0],
                        anchor: PortAnchor::directed(
                            [machine_xs[0] + port_offset_x - 2.0, split_y],
                            [-1.0, 0.0],
                        ),
                    };

                    if enter_from_east {
                        for step in 0..(pg.count - 1) {
                            let m_idx = pg.count - 1 - step;
                            let sx = machine_xs[m_idx] + port_offset_x;
                            let split_id = bp.alloc_id();
                            bp.buildings.push(PlacedBuilding {
                                id: split_id,
                                kind: BuildingKind::Splitter,
                                x: sx,
                                y: split_y,
                                rotation: Rotation::Deg90,
                                recipe: None,
                                clock_pct: 100.0,
                                node_purity: None,
                            });
                            if step == 0 {
                                entry_port = PortRef {
                                    building_id: split_id,
                                    anchor: PortAnchor::directed([sx + 2.0, split_y], [1.0, 0.0]),
                                };
                            }

                            let t_branch =
                                choose_belt_tier(per_machine_in, cfg.max_belt, &mut warnings, in_item);
                            pending_belts.push(PendingBelt {
                                tier: t_branch,
                                start: PortRef {
                                    building_id: split_id,
                                    anchor: PortAnchor::directed([sx, split_y + 2.0], [0.0, 1.0]),
                                },
                                end: PortRef {
                                    building_id: machine_ids[m_idx],
                                    anchor: PortAnchor::directed([sx, m_top], [0.0, -1.0]),
                                },
                                rate_per_min: per_machine_in,
                                item: in_item,
                                is_intra_group: true,
                            });

                            if let Some((ps_id, ps_x)) = prev_split {
                                let rem_rate = total_in_rate - per_machine_in * (step as f32);
                                let t_rem =
                                    choose_belt_tier(rem_rate, cfg.max_belt, &mut warnings, in_item);
                                pending_belts.push(PendingBelt {
                                    tier: t_rem,
                                    start: PortRef {
                                        building_id: ps_id,
                                        anchor: PortAnchor::directed([ps_x - 2.0, split_y], [-1.0, 0.0]),
                                    },
                                    end: PortRef {
                                        building_id: split_id,
                                        anchor: PortAnchor::directed([sx + 2.0, split_y], [1.0, 0.0]),
                                    },
                                    rate_per_min: rem_rate,
                                    item: in_item,
                                    is_intra_group: true,
                                });
                            }

                            prev_split = Some((split_id, sx));
                        }

                        if let Some((last_sid, last_sx)) = prev_split {
                            let first_mx = machine_xs[0] + port_offset_x;
                            let t_last =
                                choose_belt_tier(per_machine_in, cfg.max_belt, &mut warnings, in_item);
                            pending_belts.push(PendingBelt {
                                tier: t_last,
                                start: PortRef {
                                    building_id: last_sid,
                                    anchor: PortAnchor::directed([last_sx - 2.0, split_y], [-1.0, 0.0]),
                                },
                                end: PortRef {
                                    building_id: machine_ids[0],
                                    anchor: PortAnchor::directed([first_mx, m_top], [0.0, -1.0]),
                                },
                                rate_per_min: per_machine_in,
                                item: in_item,
                                is_intra_group: true,
                            });
                        }
                    } else {
                        for m_idx in 0..(pg.count - 1) {
                            let sx = machine_xs[m_idx] + port_offset_x;
                            let split_id = bp.alloc_id();
                            bp.buildings.push(PlacedBuilding {
                                id: split_id,
                                kind: BuildingKind::Splitter,
                                x: sx,
                                y: split_y,
                                rotation: Rotation::Deg270,
                                recipe: None,
                                clock_pct: 100.0,
                                node_purity: None,
                            });
                            if m_idx == 0 {
                                entry_port = PortRef {
                                    building_id: split_id,
                                    anchor: PortAnchor::directed([sx - 2.0, split_y], [-1.0, 0.0]),
                                };
                            }

                            let t_branch =
                                choose_belt_tier(per_machine_in, cfg.max_belt, &mut warnings, in_item);
                            pending_belts.push(PendingBelt {
                                tier: t_branch,
                                start: PortRef {
                                    building_id: split_id,
                                    anchor: PortAnchor::directed([sx, split_y + 2.0], [0.0, 1.0]),
                                },
                                end: PortRef {
                                    building_id: machine_ids[m_idx],
                                    anchor: PortAnchor::directed([sx, m_top], [0.0, -1.0]),
                                },
                                rate_per_min: per_machine_in,
                                item: in_item,
                                is_intra_group: true,
                            });

                            if let Some((ps_id, ps_x)) = prev_split {
                                let rem_rate = total_in_rate - per_machine_in * (m_idx as f32);
                                let t_rem =
                                    choose_belt_tier(rem_rate, cfg.max_belt, &mut warnings, in_item);
                                pending_belts.push(PendingBelt {
                                    tier: t_rem,
                                    start: PortRef {
                                        building_id: ps_id,
                                        anchor: PortAnchor::directed([ps_x + 2.0, split_y], [1.0, 0.0]),
                                    },
                                    end: PortRef {
                                        building_id: split_id,
                                        anchor: PortAnchor::directed([sx - 2.0, split_y], [-1.0, 0.0]),
                                    },
                                    rate_per_min: rem_rate,
                                    item: in_item,
                                    is_intra_group: true,
                                });
                            }

                            prev_split = Some((split_id, sx));
                        }

                        if let Some((last_sid, last_sx)) = prev_split {
                            let last_mx = machine_xs[pg.count - 1] + port_offset_x;
                            let t_last =
                                choose_belt_tier(per_machine_in, cfg.max_belt, &mut warnings, in_item);
                            pending_belts.push(PendingBelt {
                                tier: t_last,
                                start: PortRef {
                                    building_id: last_sid,
                                    anchor: PortAnchor::directed([last_sx + 2.0, split_y], [1.0, 0.0]),
                                },
                                end: PortRef {
                                    building_id: machine_ids[pg.count - 1],
                                    anchor: PortAnchor::directed([last_mx, m_top], [0.0, -1.0]),
                                },
                                rate_per_min: per_machine_in,
                                item: in_item,
                                is_intra_group: true,
                            });
                        }
                    }

                    input_ports.push((in_item, total_in_rate, entry_port));
                }
            }

            stage_placements.insert(
                pg.item,
                GroupPlacement {
                    rate: pg.rate,
                    group_cx,
                    input_ports,
                    output_port,
                },
            );

            cursor_x += pg.group_w + gap;
        }

        let has_mergers = pg_list.iter().any(|g| g.count > 1);
        current_y += max_mh
            + if cfg.allow_belt_overlap {
                if has_mergers { 18.0 } else { 12.0 }
            } else if has_mergers {
                24.0
            } else {
                18.0
            };
    }

    // 2. Gather ALL destinations (downstream stages and final storage containers)
    let mut consumers_by_item: BTreeMap<ItemId, Vec<(f32, PortRef)>> = BTreeMap::new();
    for gp in stage_placements.values() {
        for &(in_item, in_rate, port_ref) in &gp.input_ports {
            consumers_by_item
                .entry(in_item)
                .or_default()
                .push((in_rate, port_ref));
        }
    }

    if cfg.include_containers {
        let cont_y = current_y + 8.0;
        let mut sorted_targets = valid_targets.clone();
        sorted_targets.sort_by(|&(item_a, _), &(item_b, _)| {
            let key = |it: ItemId| -> (f32, f32) {
                if let Some(gp) = stage_placements.get(&it) {
                    (gp.output_port.anchor.pos[0], gp.group_cx)
                } else {
                    (center_x, center_x)
                }
            };
            let ka = key(item_a);
            let kb = key(item_b);
            ka.0.total_cmp(&kb.0).then_with(|| ka.1.total_cmp(&kb.1))
        });

        let mut desired_xs: Vec<f32> = sorted_targets
            .iter()
            .map(|&(it, _)| {
                let px = stage_placements
                    .get(&it)
                    .map(|gp| gp.output_port.anchor.pos[0])
                    .unwrap_or(center_x);
                (px / 2.0).round() * 2.0
            })
            .collect();

        let min_spacing = 10.0_f32;
        for i in 1..desired_xs.len() {
            if desired_xs[i] < desired_xs[i - 1] + min_spacing {
                desired_xs[i] = desired_xs[i - 1] + min_spacing;
            }
        }

        for (idx, &(t_item, t_rate)) in sorted_targets.iter().enumerate() {
            let cx = desired_xs[idx];
            let cid = bp.alloc_id();
            bp.buildings.push(PlacedBuilding {
                id: cid,
                kind: BuildingKind::StorageContainer,
                x: cx,
                y: cont_y,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            });
            consumers_by_item.entry(t_item).or_default().push((
                t_rate,
                PortRef {
                    building_id: cid,
                    anchor: PortAnchor::directed([cx, cont_y - 5.0], [0.0, -1.0]),
                },
            ));
        }
    }

    // 3. Place inter-stage distribution Splitters without overlapping existing buildings
    for (prod_item, mut destinations) in consumers_by_item {
        let Some(prod) = stage_placements.get(&prod_item) else {
            continue;
        };
        if destinations.is_empty() {
            continue;
        }
        if destinations.len() == 1 {
            let (rate, dest_ref) = destinations[0];
            let tier = choose_belt_tier(rate, cfg.max_belt, &mut warnings, prod_item);
            pending_belts.push(PendingBelt {
                tier,
                start: prod.output_port,
                end: dest_ref,
                rate_per_min: rate,
                item: prod_item,
                is_intra_group: false,
            });
        } else {
            destinations.sort_by(|a, b| {
                a.1.anchor.pos[0]
                    .total_cmp(&b.1.anchor.pos[0])
                    .then_with(|| a.1.anchor.pos[1].total_cmp(&b.1.anchor.pos[1]))
            });

            let px = prod.output_port.anchor.pos[0];
            let py = prod.output_port.anchor.pos[1];
            let min_dest_y = destinations
                .iter()
                .map(|d| d.1.anchor.pos[1])
                .fold(f32::INFINITY, f32::min);
            let preferred_y = ((py + min_dest_y) * 0.5)
                .min(min_dest_y - 4.0)
                .max(py + 4.0);

            let (sx, sy) = find_free_splitter_spot(&bp, px, preferred_y);
            let split_id = bp.alloc_id();
            bp.buildings.push(PlacedBuilding {
                id: split_id,
                kind: BuildingKind::Splitter,
                x: sx,
                y: sy,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            });

            let trunk_tier = choose_belt_tier(prod.rate, cfg.max_belt, &mut warnings, prod_item);
            pending_belts.push(PendingBelt {
                tier: trunk_tier,
                start: prod.output_port,
                end: PortRef {
                    building_id: split_id,
                    anchor: PortAnchor::directed([sx, sy - 2.0], [0.0, -1.0]),
                },
                rate_per_min: prod.rate,
                item: prod_item,
                is_intra_group: false,
            });

            let mut active_split_id = split_id;
            let mut active_sx = sx;
            let mut active_sy = sy;

            let total_dests = destinations.len();
            // Sort destinations in clockwise angular order from East (0) -> South (+pi/2) -> West (+pi)
            // so branches leaving the same Splitter never twist or cross each other.
            let angle_from_splitter = |dx: f32, dy: f32| -> f32 {
                let mut a = (dy - active_sy).atan2(dx - active_sx);
                if a < -std::f32::consts::FRAC_PI_2 {
                    a += std::f32::consts::TAU;
                }
                a
            };
            destinations.sort_by(|a, b| {
                angle_from_splitter(a.1.anchor.pos[0], a.1.anchor.pos[1])
                    .total_cmp(&angle_from_splitter(b.1.anchor.pos[0], b.1.anchor.pos[1]))
            });

            let two_dest_slots: Option<[u8; 2]> = if total_dests == 2 {
                let a0 = angle_from_splitter(
                    destinations[0].1.anchor.pos[0],
                    destinations[0].1.anchor.pos[1],
                );
                let a1 = angle_from_splitter(
                    destinations[1].1.anchor.pos[0],
                    destinations[1].1.anchor.pos[1],
                );
                if a0 < 1.2 && a1 > 2.0 {
                    Some([2, 0]) // East & West
                } else if a0 < std::f32::consts::FRAC_PI_2 {
                    Some([2, 1]) // East & South
                } else {
                    Some([1, 0]) // South & West
                }
            } else {
                None
            };

            for (idx, (rate, dest_ref)) in destinations.into_iter().enumerate() {
                let remaining = total_dests - idx;
                if idx >= 2 && remaining > 1 {
                    let (nx, ny) = find_free_splitter_spot(&bp, active_sx + 6.0, active_sy);
                    let next_split_id = bp.alloc_id();
                    bp.buildings.push(PlacedBuilding {
                        id: next_split_id,
                        kind: BuildingKind::Splitter,
                        x: nx,
                        y: ny,
                        rotation: Rotation::Deg0,
                        recipe: None,
                        clock_pct: 100.0,
                        node_purity: None,
                    });
                    let rem_rate = rate * remaining as f32;
                    let link_tier =
                        choose_belt_tier(rem_rate, cfg.max_belt, &mut warnings, prod_item);
                    pending_belts.push(PendingBelt {
                        tier: link_tier,
                        start: PortRef {
                            building_id: active_split_id,
                            anchor: PortAnchor::directed([active_sx + 2.0, active_sy], [1.0, 0.0]),
                        },
                        end: PortRef {
                            building_id: next_split_id,
                            anchor: PortAnchor::directed([nx, ny - 2.0], [0.0, -1.0]),
                        },
                        rate_per_min: rem_rate,
                        item: prod_item,
                        is_intra_group: false,
                    });
                    active_split_id = next_split_id;
                    active_sx = nx;
                    active_sy = ny;
                }

                let local_slot = if let Some(slots) = two_dest_slots {
                    slots[idx]
                } else {
                    match idx % 3 {
                        0 => 2, // East
                        1 => 1, // South
                        _ => 0, // West
                    }
                };
                let (out_pos, out_dir) = match local_slot {
                    0 => ([active_sx - 2.0, active_sy], [-1.0, 0.0]),
                    1 => ([active_sx, active_sy + 2.0], [0.0, 1.0]),
                    _ => ([active_sx + 2.0, active_sy], [1.0, 0.0]),
                };
                let tier = choose_belt_tier(rate, cfg.max_belt, &mut warnings, prod_item);
                pending_belts.push(PendingBelt {
                    tier,
                    start: PortRef {
                        building_id: active_split_id,
                        anchor: PortAnchor::directed(out_pos, out_dir),
                    },
                    end: dest_ref,
                    rate_per_min: rate,
                    item: prod_item,
                    is_intra_group: false,
                });
            }
        }
    }

    // 4. Reserve all port stubs, order short/intra-group belts first, then route every belt
    let mut reserved_stubs: HashSet<(i32, i32)> = HashSet::new();
    for pb in &pending_belts {
        for c in compute_port_stub_cells(pb.start.anchor, &bp.buildings) {
            reserved_stubs.insert(c);
        }
        for c in compute_port_stub_cells(pb.end.anchor, &bp.buildings) {
            reserved_stubs.insert(c);
        }
    }

    pending_belts.sort_by(|a, b| {
        let da = (a.start.anchor.pos[0] - a.end.anchor.pos[0]).abs()
            + (a.start.anchor.pos[1] - a.end.anchor.pos[1]).abs();
        let db = (b.start.anchor.pos[0] - b.end.anchor.pos[0]).abs()
            + (b.start.anchor.pos[1] - b.end.anchor.pos[1]).abs();
        b.is_intra_group
            .cmp(&a.is_intra_group)
            .then_with(|| da.total_cmp(&db))
    });

    let total_belts = pending_belts.len();
    on_progress(OptimizerProgress {
        fraction: 0.30,
        stage: "Routing conveyor belts...".to_string(),
        detail: format!("0 / {} belts ({} buildings)", total_belts, bp.buildings.len()),
    });

    for (bi, pb) in pending_belts.into_iter().enumerate() {
        check_cancel(cancel)?;
        let points = route_belt_with_reservations(
            pb.start.anchor,
            pb.end.anchor,
            &bp.buildings,
            &bp.belts,
            &reserved_stubs,
            cfg.allow_belt_overlap,
        );
        let from_port_idx =
            bp.find_port_index(pb.start.building_id, pb.start.anchor.pos, Some(PortKind::Output))
                .or_else(|| bp.find_port_index(pb.start.building_id, pb.start.anchor.pos, None));
        let to_port_idx =
            bp.find_port_index(pb.end.building_id, pb.end.anchor.pos, Some(PortKind::Input))
                .or_else(|| bp.find_port_index(pb.end.building_id, pb.end.anchor.pos, None));
        let id = bp.alloc_id();
        bp.belts.push(BeltSegment {
            id,
            tier: pb.tier,
            points,
            from_building: Some(pb.start.building_id),
            from_port_idx,
            to_building: Some(pb.end.building_id),
            to_port_idx,
            rate_per_min: Some(pb.rate_per_min),
            item: Some(pb.item),
        });
        if total_belts > 0 && (bi % 4 == 0 || bi + 1 == total_belts) {
            let frac = 0.30 + 0.58 * ((bi + 1) as f32 / total_belts as f32);
            on_progress(OptimizerProgress {
                fraction: frac,
                stage: "Routing conveyor belts...".to_string(),
                detail: format!("{} / {} belts", bi + 1, total_belts),
            });
        }
    }

    if !cfg.allow_belt_overlap {
        check_cancel(cancel)?;
        let compact_crossings = find_conduit_crossings(&bp.belts, &bp.pipes).len();
        let compact_collinear = find_conduit_collinear_overlaps(&bp.belts, &bp.pipes).len();
        if compact_crossings > 0 || compact_collinear > 0 {
            on_progress(OptimizerProgress {
                fraction: 0.32,
                stage: "Optimizing 0-crossing planar layout...".to_string(),
                detail: "Eliminating belt bridges".to_string(),
            });
            match solve_planar_modular(
                cfg,
                &valid_targets,
                &demand,
                &raw_inputs,
                cancel,
                on_progress,
            ) {
                Ok(planar_res) => {
                    let planar_crossings = find_conduit_crossings(
                        &planar_res.blueprint.belts,
                        &planar_res.blueprint.pipes,
                    )
                    .len();
                    let planar_collinear = find_conduit_collinear_overlaps(
                        &planar_res.blueprint.belts,
                        &planar_res.blueprint.pipes,
                    )
                    .len();
                    if (planar_crossings + planar_collinear)
                        < (compact_crossings + compact_collinear)
                    {
                        return Ok(planar_res);
                    }
                }
                Err(e) if e.contains("cancelled") => return Err(e),
                Err(_) => {}
            }
            warnings.push(format!(
                "{} perpendicular bridge crossing(s) (inevitable in 2D for 2-input manifolds) and {} collinear overlap(s).",
                compact_crossings,
                compact_collinear
            ));
        }
    }

    // In Vertical mode, rotate wide layered layouts 90° so they flow tall & narrow (Left -> Right).
    if cfg.layout_mode == LayoutMode::Vertical {
        if let Some((min_x, min_y, max_x, max_y)) = bp.bounding_box_m() {
            if (max_x - min_x) > (max_y - min_y) * 1.15 {
                bp.rotate_ccw_90();
            }
        }
    }

    on_progress(OptimizerProgress {
        fraction: 0.94,
        stage: "Painting foundations & summary...".to_string(),
        detail: format!("{} buildings", bp.buildings.len()),
    });
    paint_foundations_smart(&mut bp);

    let overlaps = bp.find_overlapping_ids();
    if !overlaps.is_empty() {
        warnings.push(format!(
            "Warning: {} building(s) are overlapping in the auto-layout; you can move them on the canvas.",
            overlaps.len()
        ));
    }

    Ok(OptimizationResult {
        blueprint: bp,
        stages,
        raw_inputs,
        total_power_mw,
        total_power_100_mw,
        total_power_shards,
        warnings,
    })
}

fn production_priority(kind: BuildingKind) -> u8 {
    match kind {
        BuildingKind::MinerMk1
        | BuildingKind::MinerMk2
        | BuildingKind::MinerMk3
        | BuildingKind::WaterExtractor
        | BuildingKind::OilExtractor
        | BuildingKind::ResourceWellExtractor => 10,
        BuildingKind::QuantumEncoder => 9,
        BuildingKind::ParticleAccelerator => 8,
        BuildingKind::Converter => 7,
        BuildingKind::Blender => 6,
        BuildingKind::Manufacturer => 5,
        BuildingKind::Refinery | BuildingKind::Packager => 4,
        BuildingKind::Assembler => 3,
        BuildingKind::Foundry => 2,
        BuildingKind::Constructor => 1,
        _ => 0,
    }
}

fn pack_overclock(exact: f32, count: usize, max_clock_pct: f32) -> Option<(Vec<f32>, u32)> {
    let max_extra = (max_clock_pct / 100.0) - 1.0;
    if max_extra <= 0.001 {
        return None;
    }
    let mut extra = (exact - count as f32).max(0.0);
    let mut clocks = Vec::with_capacity(count);
    for _ in 0..count {
        let add = extra.min(max_extra);
        clocks.push((1.0 + add) * 100.0);
        extra -= add;
    }
    if extra > 0.01 {
        return None;
    }
    let shards: u32 = clocks.iter().map(|&c| power_shards_for_clock(c)).sum();
    Some((clocks, shards))
}

fn allocate_overclock_for_group(
    exact: f32,
    max_clock_pct: f32,
    rem_shards: Option<u32>,
) -> Option<(usize, Vec<f32>, u32)> {
    let base_count = exact.ceil().max(1.0) as usize;
    if base_count <= 1 || max_clock_pct <= 100.01 {
        return None;
    }
    let min_count = (exact / (max_clock_pct / 100.0)).ceil().max(1.0) as usize;
    if min_count >= base_count {
        return None;
    }
    let budget = rem_shards.unwrap_or(u32::MAX);

    for c in min_count..base_count {
        let sym_clock = ((exact / c as f32) * 100.0).clamp(1.0, max_clock_pct);
        let sym_shards = c as u32 * power_shards_for_clock(sym_clock);
        if sym_clock <= max_clock_pct + 0.01 && sym_shards <= budget {
            return Some((c, vec![sym_clock; c], sym_shards));
        }

        if let Some((packed_clocks, packed_shards)) = pack_overclock(exact, c, max_clock_pct) {
            if packed_shards <= budget {
                return Some((c, packed_clocks, packed_shards));
            }
        }
    }

    None
}

fn find_free_splitter_spot(bp: &Blueprint, target_x: f32, target_y: f32) -> (f32, f32) {
    let bx = (target_x / 2.0).round() * 2.0;
    let by = (target_y / 2.0).round() * 2.0;
    let offsets = [
        (0.0, 0.0),
        (0.0, 2.0),
        (0.0, -2.0),
        (4.0, 0.0),
        (-4.0, 0.0),
        (6.0, 2.0),
        (-6.0, 2.0),
        (0.0, 4.0),
        (8.0, 0.0),
        (-8.0, 0.0),
    ];
    for (ox, oy) in offsets {
        let candidate = PlacedBuilding {
            id: 0,
            kind: BuildingKind::Splitter,
            x: bx + ox,
            y: by + oy,
            rotation: Rotation::Deg0,
            recipe: None,
            clock_pct: 100.0,
            node_purity: None,
        };
        if !bp.overlaps_any(&candidate, None) {
            return (bx + ox, by + oy);
        }
    }
    (bx, by)
}

fn choose_belt_tier(
    rate: f32,
    max_belt: BeltTier,
    warnings: &mut Vec<String>,
    item: ItemId,
) -> BeltTier {
    let needed = BeltTier::min_for_rate(rate);
    if rate > max_belt.capacity_per_min() + 0.01 {
        let msg = format!(
            "Flow of {} ({:.1}/m) exceeds your {} limit ({:.0}/m).",
            item.label(),
            rate,
            max_belt.short_label(),
            max_belt.capacity_per_min()
        );
        if !warnings.contains(&msg) {
            warnings.push(msg);
        }
    }
    needed
}

const PLANAR_COL_GAP: f32 = 8.0;
const PLANAR_ROW_GAP: f32 = 8.0;

fn snap2(v: f32) -> f32 {
    (v / 2.0).round() * 2.0
}

fn snap2_up(v: f32) -> f32 {
    (v / 2.0).ceil() * 2.0
}

fn center_offset_2(outer_w: f32, inner_w: f32) -> f32 {
    (((outer_w - inner_w).max(0.0) * 0.5) / 2.0).floor() * 2.0
}

#[derive(Debug, Clone)]
enum PlanarNode {
    External {
        #[allow(dead_code)]
        item: ItemId,
        #[allow(dead_code)]
        rate: f32,
    },
    OpenInput {
        item: ItemId,
        rate: f32,
    },
    Stage {
        item: ItemId,
        recipe: RecipeId,
        building: BuildingKind,
        count: usize,
        clocks: Vec<f32>,
        rate: f32,
        purity: Option<NodePurity>,
        children: Vec<PlanarNode>,
    },
    ParallelColumns {
        item: ItemId,
        rate: f32,
        columns: Vec<PlanarNode>,
    },
    HoistedDiamond {
        feeder: Box<PlanarNode>,
        feeder_item: ItemId,
        feeder_rate: f32,
        left: Box<PlanarNode>,
        right: Box<PlanarNode>,
        bottom_item: ItemId,
        bottom_recipe: RecipeId,
        bottom_building: BuildingKind,
        bottom_clock: f32,
        bottom_rate: f32,
    },
}

enum TopPlanarGroup {
    Single {
        item: ItemId,
        rate: f32,
        node: PlanarNode,
    },
    SharedFeeder {
        feeder: PlanarNode,
        feeder_item: ItemId,
        feeder_rate: f32,
        branches: Vec<(ItemId, f32, PlanarNode)>,
    },
}

struct PlanarShardBudget {
    miner_rem: Option<u32>,
    prod_rem: Option<u32>,
}

fn compute_group_clocks(
    exact: f32,
    max_clock_pct: f32,
    underclock_symmetric: bool,
    use_overclock: bool,
    budget: &mut Option<u32>,
) -> (usize, Vec<f32>) {
    let cap_clock_100 = max_clock_pct.clamp(1.0, 100.0);
    let max_per_machine = (cap_clock_100 / 100.0).max(0.01);
    let base_count = (exact / max_per_machine).ceil().max(1.0) as usize;
    if use_overclock && max_clock_pct > 100.01 {
        if let Some((oc_count, oc_clocks, spent)) =
            allocate_overclock_for_group(exact, max_clock_pct, *budget)
        {
            if let Some(ref mut rem) = budget {
                *rem = rem.saturating_sub(spent);
            }
            return (oc_count, oc_clocks);
        }
    }
    let clock = if underclock_symmetric {
        ((exact / base_count as f32) * 100.0).clamp(1.0, cap_clock_100)
    } else {
        cap_clock_100
    };
    (base_count, vec![clock; base_count])
}

fn choose_pipe_tier(
    rate: f32,
    max_pipe: PipeTier,
    warnings: &mut Vec<String>,
    item: ItemId,
) -> PipeTier {
    let needed = PipeTier::min_for_rate(rate);
    if rate > max_pipe.capacity_per_min() + 0.01 {
        let msg = format!(
            "Flow of {} ({:.1} m³/m) exceeds your {} limit ({:.0} m³/m).",
            item.label(),
            rate,
            max_pipe.short_label(),
            max_pipe.capacity_per_min()
        );
        if !warnings.contains(&msg) {
            warnings.push(msg);
        }
    }
    needed
}

fn splitter_kind_for(item: ItemId) -> BuildingKind {
    if item.is_fluid() {
        BuildingKind::PipelineJunctionCross
    } else {
        BuildingKind::Splitter
    }
}

fn merger_kind_for(item: ItemId) -> BuildingKind {
    if item.is_fluid() {
        BuildingKind::PipelineJunctionCross
    } else {
        BuildingKind::Merger
    }
}

fn input_port_local_xs(building: BuildingKind, inputs: &[(ItemId, f32)]) -> Vec<f32> {
    let mut belt_xs: Vec<f32> = building
        .ports()
        .iter()
        .filter(|p| p.kind == PortKind::Input && p.medium == PortMedium::Belt)
        .map(|p| p.local_x)
        .collect();
    belt_xs.sort_by(|a, b| a.total_cmp(b));
    let mut pipe_xs: Vec<f32> = building
        .ports()
        .iter()
        .filter(|p| p.kind == PortKind::Input && p.medium == PortMedium::Pipe)
        .map(|p| p.local_x)
        .collect();
    pipe_xs.sort_by(|a, b| a.total_cmp(b));

    let mut bi = 0usize;
    let mut pi = 0usize;
    let mut res = Vec::with_capacity(inputs.len());
    for &(item, _) in inputs {
        if item.is_fluid() {
            let x = pipe_xs.get(pi).copied().unwrap_or(0.0);
            pi += 1;
            res.push(x);
        } else {
            let x = belt_xs.get(bi).copied().unwrap_or(0.0);
            bi += 1;
            res.push(x);
        }
    }
    res
}

fn output_port_local_x(building: BuildingKind, out_item: ItemId) -> f32 {
    let want = if out_item.is_fluid() {
        PortMedium::Pipe
    } else {
        PortMedium::Belt
    };
    building
        .ports()
        .iter()
        .find(|p| p.kind == PortKind::Output && p.medium == want)
        .map(|p| p.local_x)
        .unwrap_or(0.0)
}

fn max_conduit_cap(item: ItemId, cfg: &OptimizerConfig) -> f32 {
    if item.is_fluid() {
        cfg.max_pipe.capacity_per_min()
    } else {
        cfg.max_belt.capacity_per_min()
    }
}

fn estimate_planar_machines(
    item: ItemId,
    rate: f32,
    cfg: &OptimizerConfig,
    depth: usize,
) -> usize {
    if depth > 14 {
        return MAX_OPTIMIZER_MACHINES;
    }
    if item.is_raw_resource() {
        if !cfg.include_miners {
            return 0;
        }
        if let Ok((_, _, base_out, _)) = extractor_for_raw_resource(item, rate, cfg) {
            let cap = max_conduit_cap(item, cfg);
            let per = if cfg.use_overclock {
                (base_out * 2.5).min(cap)
            } else {
                base_out.min(cap)
            };
            return (rate / per.max(0.01)).ceil().max(1.0) as usize;
        }
        return 1;
    }
    let Some(rec) = default_recipe_for_item(item, cfg.use_cast_screw) else {
        return 1;
    };
    let per = if cfg.use_overclock {
        rec.output.1 * 2.5
    } else {
        rec.output.1
    };
    let count = (rate / per.max(0.01)).ceil().max(1.0) as usize;
    let scale = rate / rec.output.1;
    let mut sub = count;
    for &(in_item, in_base) in rec.inputs {
        sub = sub.saturating_add(estimate_planar_machines(
            in_item,
            in_base * scale,
            cfg,
            depth + 1,
        ));
        if sub > MAX_OPTIMIZER_MACHINES {
            return MAX_OPTIMIZER_MACHINES;
        }
    }
    sub
}

fn build_planar_node(
    item: ItemId,
    rate: f32,
    cfg: &OptimizerConfig,
    shards: &mut PlanarShardBudget,
    cancel: &AtomicBool,
    depth: usize,
    total_machines: &mut usize,
) -> Result<PlanarNode, String> {
    check_cancel(cancel)?;
    if item.is_raw_resource() {
        if !cfg.include_miners {
            return Ok(PlanarNode::External { item, rate });
        }
        let (recipe, building, base_out, purity) = extractor_for_raw_resource(item, rate, cfg)?;
        let exact = rate / base_out;
        let conduit_cap = max_conduit_cap(item, cfg);
        let max_clock = ((conduit_cap / base_out) * 100.0).clamp(1.0, 250.0);
        let (count, clocks) = compute_group_clocks(
            exact,
            max_clock,
            cfg.underclock_symmetric,
            cfg.use_overclock,
            &mut shards.miner_rem,
        );
        *total_machines = total_machines.saturating_add(count);
        if *total_machines > MAX_OPTIMIZER_MACHINES {
            return Err(format!(
                "This factory exceeds the safety limit of {} machines. Lower target rates, enable Overclocking, or use higher Miner/Belt tiers.",
                MAX_OPTIMIZER_MACHINES
            ));
        }
        return Ok(PlanarNode::Stage {
            item,
            recipe,
            building,
            count,
            clocks,
            rate,
            purity,
            children: Vec::new(),
        });
    }

    let rec = default_recipe_for_item(item, cfg.use_cast_screw)
        .ok_or_else(|| format!("No recipe configured for {}.", item.label()))?;
    let exact = rate / rec.output.1;
    let (count, clocks) = compute_group_clocks(
        exact,
        250.0,
        cfg.underclock_symmetric,
        cfg.use_overclock,
        &mut shards.prod_rem,
    );

    if rec.inputs.len() >= 2 && count >= 2 {
        // Use 0-crossing ParallelColumns to guarantee 0 bridges whenever no-overlap mode is active
        // (up to a generous 3,600-machine budget), while still falling back to shared multi-input
        // manifold rows on truly gigantic late-game trees to prevent exponential OOM blowups.
        let est_single = estimate_planar_machines(item, rate / count as f32, cfg, depth);
        let est_parallel = est_single.saturating_mul(count);
        let (max_depth, max_count, max_budget) = if !cfg.allow_belt_overlap {
            (10, 48, MAX_PARALLEL_TREE_MACHINES_NO_OVERLAP)
        } else {
            (2, 6, MAX_PARALLEL_TREE_MACHINES_COMPACT)
        };
        let allow_parallel = depth <= max_depth
            && count <= max_count
            && total_machines.saturating_add(est_parallel) <= max_budget;

        if allow_parallel {
            let sum_clocks: f32 = clocks.iter().sum();
            let mut columns = Vec::with_capacity(count);
            for &clk in &clocks {
                let col_rate =
                    if sum_clocks > 0.01 && (cfg.underclock_symmetric || cfg.use_overclock) {
                        rate * (clk / sum_clocks)
                    } else {
                        rate / count as f32
                    };
                columns.push(build_planar_single_machine_stage(
                    item,
                    rec.id,
                    rec.building,
                    clk,
                    col_rate,
                    cfg,
                    shards,
                    cancel,
                    depth,
                    total_machines,
                )?);
            }
            return Ok(PlanarNode::ParallelColumns {
                item,
                rate,
                columns,
            });
        }
    }

    if rec.inputs.len() >= 2 && count == 1 {
        return build_planar_single_machine_stage(
            item,
            rec.id,
            rec.building,
            clocks[0],
            rate,
            cfg,
            shards,
            cancel,
            depth,
            total_machines,
        );
    }

    *total_machines = total_machines.saturating_add(count);
    if *total_machines > MAX_OPTIMIZER_MACHINES {
        return Err(format!(
            "This factory exceeds the safety limit of {} machines. Lower target rates, enable Overclocking, or use higher Miner/Belt tiers.",
            MAX_OPTIMIZER_MACHINES
        ));
    }

    // 1-input stage OR shared multi-input manifold row (count >= 2)
    let scale = rate / rec.output.1;
    let mut children = Vec::with_capacity(rec.inputs.len());
    for &(in_item, in_base_rate) in rec.inputs {
        children.push(build_planar_node(
            in_item,
            in_base_rate * scale,
            cfg,
            shards,
            cancel,
            depth + 1,
            total_machines,
        )?);
    }

    Ok(PlanarNode::Stage {
        item,
        recipe: rec.id,
        building: rec.building,
        count,
        clocks,
        rate,
        purity: None,
        children,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_planar_single_machine_stage(
    item: ItemId,
    recipe: RecipeId,
    building: BuildingKind,
    clock: f32,
    rate: f32,
    cfg: &OptimizerConfig,
    shards: &mut PlanarShardBudget,
    cancel: &AtomicBool,
    depth: usize,
    total_machines: &mut usize,
) -> Result<PlanarNode, String> {
    check_cancel(cancel)?;
    *total_machines = total_machines.saturating_add(1);
    if *total_machines > MAX_OPTIMIZER_MACHINES {
        return Err(format!(
            "This factory exceeds the safety limit of {} machines. Lower target rates, enable Overclocking, or use higher Miner/Belt tiers.",
            MAX_OPTIMIZER_MACHINES
        ));
    }
    let rec = recipe_by_id(recipe);
    let scale = rate / rec.output.1;
    if rec.inputs.len() == 2 {
        let left_item = rec.inputs[0].0;
        let left_rate = rec.inputs[0].1 * scale;
        let right_item = rec.inputs[1].0;
        let right_rate = rec.inputs[1].1 * scale;

        let left = build_planar_node(
            left_item,
            left_rate,
            cfg,
            shards,
            cancel,
            depth + 1,
            total_machines,
        )?;
        let right = build_planar_node(
            right_item,
            right_rate,
            cfg,
            shards,
            cancel,
            depth + 1,
            total_machines,
        )?;
        return try_hoist_diamond(
            item,
            recipe,
            building,
            clock,
            rate,
            left,
            right,
            cfg,
            shards,
            cancel,
            depth,
            total_machines,
        );
    }

    let mut children = Vec::with_capacity(rec.inputs.len());
    for &(in_item, in_base_rate) in rec.inputs {
        children.push(build_planar_node(
            in_item,
            in_base_rate * scale,
            cfg,
            shards,
            cancel,
            depth + 1,
            total_machines,
        )?);
    }
    Ok(PlanarNode::Stage {
        item,
        recipe,
        building,
        count: 1,
        clocks: vec![clock],
        rate,
        purity: None,
        children,
    })
}

fn collect_single_trunk_items(node: &PlanarNode) -> Vec<(ItemId, f32)> {
    match node {
        PlanarNode::Stage {
            item,
            rate,
            children,
            ..
        } => {
            let mut out = vec![(*item, *rate)];
            if children.len() == 1 {
                out.extend(collect_single_trunk_items(&children[0]));
            }
            out
        }
        PlanarNode::HoistedDiamond { feeder, .. } => collect_single_trunk_items(feeder),
        PlanarNode::External { .. }
        | PlanarNode::OpenInput { .. }
        | PlanarNode::ParallelColumns { .. } => Vec::new(),
    }
}

fn count_node_shards(node: &PlanarNode) -> (u32, u32) {
    match node {
        PlanarNode::External { .. } | PlanarNode::OpenInput { .. } => (0, 0),
        PlanarNode::Stage {
            building,
            clocks,
            children,
            ..
        } => {
            let own: u32 = clocks.iter().map(|&c| power_shards_for_clock(c)).sum();
            let (mut ext_sh, mut prod_sh) = if building.is_extractor() {
                (own, 0)
            } else {
                (0, own)
            };
            for ch in children {
                let (ce, cp) = count_node_shards(ch);
                ext_sh += ce;
                prod_sh += cp;
            }
            (ext_sh, prod_sh)
        }
        PlanarNode::ParallelColumns { columns, .. } => {
            let mut ext_sh = 0;
            let mut prod_sh = 0;
            for col in columns {
                let (ce, cp) = count_node_shards(col);
                ext_sh += ce;
                prod_sh += cp;
            }
            (ext_sh, prod_sh)
        }
        PlanarNode::HoistedDiamond {
            feeder,
            left,
            right,
            bottom_clock,
            ..
        } => {
            let (fe, fp) = count_node_shards(feeder);
            let (le, lp) = count_node_shards(left);
            let (re, rp) = count_node_shards(right);
            (
                fe + le + re,
                fp + lp + rp + power_shards_for_clock(*bottom_clock),
            )
        }
    }
}

fn refund_detached_shards(
    before: (u32, u32),
    after: (u32, u32),
    shards: &mut PlanarShardBudget,
) {
    let ext_refund = before.0.saturating_sub(after.0);
    let prod_refund = before.1.saturating_sub(after.1);
    if let Some(ref mut rem) = shards.miner_rem {
        *rem = rem.saturating_add(ext_refund);
    }
    if let Some(ref mut rem) = shards.prod_rem {
        *rem = rem.saturating_add(prod_refund);
    }
}

fn detach_item_as_open_input(node: PlanarNode, target: ItemId) -> PlanarNode {
    match node {
        PlanarNode::Stage {
            item,
            recipe,
            building,
            count,
            clocks,
            rate,
            purity,
            mut children,
        } => {
            if item == target {
                PlanarNode::OpenInput { item, rate }
            } else {
                if children.len() == 1 {
                    let c0 = children.remove(0);
                    children.push(detach_item_as_open_input(c0, target));
                }
                PlanarNode::Stage {
                    item,
                    recipe,
                    building,
                    count,
                    clocks,
                    rate,
                    purity,
                    children,
                }
            }
        }
        PlanarNode::HoistedDiamond {
            feeder,
            feeder_item,
            feeder_rate,
            left,
            right,
            bottom_item,
            bottom_recipe,
            bottom_building,
            bottom_clock,
            bottom_rate,
        } => PlanarNode::HoistedDiamond {
            feeder: Box::new(detach_item_as_open_input(*feeder, target)),
            feeder_item,
            feeder_rate,
            left,
            right,
            bottom_item,
            bottom_recipe,
            bottom_building,
            bottom_clock,
            bottom_rate,
        },
        other => other,
    }
}

#[allow(clippy::too_many_arguments)]
fn try_hoist_diamond(
    bottom_item: ItemId,
    bottom_recipe: RecipeId,
    bottom_building: BuildingKind,
    bottom_clock: f32,
    bottom_rate: f32,
    left: PlanarNode,
    right: PlanarNode,
    cfg: &OptimizerConfig,
    shards: &mut PlanarShardBudget,
    cancel: &AtomicBool,
    depth: usize,
    total_machines: &mut usize,
) -> Result<PlanarNode, String> {
    let left_chain = collect_single_trunk_items(&left);
    let right_chain = collect_single_trunk_items(&right);

    let mut chosen: Option<(ItemId, f32)> = None;
    for &(l_item, l_rate) in &left_chain {
        if let Some(&(_, r_rate)) = right_chain.iter().find(|&&(ri, _)| ri == l_item) {
            if l_rate + r_rate <= max_conduit_cap(l_item, cfg) + 0.01 {
                chosen = Some((l_item, l_rate + r_rate));
                break;
            }
        }
    }

    if let Some((feeder_item, feeder_rate)) = chosen {
        let left_before = count_node_shards(&left);
        let right_before = count_node_shards(&right);
        let new_left = detach_item_as_open_input(left, feeder_item);
        let new_right = detach_item_as_open_input(right, feeder_item);
        refund_detached_shards(left_before, count_node_shards(&new_left), shards);
        refund_detached_shards(right_before, count_node_shards(&new_right), shards);
        let feeder = build_planar_node(
            feeder_item,
            feeder_rate,
            cfg,
            shards,
            cancel,
            depth + 1,
            total_machines,
        )?;
        return Ok(PlanarNode::HoistedDiamond {
            feeder: Box::new(feeder),
            feeder_item,
            feeder_rate,
            left: Box::new(new_left),
            right: Box::new(new_right),
            bottom_item,
            bottom_recipe,
            bottom_building,
            bottom_clock,
            bottom_rate,
        });
    }

    Ok(PlanarNode::Stage {
        item: bottom_item,
        recipe: bottom_recipe,
        building: bottom_building,
        count: 1,
        clocks: vec![bottom_clock],
        rate: bottom_rate,
        purity: None,
        children: vec![left, right],
    })
}

fn group_top_targets(
    top_nodes: Vec<(ItemId, f32, PlanarNode)>,
    cfg: &OptimizerConfig,
    shards: &mut PlanarShardBudget,
    cancel: &AtomicBool,
    total_machines: &mut usize,
) -> Result<Vec<TopPlanarGroup>, String> {
    let mut items: Vec<Option<(ItemId, f32, PlanarNode)>> =
        top_nodes.into_iter().map(Some).collect();
    let mut groups: Vec<TopPlanarGroup> = Vec::new();

    for i in 0..items.len() {
        let Some((_, _, ref node_i)) = items[i] else {
            continue;
        };
        let chain_i = collect_single_trunk_items(node_i);
        let mut matched: Option<(ItemId, Vec<usize>, f32)> = None;

        for &(cand_item, rate_i) in &chain_i {
            let cand_cap = max_conduit_cap(cand_item, cfg) + 0.01;
            let mut indices = vec![i];
            let mut sum_rate = rate_i;
            for j in (i + 1)..items.len() {
                if indices.len() >= 3 {
                    break;
                }
                let Some((_, _, ref node_j)) = items[j] else {
                    continue;
                };
                if let Some(&(_, rate_j)) = collect_single_trunk_items(node_j)
                    .iter()
                    .find(|&&(it, _)| it == cand_item)
                {
                    if sum_rate + rate_j <= cand_cap {
                        indices.push(j);
                        sum_rate += rate_j;
                    }
                }
            }
            if indices.len() >= 2 {
                matched = Some((cand_item, indices, sum_rate));
                break;
            }
        }

        if let Some((feeder_item, indices, feeder_rate)) = matched {
            let mut branches = Vec::with_capacity(indices.len());
            for idx in indices {
                let (b_item, b_rate, b_node) = items[idx].take().unwrap();
                let before = count_node_shards(&b_node);
                let detached = detach_item_as_open_input(b_node, feeder_item);
                refund_detached_shards(before, count_node_shards(&detached), shards);
                branches.push((b_item, b_rate, detached));
            }
            let feeder = build_planar_node(
                feeder_item,
                feeder_rate,
                cfg,
                shards,
                cancel,
                1,
                total_machines,
            )?;
            groups.push(TopPlanarGroup::SharedFeeder {
                feeder,
                feeder_item,
                feeder_rate,
                branches,
            });
        } else if let Some((item, rate, node)) = items[i].take() {
            groups.push(TopPlanarGroup::Single { item, rate, node });
        }
    }

    Ok(groups)
}

fn node_needs_input_splitter(count: usize, children: &[PlanarNode]) -> bool {
    count >= 2
        && children.len() == 1
        && !matches!(children[0], PlanarNode::External { .. })
}

const PARALLEL_STACK_GAP: f32 = 12.0;
const PARALLEL_COLLECTOR_PAD: f32 = 16.0;

fn grid_cols_for_mode(sizes: &[(f32, f32)], mode: LayoutMode) -> usize {
    let n = sizes.len();
    if n <= 1 {
        return 1;
    }
    match mode {
        LayoutMode::Horizontal => n,
        LayoutMode::Vertical => 1,
        LayoutMode::Square => {
            if n <= 2 {
                return n;
            }
            let mut best_c = n;
            let mut best_ratio = f32::INFINITY;
            for c in 1..=n {
                let mut max_rw = 0.0_f32;
                let mut total_h = 0.0_f32;
                for (r_idx, chunk) in sizes.chunks(c).enumerate() {
                    let rw: f32 = chunk.iter().map(|s| s.0).sum::<f32>()
                        + PLANAR_COL_GAP * (chunk.len().saturating_sub(1) as f32);
                    let rh = chunk.iter().map(|s| s.1).fold(0.0_f32, f32::max) + 12.0;
                    max_rw = max_rw.max(rw);
                    if r_idx > 0 {
                        total_h += PARALLEL_STACK_GAP;
                    }
                    total_h += rh;
                }
                let gw = max_rw.max(1.0);
                let gh = total_h.max(1.0);
                let ratio = (gw / gh).max(gh / gw);
                if ratio < best_ratio {
                    best_ratio = ratio;
                    best_c = c;
                }
            }
            best_c
        }
    }
}

fn stage_children_grid_cols(sizes: &[(f32, f32)], mode: LayoutMode, count: usize) -> usize {
    let n = sizes.len();
    if n <= 1 || count < 2 {
        return n.max(1);
    }
    match mode {
        LayoutMode::Horizontal | LayoutMode::Vertical => n,
        LayoutMode::Square => {
            let sum_w: f32 = sizes.iter().map(|s| s.0).sum::<f32>()
                + PLANAR_COL_GAP * (n.saturating_sub(1) as f32);
            let max_h = sizes.iter().map(|s| s.1).fold(0.0_f32, f32::max);
            if sum_w <= max_h * 1.35 {
                return n;
            }
            let mut best_c = n;
            let mut best_ratio = f32::INFINITY;
            for c in 1..=n {
                let mut max_rw = 0.0_f32;
                let mut total_h = 0.0_f32;
                for (r_idx, chunk) in sizes.chunks(c).enumerate() {
                    let rw: f32 = chunk.iter().map(|s| s.0).sum::<f32>()
                        + PLANAR_COL_GAP * (chunk.len().saturating_sub(1) as f32);
                    let rh = chunk.iter().map(|s| s.1).fold(0.0_f32, f32::max);
                    max_rw = max_rw.max(rw);
                    if r_idx > 0 {
                        total_h += 16.0;
                    }
                    total_h += rh;
                }
                let gw = max_rw.max(1.0);
                let gh = total_h.max(1.0);
                let ratio = (gw / gh).max(gh / gw);
                if ratio < best_ratio {
                    best_ratio = ratio;
                    best_c = c;
                }
            }
            best_c
        }
    }
}

fn group_stage_child_rows(order: &[usize], c_cols: usize) -> Vec<Vec<usize>> {
    if c_cols < order.len() && order.len() == 4 && c_cols == 2 {
        vec![vec![order[1], order[2]], vec![order[0], order[3]]]
    } else if c_cols < order.len() && order.len() == 3 {
        vec![vec![order[1]], vec![order[0], order[2]]]
    } else {
        order.chunks(c_cols).map(|c| c.to_vec()).collect()
    }
}

fn measure_node(node: &PlanarNode, mode: LayoutMode) -> (f32, f32) {
    match node {
        PlanarNode::External { .. } | PlanarNode::OpenInput { .. } => (6.0, 0.0),
        PlanarNode::Stage {
            recipe,
            building,
            count,
            children,
            ..
        } => {
            let (mw, mh) = building.size_m();
            let slot_w = (((mw + 2.0) / 2.0).ceil() * 2.0).max(8.0);
            let row_w = snap2_up(*count as f32 * slot_w);
            let has_split = node_needs_input_splitter(*count, children);
            let has_merge = *count >= 2;
            let split_h = if has_split { 8.0 } else { 0.0 };
            let merge_h = if has_merge { 8.0 } else { 0.0 };
            let own_h = snap2_up(split_h + mh + merge_h);

            if children.is_empty()
                || (children.len() == 1
                    && matches!(
                        children[0],
                        PlanarNode::External { .. } | PlanarNode::OpenInput { .. }
                    ))
            {
                (row_w, own_h)
            } else if children.len() == 1 {
                let (cw, ch) = measure_node(&children[0], mode);
                (row_w.max(cw), ch + PLANAR_ROW_GAP + own_h)
            } else if children.len() == 2 && *count == 1 {
                let (lw, lh) = measure_node(&children[0], mode);
                let (rw, rh) = measure_node(&children[1], mode);
                let half_mw = snap2_up(mw * 0.5);
                let left_half = (lw + 4.0).max(half_mw);
                let right_half = (rw + 4.0).max(half_mw);
                (
                    left_half + right_half,
                    lh.max(rh) + PLANAR_ROW_GAP + own_h,
                )
            } else {
                let rec = recipe_by_id(*recipe);
                let port_xs = input_port_local_xs(*building, rec.inputs);
                let mut order: Vec<usize> = (0..children.len()).collect();
                order.sort_by(|&a, &b| port_xs[a].total_cmp(&port_xs[b]));
                let base_sizes: Vec<(f32, f32)> = order
                    .iter()
                    .map(|&idx| measure_node(&children[idx], mode))
                    .collect();
                let c_cols = stage_children_grid_cols(&base_sizes, mode, *count);
                let row_chunks = group_stage_child_rows(&order, c_cols);
                let mut max_rw = 0.0_f32;
                let mut total_child_h = 0.0_f32;
                for (r_idx, chunk) in row_chunks.iter().enumerate() {
                    let gap = if r_idx > 0 && c_cols < order.len() {
                        20.0
                    } else {
                        PLANAR_COL_GAP
                    };
                    let chunk_sizes: Vec<(f32, f32)> = chunk
                        .iter()
                        .map(|&idx| measure_node(&children[idx], mode))
                        .collect();
                    let rw: f32 = chunk_sizes.iter().map(|s| s.0).sum::<f32>()
                        + gap * (chunk_sizes.len().saturating_sub(1) as f32);
                    let rh = chunk_sizes.iter().map(|s| s.1).fold(0.0_f32, f32::max);
                    max_rw = max_rw.max(rw);
                    if r_idx > 0 {
                        total_child_h += 16.0;
                    }
                    total_child_h += rh;
                }
                let multi_gap_y = 14.0_f32;
                let multi_split_h = if *count >= 2 {
                    children.len() as f32 * 8.0 + 2.0
                } else {
                    0.0
                };
                let full_own_h = snap2_up(multi_split_h + mh + merge_h);
                (
                    snap2_up(max_rw.max(row_w).max(mw)),
                    total_child_h + multi_gap_y + full_own_h,
                )
            }
        }
        PlanarNode::ParallelColumns { columns, .. } => {
            let col_sizes: Vec<(f32, f32)> = columns.iter().map(|c| measure_node(c, mode)).collect();
            let cols_per_row = grid_cols_for_mode(&col_sizes, mode);
            if cols_per_row >= columns.len() {
                let mut sum_w = 0.0_f32;
                let mut max_h = 0.0_f32;
                for (idx, &(cw, ch)) in col_sizes.iter().enumerate() {
                    if idx > 0 {
                        sum_w += PLANAR_COL_GAP;
                    }
                    sum_w += cw;
                    max_h = max_h.max(ch);
                }
                let merge_h = if columns.len() >= 2 { 8.0 } else { 0.0 };
                (snap2_up(sum_w), max_h + PLANAR_ROW_GAP + merge_h)
            } else {
                let mut max_rw = 0.0_f32;
                let mut total_h = 0.0_f32;
                for (r_idx, chunk) in col_sizes.chunks(cols_per_row).enumerate() {
                    let rw: f32 = chunk.iter().map(|s| s.0).sum::<f32>()
                        + PLANAR_COL_GAP * (chunk.len().saturating_sub(1) as f32);
                    let body_h = chunk.iter().map(|s| s.1).fold(0.0_f32, f32::max);
                    let row_merge_h = if chunk.len() >= 2 {
                        PLANAR_ROW_GAP + 8.0
                    } else {
                        6.0
                    };
                    max_rw = max_rw.max(rw);
                    if r_idx > 0 {
                        total_h += PARALLEL_STACK_GAP;
                    }
                    total_h += snap2_up(body_h + row_merge_h);
                }
                (
                    snap2_up(max_rw + PARALLEL_COLLECTOR_PAD),
                    snap2_up(total_h + 6.0),
                )
            }
        }
        PlanarNode::HoistedDiamond {
            feeder,
            left,
            right,
            bottom_building,
            ..
        } => {
            let (fw, fh) = measure_node(feeder, mode);
            let (lw, lh) = measure_node(left, mode);
            let (rw, rh) = measure_node(right, mode);
            let (bmw, bmh) = bottom_building.size_m();
            let half_fw = snap2_up(fw * 0.5);
            let half_bmw = snap2_up(bmw * 0.5);
            let left_half = (lw + 4.0).max(half_fw).max(half_bmw).max(2.0);
            let right_half = (rw + 4.0).max(half_fw).max(half_bmw).max(2.0);
            let splitter_section = if fh > 0.0 {
                fh + PLANAR_ROW_GAP + 4.0
            } else {
                4.0
            };
            let branch_h = lh.max(rh);
            let branches_section = if branch_h > 0.0 {
                PLANAR_ROW_GAP + branch_h + PLANAR_ROW_GAP
            } else {
                PLANAR_ROW_GAP
            };
            (
                left_half + right_half,
                snap2_up(splitter_section + branches_section + bmh),
            )
        }
    }
}

fn measure_top_group(group: &TopPlanarGroup, mode: LayoutMode) -> (f32, f32) {
    match group {
        TopPlanarGroup::Single { node, .. } => measure_node(node, mode),
        TopPlanarGroup::SharedFeeder {
            feeder, branches, ..
        } => {
            let (fw, fh) = measure_node(feeder, mode);
            let mut sum_bw = 0.0_f32;
            let mut max_bh = 0.0_f32;
            for (idx, (_, _, b)) in branches.iter().enumerate() {
                let (bw, bh) = measure_node(b, mode);
                if idx > 0 {
                    sum_bw += PLANAR_COL_GAP;
                }
                sum_bw += bw;
                max_bh = max_bh.max(bh);
            }
            let total_w = snap2_up(fw.max(sum_bw).max(8.0));
            let total_h = fh + PLANAR_ROW_GAP + 4.0 + PLANAR_ROW_GAP + max_bh;
            (total_w, total_h)
        }
    }
}

struct PlacedSubtree {
    open_input: Option<(ItemId, f32, PortRef)>,
    output: PortRef,
}

#[allow(clippy::too_many_arguments)]
fn push_direct_conduit(
    bp: &mut Blueprint,
    from_id: u64,
    to_id: u64,
    raw_pts: Vec<[f32; 2]>,
    item: ItemId,
    rate: f32,
    cfg: &OptimizerConfig,
    warnings: &mut Vec<String>,
) {
    let pts = crate::router::simplify_orthogonal_path(raw_pts);
    let Some(&start_pos) = pts.first() else {
        return;
    };
    let Some(&end_pos) = pts.last() else {
        return;
    };
    let medium = if item.is_fluid() {
        PortMedium::Pipe
    } else {
        PortMedium::Belt
    };
    let from_port_idx = bp
        .find_port_index_with_medium(from_id, start_pos, Some(PortKind::Output), Some(medium))
        .or_else(|| bp.find_port_index_with_medium(from_id, start_pos, None, Some(medium)));
    let to_port_idx = bp
        .find_port_index_with_medium(to_id, end_pos, Some(PortKind::Input), Some(medium))
        .or_else(|| bp.find_port_index_with_medium(to_id, end_pos, None, Some(medium)));
    let cid = bp.alloc_id();
    if item.is_fluid() {
        let p_tier = choose_pipe_tier(rate, cfg.max_pipe, warnings, item);
        bp.pipes.push(PipeSegment {
            id: cid,
            tier: p_tier,
            points: pts,
            from_building: Some(from_id),
            from_port_idx,
            to_building: Some(to_id),
            to_port_idx,
            rate_per_min: Some(rate),
            fluid: Some(item),
        });
    } else {
        let b_tier = choose_belt_tier(rate, cfg.max_belt, warnings, item);
        bp.belts.push(BeltSegment {
            id: cid,
            tier: b_tier,
            points: pts,
            from_building: Some(from_id),
            from_port_idx,
            to_building: Some(to_id),
            to_port_idx,
            rate_per_min: Some(rate),
            item: Some(item),
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn place_planar_node(
    node: &PlanarNode,
    x0: f32,
    top_y: f32,
    alloc_w: f32,
    bp: &mut Blueprint,
    pending_belts: &mut Vec<PendingBelt>,
    warnings: &mut Vec<String>,
    cfg: &OptimizerConfig,
) -> PlacedSubtree {
    match node {
        PlanarNode::External { .. } => PlacedSubtree {
            open_input: None,
            output: PortRef {
                building_id: 0,
                anchor: PortAnchor::free([x0 + alloc_w * 0.5, top_y]),
            },
        },

        PlanarNode::OpenInput { item, rate } => PlacedSubtree {
            open_input: Some((
                *item,
                *rate,
                PortRef {
                    building_id: 0,
                    anchor: PortAnchor::directed([snap2(x0 + alloc_w * 0.5), top_y], [0.0, -1.0]),
                },
            )),
            output: PortRef {
                building_id: 0,
                anchor: PortAnchor::directed([snap2(x0 + alloc_w * 0.5), top_y], [0.0, 1.0]),
            },
        },

        PlanarNode::Stage {
            item,
            recipe,
            building,
            count,
            clocks,
            rate,
            purity,
            children,
        } => {
            let (mw, mh) = building.size_m();
            let slot_w = (((mw + 2.0) / 2.0).ceil() * 2.0).max(8.0);
            let row_w = snap2_up(*count as f32 * slot_w);
            let has_split = node_needs_input_splitter(*count, children);
            let has_merge = *count >= 2;
            let split_h = if has_split { 8.0 } else { 0.0 };

            let mut open_input = None;
            let mut child_out: Option<PortRef> = None;

            let m_top = if children.is_empty()
                || (children.len() == 1
                    && matches!(
                        children[0],
                        PlanarNode::External { .. } | PlanarNode::OpenInput { .. }
                    )) {
                top_y + split_h
            } else if children.len() == 1 {
                let (cw, ch) = measure_node(&children[0], cfg.layout_mode);
                let cx0 = x0 + center_offset_2(alloc_w, cw);
                let child_res = place_planar_node(
                    &children[0],
                    cx0,
                    top_y,
                    cw,
                    bp,
                    pending_belts,
                    warnings,
                    cfg,
                );
                open_input = child_res.open_input;
                child_out = Some(child_res.output);
                top_y + ch + PLANAR_ROW_GAP + split_h
            } else {
                // Multi-input Stage (2..=4 inputs): single machine OR shared manifold row (count >= 2)
                let rec = recipe_by_id(*recipe);
                let port_xs = input_port_local_xs(*building, rec.inputs);
                let mut order: Vec<usize> = (0..children.len()).collect();
                order.sort_by(|&a, &b| port_xs[a].total_cmp(&port_xs[b]));
                let scale = rate / rec.output.1;

                if *count >= 2 {
                    // Place upstream children in 1 row (Horizontal/Vertical) or a compact 2D grid (Square)
                    let base_sizes: Vec<(f32, f32)> = order
                        .iter()
                        .map(|&idx| measure_node(&children[idx], cfg.layout_mode))
                        .collect();
                    let c_cols = stage_children_grid_cols(&base_sizes, cfg.layout_mode, *count);
                    // In a 2-row Square grid, put middle inputs on Row 0 and outer inputs on Row 1
                    // with a 20m center corridor so top-row outputs drop cleanly down the middle.
                    let row_chunks = group_stage_child_rows(&order, c_cols);
                    let mut placed_inputs = Vec::with_capacity(order.len());
                    let mut cur_child_y = top_y;
                    for (r_idx, chunk) in row_chunks.iter().enumerate() {
                        if r_idx > 0 {
                            cur_child_y += 16.0;
                        }
                        let gap = if r_idx > 0 && c_cols < order.len() {
                            20.0
                        } else {
                            PLANAR_COL_GAP
                        };
                        let chunk_sizes: Vec<(f32, f32)> = chunk
                            .iter()
                            .map(|&idx| measure_node(&children[idx], cfg.layout_mode))
                            .collect();
                        let row_w_ch: f32 = chunk_sizes.iter().map(|s| s.0).sum::<f32>()
                            + gap * (chunk.len().saturating_sub(1) as f32);
                        let row_h_ch = chunk_sizes.iter().map(|s| s.1).fold(0.0_f32, f32::max);
                        let mut cur_cx = x0 + center_offset_2(alloc_w, snap2_up(row_w_ch));
                        for (pos, &in_idx) in chunk.iter().enumerate() {
                            let (cw, ch) = chunk_sizes[pos];
                            let res = place_planar_node(
                                &children[in_idx],
                                cur_cx,
                                cur_child_y + (row_h_ch - ch),
                                cw,
                                bp,
                                pending_belts,
                                warnings,
                                cfg,
                            );
                            placed_inputs.push((in_idx, res));
                            cur_cx += cw + gap;
                        }
                        cur_child_y += row_h_ch;
                    }
                    // Keep rail assignment ordered consistently left-to-right by port X
                    placed_inputs.sort_by(|a, b| port_xs[a.0].total_cmp(&port_xs[b.0]));

                    let multi_split_h = children.len() as f32 * 8.0 + 2.0;
                    let stage_m_top = cur_child_y + 14.0 + multi_split_h;
                    let row_x0 = x0 + center_offset_2(alloc_w, row_w);
                    let row_cx = row_x0 + row_w * 0.5;
                    let my = stage_m_top + mh * 0.5;
                    let m_bot = stage_m_top + mh;

                    let mut machine_ids = Vec::with_capacity(*count);
                    let mut machine_xs = Vec::with_capacity(*count);
                    for i in 0..*count {
                        let mx = snap2(row_x0 + (i as f32 + 0.5) * slot_w);
                        let id = bp.alloc_id();
                        bp.buildings.push(PlacedBuilding {
                            id,
                            kind: *building,
                            x: mx,
                            y: my,
                            rotation: Rotation::Deg0,
                            recipe: Some(*recipe),
                            clock_pct: clocks[i],
                            node_purity: *purity,
                        });
                        machine_ids.push(id);
                        machine_xs.push(mx);
                    }

                    // One dedicated horizontal splitter/junction manifold rail per input.
                    // Match rail entry side (West vs East) to the upstream child's X position
                    // so right-side children never loop across left-side drops, and emit clean
                    // direct orthogonal intra-rail conduits (0 stacked overlaps, 0 detours).
                    let placed_len = placed_inputs.len();
                    for (rank, (in_idx, c_res)) in placed_inputs.into_iter().enumerate() {
                        if matches!(children[in_idx], PlanarNode::External { .. }) {
                            continue;
                        }
                        let (in_item, in_base) = rec.inputs[in_idx];
                        let total_in_rate = in_base * scale;
                        let per_m = total_in_rate / *count as f32;
                        let in_lx = port_xs[in_idx];
                        let spl_kind = splitter_kind_for(in_item);
                        let rail_y = stage_m_top - 4.0 - (rank as f32) * 8.0;
                        let child_x = c_res.output.anchor.pos[0];
                        let enter_from_east = child_x > row_cx + 0.5
                            || (placed_len == 2 && rank == 1 && child_x >= row_cx - 0.5);

                        let spl_rot = if in_item.is_fluid() {
                            Rotation::Deg0
                        } else if enter_from_east {
                            Rotation::Deg90
                        } else {
                            Rotation::Deg270
                        };

                        let mut prev_split: Option<(u64, f32)> = None;
                        let mut rail_entry: Option<PortRef> = None;
                        for step_i in 0..(*count - 1) {
                            let m_idx = if enter_from_east {
                                *count - 1 - step_i
                            } else {
                                step_i
                            };
                            let sx = machine_xs[m_idx] + in_lx;
                            let split_id = bp.alloc_id();
                            bp.buildings.push(PlacedBuilding {
                                id: split_id,
                                kind: spl_kind,
                                x: sx,
                                y: rail_y,
                                rotation: spl_rot,
                                recipe: None,
                                clock_pct: 100.0,
                                node_purity: None,
                            });
                            if step_i == 0 {
                                rail_entry = Some(PortRef {
                                    building_id: split_id,
                                    anchor: if enter_from_east {
                                        PortAnchor::directed([sx + 2.0, rail_y], [1.0, 0.0])
                                    } else {
                                        PortAnchor::directed([sx - 2.0, rail_y], [-1.0, 0.0])
                                    },
                                });
                            }
                            // Direct straight vertical drop from splitter South port into machine input
                            push_direct_conduit(
                                bp,
                                split_id,
                                machine_ids[m_idx],
                                vec![[sx, rail_y + 2.0], [sx, stage_m_top]],
                                in_item,
                                per_m,
                                cfg,
                                warnings,
                            );
                            if let Some((ps_id, ps_x)) = prev_split {
                                let rem = total_in_rate - per_m * step_i as f32;
                                let chain_pts = if enter_from_east {
                                    vec![[ps_x - 2.0, rail_y], [sx + 2.0, rail_y]]
                                } else {
                                    vec![[ps_x + 2.0, rail_y], [sx - 2.0, rail_y]]
                                };
                                push_direct_conduit(
                                    bp,
                                    ps_id,
                                    split_id,
                                    chain_pts,
                                    in_item,
                                    rem,
                                    cfg,
                                    warnings,
                                );
                            }
                            prev_split = Some((split_id, sx));
                        }
                        if let Some((last_sid, last_sx)) = prev_split {
                            let final_idx = if enter_from_east { 0 } else { *count - 1 };
                            let final_mx = machine_xs[final_idx] + in_lx;
                            let start_pt = if enter_from_east {
                                [last_sx - 2.0, rail_y]
                            } else {
                                [last_sx + 2.0, rail_y]
                            };
                            push_direct_conduit(
                                bp,
                                last_sid,
                                machine_ids[final_idx],
                                vec![start_pt, [final_mx, rail_y], [final_mx, stage_m_top]],
                                in_item,
                                per_m,
                                cfg,
                                warnings,
                            );
                        }
                        if let Some(entry) = rail_entry {
                            let t_tot = if in_item.is_fluid() {
                                BeltTier::Mk1
                            } else {
                                choose_belt_tier(total_in_rate, cfg.max_belt, warnings, in_item)
                            };
                            pending_belts.push(PendingBelt {
                                tier: t_tot,
                                start: c_res.output,
                                end: entry,
                                rate_per_min: total_in_rate,
                                item: in_item,
                                is_intra_group: false,
                            });
                        }
                    }

                    let out_lx = output_port_local_x(*building, *item);
                    let per_out = *rate / *count as f32;
                    let m_ports: Vec<(f32, PortRef)> = machine_ids
                        .iter()
                        .zip(machine_xs.iter())
                        .map(|(&mid, &mx)| {
                            (
                                per_out,
                                PortRef {
                                    building_id: mid,
                                    anchor: PortAnchor::directed([mx + out_lx, m_bot], [0.0, 1.0]),
                                },
                            )
                        })
                        .collect();
                    let output_port = merge_south_ports(
                        &m_ports,
                        m_bot + 6.0,
                        *item,
                        bp,
                        pending_belts,
                        warnings,
                        cfg,
                    );
                    return PlacedSubtree {
                        open_input: None,
                        output: output_port,
                    };
                }

                // Multi-input single-machine Stage (2, 3, or 4 inputs, sorted left-to-right by port X)
                let (mx, stage_m_top, placed_inputs): (f32, f32, Vec<(usize, PlacedSubtree)>) =
                    if children.len() == 2 {
                        let i0 = order[0];
                        let i1 = order[1];
                        let (lw, lh) = measure_node(&children[i0], cfg.layout_mode);
                        let (rw, rh) = measure_node(&children[i1], cfg.layout_mode);
                        let half_mw = snap2_up(mw * 0.5);
                        let left_half = (lw + 4.0).max(half_mw);
                        let right_half = (rw + 4.0).max(half_mw);
                        let stage_w = left_half + right_half;
                        let stage_x0 = x0 + center_offset_2(alloc_w, stage_w);
                        let mx = stage_x0 + left_half;
                        let row_h = lh.max(rh);

                        let lx0 = mx - 4.0 - lw;
                        let rx0 = mx + 4.0;
                        let l_res = place_planar_node(
                            &children[i0],
                            lx0,
                            top_y + (row_h - lh),
                            lw,
                            bp,
                            pending_belts,
                            warnings,
                            cfg,
                        );
                        let r_res = place_planar_node(
                            &children[i1],
                            rx0,
                            top_y + (row_h - rh),
                            rw,
                            bp,
                            pending_belts,
                            warnings,
                            cfg,
                        );
                        (
                            mx,
                            top_y + row_h + PLANAR_ROW_GAP,
                            vec![(i0, l_res), (i1, r_res)],
                        )
                    } else {
                        let sizes: Vec<(f32, f32)> =
                            order.iter().map(|&idx| measure_node(&children[idx], cfg.layout_mode)).collect();
                        let sum_w: f32 = sizes.iter().map(|s| s.0).sum::<f32>()
                            + PLANAR_COL_GAP * (order.len().saturating_sub(1) as f32);
                        let row_h = sizes.iter().map(|s| s.1).fold(0.0_f32, f32::max);
                        let mut cur_cx = x0 + center_offset_2(alloc_w, snap2_up(sum_w));
                        let mut placed = Vec::with_capacity(order.len());
                        for (pos, &in_idx) in order.iter().enumerate() {
                            let (cw, ch) = sizes[pos];
                            let res = place_planar_node(
                                &children[in_idx],
                                cur_cx,
                                top_y + (row_h - ch),
                                cw,
                                bp,
                                pending_belts,
                                warnings,
                                cfg,
                            );
                            placed.push((in_idx, res));
                            cur_cx += cw + PLANAR_COL_GAP;
                        }
                        let mx = snap2(x0 + alloc_w * 0.5);
                        (mx, top_y + row_h + 14.0, placed)
                    };

                let my = stage_m_top + mh * 0.5;
                let m_bot = stage_m_top + mh;
                let mid = bp.alloc_id();
                bp.buildings.push(PlacedBuilding {
                    id: mid,
                    kind: *building,
                    x: mx,
                    y: my,
                    rotation: Rotation::Deg0,
                    recipe: Some(*recipe),
                    clock_pct: clocks[0],
                    node_purity: *purity,
                });

                if children.len() == 2 {
                    for (in_idx, c_res) in placed_inputs {
                        if !matches!(children[in_idx], PlanarNode::External { .. }) {
                            let (in_item, in_base) = rec.inputs[in_idx];
                            let in_rate = in_base * scale;
                            let px = mx + port_xs[in_idx];
                            let tier = if in_item.is_fluid() {
                                BeltTier::Mk1
                            } else {
                                choose_belt_tier(in_rate, cfg.max_belt, warnings, in_item)
                            };
                            pending_belts.push(PendingBelt {
                                tier,
                                start: c_res.output,
                                end: PortRef {
                                    building_id: mid,
                                    anchor: PortAnchor::directed([px, stage_m_top], [0.0, -1.0]),
                                },
                                rate_per_min: in_rate,
                                item: in_item,
                                is_intra_group: false,
                            });
                        }
                    }
                } else {
                    // River-routing staircase in the empty 14m corridor above 3..4-input machines:
                    // guarantees 0 crossings and >= 2m vertical stubs at every port.
                    let mut left_going: Vec<usize> = Vec::new();
                    let mut right_going: Vec<usize> = Vec::new();
                    for (pos, &(in_idx, ref c_res)) in placed_inputs.iter().enumerate() {
                        if matches!(children[in_idx], PlanarNode::External { .. }) {
                            continue;
                        }
                        let sx = c_res.output.anchor.pos[0];
                        let ex = mx + port_xs[in_idx];
                        if sx > ex + 0.05 {
                            left_going.push(pos);
                        } else {
                            right_going.push(pos);
                        }
                    }
                    let mut track_ys = vec![stage_m_top - 2.0; placed_inputs.len()];
                    let lg_len = left_going.len();
                    for (rank, &pos) in left_going.iter().enumerate() {
                        track_ys[pos] = stage_m_top - 2.0 - 2.0 * ((lg_len - 1 - rank) as f32);
                    }
                    for (rank, &pos) in right_going.iter().enumerate() {
                        track_ys[pos] = stage_m_top - 2.0 - 2.0 * (rank as f32);
                    }

                    for (pos, (in_idx, c_res)) in placed_inputs.into_iter().enumerate() {
                        if matches!(children[in_idx], PlanarNode::External { .. }) {
                            continue;
                        }
                        let (in_item, in_base) = rec.inputs[in_idx];
                        let in_rate = in_base * scale;
                        let start_pos = c_res.output.anchor.pos;
                        let end_pos = [mx + port_xs[in_idx], stage_m_top];
                        let ty = track_ys[pos];
                        let pts = crate::router::simplify_orthogonal_path(vec![
                            start_pos,
                            [start_pos[0], ty],
                            [end_pos[0], ty],
                            end_pos,
                        ]);
                        let medium = if in_item.is_fluid() {
                            PortMedium::Pipe
                        } else {
                            PortMedium::Belt
                        };
                        let from_port_idx = bp
                            .find_port_index_with_medium(
                                c_res.output.building_id,
                                start_pos,
                                Some(PortKind::Output),
                                Some(medium),
                            )
                            .or_else(|| {
                                bp.find_port_index_with_medium(
                                    c_res.output.building_id,
                                    start_pos,
                                    None,
                                    Some(medium),
                                )
                            });
                        let to_port_idx = bp
                            .find_port_index_with_medium(
                                mid,
                                end_pos,
                                Some(PortKind::Input),
                                Some(medium),
                            )
                            .or_else(|| {
                                bp.find_port_index_with_medium(mid, end_pos, None, Some(medium))
                            });
                        let cid = bp.alloc_id();
                        if in_item.is_fluid() {
                            let p_tier =
                                choose_pipe_tier(in_rate, cfg.max_pipe, warnings, in_item);
                            bp.pipes.push(PipeSegment {
                                id: cid,
                                tier: p_tier,
                                points: pts,
                                from_building: Some(c_res.output.building_id),
                                from_port_idx,
                                to_building: Some(mid),
                                to_port_idx,
                                rate_per_min: Some(in_rate),
                                fluid: Some(in_item),
                            });
                        } else {
                            let b_tier =
                                choose_belt_tier(in_rate, cfg.max_belt, warnings, in_item);
                            bp.belts.push(BeltSegment {
                                id: cid,
                                tier: b_tier,
                                points: pts,
                                from_building: Some(c_res.output.building_id),
                                from_port_idx,
                                to_building: Some(mid),
                                to_port_idx,
                                rate_per_min: Some(in_rate),
                                item: Some(in_item),
                            });
                        }
                    }
                }

                let out_lx = output_port_local_x(*building, *item);
                return PlacedSubtree {
                    open_input: None,
                    output: PortRef {
                        building_id: mid,
                        anchor: PortAnchor::directed([mx + out_lx, m_bot], [0.0, 1.0]),
                    },
                };
            };

            // Place row of `count` 0-input or 1-input machines
            let row_x0 = x0 + center_offset_2(alloc_w, row_w);
            let row_cx = snap2(row_x0 + row_w * 0.5);
            let my = m_top + mh * 0.5;
            let m_bot = m_top + mh;

            let mut machine_ids = Vec::with_capacity(*count);
            let mut machine_xs = Vec::with_capacity(*count);
            for i in 0..*count {
                let mx = snap2(row_x0 + (i as f32 + 0.5) * slot_w);
                let id = bp.alloc_id();
                bp.buildings.push(PlacedBuilding {
                    id,
                    kind: *building,
                    x: mx,
                    y: my,
                    rotation: Rotation::Deg0,
                    recipe: Some(*recipe),
                    clock_pct: clocks[i],
                    node_purity: *purity,
                });
                machine_ids.push(id);
                machine_xs.push(mx);
            }

            // Input splitter(s) & connection from single child / OpenInput
            if !children.is_empty() {
                let rec = recipe_by_id(*recipe);
                let (in_item, in_base_rate) = rec.inputs[0];
                let total_in_rate = in_base_rate * (rate / rec.output.1);
                let in_lx = input_port_local_xs(*building, rec.inputs)[0];
                let spl_kind = splitter_kind_for(in_item);

                let in_port = if *count == 1 || !has_split {
                    PortRef {
                        building_id: machine_ids[0],
                        anchor: PortAnchor::directed([machine_xs[0] + in_lx, m_top], [0.0, -1.0]),
                    }
                } else if *count <= 3 {
                    let split_y = m_top - 6.0;
                    let split_id = bp.alloc_id();
                    let spl_x = row_cx + in_lx;
                    bp.buildings.push(PlacedBuilding {
                        id: split_id,
                        kind: spl_kind,
                        x: spl_x,
                        y: split_y,
                        rotation: Rotation::Deg0,
                        recipe: None,
                        clock_pct: 100.0,
                        node_purity: None,
                    });
                    let per_m = total_in_rate / *count as f32;
                    let tier = if in_item.is_fluid() {
                        BeltTier::Mk1
                    } else {
                        choose_belt_tier(per_m, cfg.max_belt, warnings, in_item)
                    };
                    for (m_idx, &mx) in machine_xs.iter().enumerate() {
                        let tx = mx + in_lx;
                        let (s_pos, s_dir) = if (tx - spl_x).abs() < 0.2 {
                            ([spl_x, split_y + 2.0], [0.0, 1.0])
                        } else if tx < spl_x {
                            ([spl_x - 2.0, split_y], [-1.0, 0.0])
                        } else {
                            ([spl_x + 2.0, split_y], [1.0, 0.0])
                        };
                        pending_belts.push(PendingBelt {
                            tier,
                            start: PortRef {
                                building_id: split_id,
                                anchor: PortAnchor::directed(s_pos, s_dir),
                            },
                            end: PortRef {
                                building_id: machine_ids[m_idx],
                                anchor: PortAnchor::directed([tx, m_top], [0.0, -1.0]),
                            },
                            rate_per_min: per_m,
                            item: in_item,
                            is_intra_group: true,
                        });
                    }
                    PortRef {
                        building_id: split_id,
                        anchor: PortAnchor::directed([spl_x, split_y - 2.0], [0.0, -1.0]),
                    }
                } else {
                    // N >= 4: West-to-East splitter/junction manifold
                    let split_y = m_top - 6.0;
                    let per_m = total_in_rate / *count as f32;
                    let spl_rot = if in_item.is_fluid() {
                        Rotation::Deg0
                    } else {
                        Rotation::Deg270
                    };
                    let mut prev_split: Option<(u64, f32)> = None;
                    let mut entry = PortRef {
                        building_id: machine_ids[0],
                        anchor: PortAnchor::directed(
                            [machine_xs[0] + in_lx - 2.0, split_y],
                            [-1.0, 0.0],
                        ),
                    };
                    for m_idx in 0..(*count - 1) {
                        let sx = machine_xs[m_idx] + in_lx;
                        let split_id = bp.alloc_id();
                        bp.buildings.push(PlacedBuilding {
                            id: split_id,
                            kind: spl_kind,
                            x: sx,
                            y: split_y,
                            rotation: spl_rot,
                            recipe: None,
                            clock_pct: 100.0,
                            node_purity: None,
                        });
                        if m_idx == 0 {
                            entry = PortRef {
                                building_id: split_id,
                                anchor: PortAnchor::directed([sx - 2.0, split_y], [-1.0, 0.0]),
                            };
                        }
                        let t_per = if in_item.is_fluid() {
                            BeltTier::Mk1
                        } else {
                            choose_belt_tier(per_m, cfg.max_belt, warnings, in_item)
                        };
                        pending_belts.push(PendingBelt {
                            tier: t_per,
                            start: PortRef {
                                building_id: split_id,
                                anchor: PortAnchor::directed([sx, split_y + 2.0], [0.0, 1.0]),
                            },
                            end: PortRef {
                                building_id: machine_ids[m_idx],
                                anchor: PortAnchor::directed([sx, m_top], [0.0, -1.0]),
                            },
                            rate_per_min: per_m,
                            item: in_item,
                            is_intra_group: true,
                        });
                        if let Some((ps_id, ps_x)) = prev_split {
                            let rem = total_in_rate - per_m * m_idx as f32;
                            let t_rem = if in_item.is_fluid() {
                                BeltTier::Mk1
                            } else {
                                choose_belt_tier(rem, cfg.max_belt, warnings, in_item)
                            };
                            pending_belts.push(PendingBelt {
                                tier: t_rem,
                                start: PortRef {
                                    building_id: ps_id,
                                    anchor: PortAnchor::directed(
                                        [ps_x + 2.0, split_y],
                                        [1.0, 0.0],
                                    ),
                                },
                                end: PortRef {
                                    building_id: split_id,
                                    anchor: PortAnchor::directed([sx - 2.0, split_y], [-1.0, 0.0]),
                                },
                                rate_per_min: rem,
                                item: in_item,
                                is_intra_group: true,
                            });
                        }
                        prev_split = Some((split_id, sx));
                    }
                    if let Some((last_sid, last_sx)) = prev_split {
                        let last_mx = machine_xs[*count - 1] + in_lx;
                        let t_per = if in_item.is_fluid() {
                            BeltTier::Mk1
                        } else {
                            choose_belt_tier(per_m, cfg.max_belt, warnings, in_item)
                        };
                        pending_belts.push(PendingBelt {
                            tier: t_per,
                            start: PortRef {
                                building_id: last_sid,
                                anchor: PortAnchor::directed([last_sx + 2.0, split_y], [1.0, 0.0]),
                            },
                            end: PortRef {
                                building_id: machine_ids[*count - 1],
                                anchor: PortAnchor::directed([last_mx, m_top], [0.0, -1.0]),
                            },
                            rate_per_min: per_m,
                            item: in_item,
                            is_intra_group: true,
                        });
                    }
                    entry
                };

                match &children[0] {
                    PlanarNode::External { .. } => {}
                    PlanarNode::OpenInput { .. } => {
                        open_input = Some((in_item, total_in_rate, in_port));
                    }
                    _ => {
                        if let Some(c_out) = child_out {
                            pending_belts.push(PendingBelt {
                                tier: choose_belt_tier(
                                    total_in_rate,
                                    cfg.max_belt,
                                    warnings,
                                    in_item,
                                ),
                                start: c_out,
                                end: in_port,
                                rate_per_min: total_in_rate,
                                item: in_item,
                                is_intra_group: false,
                            });
                        }
                    }
                }
            }

            let out_lx = output_port_local_x(*building, *item);
            let shifted_xs: Vec<f32> = machine_xs.iter().map(|&mx| mx + out_lx).collect();
            let output_port = place_row_output_mergers(
                &machine_ids,
                &shifted_xs,
                m_bot,
                row_cx + out_lx,
                *rate,
                *item,
                has_merge,
                bp,
                pending_belts,
                warnings,
                cfg,
            );

            PlacedSubtree {
                open_input,
                output: output_port,
            }
        }

        PlanarNode::ParallelColumns {
            item,
            rate,
            columns,
        } => {
            let col_sizes: Vec<(f32, f32)> = columns
                .iter()
                .map(|c| measure_node(c, cfg.layout_mode))
                .collect();
            let cols_per_row = grid_cols_for_mode(&col_sizes, cfg.layout_mode);

            if cols_per_row >= columns.len() {
                let mut total_w = 0.0_f32;
                let mut max_h = 0.0_f32;
                for (idx, &(cw, ch)) in col_sizes.iter().enumerate() {
                    if idx > 0 {
                        total_w += PLANAR_COL_GAP;
                    }
                    total_w += cw;
                    max_h = max_h.max(ch);
                }

                let mut cur_x = x0 + center_offset_2(alloc_w, snap2_up(total_w));
                let mut col_outs: Vec<(f32, PortRef)> = Vec::with_capacity(columns.len());
                for (idx, col) in columns.iter().enumerate() {
                    let (cw, ch) = col_sizes[idx];
                    let col_top = top_y + (max_h - ch);
                    let res = place_planar_node(
                        col,
                        cur_x,
                        col_top,
                        cw,
                        bp,
                        pending_belts,
                        warnings,
                        cfg,
                    );
                    let col_rate = match col {
                        PlanarNode::Stage { rate, .. }
                        | PlanarNode::HoistedDiamond {
                            bottom_rate: rate, ..
                        }
                        | PlanarNode::ParallelColumns { rate, .. } => *rate,
                        _ => *rate / columns.len() as f32,
                    };
                    col_outs.push((col_rate, res.output));
                    cur_x += cw + PLANAR_COL_GAP;
                }

                let merger_y = top_y + max_h + PLANAR_ROW_GAP + 2.0;
                let output_port = merge_south_ports(
                    &col_outs,
                    merger_y,
                    *item,
                    bp,
                    pending_belts,
                    warnings,
                    cfg,
                );
                return PlacedSubtree {
                    open_input: None,
                    output: output_port,
                };
            }

            // Multi-row 2D grid (Square or Vertical mode) with a dedicated right-hand
            // vertical collector spine so every row merges cleanly with 0 crossings.
            let mut max_rw = 0.0_f32;
            for chunk in col_sizes.chunks(cols_per_row) {
                let rw: f32 = chunk.iter().map(|s| s.0).sum::<f32>()
                    + PLANAR_COL_GAP * (chunk.len().saturating_sub(1) as f32);
                max_rw = max_rw.max(rw);
            }
            let max_rw = snap2_up(max_rw);
            let grid_total_w = snap2_up(max_rw + PARALLEL_COLLECTOR_PAD);
            let grid_x0 = x0 + center_offset_2(alloc_w, grid_total_w);
            let collector_x = snap2(grid_x0 + max_rw + 10.0);

            let mut cur_y = top_y;
            let mut prev_spine: Option<(f32, PortRef)> = None;
            let row_count = (columns.len() + cols_per_row - 1) / cols_per_row;

            for r in 0..row_count {
                let start_i = r * cols_per_row;
                let end_i = (start_i + cols_per_row).min(columns.len());
                let body_h = col_sizes[start_i..end_i]
                    .iter()
                    .map(|s| s.1)
                    .fold(0.0_f32, f32::max);
                let row_len = end_i - start_i;
                let row_merge_h = if row_len >= 2 {
                    PLANAR_ROW_GAP + 8.0
                } else {
                    6.0
                };

                let mut cur_x = grid_x0;
                let mut row_outs: Vec<(f32, PortRef)> = Vec::with_capacity(row_len);
                let mut row_rate_sum = 0.0_f32;
                for idx in start_i..end_i {
                    let (cw, ch) = col_sizes[idx];
                    let col = &columns[idx];
                    let col_top = cur_y + (body_h - ch);
                    let res = place_planar_node(
                        col,
                        cur_x,
                        col_top,
                        cw,
                        bp,
                        pending_belts,
                        warnings,
                        cfg,
                    );
                    let col_rate = match col {
                        PlanarNode::Stage { rate, .. }
                        | PlanarNode::HoistedDiamond {
                            bottom_rate: rate, ..
                        }
                        | PlanarNode::ParallelColumns { rate, .. } => *rate,
                        _ => *rate / columns.len() as f32,
                    };
                    row_rate_sum += col_rate;
                    row_outs.push((col_rate, res.output));
                    cur_x += cw + PLANAR_COL_GAP;
                }

                let row_out = if row_len >= 2 {
                    let merger_y = cur_y + body_h + PLANAR_ROW_GAP + 2.0;
                    merge_south_ports(
                        &row_outs,
                        merger_y,
                        *item,
                        bp,
                        pending_belts,
                        warnings,
                        cfg,
                    )
                } else {
                    row_outs[0].1
                };

                let spine_y = snap2_up(row_out.anchor.pos[1] + 4.0);
                if let Some((prev_rate, prev_port)) = prev_spine {
                    let m_id = bp.alloc_id();
                    bp.buildings.push(PlacedBuilding {
                        id: m_id,
                        kind: merger_kind_for(*item),
                        x: collector_x,
                        y: spine_y,
                        rotation: Rotation::Deg0,
                        recipe: None,
                        clock_pct: 100.0,
                        node_purity: None,
                    });
                    let t_prev = if item.is_fluid() {
                        BeltTier::Mk1
                    } else {
                        choose_belt_tier(prev_rate, cfg.max_belt, warnings, *item)
                    };
                    pending_belts.push(PendingBelt {
                        tier: t_prev,
                        start: prev_port,
                        end: PortRef {
                            building_id: m_id,
                            anchor: PortAnchor::directed([collector_x, spine_y - 2.0], [0.0, -1.0]),
                        },
                        rate_per_min: prev_rate,
                        item: *item,
                        is_intra_group: false,
                    });
                    let t_row = if item.is_fluid() {
                        BeltTier::Mk1
                    } else {
                        choose_belt_tier(row_rate_sum, cfg.max_belt, warnings, *item)
                    };
                    pending_belts.push(PendingBelt {
                        tier: t_row,
                        start: row_out,
                        end: PortRef {
                            building_id: m_id,
                            anchor: PortAnchor::directed([collector_x - 2.0, spine_y], [-1.0, 0.0]),
                        },
                        rate_per_min: row_rate_sum,
                        item: *item,
                        is_intra_group: false,
                    });
                    prev_spine = Some((
                        prev_rate + row_rate_sum,
                        PortRef {
                            building_id: m_id,
                            anchor: PortAnchor::directed([collector_x, spine_y + 2.0], [0.0, 1.0]),
                        },
                    ));
                } else {
                    prev_spine = Some((row_rate_sum, row_out));
                }

                cur_y += snap2_up(body_h + row_merge_h) + PARALLEL_STACK_GAP;
            }

            let final_out = prev_spine.expect("at least one row").1;
            PlacedSubtree {
                open_input: None,
                output: final_out,
            }
        }

        PlanarNode::HoistedDiamond {
            feeder,
            feeder_item,
            feeder_rate,
            left,
            right,
            bottom_item: _,
            bottom_recipe,
            bottom_building,
            bottom_clock,
            bottom_rate,
        } => {
            let (fw, fh) = measure_node(feeder, cfg.layout_mode);
            let (lw, lh) = measure_node(left, cfg.layout_mode);
            let (rw, rh) = measure_node(right, cfg.layout_mode);
            let (bmw, bmh) = bottom_building.size_m();
            let half_fw = snap2_up(fw * 0.5);
            let half_bmw = snap2_up(bmw * 0.5);
            let left_half = (lw + 4.0).max(half_fw).max(half_bmw).max(2.0);
            let right_half = (rw + 4.0).max(half_fw).max(half_bmw).max(2.0);
            let diam_w = left_half + right_half;
            let diam_x0 = x0 + center_offset_2(alloc_w, diam_w);
            let split_x = diam_x0 + left_half;

            let mut open_input = None;
            let splitter_y = if fh > 0.0 {
                top_y + fh + PLANAR_ROW_GAP + 2.0
            } else {
                top_y + 2.0
            };

            let split_id = bp.alloc_id();
            bp.buildings.push(PlacedBuilding {
                id: split_id,
                kind: splitter_kind_for(*feeder_item),
                x: split_x,
                y: splitter_y,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            });
            let split_in = PortRef {
                building_id: split_id,
                anchor: PortAnchor::directed([split_x, splitter_y - 2.0], [0.0, -1.0]),
            };

            if matches!(**feeder, PlanarNode::OpenInput { .. }) {
                open_input = Some((*feeder_item, *feeder_rate, split_in));
            } else if !matches!(**feeder, PlanarNode::External { .. }) {
                let fx0 = snap2(split_x - fw * 0.5).max(diam_x0);
                let f_res = place_planar_node(
                    feeder,
                    fx0,
                    top_y,
                    fw,
                    bp,
                    pending_belts,
                    warnings,
                    cfg,
                );
                if f_res.open_input.is_some() {
                    open_input = f_res.open_input;
                }
                pending_belts.push(PendingBelt {
                    tier: choose_belt_tier(*feeder_rate, cfg.max_belt, warnings, *feeder_item),
                    start: f_res.output,
                    end: split_in,
                    rate_per_min: *feeder_rate,
                    item: *feeder_item,
                    is_intra_group: false,
                });
            }

            let branches_top = splitter_y + 2.0 + PLANAR_ROW_GAP;
            let branch_h = lh.max(rh);
            let lx0 = split_x - 4.0 - lw;
            let rx0 = split_x + 4.0;
            let l_res = place_planar_node(
                left,
                lx0,
                branches_top + (branch_h - lh),
                lw,
                bp,
                pending_belts,
                warnings,
                cfg,
            );
            let r_res = place_planar_node(
                right,
                rx0,
                branches_top + (branch_h - rh),
                rw,
                bp,
                pending_belts,
                warnings,
                cfg,
            );

            let m_top = branches_top
                + if branch_h > 0.0 {
                    branch_h + PLANAR_ROW_GAP
                } else {
                    0.0
                };
            let my = m_top + bmh * 0.5;
            let m_bot = m_top + bmh;
            let mid = bp.alloc_id();
            bp.buildings.push(PlacedBuilding {
                id: mid,
                kind: *bottom_building,
                x: split_x,
                y: my,
                rotation: Rotation::Deg0,
                recipe: Some(*bottom_recipe),
                clock_pct: *bottom_clock,
                node_purity: None,
            });

            let rec = recipe_by_id(*bottom_recipe);
            let scale = bottom_rate / rec.output.1;
            let l_rate = rec.inputs[0].1 * scale;
            let r_rate = rec.inputs[1].1 * scale;
            let pxs = input_port_local_xs(*bottom_building, rec.inputs);
            let bot_left_in = PortRef {
                building_id: mid,
                anchor: PortAnchor::directed([split_x + pxs[0], m_top], [0.0, -1.0]),
            };
            let bot_right_in = PortRef {
                building_id: mid,
                anchor: PortAnchor::directed([split_x + pxs[1], m_top], [0.0, -1.0]),
            };
            let split_west = PortRef {
                building_id: split_id,
                anchor: PortAnchor::directed([split_x - 2.0, splitter_y], [-1.0, 0.0]),
            };
            let split_east = PortRef {
                building_id: split_id,
                anchor: PortAnchor::directed([split_x + 2.0, splitter_y], [1.0, 0.0]),
            };

            if matches!(**left, PlanarNode::OpenInput { .. }) {
                pending_belts.push(PendingBelt {
                    tier: choose_belt_tier(l_rate, cfg.max_belt, warnings, *feeder_item),
                    start: split_west,
                    end: bot_left_in,
                    rate_per_min: l_rate,
                    item: *feeder_item,
                    is_intra_group: false,
                });
            } else {
                if let Some((in_it, in_r, target_port)) = l_res.open_input {
                    pending_belts.push(PendingBelt {
                        tier: choose_belt_tier(in_r, cfg.max_belt, warnings, in_it),
                        start: split_west,
                        end: target_port,
                        rate_per_min: in_r,
                        item: in_it,
                        is_intra_group: false,
                    });
                }
                pending_belts.push(PendingBelt {
                    tier: choose_belt_tier(l_rate, cfg.max_belt, warnings, rec.inputs[0].0),
                    start: l_res.output,
                    end: bot_left_in,
                    rate_per_min: l_rate,
                    item: rec.inputs[0].0,
                    is_intra_group: false,
                });
            }

            if matches!(**right, PlanarNode::OpenInput { .. }) {
                pending_belts.push(PendingBelt {
                    tier: choose_belt_tier(r_rate, cfg.max_belt, warnings, *feeder_item),
                    start: split_east,
                    end: bot_right_in,
                    rate_per_min: r_rate,
                    item: *feeder_item,
                    is_intra_group: false,
                });
            } else {
                if let Some((in_it, in_r, target_port)) = r_res.open_input {
                    pending_belts.push(PendingBelt {
                        tier: choose_belt_tier(in_r, cfg.max_belt, warnings, in_it),
                        start: split_east,
                        end: target_port,
                        rate_per_min: in_r,
                        item: in_it,
                        is_intra_group: false,
                    });
                }
                pending_belts.push(PendingBelt {
                    tier: choose_belt_tier(r_rate, cfg.max_belt, warnings, rec.inputs[1].0),
                    start: r_res.output,
                    end: bot_right_in,
                    rate_per_min: r_rate,
                    item: rec.inputs[1].0,
                    is_intra_group: false,
                });
            }

            let out_lx = output_port_local_x(*bottom_building, rec.output.0);
            PlacedSubtree {
                open_input,
                output: PortRef {
                    building_id: mid,
                    anchor: PortAnchor::directed([split_x + out_lx, m_bot], [0.0, 1.0]),
                },
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn place_row_output_mergers(
    machine_ids: &[u64],
    machine_xs: &[f32],
    m_bot: f32,
    row_cx: f32,
    rate: f32,
    item: ItemId,
    has_merge: bool,
    bp: &mut Blueprint,
    pending_belts: &mut Vec<PendingBelt>,
    warnings: &mut Vec<String>,
    cfg: &OptimizerConfig,
) -> PortRef {
    if !has_merge || machine_ids.len() == 1 {
        return PortRef {
            building_id: machine_ids[0],
            anchor: PortAnchor::directed([machine_xs[0], m_bot], [0.0, 1.0]),
        };
    }

    let count = machine_ids.len();
    let per_m = rate / count as f32;
    let ports: Vec<(f32, PortRef)> = machine_ids
        .iter()
        .zip(machine_xs.iter())
        .map(|(&id, &mx)| {
            (
                per_m,
                PortRef {
                    building_id: id,
                    anchor: PortAnchor::directed([mx, m_bot], [0.0, 1.0]),
                },
            )
        })
        .collect();
    if count <= 3 {
        let merger_y = m_bot + 6.0;
        let merger_id = bp.alloc_id();
        bp.buildings.push(PlacedBuilding {
            id: merger_id,
            kind: merger_kind_for(item),
            x: row_cx,
            y: merger_y,
            rotation: Rotation::Deg0,
            recipe: None,
            clock_pct: 100.0,
            node_purity: None,
        });
        let tier = if item.is_fluid() {
            BeltTier::Mk1
        } else {
            choose_belt_tier(per_m, cfg.max_belt, warnings, item)
        };
        for (idx, &mx) in machine_xs.iter().enumerate() {
            let (e_pos, e_dir) = if (mx - row_cx).abs() < 0.2 {
                ([row_cx, merger_y - 2.0], [0.0, -1.0])
            } else if mx < row_cx {
                ([row_cx - 2.0, merger_y], [-1.0, 0.0])
            } else {
                ([row_cx + 2.0, merger_y], [1.0, 0.0])
            };
            pending_belts.push(PendingBelt {
                tier,
                start: ports[idx].1,
                end: PortRef {
                    building_id: merger_id,
                    anchor: PortAnchor::directed(e_pos, e_dir),
                },
                rate_per_min: per_m,
                item,
                is_intra_group: true,
            });
        }
        PortRef {
            building_id: merger_id,
            anchor: PortAnchor::directed([row_cx, merger_y + 2.0], [0.0, 1.0]),
        }
    } else {
        merge_south_ports(&ports, m_bot + 6.0, item, bp, pending_belts, warnings, cfg)
    }
}

fn merge_south_ports(
    ports: &[(f32, PortRef)],
    merger_y: f32,
    item: ItemId,
    bp: &mut Blueprint,
    pending_belts: &mut Vec<PendingBelt>,
    warnings: &mut Vec<String>,
    cfg: &OptimizerConfig,
) -> PortRef {
    if ports.len() == 1 {
        return ports[0].1;
    }
    let mrg_kind = merger_kind_for(item);
    if ports.len() == 2 {
        let mid_x = snap2((ports[0].1.anchor.pos[0] + ports[1].1.anchor.pos[0]) * 0.5);
        let merger_id = bp.alloc_id();
        bp.buildings.push(PlacedBuilding {
            id: merger_id,
            kind: mrg_kind,
            x: mid_x,
            y: merger_y,
            rotation: Rotation::Deg0,
            recipe: None,
            clock_pct: 100.0,
            node_purity: None,
        });
        pending_belts.push(PendingBelt {
            tier: if item.is_fluid() {
                BeltTier::Mk1
            } else {
                choose_belt_tier(ports[0].0, cfg.max_belt, warnings, item)
            },
            start: ports[0].1,
            end: PortRef {
                building_id: merger_id,
                anchor: PortAnchor::directed([mid_x - 2.0, merger_y], [-1.0, 0.0]),
            },
            rate_per_min: ports[0].0,
            item,
            is_intra_group: true,
        });
        pending_belts.push(PendingBelt {
            tier: if item.is_fluid() {
                BeltTier::Mk1
            } else {
                choose_belt_tier(ports[1].0, cfg.max_belt, warnings, item)
            },
            start: ports[1].1,
            end: PortRef {
                building_id: merger_id,
                anchor: PortAnchor::directed([mid_x + 2.0, merger_y], [1.0, 0.0]),
            },
            rate_per_min: ports[1].0,
            item,
            is_intra_group: true,
        });
        return PortRef {
            building_id: merger_id,
            anchor: PortAnchor::directed([mid_x, merger_y + 2.0], [0.0, 1.0]),
        };
    }
    if ports.len() == 3 {
        let cx = ports[1].1.anchor.pos[0];
        let merger_id = bp.alloc_id();
        bp.buildings.push(PlacedBuilding {
            id: merger_id,
            kind: mrg_kind,
            x: cx,
            y: merger_y,
            rotation: Rotation::Deg0,
            recipe: None,
            clock_pct: 100.0,
            node_purity: None,
        });
        let targets = [
            ([cx - 2.0, merger_y], [-1.0, 0.0]),
            ([cx, merger_y - 2.0], [0.0, -1.0]),
            ([cx + 2.0, merger_y], [1.0, 0.0]),
        ];
        for i in 0..3 {
            pending_belts.push(PendingBelt {
                tier: choose_belt_tier(ports[i].0, cfg.max_belt, warnings, item),
                start: ports[i].1,
                end: PortRef {
                    building_id: merger_id,
                    anchor: PortAnchor::directed(targets[i].0, targets[i].1),
                },
                rate_per_min: ports[i].0,
                item,
                is_intra_group: true,
            });
        }
        return PortRef {
            building_id: merger_id,
            anchor: PortAnchor::directed([cx, merger_y + 2.0], [0.0, 1.0]),
        };
    }

    // K >= 4: West-to-East chain at ports[1..K].x; intermediate mergers Deg270 (West+North -> East), final merger Deg0 (West+North -> South)
    let mut prev_out = ports[0].1;
    let mut accum_rate = ports[0].0;
    for idx in 1..ports.len() {
        let mx = ports[idx].1.anchor.pos[0];
        let is_last = idx + 1 == ports.len();
        let rot = if is_last || item.is_fluid() {
            Rotation::Deg0
        } else {
            Rotation::Deg270
        };
        let merger_id = bp.alloc_id();
        bp.buildings.push(PlacedBuilding {
            id: merger_id,
            kind: mrg_kind,
            x: mx,
            y: merger_y,
            rotation: rot,
            recipe: None,
            clock_pct: 100.0,
            node_purity: None,
        });

        pending_belts.push(PendingBelt {
            tier: choose_belt_tier(accum_rate, cfg.max_belt, warnings, item),
            start: prev_out,
            end: PortRef {
                building_id: merger_id,
                anchor: PortAnchor::directed([mx - 2.0, merger_y], [-1.0, 0.0]),
            },
            rate_per_min: accum_rate,
            item,
            is_intra_group: true,
        });
        pending_belts.push(PendingBelt {
            tier: choose_belt_tier(ports[idx].0, cfg.max_belt, warnings, item),
            start: ports[idx].1,
            end: PortRef {
                building_id: merger_id,
                anchor: PortAnchor::directed([mx, merger_y - 2.0], [0.0, -1.0]),
            },
            rate_per_min: ports[idx].0,
            item,
            is_intra_group: true,
        });

        accum_rate += ports[idx].0;
        prev_out = if is_last {
            PortRef {
                building_id: merger_id,
                anchor: PortAnchor::directed([mx, merger_y + 2.0], [0.0, 1.0]),
            }
        } else {
            PortRef {
                building_id: merger_id,
                anchor: PortAnchor::directed([mx + 2.0, merger_y], [1.0, 0.0]),
            }
        };
    }
    prev_out
}

fn solve_planar_modular(
    cfg: &OptimizerConfig,
    valid_targets: &[(ItemId, f32)],
    demand: &BTreeMap<ItemId, f32>,
    raw_inputs: &BTreeMap<ItemId, f32>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(OptimizerProgress),
) -> Result<OptimizationResult, String> {
    check_cancel(cancel)?;
    on_progress(OptimizerProgress {
        fraction: 0.12,
        stage: "Planning factory hierarchy...".to_string(),
        detail: format!("{} recipe stages", demand.len()),
    });
    // 1. Pre-reserve shard budget for Extractors/Miners first (Phase 1) using each
    // resource's actual selected extractor (Miner Mk.1/Mk.2/Mk.3, Oil/Water/Well) and conduit cap.
    let mut shard_budget = if cfg.use_overclock {
        match cfg.max_power_shards {
            None => PlanarShardBudget {
                miner_rem: None,
                prod_rem: None,
            },
            Some(total_shards) => {
                let mut miner_rem = total_shards;
                if cfg.include_miners {
                    // Prioritize ore miners first, then fluid extractors, largest rate first.
                    let mut raw_list: Vec<(ItemId, f32)> =
                        raw_inputs.iter().map(|(&it, &r)| (it, r)).collect();
                    raw_list.sort_by(|a, b| {
                        b.0.is_raw_ore()
                            .cmp(&a.0.is_raw_ore())
                            .then_with(|| b.1.total_cmp(&a.1))
                    });
                    for (item, rate) in raw_list {
                        if let Ok((_, _, base_out, _)) =
                            extractor_for_raw_resource(item, rate, cfg)
                        {
                            let conduit_cap = max_conduit_cap(item, cfg);
                            let max_clk =
                                ((conduit_cap / base_out) * 100.0).clamp(1.0, 250.0);
                            let exact = rate / base_out;
                            if max_clk > 100.01 {
                                if let Some((_, _, spent)) =
                                    allocate_overclock_for_group(exact, max_clk, Some(miner_rem))
                                {
                                    miner_rem = miner_rem.saturating_sub(spent);
                                }
                            }
                        }
                    }
                }
                let miner_allocated = total_shards - miner_rem;
                PlanarShardBudget {
                    miner_rem: Some(miner_allocated),
                    prod_rem: Some(miner_rem),
                }
            }
        }
    } else {
        PlanarShardBudget {
            miner_rem: Some(0),
            prod_rem: Some(0),
        }
    };

    let mut total_machines: usize = 0;
    let mut top_nodes: Vec<(ItemId, f32, PlanarNode)> = Vec::with_capacity(valid_targets.len());
    for &(item, rate) in valid_targets {
        let node = build_planar_node(
            item,
            rate,
            cfg,
            &mut shard_budget,
            cancel,
            0,
            &mut total_machines,
        )?;
        top_nodes.push((item, rate, node));
    }

    let groups = group_top_targets(
        top_nodes,
        cfg,
        &mut shard_budget,
        cancel,
        &mut total_machines,
    )?;
    check_cancel(cancel)?;
    on_progress(OptimizerProgress {
        fraction: 0.25,
        stage: "Placing buildings on foundation grid...".to_string(),
        detail: format!("~{} machines", total_machines),
    });
    let group_sizes: Vec<(f32, f32)> = groups
        .iter()
        .map(|g| measure_top_group(g, cfg.layout_mode))
        .collect();
    let group_cols = grid_cols_for_mode(&group_sizes, cfg.layout_mode);

    let mut bp = Blueprint::empty(if cfg.name.trim().is_empty() {
        "Optimal Factory".to_string()
    } else {
        cfg.name.clone()
    });
    let mut warnings: Vec<String> = Vec::new();
    let mut pending_belts: Vec<PendingBelt> = Vec::new();

    let mut cur_row_y = 8.0_f32;
    let total_rows = (groups.len() + group_cols - 1) / group_cols;

    for r in 0..total_rows {
        let start_g = r * group_cols;
        let end_g = (start_g + group_cols).min(groups.len());
        let row_max_h = group_sizes[start_g..end_g]
            .iter()
            .map(|s| s.1)
            .fold(0.0_f32, f32::max);
        let mut cur_x = 8.0_f32;
        let mut row_outputs: Vec<(ItemId, f32, PortRef)> = Vec::new();

        for idx in start_g..end_g {
            let group = &groups[idx];
            let (gw, gh) = group_sizes[idx];
            let g_top = snap2_up(cur_row_y + (row_max_h - gh));
            match group {
                TopPlanarGroup::Single { item, rate, node } => {
                    let res = place_planar_node(
                        node,
                        cur_x,
                        g_top,
                        gw,
                        &mut bp,
                        &mut pending_belts,
                        &mut warnings,
                        cfg,
                    );
                    row_outputs.push((*item, *rate, res.output));
                }
                TopPlanarGroup::SharedFeeder {
                    feeder,
                    feeder_item,
                    feeder_rate,
                    branches,
                } => {
                    let (fw, fh) = measure_node(feeder, cfg.layout_mode);
                    let mut b_sizes: Vec<(f32, f32)> = Vec::with_capacity(branches.len());
                    let mut sum_bw = 0.0_f32;
                    let mut max_bh = 0.0_f32;
                    for (bi, (_, _, bnode)) in branches.iter().enumerate() {
                        let sz = measure_node(bnode, cfg.layout_mode);
                        if bi > 0 {
                            sum_bw += PLANAR_COL_GAP;
                        }
                        sum_bw += sz.0;
                        max_bh = max_bh.max(sz.1);
                        b_sizes.push(sz);
                    }

                    let inner_x0 = cur_x + center_offset_2(gw, snap2_up(sum_bw));
                    let split_x = snap2(cur_x + gw * 0.5);
                    let fx0 = snap2(split_x - fw * 0.5).max(cur_x);
                    let f_res = place_planar_node(
                        feeder,
                        fx0,
                        g_top,
                        fw,
                        &mut bp,
                        &mut pending_belts,
                        &mut warnings,
                        cfg,
                    );

                    let splitter_y = g_top + fh + PLANAR_ROW_GAP + 2.0;
                    let split_id = bp.alloc_id();
                    bp.buildings.push(PlacedBuilding {
                        id: split_id,
                        kind: splitter_kind_for(*feeder_item),
                        x: split_x,
                        y: splitter_y,
                        rotation: Rotation::Deg0,
                        recipe: None,
                        clock_pct: 100.0,
                        node_purity: None,
                    });

                    pending_belts.push(PendingBelt {
                        tier: choose_belt_tier(
                            *feeder_rate,
                            cfg.max_belt,
                            &mut warnings,
                            *feeder_item,
                        ),
                        start: f_res.output,
                        end: PortRef {
                            building_id: split_id,
                            anchor: PortAnchor::directed([split_x, splitter_y - 2.0], [0.0, -1.0]),
                        },
                        rate_per_min: *feeder_rate,
                        item: *feeder_item,
                        is_intra_group: false,
                    });

                    let branches_top = splitter_y + 2.0 + PLANAR_ROW_GAP;
                    let mut bx = inner_x0;
                    let split_slots: Vec<([f32; 2], [f32; 2])> = if branches.len() == 2 {
                        vec![
                            ([split_x - 2.0, splitter_y], [-1.0, 0.0]),
                            ([split_x + 2.0, splitter_y], [1.0, 0.0]),
                        ]
                    } else {
                        vec![
                            ([split_x - 2.0, splitter_y], [-1.0, 0.0]),
                            ([split_x, splitter_y + 2.0], [0.0, 1.0]),
                            ([split_x + 2.0, splitter_y], [1.0, 0.0]),
                        ]
                    };

                    for (bi, (b_item, b_rate, b_node)) in branches.iter().enumerate() {
                        let (bw, bh) = b_sizes[bi];
                        let b_top = branches_top + (max_bh - bh);
                        let b_res = place_planar_node(
                            b_node,
                            bx,
                            b_top,
                            bw,
                            &mut bp,
                            &mut pending_belts,
                            &mut warnings,
                            cfg,
                        );
                        if let Some((in_it, in_r, target_port)) = b_res.open_input {
                            let (s_pos, s_dir) = split_slots[bi];
                            pending_belts.push(PendingBelt {
                                tier: choose_belt_tier(in_r, cfg.max_belt, &mut warnings, in_it),
                                start: PortRef {
                                    building_id: split_id,
                                    anchor: PortAnchor::directed(s_pos, s_dir),
                                },
                                end: target_port,
                                rate_per_min: in_r,
                                item: in_it,
                                is_intra_group: false,
                            });
                        }
                        row_outputs.push((*b_item, *b_rate, b_res.output));
                        bx += bw + PLANAR_COL_GAP;
                    }
                }
            }
            cur_x += gw + PLANAR_COL_GAP;
        }

        let mut row_bottom = cur_row_y + row_max_h;
        if cfg.include_containers && !row_outputs.is_empty() {
            let max_y = row_outputs
                .iter()
                .map(|(_, _, p)| p.anchor.pos[1])
                .fold(row_bottom, f32::max);
            let cont_y = max_y + 11.0;
            let mut prev_x = f32::NEG_INFINITY;
            for &(item, rate, out_port) in &row_outputs {
                let mut cx = snap2(out_port.anchor.pos[0]);
                if cx < prev_x + 8.0 {
                    cx = prev_x + 8.0;
                }
                prev_x = cx;
                let cont_id = bp.alloc_id();
                let is_fluid = item.is_fluid();
                let (cont_kind, port_offset_y) = if is_fluid {
                    (BuildingKind::FluidBuffer, -3.0)
                } else {
                    (BuildingKind::StorageContainer, -5.0)
                };
                bp.buildings.push(PlacedBuilding {
                    id: cont_id,
                    kind: cont_kind,
                    x: cx,
                    y: cont_y,
                    rotation: Rotation::Deg0,
                    recipe: None,
                    clock_pct: 100.0,
                    node_purity: None,
                });
                pending_belts.push(PendingBelt {
                    tier: if is_fluid {
                        BeltTier::Mk1
                    } else {
                        choose_belt_tier(rate, cfg.max_belt, &mut warnings, item)
                    },
                    start: out_port,
                    end: PortRef {
                        building_id: cont_id,
                        anchor: PortAnchor::directed([cx, cont_y + port_offset_y], [0.0, -1.0]),
                    },
                    rate_per_min: rate,
                    item,
                    is_intra_group: false,
                });
            }
            row_bottom = cont_y + 7.0;
        }
        cur_row_y = snap2_up(row_bottom + 14.0);
    }

    let mut reserved_stubs: HashSet<(i32, i32)> = HashSet::new();
    for pb in &pending_belts {
        for c in compute_port_stub_cells(pb.start.anchor, &bp.buildings) {
            reserved_stubs.insert(c);
        }
        for c in compute_port_stub_cells(pb.end.anchor, &bp.buildings) {
            reserved_stubs.insert(c);
        }
    }

    pending_belts.sort_by(|a, b| {
        let da = (a.start.anchor.pos[0] - a.end.anchor.pos[0]).abs()
            + (a.start.anchor.pos[1] - a.end.anchor.pos[1]).abs();
        let db = (b.start.anchor.pos[0] - b.end.anchor.pos[0]).abs()
            + (b.start.anchor.pos[1] - b.end.anchor.pos[1]).abs();
        b.is_intra_group
            .cmp(&a.is_intra_group)
            .then_with(|| da.total_cmp(&db))
    });

    let total_conduits = pending_belts.len();
    on_progress(OptimizerProgress {
        fraction: 0.35,
        stage: "Routing conveyors & pipes...".to_string(),
        detail: format!(
            "0 / {} conduits ({} buildings)",
            total_conduits,
            bp.buildings.len()
        ),
    });

    for (ci, pb) in pending_belts.into_iter().enumerate() {
        check_cancel(cancel)?;
        let existing_paths: Vec<&[[f32; 2]]> = bp
            .belts
            .iter()
            .map(|b| b.points.as_slice())
            .chain(bp.pipes.iter().map(|p| p.points.as_slice()))
            .collect();
        let points = route_conduit_with_reservations(
            pb.start.anchor,
            pb.end.anchor,
            &bp.buildings,
            &existing_paths,
            &reserved_stubs,
            cfg.allow_belt_overlap,
        );
        let medium = if pb.item.is_fluid() {
            PortMedium::Pipe
        } else {
            PortMedium::Belt
        };
        let from_port_idx = bp
            .find_port_index_with_medium(
                pb.start.building_id,
                pb.start.anchor.pos,
                Some(PortKind::Output),
                Some(medium),
            )
            .or_else(|| {
                bp.find_port_index_with_medium(
                    pb.start.building_id,
                    pb.start.anchor.pos,
                    None,
                    Some(medium),
                )
            });
        let to_port_idx = bp
            .find_port_index_with_medium(
                pb.end.building_id,
                pb.end.anchor.pos,
                Some(PortKind::Input),
                Some(medium),
            )
            .or_else(|| {
                bp.find_port_index_with_medium(
                    pb.end.building_id,
                    pb.end.anchor.pos,
                    None,
                    Some(medium),
                )
            });
        let id = bp.alloc_id();
        if pb.item.is_fluid() {
            let p_tier = choose_pipe_tier(pb.rate_per_min, cfg.max_pipe, &mut warnings, pb.item);
            bp.pipes.push(PipeSegment {
                id,
                tier: p_tier,
                points,
                from_building: Some(pb.start.building_id),
                from_port_idx,
                to_building: Some(pb.end.building_id),
                to_port_idx,
                rate_per_min: Some(pb.rate_per_min),
                fluid: Some(pb.item),
            });
        } else {
            bp.belts.push(BeltSegment {
                id,
                tier: pb.tier,
                points,
                from_building: Some(pb.start.building_id),
                from_port_idx,
                to_building: Some(pb.end.building_id),
                to_port_idx,
                rate_per_min: Some(pb.rate_per_min),
                item: Some(pb.item),
            });
        }
        if total_conduits > 0 && (ci % 4 == 0 || ci + 1 == total_conduits) {
            let frac = 0.35 + 0.58 * ((ci + 1) as f32 / total_conduits as f32);
            on_progress(OptimizerProgress {
                fraction: frac,
                stage: "Routing conveyors & pipes...".to_string(),
                detail: format!("{} / {} conduits", ci + 1, total_conduits),
            });
        }
    }

    // In Vertical mode, if the planar/mega-factory is still wider than tall,
    // rotate the entire routed blueprint 90° CCW so it flows cleanly Left -> Right as a tall vertical layout.
    if cfg.layout_mode == LayoutMode::Vertical {
        if let Some((min_x, min_y, max_x, max_y)) = bp.bounding_box_m() {
            if (max_x - min_x) > (max_y - min_y) * 1.05 {
                bp.rotate_ccw_90();
            }
        }
    }

    on_progress(OptimizerProgress {
        fraction: 0.95,
        stage: "Painting foundations & summary...".to_string(),
        detail: format!("{} buildings", bp.buildings.len()),
    });
    paint_foundations_smart(&mut bp);

    let mut by_recipe: BTreeMap<(u8, String, String, BuildingKind), (RecipeId, BuildingKind, Vec<f32>)> =
        BTreeMap::new();
    let mut total_power_mw = 0.0_f32;
    let mut total_power_100_mw = 0.0_f32;
    let mut total_power_shards = 0_u32;

    for b in &bp.buildings {
        let Some(rec_id) = b.recipe else {
            continue;
        };
        if b.kind.is_miner() {
            let base_out = cfg.node_purity.extractor_rate(b.kind);
            push_miner_belt_cap_warning(b.kind, base_out, cfg, &mut warnings);
        }
        let p_mw = power_at_clock(b.kind, b.clock_pct);
        total_power_mw += p_mw;
        total_power_100_mw += b.kind.base_power_mw();
        total_power_shards += power_shards_for_clock(b.clock_pct);
        let tier_rank = 6_u8.saturating_sub(production_priority(b.kind));
        let rec_def = recipe_by_id(rec_id);
        let item_label = rec_def.output.0.label().to_string();
        let entry = by_recipe
            .entry((tier_rank, item_label, rec_def.label.to_string(), b.kind))
            .or_insert_with(|| (rec_id, b.kind, Vec::new()));
        entry.2.push(b.clock_pct);
    }

    let mut stages = Vec::with_capacity(by_recipe.len());
    for (_, (recipe_id, building, machine_clocks)) in by_recipe {
        let item = recipe_by_id(recipe_id).output.0;
        let machine_count = machine_clocks.len();
        if building.is_miner() {
            let base_out = cfg.node_purity.extractor_rate(building);
            let total_rate: f32 = machine_clocks.iter().map(|c| base_out * c / 100.0).sum();
            push_miner_oc_belt_warning(
                building,
                base_out,
                total_rate,
                machine_count,
                cfg,
                &mut warnings,
            );
        }
        let clock_pct = machine_clocks.iter().sum::<f32>() / machine_count.max(1) as f32;
        let power_shards = machine_clocks.iter().map(|&c| power_shards_for_clock(c)).sum();
        let power_mw = machine_clocks.iter().map(|&c| power_at_clock(building, c)).sum();
        let power_100_mw = machine_count as f32 * building.base_power_mw();
        let required_rate = demand.get(&item).copied().unwrap_or(0.0);
        stages.push(StageNodeSummary {
            recipe_id,
            item,
            building,
            required_rate,
            machine_count,
            clock_pct,
            machine_clocks,
            power_shards,
            power_mw,
            power_100_mw,
        });
    }

    Ok(OptimizationResult {
        blueprint: bp,
        stages,
        raw_inputs: raw_inputs.clone(),
        total_power_mw,
        total_power_100_mw,
        total_power_shards,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::{
        blueprint_clipping_belts, blueprint_clipping_pipes, find_belt_crossings,
        find_collinear_belt_overlaps,
    };

    fn all_allowed() -> HashSet<BuildingKind> {
        BuildingKind::OPTIMIZER_MACHINES.into_iter().collect()
    }

    fn assert_clean_layout(bp: &Blueprint, label: &str) {
        assert!(
            bp.find_overlapping_ids().is_empty(),
            "{label}: no buildings should overlap"
        );
        let clips = blueprint_clipping_belts(bp);
        if !clips.is_empty() {
            let details: Vec<String> = clips
                .iter()
                .map(|&(belt_id, bld_id)| {
                    let belt = bp.belts.iter().find(|b| b.id == belt_id).unwrap();
                    let bld = bp.buildings.iter().find(|b| b.id == bld_id).unwrap();
                    format!(
                        "belt {} ({:?} -> {:?}) pts={:?} clips bld {} {:?} at ({},{}) bounds={:?}",
                        belt_id,
                        belt.from_building,
                        belt.to_building,
                        belt.points,
                        bld_id,
                        bld.kind,
                        bld.x,
                        bld.y,
                        bld.bounds()
                    )
                })
                .collect();
            panic!(
                "{label}: no belt should clip through machines, found:\n{}",
                details.join("\n")
            );
        }
        let pipe_clips = blueprint_clipping_pipes(bp);
        if !pipe_clips.is_empty() {
            let details: Vec<String> = pipe_clips
                .iter()
                .map(|&(pipe_id, bld_id)| {
                    let pipe = bp.pipes.iter().find(|p| p.id == pipe_id).unwrap();
                    let bld = bp.buildings.iter().find(|b| b.id == bld_id).unwrap();
                    format!(
                        "pipe {} ({:?} -> {:?}) pts={:?} clips bld {} {:?} at ({},{}) bounds={:?}",
                        pipe_id,
                        pipe.from_building,
                        pipe.to_building,
                        pipe.points,
                        bld_id,
                        bld.kind,
                        bld.x,
                        bld.y,
                        bld.bounds()
                    )
                })
                .collect();
            panic!(
                "{label}: no pipe should clip through machines, found:\n{}",
                details.join("\n")
            );
        }
    }

    #[test]
    fn test_concrete_underclock_savings() {
        let cfg = OptimizerConfig {
            name: "Concrete 20".to_string(),
            targets: vec![(ItemId::Concrete, 20.0)],
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            underclock_symmetric: true,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("solve concrete");
        assert_eq!(res.raw_inputs.get(&ItemId::Limestone).copied(), Some(60.0));
        assert!(res.total_power_mw < 10.0);
        assert!((res.total_power_100_mw - 13.0).abs() < 0.05);
        assert_clean_layout(&res.blueprint, "Limestone->Concrete");
    }

    #[test]
    fn test_reinforced_iron_plate_no_overlaps_or_clips() {
        let cfg = OptimizerConfig {
            name: "RIP 5".to_string(),
            targets: vec![(ItemId::ReinforcedIronPlate, 5.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            underclock_symmetric: true,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("solve RIP");
        assert_eq!(res.raw_inputs.get(&ItemId::IronOre).copied(), Some(60.0));
        assert_clean_layout(&res.blueprint, "Reinforced Iron Plate 5/m");
    }

    #[test]
    fn test_disallowed_building_blocks_cleanly() {
        let mut allowed = all_allowed();
        allowed.remove(&BuildingKind::Assembler);
        let cfg = OptimizerConfig {
            targets: vec![(ItemId::Rotor, 4.0)],
            allowed_buildings: allowed,
            ..Default::default()
        };
        let err = solve_and_generate(&cfg).expect_err("Should fail without Assembler");
        assert!(err.contains("Assembler"));
    }

    #[test]
    fn test_starter_iron_multi_target_no_overlaps_or_clips() {
        let cfg = OptimizerConfig {
            name: "Starter Iron".to_string(),
            targets: vec![
                (ItemId::IronPlate, 20.0),
                (ItemId::IronRod, 20.0),
                (ItemId::Screw, 40.0),
            ],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            underclock_symmetric: true,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("solve starter iron");
        assert_clean_layout(&res.blueprint, "Starter Iron");
    }

    #[test]
    fn test_rotor_and_modular_frame_no_overlaps_or_clips() {
        for (name, target) in [
            ("Rotors 4/m", (ItemId::Rotor, 4.0)),
            ("Modular Frame 2/m", (ItemId::ModularFrame, 2.0)),
        ] {
            let cfg = OptimizerConfig {
                name: name.to_string(),
                targets: vec![target],
                allowed_buildings: all_allowed(),
                node_purity: NodePurity::Normal,
                max_belt: BeltTier::Mk2,
                underclock_symmetric: true,
                ..Default::default()
            };
            let res = solve_and_generate(&cfg).expect(name);
            assert_clean_layout(&res.blueprint, name);
        }
    }

    #[test]
    fn test_overclock_prioritizes_miners_over_machines() {
        let mut allowed = all_allowed();
        allowed.remove(&BuildingKind::MinerMk2);
        allowed.remove(&BuildingKind::MinerMk3);
        let cfg = OptimizerConfig {
            name: "OC Miners First".to_string(),
            targets: vec![(ItemId::Concrete, 40.0)],
            allowed_buildings: allowed,
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk2,
            underclock_symmetric: true,
            use_overclock: true,
            max_power_shards: Some(2),
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("solve OC limited shards");
        let miner_stage = res
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::MinerMk1)
            .expect("miner stage");
        let cons_stage = res
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::Constructor)
            .expect("constructor stage");

        assert_eq!(miner_stage.machine_count, 1);
        assert!((miner_stage.clock_pct - 200.0).abs() < 0.1);
        assert_eq!(miner_stage.power_shards, 2);
        assert_eq!(cons_stage.machine_count, 3);
        assert_eq!(cons_stage.power_shards, 0);
        assert_eq!(res.total_power_shards, 2);
        assert_clean_layout(&res.blueprint, "OC Miners First");
    }

    #[test]
    fn test_overclock_overflows_remaining_shards_to_production() {
        let mut allowed = all_allowed();
        allowed.remove(&BuildingKind::MinerMk2);
        allowed.remove(&BuildingKind::MinerMk3);
        let cfg = OptimizerConfig {
            name: "OC All".to_string(),
            targets: vec![(ItemId::Concrete, 40.0)],
            allowed_buildings: allowed,
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk2,
            underclock_symmetric: true,
            use_overclock: true,
            max_power_shards: None,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("solve OC unlimited");
        let miner_stage = res
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::MinerMk1)
            .expect("miner stage");
        let cons_stage = res
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::Constructor)
            .expect("constructor stage");

        assert_eq!(miner_stage.machine_count, 1);
        assert_eq!(miner_stage.power_shards, 2);
        assert_eq!(cons_stage.machine_count, 2);
        assert_eq!(cons_stage.power_shards, 2);
        assert!((cons_stage.clock_pct - 133.33).abs() < 0.2);
        assert_eq!(res.total_power_shards, 4);
        assert_clean_layout(&res.blueprint, "OC All");
    }

    #[test]
    fn test_overclock_miner_respects_max_belt_cap() {
        let cfg = OptimizerConfig {
            name: "OC Belt Cap".to_string(),
            targets: vec![(ItemId::Concrete, 40.0)],
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            underclock_symmetric: true,
            use_overclock: true,
            max_power_shards: None,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("solve OC belt cap");
        let miner_stage = res
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::MinerMk1)
            .expect("miner stage");
        let cons_stage = res
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::Constructor)
            .expect("constructor stage");

        assert_eq!(miner_stage.machine_count, 2);
        assert_eq!(miner_stage.power_shards, 0);
        assert_eq!(cons_stage.machine_count, 2);
        assert_eq!(cons_stage.power_shards, 2);
        assert_clean_layout(&res.blueprint, "OC Belt Cap");
    }

    #[test]
    fn test_optimizer_no_belt_overlap_mode() {
        for (name, targets) in [
            ("RIP 5/m (No Overlap)", vec![(ItemId::ReinforcedIronPlate, 5.0)]),
            (
                "Starter Iron (No Overlap)",
                vec![
                    (ItemId::IronPlate, 20.0),
                    (ItemId::IronRod, 20.0),
                    (ItemId::Screw, 40.0),
                ],
            ),
        ] {
            let cfg = OptimizerConfig {
                name: name.to_string(),
                targets,
                allowed_buildings: all_allowed(),
                node_purity: NodePurity::Normal,
                max_belt: BeltTier::Mk1,
                underclock_symmetric: true,
                allow_belt_overlap: false,
                ..Default::default()
            };
            let res = solve_and_generate(&cfg).expect(name);
            assert_clean_layout(&res.blueprint, name);
        }
    }

    #[test]
    fn test_large_factories_no_overlap_mode() {
        let cases = [
            ("Motor 5/m", vec![(ItemId::Motor, 5.0)]),
            ("Smart Plating 4/m", vec![(ItemId::SmartPlating, 4.0)]),
            (
                "Reinforced Iron Plate 15/m",
                vec![(ItemId::ReinforcedIronPlate, 15.0)],
            ),
            (
                "Starter Iron Large",
                vec![
                    (ItemId::IronPlate, 40.0),
                    (ItemId::IronRod, 40.0),
                    (ItemId::Screw, 80.0),
                ],
            ),
            (
                "Reinforced Iron Plate 5/m (Planar)",
                vec![(ItemId::ReinforcedIronPlate, 5.0)],
            ),
        ];

        for (name, targets) in cases {
            let cfg = OptimizerConfig {
                name: name.to_string(),
                targets,
                allowed_buildings: all_allowed(),
                node_purity: NodePurity::Normal,
                max_belt: BeltTier::Mk2,
                underclock_symmetric: true,
                allow_belt_overlap: false,
                ..Default::default()
            };
            let res = solve_and_generate(&cfg).expect(name);
            assert_clean_layout(&res.blueprint, name);

            let collinear = find_collinear_belt_overlaps(&res.blueprint.belts);
            assert!(
                collinear.is_empty(),
                "{name}: expected 0 collinear belt overlaps, found {:?}",
                collinear
            );

            let crossings = find_belt_crossings(&res.blueprint.belts);
            assert!(
                crossings.is_empty(),
                "{name}: expected 0 belt crossings in planar layout, found {:?}",
                crossings
            );
        }
    }

    #[test]
    fn test_screenshot_factory_minimal_crossings() {
        let cfg = OptimizerConfig {
            name: "Screenshot Factory".to_string(),
            targets: vec![
                (ItemId::IronPlate, 20.0),
                (ItemId::IronRod, 20.0),
                (ItemId::Screw, 40.0),
                (ItemId::ReinforcedIronPlate, 20.0),
            ],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            underclock_symmetric: true,
            allow_belt_overlap: false,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("solve screenshot factory");
        assert_clean_layout(&res.blueprint, "Screenshot Factory");

        let collinear = find_collinear_belt_overlaps(&res.blueprint.belts);
        assert!(
            collinear.is_empty(),
            "Expected 0 collinear overlaps, found {:?}",
            collinear
        );

        let crossings = find_belt_crossings(&res.blueprint.belts);
        assert!(
            crossings.is_empty(),
            "Expected 0 belt crossings in planar layout, got {} crossings: {:?}",
            crossings.len(),
            crossings
        );
    }

    #[test]
    fn test_planar_overclock_no_overlap() {
        let cfg = OptimizerConfig {
            name: "RIP 20 Overclock Planar".to_string(),
            targets: vec![(ItemId::ReinforcedIronPlate, 20.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk2,
            underclock_symmetric: true,
            use_overclock: true,
            allow_belt_overlap: false,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("solve planar overclock");
        assert_clean_layout(&res.blueprint, "RIP 20 Overclock Planar");
        assert!(
            find_collinear_belt_overlaps(&res.blueprint.belts).is_empty(),
            "Expected 0 collinear overlaps"
        );
        assert!(
            find_belt_crossings(&res.blueprint.belts).is_empty(),
            "Expected 0 crossings"
        );
        assert!(res.total_power_shards > 0);
    }

    #[test]
    fn test_miner_mk2_mk3_auto_selection() {
        // 1. Miner Mk.1 + Mk.2 enabled -> ALWAYS uses Miner Mk.2 (even for small/planar factories)
        let mut allowed_mk2 = all_allowed();
        allowed_mk2.remove(&BuildingKind::MinerMk3);
        let cfg_mk2 = OptimizerConfig {
            name: "RIP 5 Mk2 Planar".to_string(),
            targets: vec![(ItemId::ReinforcedIronPlate, 5.0)],
            allowed_buildings: allowed_mk2,
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk2,
            underclock_symmetric: true,
            allow_belt_overlap: false,
            ..Default::default()
        };
        let res_mk2 = solve_and_generate(&cfg_mk2).expect("solve mk2");
        let mk2_miners: Vec<_> = res_mk2
            .blueprint
            .buildings
            .iter()
            .filter(|b| b.kind.is_miner())
            .collect();
        assert!(!mk2_miners.is_empty());
        assert!(
            mk2_miners.iter().all(|b| b.kind == BuildingKind::MinerMk2),
            "All miners should be Miner Mk.2 when Mk.2 is highest enabled"
        );
        assert_clean_layout(&res_mk2.blueprint, "RIP 5 Mk2 Planar");

        // 2. Miner Mk.1 + Mk.2 + Mk.3 enabled -> ALWAYS uses Miner Mk.3
        let cfg_mk3 = OptimizerConfig {
            name: "Iron Ingot 240 Mk3".to_string(),
            targets: vec![(ItemId::IronIngot, 240.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk3,
            underclock_symmetric: true,
            ..Default::default()
        };
        let res_mk3 = solve_and_generate(&cfg_mk3).expect("solve mk3");
        let mk3_miners: Vec<_> = res_mk3
            .blueprint
            .buildings
            .iter()
            .filter(|b| b.kind.is_miner())
            .collect();
        assert_eq!(mk3_miners.len(), 1);
        assert_eq!(mk3_miners[0].kind, BuildingKind::MinerMk3);
        assert_clean_layout(&res_mk3.blueprint, "Iron Ingot 240 Mk3");

        // 3. Miner Mk.3 with Max Belt Mk.1 -> still uses Miner Mk.3, caps clock to 25% (60/m) & warns
        let cfg_capped = OptimizerConfig {
            name: "Iron Ingot 120 Mk3 Capped".to_string(),
            targets: vec![(ItemId::IronIngot, 120.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            underclock_symmetric: true,
            ..Default::default()
        };
        let res_capped = solve_and_generate(&cfg_capped).expect("solve mk3 capped");
        let capped_miners: Vec<_> = res_capped
            .blueprint
            .buildings
            .iter()
            .filter(|b| b.kind.is_miner())
            .collect();
        assert_eq!(capped_miners.len(), 2);
        assert!(capped_miners.iter().all(|b| b.kind == BuildingKind::MinerMk3));
        assert!(capped_miners.iter().all(|b| (b.clock_pct - 25.0).abs() < 0.2));
        assert!(
            res_capped
                .warnings
                .iter()
                .any(|w| w.contains("Miner Mk.3") && w.contains("Max Belt")),
            "Should warn when Max Belt caps Miner Mk.3, got {:?}",
            res_capped.warnings
        );
        assert_clean_layout(&res_capped.blueprint, "Iron Ingot 120 Mk3 Capped");
    }

    #[test]
    fn test_overclock_prioritizes_miner_mk2_mk3_layered_and_planar() {
        // 1. Planar no-overlap + Miner Mk.2 + Max Belt Mk.4 + 2 shards -> spends both shards on Miner Mk.2
        let mut allowed_mk2 = all_allowed();
        allowed_mk2.remove(&BuildingKind::MinerMk3);
        let cfg_planar = OptimizerConfig {
            name: "Concrete 80 Mk2 OC Planar".to_string(),
            targets: vec![(ItemId::Concrete, 80.0)],
            allowed_buildings: allowed_mk2.clone(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk4,
            underclock_symmetric: true,
            use_overclock: true,
            max_power_shards: Some(2),
            allow_belt_overlap: false,
            ..Default::default()
        };
        let res_planar = solve_and_generate(&cfg_planar).expect("planar mk2 OC");
        let miner_st = res_planar
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::MinerMk2)
            .expect("Miner Mk.2 stage");
        let cons_st = res_planar
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::Constructor)
            .expect("Constructor stage");
        assert_eq!(miner_st.machine_count, 1);
        assert!((miner_st.clock_pct - 200.0).abs() < 0.2);
        assert_eq!(miner_st.power_shards, 2);
        assert_eq!(cons_st.power_shards, 0);
        assert_clean_layout(&res_planar.blueprint, "Concrete 80 Mk2 OC Planar");

        // 2. Planar multi-target hoist + Miner Mk.2 + 2 shards -> refunds & spends on hoisted Miner Mk.2
        let cfg_hoist = OptimizerConfig {
            name: "Multi Iron 240 Mk2 OC Planar".to_string(),
            targets: vec![
                (ItemId::IronPlate, 80.0),
                (ItemId::IronRod, 80.0),
                (ItemId::Screw, 160.0),
            ],
            allowed_buildings: allowed_mk2.clone(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk4,
            underclock_symmetric: true,
            use_overclock: true,
            max_power_shards: Some(2),
            allow_belt_overlap: false,
            ..Default::default()
        };
        let res_hoist = solve_and_generate(&cfg_hoist).expect("hoisted mk2 OC");
        let hoist_miner = res_hoist
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::MinerMk2)
            .expect("hoisted Miner Mk.2");
        assert_eq!(hoist_miner.machine_count, 1);
        assert!((hoist_miner.clock_pct - 200.0).abs() < 0.2);
        assert_eq!(hoist_miner.power_shards, 2);
        assert_clean_layout(&res_hoist.blueprint, "Multi Iron 240 Mk2 OC Planar");

        // 3. Layered + Miner Mk.3 + Max Belt Mk.5 + 2 shards -> spends on Miner Mk.3 first
        let cfg_mk3 = OptimizerConfig {
            name: "Iron Ingot 480 Mk3 OC".to_string(),
            targets: vec![(ItemId::IronIngot, 480.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk5,
            underclock_symmetric: true,
            use_overclock: true,
            max_power_shards: Some(2),
            ..Default::default()
        };
        let res_mk3 = solve_and_generate(&cfg_mk3).expect("layered mk3 OC");
        let m3 = res_mk3
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::MinerMk3)
            .expect("Miner Mk.3 stage");
        let sm = res_mk3
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::Smelter)
            .expect("Smelter stage");
        assert_eq!(m3.machine_count, 1);
        assert!((m3.clock_pct - 200.0).abs() < 0.2);
        assert_eq!(m3.power_shards, 2);
        assert_eq!(sm.power_shards, 0);

        // 4. Miner Mk.2 + Max Belt Mk.2 (120/m) + OC -> warns that Max Belt blocks miner overclock
        let cfg_warn = OptimizerConfig {
            name: "Iron Ingot 240 Mk2 Belt Blocked OC".to_string(),
            targets: vec![(ItemId::IronIngot, 240.0)],
            allowed_buildings: allowed_mk2,
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk2,
            underclock_symmetric: true,
            use_overclock: true,
            ..Default::default()
        };
        let res_warn = solve_and_generate(&cfg_warn).expect("blocked OC warning");
        assert!(
            res_warn
                .warnings
                .iter()
                .any(|w| w.contains("overclock is capped") && w.contains("Max Belt")),
            "Expected warning about Max Belt blocking miner overclock, got {:?}",
            res_warn.warnings
        );

        // 5. Screenshot case: Miner Mk.3 + Max Belt Mk.3 (270/m) cannot merge 450/m into 1 miner;
        //    with Max Belt Mk.4 (480/m) it collapses to a single Miner Mk.3 @ 187.5%.
        let mut cfg_belt3 = OptimizerConfig {
            name: "Iron Ingot 450 Mk3".to_string(),
            targets: vec![(ItemId::IronIngot, 450.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk3,
            underclock_symmetric: true,
            use_overclock: true,
            ..Default::default()
        };
        let res_b3 = solve_and_generate(&cfg_belt3).expect("mk3 belt");
        let m_b3 = res_b3
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::MinerMk3)
            .expect("Miner Mk.3 stage");
        assert_eq!(m_b3.machine_count, 2);
        assert!(
            res_b3
                .warnings
                .iter()
                .any(|w| w.contains("overclock is capped") && w.contains("Mk.4")),
            "Expected merge hint suggesting Mk.4, got {:?}",
            res_b3.warnings
        );

        cfg_belt3.max_belt = BeltTier::Mk4;
        let res_b4 = solve_and_generate(&cfg_belt3).expect("mk4 belt");
        let m_b4 = res_b4
            .stages
            .iter()
            .find(|s| s.building == BuildingKind::MinerMk3)
            .expect("Miner Mk.3 stage");
        assert_eq!(m_b4.machine_count, 1);
        assert!((m_b4.clock_pct - 187.5).abs() < 0.2);
    }

    #[test]
    fn test_refinery_oil_pipes_planar() {
        let cfg = OptimizerConfig {
            name: "Plastic 40/m".to_string(),
            targets: vec![(ItemId::Plastic, 40.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk2,
            max_pipe: PipeTier::Mk1,
            underclock_symmetric: true,
            allow_belt_overlap: false,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("solve plastic");
        assert_clean_layout(&res.blueprint, "Plastic 40/m");
        assert!(
            !res.blueprint.pipes.is_empty(),
            "Refinery chain must generate PipeSegments for Crude Oil"
        );
        assert!(
            res.blueprint
                .buildings
                .iter()
                .any(|b| b.kind == BuildingKind::OilExtractor),
            "Should place Oil Extractor"
        );
        assert!(
            res.blueprint
                .buildings
                .iter()
                .any(|b| b.kind == BuildingKind::Refinery),
            "Should place Refinery"
        );
        assert!(
            find_conduit_crossings(&res.blueprint.belts, &res.blueprint.pipes).is_empty(),
            "Expected 0 conduit crossings"
        );
        assert!(
            find_conduit_collinear_overlaps(&res.blueprint.belts, &res.blueprint.pipes).is_empty(),
            "Expected 0 collinear overlaps"
        );
    }

    #[test]
    fn test_manufacturer_computer_and_blender_cooling_system() {
        for (name, target) in [
            ("Computer 2.5/m", (ItemId::Computer, 2.5)),
            ("Cooling System 6/m", (ItemId::CoolingSystem, 6.0)),
        ] {
            let cfg = OptimizerConfig {
                name: name.to_string(),
                targets: vec![target],
                allowed_buildings: all_allowed(),
                node_purity: NodePurity::Normal,
                max_belt: BeltTier::Mk4,
                max_pipe: PipeTier::Mk2,
                underclock_symmetric: true,
                allow_belt_overlap: false,
                ..Default::default()
            };
            let res = solve_and_generate(&cfg).expect(name);
            assert_clean_layout(&res.blueprint, name);
            assert!(
                !res.blueprint.pipes.is_empty(),
                "{name}: expected fluid pipes to be generated"
            );
            let crossings = find_conduit_crossings(&res.blueprint.belts, &res.blueprint.pipes);
            assert!(
                crossings.is_empty(),
                "{name}: expected 0 conduit crossings, got {:?}",
                crossings
            );
            assert!(
                find_conduit_collinear_overlaps(&res.blueprint.belts, &res.blueprint.pipes)
                    .is_empty(),
                "{name}: expected 0 collinear overlaps"
            );
        }
    }

    #[test]
    fn test_late_game_particle_accelerator_converter_quantum_encoder() {
        for (name, target, expected_bld) in [
            ("Diamonds 30/m", (ItemId::Diamonds, 30.0), BuildingKind::ParticleAccelerator),
            ("Time Crystal 6/m", (ItemId::TimeCrystal, 6.0), BuildingKind::Converter),
            (
                "Superposition Oscillator 5/m",
                (ItemId::SuperpositionOscillator, 5.0),
                BuildingKind::QuantumEncoder,
            ),
        ] {
            let cfg = OptimizerConfig {
                name: name.to_string(),
                targets: vec![target],
                allowed_buildings: all_allowed(),
                node_purity: NodePurity::Normal,
                max_belt: BeltTier::Mk6,
                max_pipe: PipeTier::Mk2,
                underclock_symmetric: true,
                allow_belt_overlap: false,
                ..Default::default()
            };
            let res = solve_and_generate(&cfg).expect(name);
            assert_clean_layout(&res.blueprint, name);
            assert!(
                res.blueprint.buildings.iter().any(|b| b.kind == expected_bld),
                "{name}: expected {expected_bld:?}"
            );
        }
    }

    #[test]
    fn test_mega_factory_no_crash_and_progress_cancel() {
        // 1. Huge late-game factory (AI Expansion Server 4/m + Supercomputer 8/m)
        // Previously exploded exponentially & OOM-crashed!
        let cfg = OptimizerConfig {
            name: "Mega AI Expansion Server".to_string(),
            targets: vec![
                (ItemId::AIExpansionServer, 4.0),
                (ItemId::Supercomputer, 8.0),
            ],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Pure,
            max_belt: BeltTier::Mk6,
            max_pipe: PipeTier::Mk2,
            underclock_symmetric: true,
            use_overclock: true,
            allow_belt_overlap: true,
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let mut progress_updates = 0usize;
        let res = solve_and_generate_with_progress(&cfg, &cancel, &mut |p| {
            assert!((0.0..=1.0).contains(&p.fraction));
            progress_updates += 1;
        })
        .expect("Mega AI Expansion Server should succeed without crashing");
        assert!(progress_updates >= 3, "Should emit progress updates");
        assert!(
            res.blueprint.find_overlapping_ids().is_empty(),
            "Mega factory should have no overlapping buildings"
        );
        assert!(
            res.blueprint.buildings.len() < 4000,
            "Shared multi-input manifolds should prevent exponential blowup (got {})",
            res.blueprint.buildings.len()
        );

        // 2. Cooperative cancellation aborts immediately
        let cancelled = AtomicBool::new(true);
        let cancel_err = solve_and_generate_with_progress(&cfg, &cancelled, &mut |_| {})
            .expect_err("Cancelled job must return Err");
        assert!(cancel_err.to_ascii_lowercase().contains("cancelled"));

        // 3. Absurdly massive target hits clean safety limit instead of OOMing
        let absurd = OptimizerConfig {
            name: "Absurd 1200 AI Servers".to_string(),
            targets: vec![(ItemId::AIExpansionServer, 1200.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Impure,
            max_belt: BeltTier::Mk1,
            max_pipe: PipeTier::Mk1,
            use_overclock: false,
            ..Default::default()
        };
        let cap_err =
            solve_and_generate(&absurd).expect_err("Absurd factory should fail cleanly at cap");
        assert!(
            cap_err.contains("limit") || cap_err.contains("machines"),
            "Unexpected error message: {cap_err}"
        );
    }

    #[test]
    fn test_smart_plating_20_no_overlap_zero_bridges() {
        // Exact user screenshot config: Smart Plating 20/m, Miner Mk.1, Max Belt Mk.1, no overlap
        let cfg = OptimizerConfig {
            name: "Optimal: 20 SmartPlt".to_string(),
            targets: vec![(ItemId::SmartPlating, 20.0)],
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            max_pipe: PipeTier::Mk1,
            underclock_symmetric: true,
            allow_belt_overlap: false,
            use_overclock: false,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("Smart Plating 20/m no overlap");
        assert_clean_layout(&res.blueprint, "Smart Plating 20/m No Overlap");
        let crossings = find_conduit_crossings(&res.blueprint.belts, &res.blueprint.pipes);
        let overlaps = find_conduit_collinear_overlaps(&res.blueprint.belts, &res.blueprint.pipes);
        assert!(
            crossings.is_empty(),
            "Smart Plating 20/m with no-overlap should have 0 bridges, got {}",
            crossings.len()
        );
        assert!(
            overlaps.is_empty(),
            "Smart Plating 20/m with no-overlap should have 0 stacked overlaps, got {}",
            overlaps.len()
        );
    }

    #[test]
    fn test_layout_modes_horizontal_square_vertical() {
        let base = OptimizerConfig {
            name: "Smart Plating 16/m".to_string(),
            targets: vec![(ItemId::SmartPlating, 16.0)],
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk3,
            max_pipe: PipeTier::Mk1,
            underclock_symmetric: true,
            allow_belt_overlap: false,
            ..Default::default()
        };

        let mut cfg_h = base.clone();
        cfg_h.layout_mode = LayoutMode::Horizontal;
        let res_h = solve_and_generate(&cfg_h).expect("horizontal");
        assert_clean_layout(&res_h.blueprint, "SmartPlating Horizontal");
        let (hx0, hy0, hx1, hy1) = res_h.blueprint.bounding_box_m().unwrap();
        let hw = hx1 - hx0;
        let hh = hy1 - hy0;

        let mut cfg_sq = base.clone();
        cfg_sq.layout_mode = LayoutMode::Square;
        let res_sq = solve_and_generate(&cfg_sq).expect("square");
        assert_clean_layout(&res_sq.blueprint, "SmartPlating Square");
        assert!(
            find_conduit_crossings(&res_sq.blueprint.belts, &res_sq.blueprint.pipes).is_empty(),
            "Square no-overlap mode should preserve 0 bridges"
        );
        let (sx0, sy0, sx1, sy1) = res_sq.blueprint.bounding_box_m().unwrap();
        let sw = sx1 - sx0;
        let sh = sy1 - sy0;
        assert!(
            sw < hw * 0.75,
            "Square mode ({sw:.0}x{sh:.0}) should be much narrower than Horizontal ({hw:.0}x{hh:.0})"
        );

        let mut cfg_v = base;
        cfg_v.layout_mode = LayoutMode::Vertical;
        let res_v = solve_and_generate(&cfg_v).expect("vertical");
        assert_clean_layout(&res_v.blueprint, "SmartPlating Vertical");
        assert!(
            find_conduit_crossings(&res_v.blueprint.belts, &res_v.blueprint.pipes).is_empty(),
            "Vertical no-overlap mode should preserve 0 bridges"
        );
        let (vx0, vy0, vx1, vy1) = res_v.blueprint.bounding_box_m().unwrap();
        let vw = vx1 - vx0;
        let vh = vy1 - vy0;
        assert!(
            vh > vw * 1.5,
            "Vertical mode ({vw:.0}x{vh:.0}) should be tall & narrow"
        );

        // Layered mode in Vertical rotates cleanly (0 overlaps, 0 clips, taller than wide)
        let cfg_lv = OptimizerConfig {
            name: "Iron Ingot 480 Vertical".to_string(),
            targets: vec![(ItemId::IronIngot, 480.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk5,
            layout_mode: LayoutMode::Vertical,
            allow_belt_overlap: true,
            ..Default::default()
        };
        let res_lv = solve_and_generate(&cfg_lv).expect("layered vertical");
        assert_clean_layout(&res_lv.blueprint, "Iron Ingot 480 Vertical");
        let (lx0, ly0, lx1, ly1) = res_lv.blueprint.bounding_box_m().unwrap();
        assert!(
            (ly1 - ly0) >= (lx1 - lx0),
            "Layered vertical should be at least as tall as wide ({:.0}x{:.0})",
            lx1 - lx0,
            ly1 - ly0
        );
    }

    #[test]
    fn test_nqp_20_layout_modes_and_full_foundations() {
        // Exact mega-factory from user screenshot: 20 NQP/m, Pure, Mk.6 belt, Mk.2 pipe, OC on
        let base = OptimizerConfig {
            name: "20 NQP".to_string(),
            targets: vec![(ItemId::NeuralQuantumProcessor, 20.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Pure,
            max_belt: BeltTier::Mk6,
            max_pipe: PipeTier::Mk2,
            underclock_symmetric: true,
            allow_belt_overlap: true,
            use_overclock: true,
            ..Default::default()
        };

        let mut cfg_h = base.clone();
        cfg_h.layout_mode = LayoutMode::Horizontal;
        let res_h = solve_and_generate(&cfg_h).expect("20 NQP Horizontal");
        let (hx0, hy0, hx1, hy1) = res_h.blueprint.bounding_box_m().unwrap();
        let hw = hx1 - hx0;
        let hh = hy1 - hy0;

        let mut cfg_sq = base.clone();
        cfg_sq.layout_mode = LayoutMode::Square;
        let res_sq = solve_and_generate(&cfg_sq).expect("20 NQP Square");
        assert!(
            res_sq.blueprint.find_overlapping_ids().is_empty(),
            "20 NQP Square must have 0 overlapping buildings"
        );
        let (sx0, sy0, sx1, sy1) = res_sq.blueprint.bounding_box_m().unwrap();
        let sw = sx1 - sx0;
        let sh = sy1 - sy0;
        assert!(
            sw < hw * 0.85,
            "20 NQP Square ({sw:.0}x{sh:.0}) should be meaningfully narrower than Horizontal ({hw:.0}x{hh:.0})"
        );
        // Full solid rectangular foundations
        let fx0 = (sx0 / FOUNDATION_SIZE_M).floor() as i32;
        let fy0 = (sy0 / FOUNDATION_SIZE_M).floor() as i32;
        let fx1 = ((sx1 - 0.01) / FOUNDATION_SIZE_M).floor() as i32;
        let fy1 = ((sy1 - 0.01) / FOUNDATION_SIZE_M).floor() as i32;
        let expected_foundations = ((fx1 - fx0 + 1) * (fy1 - fy0 + 1)) as usize;
        assert_eq!(
            res_sq.blueprint.foundations.len(),
            expected_foundations,
            "Foundations should form a complete solid rectangle"
        );

        let mut cfg_v = base;
        cfg_v.layout_mode = LayoutMode::Vertical;
        let res_v = solve_and_generate(&cfg_v).expect("20 NQP Vertical");
        assert!(
            res_v.blueprint.find_overlapping_ids().is_empty(),
            "20 NQP Vertical must have 0 overlapping buildings"
        );
        let (vx0, vy0, vx1, vy1) = res_v.blueprint.bounding_box_m().unwrap();
        let vw = vx1 - vx0;
        let vh = vy1 - vy0;
        assert!(
            vh > vw * 1.2,
            "20 NQP Vertical ({vw:.0}x{vh:.0}) must be taller than wide"
        );
    }

    #[test]
    fn test_nqp_20_no_overlap_zero_stacked_and_zero_bridges() {
        // Exact mega-factory from user screenshot: 20 NQP/m, Pure, Mk.6 belt, Mk.2 pipe,
        // Square layout, OC OFF, Allow conveyor overlap / bridges OFF
        let cfg = OptimizerConfig {
            name: "20 NQP No-Overlap".to_string(),
            targets: vec![(ItemId::NeuralQuantumProcessor, 20.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Pure,
            max_belt: BeltTier::Mk6,
            max_pipe: PipeTier::Mk2,
            layout_mode: LayoutMode::Square,
            underclock_symmetric: true,
            allow_belt_overlap: false,
            use_overclock: false,
            ..Default::default()
        };
        let res = solve_and_generate(&cfg).expect("20 NQP no-overlap");
        let bp = &res.blueprint;
        let bld_overlaps = bp.find_overlapping_ids();
        let stacked = find_conduit_collinear_overlaps(&bp.belts, &bp.pipes);
        let bridges = find_conduit_crossings(&bp.belts, &bp.pipes);
        let clip_belts = blueprint_clipping_belts(bp);
        let clip_pipes = blueprint_clipping_pipes(bp);
        assert!(
            bld_overlaps.is_empty(),
            "20 NQP No-Overlap must have 0 building overlaps (got {})",
            bld_overlaps.len()
        );
        assert!(
            clip_belts.is_empty() && clip_pipes.is_empty(),
            "20 NQP No-Overlap must have 0 conduit clips (belts={}, pipes={})",
            clip_belts.len(),
            clip_pipes.len()
        );
        assert!(
            stacked.is_empty(),
            "20 NQP No-Overlap must have 0 stacked overlaps (got {})",
            stacked.len()
        );
        assert!(
            bridges.is_empty(),
            "20 NQP No-Overlap must have 0 bridges (got {})",
            bridges.len()
        );

        // Also verify compact shared-manifold mode (allow_belt_overlap = true) has 0 stacked overlaps & 0 clips
        let mut cfg_compact = cfg;
        cfg_compact.allow_belt_overlap = true;
        let res_c = solve_and_generate(&cfg_compact).expect("20 NQP compact");
        let bp_c = &res_c.blueprint;
        let c_stacked = find_conduit_collinear_overlaps(&bp_c.belts, &bp_c.pipes);
        let c_bld = bp_c.find_overlapping_ids();
        let c_clip_b = blueprint_clipping_belts(bp_c);
        let c_clip_p = blueprint_clipping_pipes(bp_c);
        assert!(
            c_bld.is_empty(),
            "20 NQP Compact must have 0 building overlaps (got {})",
            c_bld.len()
        );
        assert!(
            c_clip_b.is_empty() && c_clip_p.is_empty(),
            "20 NQP Compact must have 0 conduit clips (belts={}, pipes={})",
            c_clip_b.len(),
            c_clip_p.len()
        );
        assert!(
            c_stacked.is_empty(),
            "20 NQP Compact must have 0 stacked overlaps (got {})",
            c_stacked.len()
        );

        // Also test with default allowed_buildings (Miner Mk.1 only!) as in the app startup state
        let cfg_mk1 = OptimizerConfig {
            name: "20 NQP Mk1 No-Overlap".to_string(),
            targets: vec![(ItemId::NeuralQuantumProcessor, 20.0)],
            node_purity: NodePurity::Pure,
            max_belt: BeltTier::Mk6,
            max_pipe: PipeTier::Mk2,
            layout_mode: LayoutMode::Square,
            underclock_symmetric: true,
            allow_belt_overlap: false,
            use_overclock: false,
            ..Default::default()
        };
        let res_mk1 = solve_and_generate(&cfg_mk1).expect("20 NQP Mk1 no-overlap");
        let bp_mk1 = &res_mk1.blueprint;
        let mk1_bridges = find_conduit_crossings(&bp_mk1.belts, &bp_mk1.pipes);
        let mk1_stacked = find_conduit_collinear_overlaps(&bp_mk1.belts, &bp_mk1.pipes);
        assert!(
            mk1_stacked.is_empty(),
            "20 NQP Mk1 No-Overlap must have 0 stacked overlaps (got {})",
            mk1_stacked.len()
        );
        assert!(
            mk1_bridges.is_empty(),
            "20 NQP Mk1 No-Overlap must have 0 bridges (got {})",
            mk1_bridges.len()
        );
    }
}
