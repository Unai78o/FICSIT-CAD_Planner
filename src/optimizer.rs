use crate::blueprint::{BeltSegment, Blueprint, PlacedBuilding, Rotation};
use crate::game_data::{
    default_recipe_for_item, power_at_clock, power_shards_for_clock, recipe_by_id, BeltTier,
    BuildingKind, ItemId, NodePurity, RecipeId, FOUNDATION_SIZE_M,
};
use crate::router::{route_belt, PortAnchor};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct OptimizerConfig {
    pub name: String,
    pub targets: Vec<(ItemId, f32)>,
    pub allowed_buildings: HashSet<BuildingKind>,
    pub node_purity: NodePurity,
    pub max_belt: BeltTier,
    pub underclock_symmetric: bool,
    pub use_overclock: bool,
    pub max_power_shards: Option<u32>,
    pub use_cast_screw: bool,
    pub include_miners: bool,
    pub include_containers: bool,
}

impl Default for OptimizerConfig {
    fn default() -> Self {
        let mut allowed = HashSet::new();
        for b in BuildingKind::OPTIMIZER_MACHINES {
            allowed.insert(b);
        }
        Self {
            name: "Limestone -> Concrete (20/m)".to_string(),
            targets: vec![(ItemId::Concrete, 20.0)],
            allowed_buildings: allowed,
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            underclock_symmetric: true,
            use_overclock: false,
            max_power_shards: None,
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

pub fn preset_configs(
    allowed: &HashSet<BuildingKind>,
    purity: NodePurity,
    max_belt: BeltTier,
    underclock_symmetric: bool,
    use_overclock: bool,
    max_power_shards: Option<u32>,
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
                underclock_symmetric,
                use_overclock,
                max_power_shards,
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
                underclock_symmetric,
                use_overclock,
                max_power_shards,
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
                underclock_symmetric,
                use_overclock,
                max_power_shards,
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
                underclock_symmetric,
                use_overclock,
                max_power_shards,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
    ]
}

fn miner_recipe_for_ore(ore: ItemId) -> Option<RecipeId> {
    match ore {
        ItemId::IronOre => Some(RecipeId::MineIron),
        ItemId::CopperOre => Some(RecipeId::MineCopper),
        ItemId::Limestone => Some(RecipeId::MineLimestone),
        ItemId::Coal => Some(RecipeId::MineCoal),
        _ => None,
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

    if item.is_raw_ore() {
        if cfg.include_miners && !cfg.allowed_buildings.contains(&BuildingKind::MinerMk1) {
            return Err("This chain requires Miner Mk.1, which is disabled in allowed buildings.".to_string());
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
    input_ports: Vec<(ItemId, f32, PortRef)>,
    output_port: PortRef,
}

struct PendingBelt {
    tier: BeltTier,
    start: PortRef,
    end: PortRef,
    rate_per_min: f32,
    item: ItemId,
}

pub fn solve_and_generate(cfg: &OptimizerConfig) -> Result<OptimizationResult, String> {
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
        if item.is_raw_ore() {
            raw_inputs.insert(item, rate);
            if !cfg.include_miners {
                continue;
            }
        }
        let d = max_depth - depth_from_target[&item];
        layers[d].push((item, rate));
    }

    let mut stages: Vec<StageNodeSummary> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut bp = Blueprint::empty(if cfg.name.trim().is_empty() {
        "Optimal Factory".to_string()
    } else {
        cfg.name.clone()
    });

    let mut stage_placements: HashMap<ItemId, GroupPlacement> = HashMap::new();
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
            let (recipe_id, building, base_out, purity) = if item.is_raw_ore() {
                let rid = miner_recipe_for_ore(item).expect("raw ore has miner recipe");
                (
                    rid,
                    BuildingKind::MinerMk1,
                    cfg.node_purity.miner_mk1_rate(),
                    Some(cfg.node_purity),
                )
            } else {
                let rec = default_recipe_for_item(item, cfg.use_cast_screw).expect("recipe exists");
                (rec.id, rec.building, rec.output.1, None)
            };

            let exact = rate / base_out;
            let count = exact.ceil().max(1.0) as usize;
            let clock_pct = if cfg.underclock_symmetric {
                ((exact / count as f32) * 100.0).clamp(1.0, 100.0)
            } else {
                100.0
            };
            let max_clock_pct = if building == BuildingKind::MinerMk1 {
                ((cfg.max_belt.capacity_per_min() / base_out) * 100.0).clamp(100.0, 250.0)
            } else {
                250.0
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
            let a_miner = a.building == BuildingKind::MinerMk1;
            let b_miner = b.building == BuildingKind::MinerMk1;
            b_miner
                .cmp(&a_miner)
                .then_with(|| production_priority(b.building).cmp(&production_priority(a.building)))
                .then_with(|| b.rate.total_cmp(&a.rate))
        });

        for (li, gi) in order {
            let pg = &mut planned_layers[li][gi];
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
    }

    // Compute final layer widths and stage summaries after overclocking
    let mut total_power_shards: u32 = 0;
    for pg_list in &planned_layers {
        let gap = 8.0_f32;
        let total_w: f32 = pg_list.iter().map(|g| g.group_w).sum::<f32>()
            + gap * (pg_list.len().saturating_sub(1) as f32);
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
            current_y += 20.0;
        } else if any_multi_or_inputs {
            current_y += 14.0;
        }

        let max_mh = pg_list.iter().map(|g| g.machine_h).fold(8.0_f32, f32::max);
        let gap = 8.0_f32;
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
                    });
                }

