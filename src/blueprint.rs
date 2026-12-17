use crate::game_data::{
    add_foundation_cost, power_at_clock, power_shards_for_clock, recipe_by_id, BeltTier,
    BuildingKind, ItemId, NodePurity, PortKind, RecipeId, FOUNDATION_SIZE_M,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
        if self.kind == BuildingKind::MinerMk1 {
            match self.node_purity.unwrap_or(NodePurity::Normal) {
                NodePurity::Impure => 0.5,
                NodePurity::Normal => 1.0,
                NodePurity::Pure => 2.0,
            }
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
    pub to_building: Option<u64>,
    pub rate_per_min: Option<f32>,
    pub item: Option<ItemId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Blueprint {
    pub name: String,
    pub foundations: HashSet<(i32, i32)>,
    pub buildings: Vec<PlacedBuilding>,
    pub belts: Vec<BeltSegment>,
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
            }
            if belt.to_building == Some(id) {
                belt.to_building = None;
            }
        }
    }

    pub fn remove_belt(&mut self, id: u64) {
        self.belts.retain(|b| b.id != id);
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
                    *item_balance.entry(in_item).or_insert(0.0) -= in_rate * scale;
                }
                let (out_item, out_rate) = rec.output;
                *item_balance.entry(out_item).or_insert(0.0) += out_rate * scale;
            }
        }

        add_foundation_cost(&mut bom, self.foundations.len());

        BlueprintStats {
            foundation_count: self.foundations.len(),
            building_count: self.buildings.len(),
            belt_count: self.belts.len(),
            consumed_mw,
            generated_mw,
            building_counts,
            bom,
            item_balance,
        }
    }
}

#[allow(dead_code)]
pub struct BlueprintStats {
    pub foundation_count: usize,
    pub building_count: usize,
    pub belt_count: usize,
    pub consumed_mw: f32,
    pub generated_mw: f32,
    pub building_counts: BTreeMap<BuildingKind, u32>,
    pub bom: BTreeMap<String, u32>,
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

pub fn load_blueprint(path: &Path) -> Result<Blueprint, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("Failed to read file: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("Invalid JSON: {e}"))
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
}
