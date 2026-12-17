use crate::blueprint::{BeltSegment, Blueprint, PlacedBuilding, Rotation};
use crate::game_data::{
    default_recipe_for_item, power_at_clock, recipe_by_id, BeltTier, BuildingKind, ItemId,
    NodePurity, RecipeId, FOUNDATION_SIZE_M,
};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct OptimizerConfig {
    pub name: String,
    pub targets: Vec<(ItemId, f32)>,
    pub allowed_buildings: HashSet<BuildingKind>,
    pub node_purity: NodePurity,
    pub max_belt: BeltTier,
    pub underclock_symmetric: bool,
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
            name: "Hormigón Óptimo (Caliza)".to_string(),
            targets: vec![(ItemId::Concrete, 20.0)],
            allowed_buildings: allowed,
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            underclock_symmetric: true,
            use_cast_screw: false,
            include_miners: true,
            include_containers: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StageNodeSummary {
    pub recipe_id: RecipeId,
    pub item: ItemId,
    pub building: BuildingKind,
    pub required_rate: f32,
    pub machine_count: usize,
    pub clock_pct: f32,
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
    pub warnings: Vec<String>,
}

pub fn preset_configs(
    allowed: &HashSet<BuildingKind>,
    purity: NodePurity,
    max_belt: BeltTier,
    underclock_symmetric: bool,
) -> Vec<(&'static str, OptimizerConfig)> {
    vec![
        (
            "Caliza → Hormigón (20/m)",
            OptimizerConfig {
                name: "Caliza a Hormigón (20/m)".to_string(),
                targets: vec![(ItemId::Concrete, 20.0)],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                underclock_symmetric,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
        (
            "Hierro Inicial (Placas+Barras+Torn.)",
            OptimizerConfig {
                name: "Hierro Inicial".to_string(),
                targets: vec![
                    (ItemId::IronPlate, 20.0),
                    (ItemId::IronRod, 20.0),
                    (ItemId::Screw, 40.0),
                ],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                underclock_symmetric,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
        (
            "Placas Reforzadas (5/m)",
            OptimizerConfig {
                name: "Placas Reforzadas (5/m)".to_string(),
                targets: vec![(ItemId::ReinforcedIronPlate, 5.0)],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                underclock_symmetric,
                use_cast_screw: false,
                include_miners: true,
                include_containers: true,
            },
        ),
        (
            "Rotores (4/m)",
            OptimizerConfig {
                name: "Rotores (4/m)".to_string(),
                targets: vec![(ItemId::Rotor, 4.0)],
                allowed_buildings: allowed.clone(),
                node_purity: purity,
                max_belt,
                underclock_symmetric,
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
            return Err("La cadena necesita Miner Mk.1, pero lo desactivaste en las construcciones permitidas.".to_string());
        }
        return Ok(());
    }

    let recipe = default_recipe_for_item(item, cfg.use_cast_screw)
        .ok_or_else(|| format!("No hay receta configurada para {}.", item.label()))?;

    if !cfg.allowed_buildings.contains(&recipe.building) {
        return Err(format!(
            "Para fabricar {} necesitas '{}' (actívalo en Construcciones permitidas).",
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

struct GroupPlacement {
    item: ItemId,
    rate: f32,
    input_ports: Vec<(ItemId, f32, f32, f32)>, // (item, rate_needed, wx, wy)
    output_port: (f32, f32),
}

pub fn solve_and_generate(cfg: &OptimizerConfig) -> Result<OptimizationResult, String> {
    let valid_targets: Vec<(ItemId, f32)> = cfg
        .targets
        .iter()
        .copied()
        .filter(|(_, r)| *r > 0.001)
        .collect();

    if valid_targets.is_empty() {
        return Err("Añade al menos 1 salida objetivo mayor que 0/min.".to_string());
    }

    let mut demand: BTreeMap<ItemId, f32> = BTreeMap::new();
    let mut depth_from_target: HashMap<ItemId, usize> = HashMap::new();

    for &(item, rate) in &valid_targets {
        collect_demand(item, rate, cfg, &mut demand, &mut depth_from_target, 0)?;
    }

    let max_depth = depth_from_target.values().copied().max().unwrap_or(0);
    // Invertimos profundidad para ir de materias primas (capa 0) -> producto final (capa max_depth)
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
        "Fábrica Óptima".to_string()
    } else {
        cfg.name.clone()
    });

    // Calculamos consumo/nodos primero y construimos layout fila a fila de arriba (Y=0) hacia abajo (+Y)
    let mut stage_placements: HashMap<ItemId, GroupPlacement> = HashMap::new();
    let mut current_y: f32 = 4.0;
    let mut total_power_mw = 0.0_f32;
    let mut total_power_100_mw = 0.0_f32;

    let mut max_layer_width = 24.0_f32;

    // Primera pasada rápida para calcular especificaciones de cada grupo por capa
    struct PlannedGroup {
        item: ItemId,
        recipe_id: RecipeId,
        building: BuildingKind,
        rate: f32,
        count: usize,
        clock_pct: f32,
        slot_w: f32,
        machine_w: f32,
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

            let power_mw = count as f32 * power_at_clock(building, clock_pct);
            let power_100_mw = count as f32 * building.base_power_mw();
            total_power_mw += power_mw;
            total_power_100_mw += power_100_mw;

            stages.push(StageNodeSummary {
                recipe_id,
                item,
                building,
                required_rate: rate,
                machine_count: count,
                clock_pct,
                power_mw,
                power_100_mw,
            });

            let (mw, mh) = building.size_m();
            let slot_w = (((mw + 2.0) / 2.0).ceil() * 2.0).max(8.0);
            let group_w = count as f32 * slot_w;
            let rec = recipe_by_id(recipe_id);
            pg_list.push(PlannedGroup {
                item,
                recipe_id,
                building,
                rate,
                count,
                clock_pct,
                slot_w,
                machine_w: mw,
                machine_h: mh,
                group_w,
                has_two_inputs: rec.inputs.len() >= 2,
                purity,
            });
        }

        if !pg_list.is_empty() {
            let gap = 8.0_f32;
            let total_w: f32 =
                pg_list.iter().map(|g| g.group_w).sum::<f32>() + gap * (pg_list.len().saturating_sub(1) as f32);
            if total_w > max_layer_width {
                max_layer_width = total_w;
            }
            planned_layers.push(pg_list);
        }
    }

    // Colocamos cada capa centrada horizontalmente alrededor de X = center_x
    let center_x = ((max_layer_width * 0.5) / FOUNDATION_SIZE_M).ceil() * FOUNDATION_SIZE_M + 8.0;

    for (layer_idx, pg_list) in planned_layers.iter().enumerate() {
        let any_two_inputs = pg_list.iter().any(|g| g.has_two_inputs);
        let any_multi_or_inputs = layer_idx > 0 || pg_list.iter().any(|g| !g.item.is_raw_ore());

        // Espacio superior para divisores de entrada de esta capa
        if any_two_inputs {
            current_y += 16.0;
        } else if any_multi_or_inputs {
            current_y += 10.0;
        }

        let max_mh = pg_list.iter().map(|g| g.machine_h).fold(8.0_f32, f32::max);
        let gap = 8.0_f32;
        let total_w: f32 =
            pg_list.iter().map(|g| g.group_w).sum::<f32>() + gap * (pg_list.len().saturating_sub(1) as f32);
        let mut cursor_x = center_x - total_w * 0.5;
        // Alinear a 2m
        cursor_x = (cursor_x / 2.0).round() * 2.0;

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
                    clock_pct: pg.clock_pct,
                    node_purity: pg.purity,
                });
                machine_ids.push(id);
                machine_xs.push(mx);
            }

            // Salida del grupo (directa o con Merger)
            let output_port = if pg.count == 1 {
                (machine_xs[0], m_bot)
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
                    let bid = bp.alloc_id();
                    let pts = if (mx - group_cx).abs() < 0.2 {
                        vec![[mx, m_bot], [group_cx, merger_y - 2.0]]
                    } else if mx < group_cx {
                        vec![[mx, m_bot], [mx, merger_y], [group_cx - 2.0, merger_y]]
                    } else {
                        vec![[mx, m_bot], [mx, merger_y], [group_cx + 2.0, merger_y]]
                    };
                    bp.belts.push(BeltSegment {
                        id: bid,
                        tier: in_tier,
                        points: pts,
                        from_building: Some(machine_ids[idx]),
                        to_building: Some(merger_id),
                        rate_per_min: Some(per_machine_out),
                        item: Some(pg.item),
                    });
                }
                (group_cx, merger_y + 2.0)
            } else {
                // Manifold de salida (N >= 4): Merger debajo de cada máquina excepto la última, encadenados de izquierda a derecha
                let merger_y = m_bot + 6.0;
                let per_machine_out = pg.rate / pg.count as f32;
                let mut prev_merger: Option<(u64, f32)> = None;
                let mut last_out = (machine_xs[0], m_bot);

                for idx in 0..pg.count {
                    let mx = machine_xs[idx];
                    if idx == 0 {
                        // Primera máquina entra al primer merger en machine_xs[1]
                        prev_merger = None;
                        continue;
                    }
                    let merger_id = bp.alloc_id();
                    bp.buildings.push(PlacedBuilding {
                        id: merger_id,
                        kind: BuildingKind::Merger,
                        x: mx,
                        y: merger_y,
                        rotation: Rotation::Deg270, // Recibe Norte (+2y local -> 0,-2) y Oeste (0,-2 -> -2,0), sale Este (+2,0)
                        recipe: None,
                        clock_pct: 100.0,
                        node_purity: None,
                    });

                    // Desde máquina actual (Norte -> merger)
                    let t_single = choose_belt_tier(per_machine_out, cfg.max_belt, &mut warnings, pg.item);
                    let b1 = bp.alloc_id();
                    bp.belts.push(BeltSegment {
                        id: b1,
                        tier: t_single,
                        points: vec![[mx, m_bot], [mx, merger_y - 2.0]],
                        from_building: Some(machine_ids[idx]),
                        to_building: Some(merger_id),
                        rate_per_min: Some(per_machine_out),
                        item: Some(pg.item),
                    });

                    // Desde izquierda (primera máquina o merger anterior)
                    let accum_rate = per_machine_out * idx as f32;
                    let t_accum = choose_belt_tier(accum_rate, cfg.max_belt, &mut warnings, pg.item);
                    let b2 = bp.alloc_id();
                    if let Some((pm_id, pm_x)) = prev_merger {
                        bp.belts.push(BeltSegment {
                            id: b2,
                            tier: t_accum,
                            points: vec![[pm_x + 2.0, merger_y], [mx - 2.0, merger_y]],
                            from_building: Some(pm_id),
                            to_building: Some(merger_id),
                            rate_per_min: Some(accum_rate),
                            item: Some(pg.item),
                        });
                    } else {
                        bp.belts.push(BeltSegment {
                            id: b2,
                            tier: t_accum,
                            points: vec![
                                [machine_xs[0], m_bot],
                                [machine_xs[0], merger_y],
                                [mx - 2.0, merger_y],
                            ],
                            from_building: Some(machine_ids[0]),
                            to_building: Some(merger_id),
                            rate_per_min: Some(accum_rate),
                            item: Some(pg.item),
                        });
                    }

                    prev_merger = Some((merger_id, mx));
                    last_out = (mx + 2.0, merger_y);
                }
                last_out
            };

            // Entradas del grupo (directa o Splitters)
            let mut input_ports = Vec::new();
            let scale = pg.rate / rec.output.1;
            for (in_idx, &(in_item, in_base_rate)) in rec.inputs.iter().enumerate() {
                let total_in_rate = in_base_rate * scale;
                let port_offset_x = if rec.inputs.len() >= 2 {
                    if in_idx == 0 { -2.0 } else { 2.0 }
                } else {
                    0.0
                };

                if pg.count == 1 {
                    input_ports.push((
                        in_item,
                        total_in_rate,
                        machine_xs[0] + port_offset_x,
                        m_top,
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
                        let bid = bp.alloc_id();
                        let pts = if (target_x - split_cx).abs() < 0.2 {
                            vec![[split_cx, split_y + 2.0], [target_x, m_top]]
                        } else if target_x < split_cx {
                            vec![[split_cx - 2.0, split_y], [target_x, split_y], [target_x, m_top]]
                        } else {
                            vec![[split_cx + 2.0, split_y], [target_x, split_y], [target_x, m_top]]
                        };
                        bp.belts.push(BeltSegment {
                            id: bid,
                            tier: out_tier,
                            points: pts,
                            from_building: Some(split_id),
                            to_building: Some(machine_ids[m_idx]),
                            rate_per_min: Some(per_machine_in),
                            item: Some(in_item),
                        });
                    }
                    input_ports.push((in_item, total_in_rate, split_cx, split_y - 2.0));
                } else {
                    // Manifold de entrada (N >= 4): N-1 Splitters encadenados desde izquierda hacia derecha
                    let split_y = m_top - if in_idx == 0 { 6.0 } else { 12.0 };
                    let per_machine_in = total_in_rate / pg.count as f32;
                    let mut prev_split: Option<(u64, f32)> = None;
                    let mut entry_port = (machine_xs[0] + port_offset_x - 2.0, split_y);

                    for m_idx in 0..(pg.count - 1) {
                        let sx = machine_xs[m_idx] + port_offset_x;
                        let split_id = bp.alloc_id();
                        bp.buildings.push(PlacedBuilding {
                            id: split_id,
                            kind: BuildingKind::Splitter,
                            x: sx,
                            y: split_y,
                            rotation: Rotation::Deg270, // Entra por Oeste (-2,0), sale Sur (0,+2) a máquina y Este (+2,0) a siguiente
                            recipe: None,
                            clock_pct: 100.0,
                            node_purity: None,
                        });
                        if m_idx == 0 {
                            entry_port = (sx - 2.0, split_y);
                        }

                        // Hacia máquina actual
                        let t_branch =
                            choose_belt_tier(per_machine_in, cfg.max_belt, &mut warnings, in_item);
                        let b1 = bp.alloc_id();
                        bp.belts.push(BeltSegment {
                            id: b1,
                            tier: t_branch,
                            points: vec![[sx, split_y + 2.0], [sx, m_top]],
                            from_building: Some(split_id),
                            to_building: Some(machine_ids[m_idx]),
                            rate_per_min: Some(per_machine_in),
                            item: Some(in_item),
                        });

                        // Desde splitter anterior
                        if let Some((ps_id, ps_x)) = prev_split {
                            let rem_rate = total_in_rate - per_machine_in * (m_idx as f32);
                            let t_rem =
                                choose_belt_tier(rem_rate, cfg.max_belt, &mut warnings, in_item);
                            let b2 = bp.alloc_id();
                            bp.belts.push(BeltSegment {
                                id: b2,
                                tier: t_rem,
                                points: vec![[ps_x + 2.0, split_y], [sx - 2.0, split_y]],
                                from_building: Some(ps_id),
                                to_building: Some(split_id),
                                rate_per_min: Some(rem_rate),
                                item: Some(in_item),
                            });
                        }

                        prev_split = Some((split_id, sx));
                    }

                    // Última máquina conectada al output Este del último splitter
                    if let Some((last_sid, last_sx)) = prev_split {
                        let last_mx = machine_xs[pg.count - 1] + port_offset_x;
                        let t_last =
                            choose_belt_tier(per_machine_in, cfg.max_belt, &mut warnings, in_item);
                        let blast = bp.alloc_id();
                        bp.belts.push(BeltSegment {
                            id: blast,
                            tier: t_last,
                            points: vec![
                                [last_sx + 2.0, split_y],
                                [last_mx, split_y],
                                [last_mx, m_top],
                            ],
                            from_building: Some(last_sid),
                            to_building: Some(machine_ids[pg.count - 1]),
                            rate_per_min: Some(per_machine_in),
                            item: Some(in_item),
                        });
                    }

                    input_ports.push((in_item, total_in_rate, entry_port.0, entry_port.1));
                }
            }

            stage_placements.insert(
                pg.item,
                GroupPlacement {
                    item: pg.item,
                    rate: pg.rate,
                    input_ports,
                    output_port,
                },
            );

            cursor_x += pg.group_w + gap;
        }

        // Espacio inferior si la capa tuvo Mergers + pasillo de enrutamiento entre capas
        let has_mergers = pg_list.iter().any(|g| g.count > 1);
        current_y += max_mh + if has_mergers { 16.0 } else { 10.0 };
    }

    // Conectamos salidas de productores con entradas de consumidores entre etapas
    let mut consumers_by_item: HashMap<ItemId, Vec<(f32, f32, f32)>> = HashMap::new();
    for gp in stage_placements.values() {
        for &(in_item, in_rate, ix, iy) in &gp.input_ports {
            consumers_by_item
                .entry(in_item)
                .or_default()
                .push((in_rate, ix, iy));
        }
    }

    for (prod_item, destinations) in consumers_by_item {
        let Some(prod) = stage_placements.get(&prod_item) else {
            continue;
        };
        let (px, py) = prod.output_port;
        if destinations.len() == 1 {
            let (rate, dx, dy) = destinations[0];
            let tier = choose_belt_tier(rate, cfg.max_belt, &mut warnings, prod_item);
            let bid = bp.alloc_id();
            let mid_y = ((py + dy) * 0.5).round();
            let pts = if (px - dx).abs() < 0.2 {
                vec![[px, py], [dx, dy]]
            } else {
                vec![[px, py], [px, mid_y], [dx, mid_y], [dx, dy]]
            };
            bp.belts.push(BeltSegment {
                id: bid,
                tier,
                points: pts,
                from_building: None,
                to_building: None,
                rate_per_min: Some(rate),
                item: Some(prod_item),
            });
        } else {
            // Un Splitter distribuidor entre el productor y múltiples grupos consumidores
            let min_dest_y = destinations
                .iter()
                .map(|d| d.2)
                .fold(f32::INFINITY, f32::min);
            let split_y = ((py + min_dest_y) * 0.5).min(min_dest_y - 4.0).max(py + 3.0);
            let split_id = bp.alloc_id();
            bp.buildings.push(PlacedBuilding {
                id: split_id,
                kind: BuildingKind::Splitter,
                x: px,
                y: split_y,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            });

            let trunk_tier = choose_belt_tier(prod.rate, cfg.max_belt, &mut warnings, prod_item);
            let trunk_id = bp.alloc_id();
            bp.belts.push(BeltSegment {
                id: trunk_id,
                tier: trunk_tier,
                points: vec![[px, py], [px, split_y - 2.0]],
                from_building: None,
                to_building: Some(split_id),
                rate_per_min: Some(prod.rate),
                item: Some(prod_item),
            });

            // Ordenar destinos de izquierda a derecha para asignar puertos Oeste, Sur, Este
            let mut sorted_dests = destinations;
            sorted_dests.sort_by(|a, b| a.1.total_cmp(&b.1));

            for (idx, (rate, dx, dy)) in sorted_dests.into_iter().enumerate() {
                let tier = choose_belt_tier(rate, cfg.max_belt, &mut warnings, prod_item);
                let bid = bp.alloc_id();
                let (sx, sy) = match idx {
                    0 => (px - 2.0, split_y),
                    1 => (px, split_y + 2.0),
                    _ => (px + 2.0, split_y),
                };
                let mid_y = ((sy + dy) * 0.5).round();
                let pts = if (sx - dx).abs() < 0.2 {
                    vec![[sx, sy], [dx, dy]]
                } else {
                    vec![[sx, sy], [sx, mid_y], [dx, mid_y], [dx, dy]]
                };
                bp.belts.push(BeltSegment {
                    id: bid,
                    tier,
                    points: pts,
                    from_building: Some(split_id),
                    to_building: None,
                    rate_per_min: Some(rate),
                    item: Some(prod_item),
                });
            }
        }
    }

    // Contenedores de salida final
    if cfg.include_containers {
        let cont_y = current_y + 7.0;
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

            if let Some(prod) = stage_placements.get(&t_item) {
                let (px, py) = prod.output_port;
                let tier = choose_belt_tier(t_rate, cfg.max_belt, &mut warnings, t_item);
                let bid = bp.alloc_id();
                let mid_y = ((py + (cont_y - 5.0)) * 0.5).round();
                let pts = if (px - cx).abs() < 0.2 {
                    vec![[px, py], [cx, cont_y - 5.0]]
                } else {
                    vec![[px, py], [px, mid_y], [cx, mid_y], [cx, cont_y - 5.0]]
                };
                bp.belts.push(BeltSegment {
                    id: bid,
                    tier,
                    points: pts,
                    from_building: None,
                    to_building: Some(cid),
                    rate_per_min: Some(t_rate),
                    item: Some(t_item),
                });
            }
        }
    }

    // Pintar automáticamente todos los cimientos 8x8m bajo la planta con 1 fila/columna limpia si cabe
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

    // Verificar si algún edificio solapó (seguridad estructural)
    let overlaps = bp.find_overlapping_ids();
    if !overlaps.is_empty() {
        warnings.push(format!(
            "Aviso: {} edificio(s) quedaron muy juntos en el layout automático; puedes separarlos en el lienzo.",
            overlaps.len()
        ));
    }

    Ok(OptimizationResult {
        blueprint: bp,
        stages,
        raw_inputs,
        total_power_mw,
        total_power_100_mw,
        warnings,
    })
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
            "Caudal de {} ({:.1}/m) supera el límite de tu {} ({:.0}/m).",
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

    fn all_allowed() -> HashSet<BuildingKind> {
        BuildingKind::OPTIMIZER_MACHINES.into_iter().collect()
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
            use_cast_screw: false,
            include_miners: true,
            include_containers: true,
        };
        let res = solve_and_generate(&cfg).expect("solve concrete");
        assert_eq!(res.raw_inputs.get(&ItemId::Limestone).copied(), Some(60.0));
        // 1 Miner (5 MW) + 2 Constructores al 66.67% (~4.68 MW) = ~9.68 MW < 13.0 MW
        assert!(res.total_power_mw < 10.0);
        assert!((res.total_power_100_mw - 13.0).abs() < 0.05);
        assert!(
            res.blueprint.find_overlapping_ids().is_empty(),
            "No debe haber solapamientos en Caliza->Hormigón"
        );
    }

    #[test]
    fn test_reinforced_iron_plate_no_overlaps() {
        let cfg = OptimizerConfig {
            name: "RIP 5".to_string(),
            targets: vec![(ItemId::ReinforcedIronPlate, 5.0)],
            allowed_buildings: all_allowed(),
            node_purity: NodePurity::Normal,
            max_belt: BeltTier::Mk1,
            underclock_symmetric: true,
            use_cast_screw: false,
            include_miners: true,
            include_containers: true,
        };
        let res = solve_and_generate(&cfg).expect("solve RIP");
        assert_eq!(res.raw_inputs.get(&ItemId::IronOre).copied(), Some(60.0));
        assert!(
            res.blueprint.find_overlapping_ids().is_empty(),
            "No debe haber solapamientos en Placas Reforzadas"
        );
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
        let err = solve_and_generate(&cfg).expect_err("Debe fallar sin Ensambladora");
        assert!(err.contains("Ensambladora"));
    }

    #[test]
    fn test_starter_iron_multi_target_no_overlaps() {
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
            use_cast_screw: false,
            include_miners: true,
            include_containers: true,
        };
        let res = solve_and_generate(&cfg).expect("solve starter iron");
        assert!(
            res.blueprint.find_overlapping_ids().is_empty(),
            "No debe haber solapamientos en Hierro Inicial"
        );
    }
}
