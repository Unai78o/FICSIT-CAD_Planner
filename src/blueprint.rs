use crate::game_data::{
    add_foundation_cost, power_at_clock, power_shards_for_clock, recipe_by_id, BeltTier,
    BuildingKind, ItemId, NodePurity, PipeTier, PortKind, PortMedium, RecipeId, FOUNDATION_SIZE_M,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Rotation {
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    pub fn rotate_cw(self) -> Self {
        match self {
            Rotation::Deg0 => Rotation::Deg90,
            Rotation::Deg90 => Rotation::Deg180,
            Rotation::Deg180 => Rotation::Deg270,
            Rotation::Deg270 => Rotation::Deg0,
        }
    }

    pub fn rotate_ccw(self) -> Self {
        match self {
            Rotation::Deg0 => Rotation::Deg270,
            Rotation::Deg90 => Rotation::Deg0,
            Rotation::Deg180 => Rotation::Deg90,
            Rotation::Deg270 => Rotation::Deg180,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Rotation::Deg0 => "0° (South)",
            Rotation::Deg90 => "90° (West)",
            Rotation::Deg180 => "180° (North)",
            Rotation::Deg270 => "270° (East)",
        }
    }

    pub fn rotate_vec(self, x: f32, y: f32) -> (f32, f32) {
        match self {
            Rotation::Deg0 => (x, y),
            Rotation::Deg90 => (-y, x),
            Rotation::Deg180 => (-x, -y),
            Rotation::Deg270 => (y, -x),
        }
    }

    pub fn rotated_size(self, w: f32, h: f32) -> (f32, f32) {
        match self {
            Rotation::Deg0 | Rotation::Deg180 => (w, h),
            Rotation::Deg90 | Rotation::Deg270 => (h, w),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacedBuilding {
    pub id: u64,
    pub kind: BuildingKind,
    /// World center X in meters.
    pub x: f32,
    /// World center Y in meters.
    pub y: f32,
    pub rotation: Rotation,
    pub recipe: Option<RecipeId>,
    pub clock_pct: f32,
    pub node_purity: Option<NodePurity>,
}

#[derive(Debug, Clone, Copy)]
pub struct WorldPort {
    pub kind: PortKind,
    pub medium: PortMedium,
    pub x: f32,
    pub y: f32,
    pub dir_x: f32,
    pub dir_y: f32,
}

impl PlacedBuilding {
    pub fn half_extents(&self) -> (f32, f32) {
        let (w, h) = self.kind.size_m();
        let (rw, rh) = self.rotation.rotated_size(w, h);
        (rw * 0.5, rh * 0.5)
    }

    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let (hw, hh) = self.half_extents();
        (self.x - hw, self.y - hh, self.x + hw, self.y + hh)
    }

    pub fn contains_point(&self, px: f32, py: f32) -> bool {
        let (min_x, min_y, max_x, max_y) = self.bounds();
        px >= min_x && px <= max_x && py >= min_y && py <= max_y
    }

    pub fn world_ports(&self) -> Vec<WorldPort> {
        self.kind
            .ports()
            .iter()
            .map(|p| {
                let (rx, ry) = self.rotation.rotate_vec(p.local_x, p.local_y);
                let (dx, dy) = self.rotation.rotate_vec(p.dir_x, p.dir_y);
                WorldPort {
                    kind: p.kind,
                    medium: p.medium,
                    x: self.x + rx,
                    y: self.y + ry,
                    dir_x: dx,
                    dir_y: dy,
                }
            })
            .collect()
    }

    pub fn effective_power_mw(&self) -> f32 {
        power_at_clock(self.kind, self.clock_pct)
    }

    pub fn purity_multiplier(&self) -> f32 {
        if self.kind.uses_node_purity() {
            self.node_purity.unwrap_or(NodePurity::Normal).multiplier()
                * self.kind.miner_tier_multiplier()
        } else {
            1.0
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BeltSegment {
    pub id: u64,
    pub tier: BeltTier,
    pub points: Vec<[f32; 2]>,
    pub from_building: Option<u64>,
    #[serde(default)]
    pub from_port_idx: Option<usize>,
    pub to_building: Option<u64>,
    #[serde(default)]
    pub to_port_idx: Option<usize>,
    pub rate_per_min: Option<f32>,
    pub item: Option<ItemId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PipeSegment {
    pub id: u64,
    pub tier: PipeTier,
    pub points: Vec<[f32; 2]>,
    pub from_building: Option<u64>,
    #[serde(default)]
    pub from_port_idx: Option<usize>,
    pub to_building: Option<u64>,
    #[serde(default)]
    pub to_port_idx: Option<usize>,
    pub rate_per_min: Option<f32>,
    pub fluid: Option<ItemId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Blueprint {
    pub name: String,
    pub foundations: HashSet<(i32, i32)>,
    pub buildings: Vec<PlacedBuilding>,
    pub belts: Vec<BeltSegment>,
    #[serde(default)]
    pub pipes: Vec<PipeSegment>,
    pub next_id: u64,
}

impl Default for Blueprint {
    fn default() -> Self {
        Self::new_starter()
    }
}

impl Blueprint {
    pub fn empty(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            foundations: HashSet::new(),
            buildings: Vec::new(),
            belts: Vec::new(),
            pipes: Vec::new(),
            next_id: 1,
        }
    }

    pub fn new_starter() -> Self {
        let mut bp = Self::empty("Starter Platform (3x5)");
        for fx in 0..3 {
            for fy in 0..5 {
                bp.foundations.insert((fx, fy));
            }
        }
        bp
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn foundation_rect_m(fx: i32, fy: i32) -> (f32, f32, f32, f32) {
        let x0 = fx as f32 * FOUNDATION_SIZE_M;
        let y0 = fy as f32 * FOUNDATION_SIZE_M;
        (x0, y0, x0 + FOUNDATION_SIZE_M, y0 + FOUNDATION_SIZE_M)
    }

    pub fn world_to_foundation(wx: f32, wy: f32) -> (i32, i32) {
        (
            (wx / FOUNDATION_SIZE_M).floor() as i32,
            (wy / FOUNDATION_SIZE_M).floor() as i32,
        )
    }

    pub fn overlaps_any(&self, candidate: &PlacedBuilding, ignore_id: Option<u64>) -> bool {
        self.buildings.iter().any(|other| {
            if Some(other.id) == ignore_id {
                return false;
            }
            buildings_overlap(candidate, other)
        })
    }

    pub fn find_overlapping_ids(&self) -> HashSet<u64> {
        let mut bad = HashSet::new();
        for i in 0..self.buildings.len() {
            for j in (i + 1)..self.buildings.len() {
                if buildings_overlap(&self.buildings[i], &self.buildings[j]) {
                    bad.insert(self.buildings[i].id);
                    bad.insert(self.buildings[j].id);
                }
            }
        }
        bad
    }

    pub fn remove_building(&mut self, id: u64) {
        self.buildings.retain(|b| b.id != id);
        for belt in &mut self.belts {
            if belt.from_building == Some(id) {
                belt.from_building = None;
                belt.from_port_idx = None;
            }
            if belt.to_building == Some(id) {
                belt.to_building = None;
                belt.to_port_idx = None;
            }
        }
        for pipe in &mut self.pipes {
            if pipe.from_building == Some(id) {
                pipe.from_building = None;
                pipe.from_port_idx = None;
            }
            if pipe.to_building == Some(id) {
                pipe.to_building = None;
                pipe.to_port_idx = None;
            }
        }
    }

    pub fn remove_belt(&mut self, id: u64) {
        self.belts.retain(|b| b.id != id);
    }

    pub fn remove_pipe(&mut self, id: u64) {
        self.pipes.retain(|p| p.id != id);
    }

    pub fn find_port_index(
        &self,
        building_id: u64,
        pos: [f32; 2],
        expected_kind: Option<PortKind>,
    ) -> Option<usize> {
        find_port_index_in(&self.buildings, building_id, pos, expected_kind, None)
    }

    pub fn find_port_index_with_medium(
        &self,
        building_id: u64,
        pos: [f32; 2],
        expected_kind: Option<PortKind>,
        expected_medium: Option<PortMedium>,
    ) -> Option<usize> {
        find_port_index_in(
            &self.buildings,
            building_id,
            pos,
            expected_kind,
            expected_medium,
        )
    }

    pub fn get_world_port(&self, building_id: u64, port_idx: usize) -> Option<WorldPort> {
        get_world_port_in(&self.buildings, building_id, port_idx)
    }

    pub fn repair_belt_port_links(&mut self) {
        for belt in &mut self.belts {
            if let (Some(bid), None, Some(&first)) =
                (belt.from_building, belt.from_port_idx, belt.points.first())
            {
                belt.from_port_idx = find_port_index_in(
                    &self.buildings,
                    bid,
                    first,
                    Some(PortKind::Output),
                    Some(PortMedium::Belt),
                )
                .or_else(|| {
                    find_port_index_in(&self.buildings, bid, first, None, Some(PortMedium::Belt))
                });
            }
            if let (Some(bid), None, Some(&last)) =
                (belt.to_building, belt.to_port_idx, belt.points.last())
            {
                belt.to_port_idx = find_port_index_in(
                    &self.buildings,
                    bid,
                    last,
                    Some(PortKind::Input),
                    Some(PortMedium::Belt),
                )
                .or_else(|| {
                    find_port_index_in(&self.buildings, bid, last, None, Some(PortMedium::Belt))
                });
            }
        }
        for pipe in &mut self.pipes {
            if let (Some(bid), None, Some(&first)) =
                (pipe.from_building, pipe.from_port_idx, pipe.points.first())
            {
                pipe.from_port_idx = find_port_index_in(
                    &self.buildings,
                    bid,
                    first,
                    Some(PortKind::Output),
                    Some(PortMedium::Pipe),
                )
                .or_else(|| {
                    find_port_index_in(&self.buildings, bid, first, None, Some(PortMedium::Pipe))
                });
            }
            if let (Some(bid), None, Some(&last)) =
                (pipe.to_building, pipe.to_port_idx, pipe.points.last())
            {
                pipe.to_port_idx = find_port_index_in(
                    &self.buildings,
                    bid,
                    last,
                    Some(PortKind::Input),
                    Some(PortMedium::Pipe),
                )
                .or_else(|| {
                    find_port_index_in(&self.buildings, bid, last, None, Some(PortMedium::Pipe))
                });
            }
        }
    }

    pub fn reroute_connected_belts(&mut self, building_id: u64, allow_belt_overlap: bool) {
        self.repair_belt_port_links();
        let affected_belt_indices: Vec<usize> = self
            .belts
            .iter()
            .enumerate()
            .filter(|(_, b)| {
                b.from_building == Some(building_id) || b.to_building == Some(building_id)
            })
            .map(|(i, _)| i)
            .collect();

        for idx in affected_belt_indices {
            let belt_id = self.belts[idx].id;
            let from_building = self.belts[idx].from_building;
            let from_port_idx = self.belts[idx].from_port_idx;
            let to_building = self.belts[idx].to_building;
            let to_port_idx = self.belts[idx].to_port_idx;

            let Some(start_anchor) = resolve_conduit_anchor(
                &self.buildings,
                from_building,
                from_port_idx,
                self.belts[idx].points.first().copied(),
            ) else {
                continue;
            };
            let Some(end_anchor) = resolve_conduit_anchor(
                &self.buildings,
                to_building,
                to_port_idx,
                self.belts[idx].points.last().copied(),
            ) else {
                continue;
            };

            let other_paths: Vec<Vec<[f32; 2]>> = self
                .belts
                .iter()
                .filter(|b| b.id != belt_id)
                .map(|b| b.points.clone())
                .chain(self.pipes.iter().map(|p| p.points.clone()))
                .collect();
            let path_refs: Vec<&[[f32; 2]]> = other_paths.iter().map(|v| v.as_slice()).collect();

            let new_points = crate::router::route_conduit(
                start_anchor,
                end_anchor,
                &self.buildings,
                &path_refs,
                allow_belt_overlap,
            );
            self.belts[idx].points = new_points;
        }

        let affected_pipe_indices: Vec<usize> = self
            .pipes
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.from_building == Some(building_id) || p.to_building == Some(building_id)
            })
            .map(|(i, _)| i)
            .collect();

        for idx in affected_pipe_indices {
            let pipe_id = self.pipes[idx].id;
            let from_building = self.pipes[idx].from_building;
            let from_port_idx = self.pipes[idx].from_port_idx;
            let to_building = self.pipes[idx].to_building;
            let to_port_idx = self.pipes[idx].to_port_idx;

            let Some(start_anchor) = resolve_conduit_anchor(
                &self.buildings,
                from_building,
                from_port_idx,
                self.pipes[idx].points.first().copied(),
            ) else {
                continue;
            };
            let Some(end_anchor) = resolve_conduit_anchor(
                &self.buildings,
                to_building,
                to_port_idx,
                self.pipes[idx].points.last().copied(),
            ) else {
                continue;
            };

            let other_paths: Vec<Vec<[f32; 2]>> = self
                .belts
                .iter()
                .map(|b| b.points.clone())
                .chain(
                    self.pipes
                        .iter()
                        .filter(|p| p.id != pipe_id)
                        .map(|p| p.points.clone()),
                )
                .collect();
            let path_refs: Vec<&[[f32; 2]]> = other_paths.iter().map(|v| v.as_slice()).collect();

            let new_points = crate::router::route_conduit(
                start_anchor,
                end_anchor,
                &self.buildings,
                &path_refs,
                allow_belt_overlap,
            );
            self.pipes[idx].points = new_points;
        }
    }

    pub fn bounding_box_m(&self) -> Option<(f32, f32, f32, f32)> {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut any = false;

        for &(fx, fy) in &self.foundations {
            let (x0, y0, x1, y1) = Self::foundation_rect_m(fx, fy);
            min_x = min_x.min(x0);
            min_y = min_y.min(y0);
            max_x = max_x.max(x1);
            max_y = max_y.max(y1);
            any = true;
        }
        for b in &self.buildings {
            let (x0, y0, x1, y1) = b.bounds();
            min_x = min_x.min(x0);
            min_y = min_y.min(y0);
            max_x = max_x.max(x1);
            max_y = max_y.max(y1);
            any = true;
        }
        for belt in &self.belts {
            for p in &belt.points {
                min_x = min_x.min(p[0]);
                min_y = min_y.min(p[1]);
                max_x = max_x.max(p[0]);
                max_y = max_y.max(p[1]);
                any = true;
            }
        }
        for pipe in &self.pipes {
            for p in &pipe.points {
                min_x = min_x.min(p[0]);
                min_y = min_y.min(p[1]);
                max_x = max_x.max(p[0]);
                max_y = max_y.max(p[1]);
                any = true;
            }
        }

        if any {
            Some((min_x, min_y, max_x, max_y))
        } else {
            None
        }
    }

    pub fn compute_stats(&self) -> BlueprintStats {
        let mut consumed_mw = 0.0_f32;
        let mut generated_mw = 0.0_f32;
        let mut building_counts: BTreeMap<BuildingKind, u32> = BTreeMap::new();
        let mut bom: BTreeMap<String, u32> = BTreeMap::new();
        let mut item_consumption: BTreeMap<ItemId, f32> = BTreeMap::new();
        let mut item_production: BTreeMap<ItemId, f32> = BTreeMap::new();
        let mut item_balance: BTreeMap<ItemId, f32> = BTreeMap::new();

        for b in &self.buildings {
            *building_counts.entry(b.kind).or_insert(0) += 1;
            for &(mat, qty) in b.kind.build_cost() {
                *bom.entry(mat.to_string()).or_insert(0) += qty;
            }
            let shards = power_shards_for_clock(b.clock_pct);
            if shards > 0 {
                *bom.entry("Power Shard".to_string()).or_insert(0) += shards;
            }
            let mw = b.effective_power_mw();
            if mw >= 0.0 {
                consumed_mw += mw;
            } else {
                generated_mw += -mw;
            }

            if let Some(rec_id) = b.recipe {
                let rec = recipe_by_id(rec_id);
                let scale = (b.clock_pct / 100.0) * b.purity_multiplier();
                for &(in_item, in_rate) in rec.inputs {
                    let amt = in_rate * scale;
                    *item_consumption.entry(in_item).or_insert(0.0) += amt;
                    *item_balance.entry(in_item).or_insert(0.0) -= amt;
                }
                let (out_item, out_rate) = rec.output;
                let out_amt = out_rate * scale;
                *item_production.entry(out_item).or_insert(0.0) += out_amt;
                *item_balance.entry(out_item).or_insert(0.0) += out_amt;
                if let Some((byp_item, byp_rate)) = rec.byproduct {
                    let byp_amt = byp_rate * scale;
                    *item_production.entry(byp_item).or_insert(0.0) += byp_amt;
                    *item_balance.entry(byp_item).or_insert(0.0) += byp_amt;
                }
            }
        }

        for pipe in &self.pipes {
            let mut len_m = 0.0_f32;
            for win in pipe.points.windows(2) {
                len_m += ((win[1][0] - win[0][0]).powi(2) + (win[1][1] - win[0][1]).powi(2)).sqrt();
            }
            let units = (len_m / 4.0).ceil().max(1.0) as u32;
            match pipe.tier {
                PipeTier::Mk1 => {
                    *bom.entry("Copper Sheet".to_string()).or_insert(0) += units;
                }
                PipeTier::Mk2 => {
                    *bom.entry("Copper Sheet".to_string()).or_insert(0) += units * 2;
                    *bom.entry("Plastic".to_string()).or_insert(0) += units;
                }
            }
        }

        add_foundation_cost(&mut bom, self.foundations.len());

        BlueprintStats {
            foundation_count: self.foundations.len(),
            building_count: self.buildings.len(),
            belt_count: self.belts.len(),
            pipe_count: self.pipes.len(),
            consumed_mw,
            generated_mw,
            building_counts,
            bom,
            item_consumption,
            item_production,
            item_balance,
        }
    }
    /// Rotates the entire blueprint 90° counter-clockwise (`(x, y) -> (y, -x)`),
    /// turning a wide Top->Bottom factory into a tall Left->Right vertical layout
    /// while preserving exact port-to-conduit alignment and shifting coordinates positive.
    pub fn rotate_ccw_90(&mut self) {
        for b in &mut self.buildings {
            let (nx, ny) = (b.y, -b.x);
            b.x = nx;
            b.y = ny;
            b.rotation = b.rotation.rotate_ccw();
        }
        for belt in &mut self.belts {
            for p in &mut belt.points {
                let (nx, ny) = (p[1], -p[0]);
                p[0] = nx;
                p[1] = ny;
            }
        }
        for pipe in &mut self.pipes {
            for p in &mut pipe.points {
                let (nx, ny) = (p[1], -p[0]);
                p[0] = nx;
                p[1] = ny;
            }
        }
        if let Some((min_x, min_y, _, _)) = self.bounding_box_m() {
            let shift_x = ((8.0 - min_x) / 2.0).round() * 2.0;
            let shift_y = ((8.0 - min_y) / 2.0).round() * 2.0;
            for b in &mut self.buildings {
                b.x += shift_x;
                b.y += shift_y;
            }
            for belt in &mut self.belts {
                for p in &mut belt.points {
                    p[0] += shift_x;
                    p[1] += shift_y;
                }
            }
            for pipe in &mut self.pipes {
                for p in &mut pipe.points {
                    p[0] += shift_x;
                    p[1] += shift_y;
                }
            }
        }
        self.foundations.clear();
    }
}

#[allow(dead_code)]
pub struct BlueprintStats {
    pub foundation_count: usize,
    pub building_count: usize,
    pub belt_count: usize,
    pub pipe_count: usize,
    pub consumed_mw: f32,
    pub generated_mw: f32,
    pub building_counts: BTreeMap<BuildingKind, u32>,
    pub bom: BTreeMap<String, u32>,
    pub item_consumption: BTreeMap<ItemId, f32>,
    pub item_production: BTreeMap<ItemId, f32>,
    pub item_balance: BTreeMap<ItemId, f32>,
}

pub fn buildings_overlap(a: &PlacedBuilding, b: &PlacedBuilding) -> bool {
    let (ax0, ay0, ax1, ay1) = a.bounds();
    let (bx0, by0, bx1, by1) = b.bounds();
    const EPS: f32 = 0.05;
    ax0 + EPS < bx1 && ax1 - EPS > bx0 && ay0 + EPS < by1 && ay1 - EPS > by0
}

pub fn blueprints_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("blueprints")))
        .unwrap_or_else(|| PathBuf::from("blueprints"))
}

pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "satisfactory_blueprint".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn save_blueprint(bp: &Blueprint) -> Result<PathBuf, String> {
    let dir = blueprints_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create blueprints folder: {e}"))?;
    let path = dir.join(format!("{}.json", sanitize_filename(&bp.name)));
    let json = serde_json::to_string_pretty(bp).map_err(|e| format!("Serialization error: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write file: {e}"))?;
    Ok(path)
}

pub fn list_saved_blueprints() -> Vec<PathBuf> {
    let dir = blueprints_dir();
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|x| x.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    files.sort();
    files
}

fn resolve_conduit_anchor(
    buildings: &[PlacedBuilding],
    building_id: Option<u64>,
    port_idx: Option<usize>,
    fallback_pt: Option<[f32; 2]>,
) -> Option<crate::router::PortAnchor> {
    if let (Some(bid), Some(pidx)) = (building_id, port_idx) {
        if let Some(wp) = get_world_port_in(buildings, bid, pidx) {
            return Some(crate::router::PortAnchor::directed(
                [wp.x, wp.y],
                [wp.dir_x, wp.dir_y],
            ));
        }
    }
    fallback_pt.map(crate::router::PortAnchor::free)
}

fn find_port_index_in(
    buildings: &[PlacedBuilding],
    building_id: u64,
    pos: [f32; 2],
    expected_kind: Option<PortKind>,
    expected_medium: Option<PortMedium>,
) -> Option<usize> {
    let b = buildings.iter().find(|b| b.id == building_id)?;
    let mut best: Option<(usize, f32)> = None;
    for (idx, p) in b.world_ports().into_iter().enumerate() {
        if let Some(m) = expected_medium {
            if p.medium != m {
                continue;
            }
        }
        if let Some(k) = expected_kind {
            if p.kind != k && p.kind != PortKind::Bidirectional {
                continue;
            }
        }
        let d = ((p.x - pos[0]).powi(2) + (p.y - pos[1]).powi(2)).sqrt();
        if d <= 1.5 && best.map_or(true, |(_, bd)| d < bd) {
            best = Some((idx, d));
        }
    }
    best.map(|(idx, _)| idx)
}

fn get_world_port_in(
    buildings: &[PlacedBuilding],
    building_id: u64,
    port_idx: usize,
) -> Option<WorldPort> {
    buildings
        .iter()
        .find(|b| b.id == building_id)?
        .world_ports()
        .into_iter()
        .nth(port_idx)
}

pub fn load_blueprint(path: &Path) -> Result<Blueprint, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("Failed to read file: {e}"))?;
    let mut bp: Blueprint =
        serde_json::from_str(&text).map_err(|e| format!("Invalid JSON: {e}"))?;
    bp.repair_belt_port_links();
    Ok(bp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_overlap_and_rotation() {
        let a = PlacedBuilding {
            id: 1,
            kind: BuildingKind::Constructor,
            x: 4.0,
            y: 12.0,
            rotation: Rotation::Deg0,
            recipe: Some(RecipeId::Concrete),
            clock_pct: 100.0,
            node_purity: None,
        };
        let b = PlacedBuilding {
            id: 2,
            kind: BuildingKind::Constructor,
            x: 12.0, // Constructor is 8m wide -> edge-to-edge without overlap
            y: 12.0,
            rotation: Rotation::Deg0,
            recipe: Some(RecipeId::Concrete),
            clock_pct: 100.0,
            node_purity: None,
        };
        assert!(!buildings_overlap(&a, &b));

        let c = PlacedBuilding {
            id: 3,
            x: 10.0,
            ..b.clone()
        };
        assert!(buildings_overlap(&a, &c));
    }

    #[test]
    fn test_json_roundtrip() {
        let mut bp = Blueprint::new_starter();
        let id = bp.alloc_id();
        bp.buildings.push(PlacedBuilding {
            id,
            kind: BuildingKind::Constructor,
            x: 12.0,
            y: 20.0,
            rotation: Rotation::Deg0,
            recipe: Some(RecipeId::Concrete),
            clock_pct: 66.67,
            node_purity: None,
        });
        let raw = serde_json::to_string(&bp).expect("serialize");
        let parsed: Blueprint = serde_json::from_str(&raw).expect("deserialize");
        assert_eq!(parsed.buildings.len(), 1);
        assert_eq!(parsed.foundations.len(), 15);
    }

    #[test]
    fn test_moving_and_rotating_building_keeps_belts_attached() {
        let mut bp = Blueprint::new_starter();
        let smelter_id = bp.alloc_id();
        bp.buildings.push(PlacedBuilding {
            id: smelter_id,
            kind: BuildingKind::Smelter,
            x: 8.0,
            y: 12.0,
            rotation: Rotation::Deg0,
            recipe: Some(RecipeId::IronIngot),
            clock_pct: 100.0,
            node_purity: None,
        });
        let ctor_id = bp.alloc_id();
        bp.buildings.push(PlacedBuilding {
            id: ctor_id,
            kind: BuildingKind::Constructor,
            x: 8.0,
            y: 28.0,
            rotation: Rotation::Deg0,
            recipe: Some(RecipeId::IronPlate),
            clock_pct: 100.0,
            node_purity: None,
        });

        let out_wp = bp.get_world_port(smelter_id, 1).expect("smelter output port");
        let in_wp = bp.get_world_port(ctor_id, 0).expect("constructor input port");
        let belt_id = bp.alloc_id();
        let initial_pts = crate::router::route_belt(
            crate::router::PortAnchor::directed([out_wp.x, out_wp.y], [out_wp.dir_x, out_wp.dir_y]),
            crate::router::PortAnchor::directed([in_wp.x, in_wp.y], [in_wp.dir_x, in_wp.dir_y]),
            &bp.buildings,
            &[],
            false,
        );
        bp.belts.push(BeltSegment {
            id: belt_id,
            tier: BeltTier::Mk1,
            points: initial_pts,
            from_building: Some(smelter_id),
            from_port_idx: Some(1),
            to_building: Some(ctor_id),
            to_port_idx: Some(0),
            rate_per_min: Some(30.0),
            item: Some(ItemId::IronIngot),
        });

        // Move and rotate the Constructor
        if let Some(c) = bp.buildings.iter_mut().find(|b| b.id == ctor_id) {
            c.x = 20.0;
            c.y = 26.0;
            c.rotation = Rotation::Deg90;
        }
        bp.reroute_connected_belts(ctor_id, false);

        let moved_in = bp.get_world_port(ctor_id, 0).expect("moved input port");
        let belt = bp.belts.iter().find(|b| b.id == belt_id).unwrap();
        let first = belt.points.first().unwrap();
        let last = belt.points.last().unwrap();
        assert!((first[0] - out_wp.x).abs() < 0.05 && (first[1] - out_wp.y).abs() < 0.05);
        assert!(
            (last[0] - moved_in.x).abs() < 0.05 && (last[1] - moved_in.y).abs() < 0.05,
            "Belt end {:?} did not stay attached to moved/rotated port {:?}",
            last,
            [moved_in.x, moved_in.y]
        );
    }

    #[test]
    fn test_moving_and_rotating_building_keeps_pipes_attached() {
        let mut bp = Blueprint::new_starter();
        let oil_id = bp.alloc_id();
        bp.buildings.push(PlacedBuilding {
            id: oil_id,
            kind: BuildingKind::OilExtractor,
            x: 12.0,
            y: 12.0,
            rotation: Rotation::Deg0,
            recipe: Some(RecipeId::ExtractCrudeOil),
            clock_pct: 100.0,
            node_purity: Some(NodePurity::Normal),
        });
        let ref_id = bp.alloc_id();
        bp.buildings.push(PlacedBuilding {
            id: ref_id,
            kind: BuildingKind::Refinery,
            x: 12.0,
            y: 42.0,
            rotation: Rotation::Deg0,
            recipe: Some(RecipeId::Plastic),
            clock_pct: 100.0,
            node_purity: None,
        });

        let oil_out = bp.get_world_port(oil_id, 0).expect("oil output pipe");
        let ref_in = bp.get_world_port(ref_id, 1).expect("refinery pipe input");
        assert_eq!(oil_out.medium, PortMedium::Pipe);
        assert_eq!(ref_in.medium, PortMedium::Pipe);

        let pipe_id = bp.alloc_id();
        let pts = crate::router::route_conduit(
            crate::router::PortAnchor::directed([oil_out.x, oil_out.y], [oil_out.dir_x, oil_out.dir_y]),
            crate::router::PortAnchor::directed([ref_in.x, ref_in.y], [ref_in.dir_x, ref_in.dir_y]),
            &bp.buildings,
            &[],
            false,
        );
        bp.pipes.push(PipeSegment {
            id: pipe_id,
            tier: PipeTier::Mk1,
            points: pts,
            from_building: Some(oil_id),
            from_port_idx: Some(0),
            to_building: Some(ref_id),
            to_port_idx: Some(1),
            rate_per_min: Some(30.0),
            fluid: Some(ItemId::CrudeOil),
        });

        if let Some(r) = bp.buildings.iter_mut().find(|b| b.id == ref_id) {
            r.x = 28.0;
            r.y = 44.0;
            r.rotation = Rotation::Deg270;
        }
        bp.reroute_connected_belts(ref_id, false);

        let moved_in = bp.get_world_port(ref_id, 1).expect("moved refinery pipe input");
        let pipe = bp.pipes.iter().find(|p| p.id == pipe_id).unwrap();
        let last = pipe.points.last().unwrap();
        assert!(
            (last[0] - moved_in.x).abs() < 0.05 && (last[1] - moved_in.y).abs() < 0.05,
            "Pipe end {:?} did not stay attached to moved/rotated port {:?}",
            last,
            [moved_in.x, moved_in.y]
        );
    }
}