                PortRef {
                    building_id: merger_id,
                    anchor: PortAnchor::directed([group_cx, merger_y + 2.0], [0.0, 1.0]),
                }
            } else {
                // Output manifold (N >= 4)
                let merger_y = m_bot + 6.0;
                let per_machine_out = pg.rate / pg.count as f32;
                let mut prev_merger: Option<(u64, f32)> = None;
                let mut last_out = PortRef {
                    building_id: machine_ids[0],
                    anchor: PortAnchor::directed([machine_xs[0], m_bot], [0.0, 1.0]),
                };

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
                        });
                    }

                    prev_merger = Some((merger_id, mx));
                    last_out = PortRef {
                        building_id: merger_id,
                        anchor: PortAnchor::directed([mx + 2.0, merger_y], [1.0, 0.0]),
                    };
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
                    // Input manifold (N >= 4)
                    let split_y = m_top - if in_idx == 0 { 6.0 } else { 12.0 };
                    let per_machine_in = total_in_rate / pg.count as f32;
                    let mut prev_split: Option<(u64, f32)> = None;
                    let mut entry_port = PortRef {
                        building_id: machine_ids[0],
                        anchor: PortAnchor::directed(
                            [machine_xs[0] + port_offset_x - 2.0, split_y],
                            [-1.0, 0.0],
                        ),
                    };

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
                        });
                    }

                    input_ports.push((in_item, total_in_rate, entry_port));
                }
            }

            stage_placements.insert(
                pg.item,
                GroupPlacement {
                    rate: pg.rate,
                    input_ports,
                    output_port,
                },
            );

            cursor_x += pg.group_w + gap;
        }

        let has_mergers = pg_list.iter().any(|g| g.count > 1);
        current_y += max_mh + if has_mergers { 18.0 } else { 12.0 };
    }

    // 2. Gather ALL destinations (downstream stages and final storage containers)
    let mut consumers_by_item: HashMap<ItemId, Vec<(f32, PortRef)>> = HashMap::new();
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
        let n = valid_targets.len();
        let spacing = 10.0_f32;
        let start_x = center_x - ((n as f32 - 1.0) * spacing) * 0.5;

        for (idx, &(t_item, t_rate)) in valid_targets.iter().enumerate() {
            let cx = ((start_x + idx as f32 * spacing) / 2.0).round() * 2.0;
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
            });

            let mut active_split_id = split_id;
            let mut active_sx = sx;
            let mut active_sy = sy;

            let total_dests = destinations.len();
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
                    });
                    active_split_id = next_split_id;
                    active_sx = nx;
                    active_sy = ny;
                }

                let local_slot = if idx < 2 { idx } else { (idx - 2) % 3 };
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
                });
            }
        }
    }

    // 4. Route all belts now that every building is placed
    for pb in pending_belts {
        let points = route_belt(pb.start.anchor, pb.end.anchor, &bp.buildings, &bp.belts);
        let id = bp.alloc_id();
        bp.belts.push(BeltSegment {
            id,
            tier: pb.tier,
            points,
            from_building: Some(pb.start.building_id),
            to_building: Some(pb.end.building_id),
            rate_per_min: Some(pb.rate_per_min),
            item: Some(pb.item),
        });
    }

    // 5. Paint 8x8m foundations underneath the entire factory
    if let Some((min_x, min_y, max_x, max_y)) = bp.bounding_box_m() {
        let fx0 = (min_x / FOUNDATION_SIZE_M).floor() as i32;
        let fy0 = (min_y / FOUNDATION_SIZE_M).floor() as i32;
        let fx1 = ((max_x - 0.01) / FOUNDATION_SIZE_M).floor() as i32;
        let fy1 = ((max_y - 0.01) / FOUNDATION_SIZE_M).floor() as i32;
        for fx in fx0..=fx1 {
            for fy in fy0..=fy1 {
                bp.foundations.insert((fx, fy));
            }
        }
    }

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
        BuildingKind::MinerMk1 => 5,
        BuildingKind::Assembler => 4,
        BuildingKind::Foundry => 3,
        BuildingKind::Constructor => 2,
        BuildingKind::Smelter => 1,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::blueprint_clipping_belts;

    fn all_allowed() -> HashSet<BuildingKind> {
        BuildingKind::OPTIMIZER_MACHINES.into_iter().collect()
    }

    fn assert_clean_layout(bp: &Blueprint, label: &str) {
        assert!(
            bp.find_overlapping_ids().is_empty(),
            "{label}: no buildings should overlap"
        );
        let clips = blueprint_clipping_belts(bp);
        assert!(
            clips.is_empty(),
            "{label}: no belt should clip through machines, found: {:?}",
            clips
        );
    }

    #[test]
    fn test_concrete_underclock_savings() {
        let cfg = OptimizerConfig {
            name: "Concrete 20".to_string(),
            targets: vec![(ItemId::Concrete, 20.0)],
            allowed_buildings: all_allowed(),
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
        let cfg = OptimizerConfig {
            name: "OC Miners First".to_string(),
            targets: vec![(ItemId::Concrete, 40.0)],
            allowed_buildings: all_allowed(),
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
        let cfg = OptimizerConfig {
            name: "OC All".to_string(),
            targets: vec![(ItemId::Concrete, 40.0)],
            allowed_buildings: all_allowed(),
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
            allowed_buildings: all_allowed(),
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
}
