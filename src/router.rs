use crate::blueprint::{BeltSegment, PlacedBuilding};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};

#[derive(Debug, Clone, Copy)]
pub struct PortAnchor {
    pub pos: [f32; 2],
    /// Outward direction from port (e.g. [0.0, 1.0] for South). `None` for a free waypoint.
    pub dir: Option<[f32; 2]>,
}

impl PortAnchor {
    pub fn free(pos: [f32; 2]) -> Self {
        Self { pos, dir: None }
    }

    pub fn directed(pos: [f32; 2], dir: [f32; 2]) -> Self {
        Self {
            pos,
            dir: Some(dir),
        }
    }
}

/// Checks if a segment [a, b] intersects the strict interior of a building.
pub fn segment_clips_building(a: [f32; 2], b: [f32; 2], bld: &PlacedBuilding) -> bool {
    const EPS: f32 = 0.08;
    let (bx0, by0, bx1, by1) = bld.bounds();
    let min_x = bx0 + EPS;
    let max_x = bx1 - EPS;
    let min_y = by0 + EPS;
    let max_y = by1 - EPS;
    if min_x >= max_x || min_y >= max_y {
        return false;
    }

    let dx = b[0] - a[0];
    let dy = b[1] - a[1];

    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;

    let checks = [
        (-dx, a[0] - min_x),
        (dx, max_x - a[0]),
        (-dy, a[1] - min_y),
        (dy, max_y - a[1]),
    ];

    for (p, q) in checks {
        if p.abs() < 1e-6 {
            if q < 0.0 {
                return false;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return false;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }

    t0 <= t1
}

#[allow(dead_code)]
pub fn blueprint_clipping_belts(bp: &crate::blueprint::Blueprint) -> Vec<(u64, u64)> {
    let mut hits = Vec::new();
    for belt in &bp.belts {
        for win in belt.points.windows(2) {
            for bld in &bp.buildings {
                if segment_clips_building(win[0], win[1], bld) {
                    hits.push((belt.id, bld.id));
                }
            }
        }
    }
    hits
}

#[allow(dead_code)]
pub fn blueprint_clipping_pipes(bp: &crate::blueprint::Blueprint) -> Vec<(u64, u64)> {
    let mut hits = Vec::new();
    for pipe in &bp.pipes {
        for win in pipe.points.windows(2) {
            for bld in &bp.buildings {
                if segment_clips_building(win[0], win[1], bld) {
                    hits.push((pipe.id, bld.id));
                }
            }
        }
    }
    hits
}

/// Detects perpendicular crossings between distinct belts to highlight bridges on the canvas.
#[allow(dead_code)]
pub fn find_belt_crossings(belts: &[BeltSegment]) -> Vec<[f32; 2]> {
    let paths: Vec<&[[f32; 2]]> = belts.iter().map(|b| b.points.as_slice()).collect();
    find_path_crossings(&paths)
}

/// Detects perpendicular crossings across all belts and pipes together.
pub fn find_conduit_crossings(
    belts: &[BeltSegment],
    pipes: &[crate::blueprint::PipeSegment],
) -> Vec<[f32; 2]> {
    let mut paths: Vec<&[[f32; 2]]> = Vec::with_capacity(belts.len() + pipes.len());
    for b in belts {
        paths.push(b.points.as_slice());
    }
    for p in pipes {
        paths.push(p.points.as_slice());
    }
    find_path_crossings(&paths)
}

fn find_path_crossings(paths: &[&[[f32; 2]]]) -> Vec<[f32; 2]> {
    let mut crossings = Vec::new();
    for i in 0..paths.len() {
        for j in (i + 1)..paths.len() {
            for w1 in paths[i].windows(2) {
                for w2 in paths[j].windows(2) {
                    if let Some(pt) = orthogonal_crossing(w1[0], w1[1], w2[0], w2[1]) {
                        crossings.push(pt);
                    }
                }
            }
        }
    }
    crossings
}

/// Detects collinear overlaps (> 0.3m on the same line) between distinct belts.
#[allow(dead_code)]
pub fn find_collinear_belt_overlaps(belts: &[BeltSegment]) -> Vec<([f32; 2], [f32; 2])> {
    let paths: Vec<&[[f32; 2]]> = belts.iter().map(|b| b.points.as_slice()).collect();
    find_path_collinear_overlaps(&paths)
}

/// Detects collinear overlaps (> 0.3m on the same line) across all belts and pipes together.
pub fn find_conduit_collinear_overlaps(
    belts: &[BeltSegment],
    pipes: &[crate::blueprint::PipeSegment],
) -> Vec<([f32; 2], [f32; 2])> {
    let mut paths: Vec<&[[f32; 2]]> = Vec::with_capacity(belts.len() + pipes.len());
    for b in belts {
        paths.push(b.points.as_slice());
    }
    for p in pipes {
        paths.push(p.points.as_slice());
    }
    find_path_collinear_overlaps(&paths)
}

fn find_path_collinear_overlaps(paths: &[&[[f32; 2]]]) -> Vec<([f32; 2], [f32; 2])> {
    let mut overlaps = Vec::new();
    for i in 0..paths.len() {
        for j in (i + 1)..paths.len() {
            for w1 in paths[i].windows(2) {
                for w2 in paths[j].windows(2) {
                    let a = w1[0];
                    let b = w1[1];
                    let c = w2[0];
                    let d = w2[1];
                    let a_horz = (a[1] - b[1]).abs() < 0.1 && (a[0] - b[0]).abs() > 0.3;
                    let c_horz = (c[1] - d[1]).abs() < 0.1 && (c[0] - d[0]).abs() > 0.3;
                    let a_vert = (a[0] - b[0]).abs() < 0.1 && (a[1] - b[1]).abs() > 0.3;
                    let c_vert = (c[0] - d[0]).abs() < 0.1 && (c[1] - d[1]).abs() > 0.3;

                    if a_horz && c_horz && (a[1] - c[1]).abs() < 0.25 {
                        let lo = a[0].min(b[0]).max(c[0].min(d[0]));
                        let hi = a[0].max(b[0]).min(c[0].max(d[0]));
                        if hi - lo > 0.3 {
                            overlaps.push(([lo, a[1]], [hi, a[1]]));
                        }
                    } else if a_vert && c_vert && (a[0] - c[0]).abs() < 0.25 {
                        let lo = a[1].min(b[1]).max(c[1].min(d[1]));
                        let hi = a[1].max(b[1]).min(c[1].max(d[1]));
                        if hi - lo > 0.3 {
                            overlaps.push(([a[0], lo], [a[0], hi]));
                        }
                    }
                }
            }
        }
    }
    overlaps
}

fn orthogonal_crossing(a0: [f32; 2], a1: [f32; 2], b0: [f32; 2], b1: [f32; 2]) -> Option<[f32; 2]> {
    let a_horz = (a0[1] - a1[1]).abs() < 0.05 && (a0[0] - a1[0]).abs() > 0.4;
    let a_vert = (a0[0] - a1[0]).abs() < 0.05 && (a0[1] - a1[1]).abs() > 0.4;
    let b_horz = (b0[1] - b1[1]).abs() < 0.05 && (b0[0] - b1[0]).abs() > 0.4;
    let b_vert = (b0[0] - b1[0]).abs() < 0.05 && (b0[1] - b1[1]).abs() > 0.4;

    let (h0, h1, v0, v1) = if a_horz && b_vert {
        (a0, a1, b0, b1)
    } else if a_vert && b_horz {
        (b0, b1, a0, a1)
    } else {
        return None;
    };

    let hx_min = h0[0].min(h1[0]) + 0.25;
    let hx_max = h0[0].max(h1[0]) - 0.25;
    let vy_min = v0[1].min(v1[1]) + 0.25;
    let vy_max = v0[1].max(v1[1]) - 0.25;
    let vx = v0[0];
    let hy = h0[1];

    if vx >= hx_min && vx <= hx_max && hy >= vy_min && hy <= vy_max {
        Some([vx, hy])
    } else {
        None
    }
}

fn is_point_inside_buildings(x: f32, y: f32, buildings: &[PlacedBuilding], pad: f32) -> bool {
    buildings.iter().any(|b| {
        let (x0, y0, x1, y1) = b.bounds();
        x >= x0 - pad && x <= x1 + pad && y >= y0 - pad && y <= y1 + pad
    })
}

fn any_segment_clips_buildings(a: [f32; 2], b: [f32; 2], buildings: &[PlacedBuilding]) -> bool {
    buildings.iter().any(|bld| segment_clips_building(a, b, bld))
}

fn compute_stub(anchor: PortAnchor, buildings: &[PlacedBuilding]) -> [f32; 2] {
    let Some(dir) = anchor.dir else {
        return anchor.pos;
    };
    let len = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
    if len < 0.1 {
        return anchor.pos;
    }
    let dx = dir[0] / len;
    let dy = dir[1] / len;

    // Prefer 2.0m clearance if free; otherwise enforce at least 1.0m straight out of the port.
    let p2 = [anchor.pos[0] + dx * 2.0, anchor.pos[1] + dy * 2.0];
    if !any_segment_clips_buildings(anchor.pos, p2, buildings)
        && !is_point_inside_buildings(p2[0], p2[1], buildings, 0.05)
    {
        return p2;
    }

    [anchor.pos[0] + dx * 1.0, anchor.pos[1] + dy * 1.0]
}

/// Returns integer grid cells (1m and 2m in front of a directed port) to reserve
/// so earlier belts do not trap unconnected machine ports.
pub fn compute_port_stub_cells(anchor: PortAnchor, buildings: &[PlacedBuilding]) -> Vec<(i32, i32)> {
    let Some(dir) = anchor.dir else {
        return Vec::new();
    };
    let len = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
    if len < 0.1 {
        return Vec::new();
    }
    let dx = dir[0] / len;
    let dy = dir[1] / len;
    let mut cells = Vec::with_capacity(2);
    for dist in [1.0_f32, 2.0_f32] {
        let p = [anchor.pos[0] + dx * dist, anchor.pos[1] + dy * dist];
        if !any_segment_clips_buildings(anchor.pos, p, buildings)
            && !is_point_inside_buildings(p[0], p[1], buildings, 0.05)
        {
            cells.push((p[0].round() as i32, p[1].round() as i32));
        }
    }
    cells
}

fn dir_to_idx(dir: [f32; 2]) -> Option<u8> {
    if dir[0].abs() >= dir[1].abs() {
        if dir[0] > 0.1 {
            Some(0) // East (+X)
        } else if dir[0] < -0.1 {
            Some(2) // West (-X)
        } else {
            None
        }
    } else if dir[1] > 0.1 {
        Some(1) // South (+Y)
    } else if dir[1] < -0.1 {
        Some(3) // North (-Y)
    } else {
        None
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct AStarNode {
    f: i32,
    g: i32,
    x: i32,
    y: i32,
    dir: u8,
}

impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .f
            .cmp(&self.f)
            .then_with(|| other.g.cmp(&self.g))
            .then_with(|| self.x.cmp(&other.x))
            .then_with(|| self.y.cmp(&other.y))
    }
}

impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn segment_touches_existing_paths(a: [f32; 2], b: [f32; 2], paths: &[&[[f32; 2]]]) -> bool {
    let a_horz = (a[1] - b[1]).abs() < 0.1;
    let a_vert = (a[0] - b[0]).abs() < 0.1;
    for path in paths {
        for win in path.windows(2) {
            if orthogonal_crossing(a, b, win[0], win[1]).is_some() {
                return true;
            }
            let c = win[0];
            let d = win[1];
            if a_horz && (c[1] - d[1]).abs() < 0.1 && (a[1] - c[1]).abs() < 0.25 {
                let lo = a[0].min(b[0]).max(c[0].min(d[0]));
                let hi = a[0].max(b[0]).min(c[0].max(d[0]));
                if hi - lo > 0.3 {
                    return true;
                }
            } else if a_vert && (c[0] - d[0]).abs() < 0.1 && (a[0] - c[0]).abs() < 0.25 {
                let lo = a[1].min(b[1]).max(c[1].min(d[1]));
                let hi = a[1].max(b[1]).min(c[1].max(d[1]));
                if hi - lo > 0.3 {
                    return true;
                }
            }
        }
    }
    false
}

fn segment_touches_reserved(
    a: [f32; 2],
    b: [f32; 2],
    reserved: &HashSet<(i32, i32)>,
    own_exempt: &HashSet<(i32, i32)>,
) -> bool {
    if reserved.is_empty() {
        return false;
    }
    let a_horz = (a[1] - b[1]).abs() < 0.25;
    let a_vert = (a[0] - b[0]).abs() < 0.25;
    if a_horz {
        let y = a[1].round() as i32;
        let x0 = a[0].min(b[0]).round() as i32;
        let x1 = a[0].max(b[0]).round() as i32;
        for x in x0..=x1 {
            if reserved.contains(&(x, y)) && !own_exempt.contains(&(x, y)) {
                return true;
            }
        }
    } else if a_vert {
        let x = a[0].round() as i32;
        let y0 = a[1].min(b[1]).round() as i32;
        let y1 = a[1].max(b[1]).round() as i32;
        for y in y0..=y1 {
            if reserved.contains(&(x, y)) && !own_exempt.contains(&(x, y)) {
                return true;
            }
        }
    }
    false
}

pub fn route_conduit(
    start: PortAnchor,
    end: PortAnchor,
    buildings: &[PlacedBuilding],
    existing_paths: &[&[[f32; 2]]],
    allow_overlap: bool,
) -> Vec<[f32; 2]> {
    let empty = HashSet::new();
    route_conduit_with_reservations(
        start,
        end,
        buildings,
        existing_paths,
        &empty,
        allow_overlap,
    )
}

#[allow(dead_code)]
pub fn route_belt(
    start: PortAnchor,
    end: PortAnchor,
    buildings: &[PlacedBuilding],
    existing_belts: &[BeltSegment],
    allow_belt_overlap: bool,
) -> Vec<[f32; 2]> {
    let empty = HashSet::new();
    route_belt_with_reservations(
        start,
        end,
        buildings,
        existing_belts,
        &empty,
        allow_belt_overlap,
    )
}

pub fn route_belt_with_reservations(
    start: PortAnchor,
    end: PortAnchor,
    buildings: &[PlacedBuilding],
    existing_belts: &[BeltSegment],
    reserved_cells: &HashSet<(i32, i32)>,
    allow_belt_overlap: bool,
) -> Vec<[f32; 2]> {
    let paths: Vec<&[[f32; 2]]> = existing_belts.iter().map(|b| b.points.as_slice()).collect();
    route_conduit_with_reservations(
        start,
        end,
        buildings,
        &paths,
        reserved_cells,
        allow_belt_overlap,
    )
}

fn any_segment_clips_building_refs(
    a: [f32; 2],
    b: [f32; 2],
    buildings: &[&PlacedBuilding],
) -> bool {
    buildings.iter().any(|bld| segment_clips_building(a, b, bld))
}

fn dir_allows_step(dir: Option<[f32; 2]>, from: [f32; 2], to: [f32; 2], is_end: bool) -> bool {
    let Some(d) = dir else {
        return true;
    };
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.05 {
        return true;
    }
    let u = [dx / len, dy / len];
    let dot = u[0] * d[0] + u[1] * d[1];
    if is_end {
        dot < -0.7
    } else {
        dot > 0.7
    }
}

/// Zero-allocation fast path: tests clean 1-bend (L) and 2-bend (Z) orthogonal paths
/// that have zero building clips, zero conduit touches, and zero reserved-stub conflicts.
#[allow(clippy::too_many_arguments)]
fn try_fast_orthogonal_path(
    start: PortAnchor,
    end: PortAnchor,
    start_stub: [f32; 2],
    end_stub: [f32; 2],
    buildings: &[PlacedBuilding],
    existing_paths: &[&[[f32; 2]]],
    reserved_cells: &HashSet<(i32, i32)>,
    own_exempt: &HashSet<(i32, i32)>,
) -> Option<Vec<[f32; 2]>> {
    let min_x = start_stub[0].min(end_stub[0]) - 2.0;
    let max_x = start_stub[0].max(end_stub[0]) + 2.0;
    let min_y = start_stub[1].min(end_stub[1]) - 2.0;
    let max_y = start_stub[1].max(end_stub[1]) + 2.0;
    let local_blds: Vec<&PlacedBuilding> = buildings
        .iter()
        .filter(|b| {
            let (bx0, by0, bx1, by1) = b.bounds();
            bx1 >= min_x && bx0 <= max_x && by1 >= min_y && by0 <= max_y
        })
        .collect();
    let local_paths: Vec<&[[f32; 2]]> = existing_paths
        .iter()
        .copied()
        .filter(|path| {
            path.windows(2).any(|w| {
                let px0 = w[0][0].min(w[1][0]);
                let px1 = w[0][0].max(w[1][0]);
                let py0 = w[0][1].min(w[1][1]);
                let py1 = w[0][1].max(w[1][1]);
                px1 >= min_x && px0 <= max_x && py1 >= min_y && py0 <= max_y
            })
        })
        .collect();

    let sx = start_stub[0].round();
    let sy = start_stub[1].round();
    let gx = end_stub[0].round();
    let gy = end_stub[1].round();
    let mid_y = ((sy + gy) * 0.5).round();
    let mid_x = ((sx + gx) * 0.5).round();

    let candidates: [(Vec<[f32; 2]>, bool); 4] = [
        (vec![[sx, sy], [sx, gy], [gx, gy]], false),
        (vec![[sx, sy], [gx, sy], [gx, gy]], false),
        (vec![[sx, sy], [sx, mid_y], [gx, mid_y], [gx, gy]], true),
        (vec![[sx, sy], [mid_x, sy], [mid_x, gy], [gx, gy]], true),
    ];

    let mut best: Option<(usize, u8, i32, Vec<[f32; 2]>)> = None;

    for (cand, is_centered_z) in candidates {
        let mut pts = Vec::with_capacity(cand.len() + 2);
        pts.push(start.pos);
        if (start.pos[0] - start_stub[0]).abs() > 0.05 || (start.pos[1] - start_stub[1]).abs() > 0.05
        {
            pts.push(start_stub);
        }
        pts.extend(cand);
        if (end_stub[0] - end.pos[0]).abs() > 0.05 || (end_stub[1] - end.pos[1]).abs() > 0.05 {
            pts.push(end_stub);
        }
        pts.push(end.pos);
        let simp = simplify_orthogonal_path(pts);
        if simp.len() < 2 {
            continue;
        }
        if !dir_allows_step(start.dir, simp[0], simp[1], false) {
            continue;
        }
        let n = simp.len();
        if !dir_allows_step(end.dir, simp[n - 2], simp[n - 1], true) {
            continue;
        }
        // Reject paths with 180-degree hairpins or stubs shorter than 0.95m at directed ports
        let seg_len = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs();
        if start.dir.is_some() && seg_len(simp[0], simp[1]) < 0.95 {
            continue;
        }
        if end.dir.is_some() && seg_len(simp[n - 2], simp[n - 1]) < 0.95 {
            continue;
        }
        let mut has_reversal = false;
        for w in simp.windows(3) {
            let d1 = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
            let d2 = [w[2][0] - w[1][0], w[2][1] - w[1][1]];
            let l1 = (d1[0] * d1[0] + d1[1] * d1[1]).sqrt();
            let l2 = (d2[0] * d2[0] + d2[1] * d2[1]).sqrt();
            if l1 > 0.05 && l2 > 0.05 && (d1[0] * d2[0] + d1[1] * d2[1]) / (l1 * l2) < -0.5 {
                has_reversal = true;
                break;
            }
        }
        if has_reversal {
            continue;
        }
        let mut ok = true;
        let mut total_len = 0.0_f32;
        for win in simp.windows(2) {
            let a = win[0];
            let b = win[1];
            if (a[0] - b[0]).abs() > 0.1 && (a[1] - b[1]).abs() > 0.1 {
                ok = false;
                break;
            }
            total_len += seg_len(a, b);
            if any_segment_clips_building_refs(a, b, &local_blds)
                || segment_touches_existing_paths(a, b, &local_paths)
                || segment_touches_reserved(a, b, reserved_cells, own_exempt)
            {
                ok = false;
                break;
            }
        }
        if ok {
            let bends = simp.len();
            // Prefer centered Z-bend on tie (e.g. symmetric S-bend between parallel rows)
            let tie_pref = if is_centered_z { 0_u8 } else { 1_u8 };
            let len_key = (total_len * 10.0).round() as i32;
            let is_better = match &best {
                None => true,
                Some((bb, bt, bl, _)) => (bends, len_key, tie_pref) < (*bb, *bl, *bt),
            };
            if is_better {
                best = Some((bends, tie_pref, len_key, simp));
            }
        }
    }
    best.map(|(_, _, _, path)| path)
}

const MAX_GRID_CELLS: usize = 200_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum OverlapPolicy {
    /// Forbid touching any existing conduit (0 crossings, 0 collinear overlaps).
    StrictNoTouch,
    /// Allow clean perpendicular crossings (penalized), but strictly forbid collinear stacking.
    NoCollinear,
    /// Allow both crossings and collinear (emergency fallback only).
    Relaxed,
}

#[allow(clippy::too_many_arguments)]
fn run_windowed_route(
    bounds: [i32; 4],
    sx: i32,
    sy: i32,
    gx: i32,
    gy: i32,
    start_dir_idx: u8,
    end_in_dir_idx: u8,
    buildings: &[PlacedBuilding],
    existing_paths: &[&[[f32; 2]]],
    reserved_cells: &HashSet<(i32, i32)>,
    own_exempt: &HashSet<(i32, i32)>,
    policy: OverlapPolicy,
    high_crossing_penalty: bool,
) -> Option<Vec<[f32; 2]>> {
    let bmin_x = bounds[0] as f32 - 4.0;
    let bmax_x = bounds[1] as f32 + 4.0;
    let bmin_y = bounds[2] as f32 - 4.0;
    let bmax_y = bounds[3] as f32 + 4.0;

    let local_buildings: Vec<&PlacedBuilding> = buildings
        .iter()
        .filter(|b| {
            let (bx0, by0, bx1, by1) = b.bounds();
            bx1 >= bmin_x && bx0 <= bmax_x && by1 >= bmin_y && by0 <= bmax_y
        })
        .collect();

    let grid = FlatGrid::new(
        bounds,
        &local_buildings,
        existing_paths,
        reserved_cells,
        own_exempt,
    );
    run_astar(
        &grid,
        sx,
        sy,
        gx,
        gy,
        start_dir_idx,
        end_in_dir_idx,
        &local_buildings,
        policy,
        high_crossing_penalty,
    )
}

/// Routes an orthogonal belt or pipe between `start` and `end`, avoiding machine clipping,
/// preserving reserved port stubs, and enforcing >= 1m straight stubs at ports.
/// When `allow_overlap` is false, avoids crossing or overlapping existing conduits
/// unless topologically impossible in 2D.
pub fn route_conduit_with_reservations(
    start: PortAnchor,
    end: PortAnchor,
    buildings: &[PlacedBuilding],
    existing_paths: &[&[[f32; 2]]],
    reserved_cells: &HashSet<(i32, i32)>,
    allow_overlap: bool,
) -> Vec<[f32; 2]> {
    let start_stub = compute_stub(start, buildings);
    let end_stub = compute_stub(end, buildings);

    let sx = start_stub[0].round() as i32;
    let sy = start_stub[1].round() as i32;
    let gx = end_stub[0].round() as i32;
    let gy = end_stub[1].round() as i32;

    let mut own_exempt = HashSet::new();
    for c in compute_port_stub_cells(start, buildings) {
        own_exempt.insert(c);
    }
    for c in compute_port_stub_cells(end, buildings) {
        own_exempt.insert(c);
    }
    own_exempt.insert((sx, sy));
    own_exempt.insert((gx, gy));

    if (start.pos[0] - end.pos[0]).abs() < 0.1 || (start.pos[1] - end.pos[1]).abs() < 0.1 {
        let dx = end.pos[0] - start.pos[0];
        let dy = end.pos[1] - start.pos[1];
        let dist = (dx * dx + dy * dy).sqrt();
        if dist >= 0.5 {
            let u = [dx / dist, dy / dist];
            let start_ok = start
                .dir
                .map_or(true, |sd| sd[0] * u[0] + sd[1] * u[1] > 0.7);
            let end_ok = end
                .dir
                .map_or(true, |ed| ed[0] * -u[0] + ed[1] * -u[1] > 0.7);
            if start_ok
                && end_ok
                && !any_segment_clips_buildings(start.pos, end.pos, buildings)
                && !segment_touches_existing_paths(start.pos, end.pos, existing_paths)
                && !segment_touches_reserved(start.pos, end.pos, reserved_cells, &own_exempt)
            {
                return vec![start.pos, end.pos];
            }
        }
    }

    if let Some(fast) = try_fast_orthogonal_path(
        start,
        end,
        start_stub,
        end_stub,
        buildings,
        existing_paths,
        reserved_cells,
        &own_exempt,
    ) {
        return fast;
    }

    let start_dir_idx = start.dir.and_then(dir_to_idx).unwrap_or(4);
    let end_in_dir_idx = end
        .dir
        .and_then(|d| dir_to_idx([-d[0], -d[1]]))
        .unwrap_or(4);

    let local_pad = if allow_overlap { 20 } else { 44 };
    let local_bounds = [
        sx.min(gx) - local_pad,
        sx.max(gx) + local_pad,
        sy.min(gy) - local_pad,
        sy.max(gy) + local_pad,
    ];
    let mid_pad = 110;
    let mid_bounds = [
        sx.min(gx) - mid_pad,
        sx.max(gx) + mid_pad,
        sy.min(gy) - mid_pad,
        sy.max(gy) + mid_pad,
    ];

    let full_bounds = || {
        let mut min_x = sx.min(gx);
        let mut max_x = sx.max(gx);
        let mut min_y = sy.min(gy);
        let mut max_y = sy.max(gy);
        for b in buildings {
            let (bx0, by0, bx1, by1) = b.bounds();
            min_x = min_x.min(bx0.floor() as i32);
            max_x = max_x.max(bx1.ceil() as i32);
            min_y = min_y.min(by0.floor() as i32);
            max_y = max_y.max(by1.ceil() as i32);
        }
        if !allow_overlap {
            for path in existing_paths {
                for p in *path {
                    min_x = min_x.min(p[0].floor() as i32);
                    max_x = max_x.max(p[0].ceil() as i32);
                    min_y = min_y.min(p[1].floor() as i32);
                    max_y = max_y.max(p[1].ceil() as i32);
                }
            }
        }
        let pad = if allow_overlap { 14 } else { 36 };
        [min_x - pad, max_x + pad, min_y - pad, max_y + pad]
    };

    let route_pass = |bounds: [i32; 4], policy: OverlapPolicy, high_pen: bool| {
        run_windowed_route(
            bounds,
            sx,
            sy,
            gx,
            gy,
            start_dir_idx,
            end_in_dir_idx,
            buildings,
            existing_paths,
            reserved_cells,
            &own_exempt,
            policy,
            high_pen,
        )
    };

    let grid_path = if allow_overlap {
        route_pass(local_bounds, OverlapPolicy::NoCollinear, false)
            .or_else(|| route_pass(mid_bounds, OverlapPolicy::NoCollinear, false))
            .or_else(|| route_pass(local_bounds, OverlapPolicy::Relaxed, false))
            .or_else(|| {
                let fb = full_bounds();
                route_pass(fb, OverlapPolicy::NoCollinear, false)
                    .or_else(|| route_pass(fb, OverlapPolicy::Relaxed, false))
            })
    } else {
        route_pass(local_bounds, OverlapPolicy::StrictNoTouch, true)
            .or_else(|| route_pass(mid_bounds, OverlapPolicy::StrictNoTouch, true))
            .or_else(|| route_pass(local_bounds, OverlapPolicy::NoCollinear, true))
            .or_else(|| route_pass(mid_bounds, OverlapPolicy::NoCollinear, true))
            .or_else(|| {
                let fb = full_bounds();
                route_pass(fb, OverlapPolicy::StrictNoTouch, true)
                    .or_else(|| route_pass(fb, OverlapPolicy::NoCollinear, true))
                    .or_else(|| route_pass(local_bounds, OverlapPolicy::Relaxed, true))
                    .or_else(|| route_pass(fb, OverlapPolicy::Relaxed, true))
            })
    };

    let mut raw_points: Vec<[f32; 2]> = Vec::new();
    raw_points.push(start.pos);
    if (start.pos[0] - start_stub[0]).abs() > 0.05 || (start.pos[1] - start_stub[1]).abs() > 0.05 {
        raw_points.push(start_stub);
    }

    if let Some(grid_path) = grid_path {
        if let Some(&first_g) = grid_path.first() {
            if (start_stub[0] - first_g[0]).abs() > 0.05 && (start_stub[1] - first_g[1]).abs() > 0.05 {
                let c1 = [first_g[0], start_stub[1]];
                let c2 = [start_stub[0], first_g[1]];
                if !any_segment_clips_buildings(start_stub, c1, buildings)
                    && !any_segment_clips_buildings(c1, first_g, buildings)
                {
                    raw_points.push(c1);
                } else {
                    raw_points.push(c2);
                }
            }
        }
        raw_points.extend(grid_path);
        if let Some(&last_g) = raw_points.last() {
            if (last_g[0] - end_stub[0]).abs() > 0.05 && (last_g[1] - end_stub[1]).abs() > 0.05 {
                let c1 = [end_stub[0], last_g[1]];
                let c2 = [last_g[0], end_stub[1]];
                if !any_segment_clips_buildings(last_g, c1, buildings)
                    && !any_segment_clips_buildings(c1, end_stub, buildings)
                {
                    raw_points.push(c1);
                } else {
                    raw_points.push(c2);
                }
            }
        }
    } else {
        // Emergency fallback: route around the factory's outer X perimeter so we never clip buildings.
        let mut min_bx = start_stub[0].min(end_stub[0]);
        let mut max_bx = start_stub[0].max(end_stub[0]);
        for b in buildings {
            let (bx0, _, bx1, _) = b.bounds();
            min_bx = min_bx.min(bx0);
            max_bx = max_bx.max(bx1);
        }
        let left_x = (min_bx - 6.0).floor();
        let right_x = (max_bx + 6.0).ceil();
        let left_cost = (start_stub[0] - left_x).abs() + (end_stub[0] - left_x).abs();
        let right_cost = (start_stub[0] - right_x).abs() + (end_stub[0] - right_x).abs();
        let side_x = if left_cost <= right_cost {
            left_x
        } else {
            right_x
        };
        raw_points.push([side_x, start_stub[1]]);
        raw_points.push([side_x, end_stub[1]]);
    }

    if (end_stub[0] - end.pos[0]).abs() > 0.05 || (end_stub[1] - end.pos[1]).abs() > 0.05 {
        raw_points.push(end_stub);
    }
    raw_points.push(end.pos);

    simplify_orthogonal_path(raw_points)
}

struct FlatGrid {
    min_x: i32,
    min_y: i32,
    step: i32,
    width: usize,
    height: usize,
    /// Bit 1 = inside building, Bit 2 = reserved other port stub, Bit 4 = near building wall
    cell_flags: Vec<u8>,
    /// Bit 1 = horizontal belt, Bit 2 = vertical belt
    belt_occ: Vec<u8>,
}

impl FlatGrid {
    fn new(
        bounds: [i32; 4],
        buildings: &[&PlacedBuilding],
        existing_paths: &[&[[f32; 2]]],
        reserved_cells: &HashSet<(i32, i32)>,
        own_exempt: &HashSet<(i32, i32)>,
    ) -> Self {
        let [min_x, max_x, min_y, max_y] = bounds;
        let span_x = (max_x - min_x).max(1) as u64 + 1;
        let span_y = (max_y - min_y).max(1) as u64 + 1;
        let raw_cells = span_x.saturating_mul(span_y);
        let mut step = 1_i32;
        if raw_cells > MAX_GRID_CELLS as u64 {
            let ratio = (raw_cells as f64 / MAX_GRID_CELLS as f64).sqrt().ceil() as i32;
            step = ratio.max(2);
        }

        let width = ((max_x - min_x).max(0) / step) as usize + 2;
        let height = ((max_y - min_y).max(0) / step) as usize + 2;
        let len = width * height;
        let mut cell_flags = vec![0u8; len];
        let mut belt_occ = vec![0u8; len];

        let world_to_gx_lo = |wx: i32| -> usize {
            if wx <= min_x {
                0
            } else {
                (((wx - min_x) / step) as usize).min(width - 1)
            }
        };
        let world_to_gx_hi = |wx: i32| -> usize {
            if wx < min_x {
                0
            } else {
                (((wx - min_x + step - 1) / step) as usize).min(width - 1)
            }
        };
        let world_to_gy_lo = |wy: i32| -> usize {
            if wy <= min_y {
                0
            } else {
                (((wy - min_y) / step) as usize).min(height - 1)
            }
        };
        let world_to_gy_hi = |wy: i32| -> usize {
            if wy < min_y {
                0
            } else {
                (((wy - min_y + step - 1) / step) as usize).min(height - 1)
            }
        };

        for b in buildings {
            let (bx0, by0, bx1, by1) = b.bounds();
            let ix0 = (bx0 - 0.05).ceil() as i32;
            let ix1 = (bx1 + 0.05).floor() as i32;
            let iy0 = (by0 - 0.05).ceil() as i32;
            let iy1 = (by1 + 0.05).floor() as i32;
            if ix1 >= min_x && ix0 <= max_x && iy1 >= min_y && iy0 <= max_y {
                if step == 1 {
                    for y in iy0.max(min_y)..=iy1.min(max_y) {
                        for x in ix0.max(min_x)..=ix1.min(max_x) {
                            let idx = (y - min_y) as usize * width + (x - min_x) as usize;
                            cell_flags[idx] |= 1;
                        }
                    }
                } else {
                    for gy in world_to_gy_lo(iy0)..=world_to_gy_hi(iy1) {
                        let wy = min_y + gy as i32 * step;
                        if wy < iy0 || wy > iy1 {
                            continue;
                        }
                        for gx in world_to_gx_lo(ix0)..=world_to_gx_hi(ix1) {
                            let wx = min_x + gx as i32 * step;
                            if wx >= ix0 && wx <= ix1 {
                                cell_flags[gy * width + gx] |= 1;
                            }
                        }
                    }
                }
            }

            let wall_pad = if step == 1 { 0.9 } else { step as f32 + 0.5 };
            let wx0 = (bx0 - wall_pad).ceil() as i32;
            let wx1 = (bx1 + wall_pad).floor() as i32;
            let wy0 = (by0 - wall_pad).ceil() as i32;
            let wy1 = (by1 + wall_pad).floor() as i32;
            if wx1 >= min_x && wx0 <= max_x && wy1 >= min_y && wy0 <= max_y {
                for gy in world_to_gy_lo(wy0)..=world_to_gy_hi(wy1) {
                    for gx in world_to_gx_lo(wx0)..=world_to_gx_hi(wx1) {
                        cell_flags[gy * width + gx] |= 4;
                    }
                }
            }
        }

        for &(rx, ry) in reserved_cells {
            if own_exempt.contains(&(rx, ry)) {
                continue;
            }
            if rx >= min_x && rx <= max_x && ry >= min_y && ry <= max_y {
                let gx = ((rx - min_x) / step) as usize;
                let gy = ((ry - min_y) / step) as usize;
                if gx < width && gy < height {
                    cell_flags[gy * width + gx] |= 2;
                }
            }
        }

        for path in existing_paths {
            for win in path.windows(2) {
                let a = win[0];
                let b = win[1];
                let horz = (a[1] - b[1]).abs() < 0.25;
                let vert = (a[0] - b[0]).abs() < 0.25;
                if horz {
                    let y = a[1].round() as i32;
                    if y < min_y || y > max_y {
                        continue;
                    }
                    let x0 = a[0].min(b[0]).round() as i32;
                    let x1 = a[0].max(b[0]).round() as i32;
                    if x1 < min_x || x0 > max_x {
                        continue;
                    }
                    for gy in world_to_gy_lo(y)..=world_to_gy_hi(y) {
                        for gx in world_to_gx_lo(x0.max(min_x))..=world_to_gx_hi(x1.min(max_x)) {
                            belt_occ[gy * width + gx] |= 1;
                        }
                    }
                } else if vert {
                    let x = a[0].round() as i32;
                    if x < min_x || x > max_x {
                        continue;
                    }
                    let y0 = a[1].min(b[1]).round() as i32;
                    let y1 = a[1].max(b[1]).round() as i32;
                    if y1 < min_y || y0 > max_y {
                        continue;
                    }
                    for gx in world_to_gx_lo(x)..=world_to_gx_hi(x) {
                        for gy in world_to_gy_lo(y0.max(min_y))..=world_to_gy_hi(y1.min(max_y)) {
                            belt_occ[gy * width + gx] |= 2;
                        }
                    }
                }
            }
        }

        Self {
            min_x,
            min_y,
            step,
            width,
            height,
            cell_flags,
            belt_occ,
        }
    }

    #[inline]
    fn world_to_grid(&self, x: i32, y: i32) -> Option<(usize, usize)> {
        let lx = x - self.min_x;
        let ly = y - self.min_y;
        if lx < 0 || ly < 0 {
            return None;
        }
        let ux = ((lx + self.step / 2) / self.step) as usize;
        let uy = ((ly + self.step / 2) / self.step) as usize;
        if ux >= self.width || uy >= self.height {
            return None;
        }
        Some((ux, uy))
    }

    #[inline]
    fn grid_to_world(&self, gx: usize, gy: usize) -> (i32, i32) {
        (
            self.min_x + gx as i32 * self.step,
            self.min_y + gy as i32 * self.step,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn run_astar(
    grid: &FlatGrid,
    sx: i32,
    sy: i32,
    gx: i32,
    gy: i32,
    start_dir_idx: u8,
    end_in_dir_idx: u8,
    buildings: &[&PlacedBuilding],
    policy: OverlapPolicy,
    high_crossing_penalty: bool,
) -> Option<Vec<[f32; 2]>> {
    let total_states = grid.width.checked_mul(grid.height)?.checked_mul(5)?;
    if total_states > MAX_GRID_CELLS * 8 {
        return None;
    }
    let mut dist = vec![i32::MAX; total_states];
    let mut parent = vec![u32::MAX; total_states];

    let (sgx, sgy) = grid.world_to_grid(sx, sy)?;
    let (ggx, ggy) = grid.world_to_grid(gx, gy)?;
    let s_cell = sgy * grid.width + sgx;
    let s_state = s_cell * 5 + (start_dir_idx as usize);
    dist[s_state] = 0;

    let h_weight = if grid.step > 1 {
        16
    } else if policy == OverlapPolicy::StrictNoTouch || high_crossing_penalty {
        11
    } else {
        10
    };
    let mut open = BinaryHeap::new();
    let h0 = ((sgx as i32 - ggx as i32).abs() + (sgy as i32 - ggy as i32).abs()) * h_weight;
    open.push(AStarNode {
        f: h0,
        g: 0,
        x: sgx as i32,
        y: sgy as i32,
        dir: start_dir_idx,
    });

    const DIRS: [(i32, i32, u8); 4] = [
        (1, 0, 0),  // East
        (0, 1, 1),  // South
        (-1, 0, 2), // West
        (0, -1, 3), // North
    ];

    let mut goal_state: Option<usize> = None;
    let mut iterations = 0usize;
    let max_iterations = if grid.step > 1 {
        260_000
    } else if policy == OverlapPolicy::StrictNoTouch {
        180_000
    } else {
        120_000
    };

    while let Some(cur) = open.pop() {
        iterations += 1;
        if iterations > max_iterations {
            break;
        }
        let cur_gx = cur.x as usize;
        let cur_gy = cur.y as usize;
        let cur_cell = cur_gy * grid.width + cur_gx;
        let cur_state = cur_cell * 5 + (cur.dir as usize);
        if cur.g > dist[cur_state] {
            continue;
        }
        if cur_gx == ggx && cur_gy == ggy {
            goal_state = Some(cur_state);
            break;
        }
        let (cur_wx, cur_wy) = grid.grid_to_world(cur_gx, cur_gy);

        for (dx, dy, ndir) in DIRS {
            if cur.dir < 4 && ((cur.dir + 2) % 4) == ndir {
                continue;
            }
            let ngx_i = cur.x + dx;
            let ngy_i = cur.y + dy;
            if ngx_i < 0
                || ngy_i < 0
                || ngx_i as usize >= grid.width
                || ngy_i as usize >= grid.height
            {
                continue;
            }
            let ngx = ngx_i as usize;
            let ngy = ngy_i as usize;
            let ncell = ngy * grid.width + ngx;

            let is_goal = ngx == ggx && ngy == ggy;
            let flags = grid.cell_flags[ncell];
            if !is_goal && (flags & 1) != 0 {
                continue;
            }
            if !is_goal && (flags & 2) != 0 {
                continue;
            }
            if (flags & 4) != 0 {
                let (nwx, nwy) = grid.grid_to_world(ngx, ngy);
                if any_segment_clips_building_refs(
                    [cur_wx as f32, cur_wy as f32],
                    [nwx as f32, nwy as f32],
                    buildings,
                ) {
                    continue;
                }
            }

            let occ = grid.belt_occ[ncell];
            let cur_occ = grid.belt_occ[cur_cell];
            let moving_horz = ndir == 0 || ndir == 2;
            match policy {
                OverlapPolicy::StrictNoTouch => {
                    if !is_goal && occ != 0 {
                        continue;
                    }
                }
                OverlapPolicy::NoCollinear => {
                    let hits_collinear = if moving_horz {
                        (occ & 1) != 0
                    } else {
                        (occ & 2) != 0
                    };
                    if !is_goal && hits_collinear {
                        continue;
                    }
                    let cur_collinear = if moving_horz {
                        (cur_occ & 1) != 0
                    } else {
                        (cur_occ & 2) != 0
                    };
                    if hits_collinear && cur_collinear {
                        continue;
                    }
                    // Do not turn 90° directly on top of an existing conduit
                    if cur_cell != s_cell && cur_occ != 0 && cur.dir < 4 && cur.dir != ndir {
                        continue;
                    }
                }
                OverlapPolicy::Relaxed => {}
            }

            let mut step_cost = 10_i32;
            if cur.dir != 4 && cur.dir != ndir {
                step_cost += 12;
            }
            if is_goal && end_in_dir_idx < 4 && ndir != end_in_dir_idx {
                step_cost += 12;
            }

            if occ != 0 {
                let (col_pen, cross_pen) = if high_crossing_penalty {
                    (1200, 180)
                } else {
                    (95, 45)
                };
                if moving_horz {
                    if (occ & 1) != 0 {
                        step_cost += col_pen;
                    }
                    if (occ & 2) != 0 {
                        step_cost += cross_pen;
                    }
                } else {
                    if (occ & 2) != 0 {
                        step_cost += col_pen;
                    }
                    if (occ & 1) != 0 {
                        step_cost += cross_pen;
                    }
                }
            }

            if !is_goal && (flags & 4) != 0 {
                step_cost += 2;
            }

            let ng = cur.g + step_cost;
            let nstate = ncell * 5 + (ndir as usize);
            if ng < dist[nstate] {
                dist[nstate] = ng;
                parent[nstate] = cur_state as u32;
                let h = ((ngx_i - ggx as i32).abs() + (ngy_i - ggy as i32).abs()) * h_weight;
                open.push(AStarNode {
                    f: ng + h,
                    g: ng,
                    x: ngx_i,
                    y: ngy_i,
                    dir: ndir,
                });
            }
        }
    }

    let mut state = goal_state?;
    let mut grid_path = Vec::new();
    loop {
        let cell = state / 5;
        let lx = cell % grid.width;
        let ly = cell / grid.width;
        let (wx, wy) = grid.grid_to_world(lx, ly);
        grid_path.push([wx as f32, wy as f32]);
        let p = parent[state];
        if p == u32::MAX {
            break;
        }
        state = p as usize;
    }
    grid_path.reverse();
    Some(grid_path)
}

pub fn simplify_orthogonal_path(pts: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    let mut dedup: Vec<[f32; 2]> = Vec::with_capacity(pts.len());
    for p in pts {
        if let Some(&last) = dedup.last() {
            if (last[0] - p[0]).abs() < 0.05 && (last[1] - p[1]).abs() < 0.05 {
                continue;
            }
        }
        dedup.push(p);
    }
    if dedup.len() <= 2 {
        return dedup;
    }

    let mut out: Vec<[f32; 2]> = Vec::with_capacity(dedup.len());
    out.push(dedup[0]);
    for i in 1..(dedup.len() - 1) {
        let a = *out.last().unwrap();
        let b = dedup[i];
        let c = dedup[i + 1];
        let colinear_x = (a[0] - b[0]).abs() < 0.05 && (b[0] - c[0]).abs() < 0.05;
        let colinear_y = (a[1] - b[1]).abs() < 0.05 && (b[1] - c[1]).abs() < 0.05;
        if colinear_x || colinear_y {
            continue;
        }
        out.push(b);
    }
    out.push(*dedup.last().unwrap());
    out
}

/// Wokwi-style interactive segment slide: moves an orthogonal segment along its perpendicular
/// axis to `target_pos` while preserving endpoints (`points[0]` and `points.last()`) and
/// keeping every segment strictly orthogonal.
pub fn slide_belt_segment(
    points: &[[f32; 2]],
    seg_idx: usize,
    target_pos: [f32; 2],
) -> Vec<[f32; 2]> {
    if seg_idx + 1 >= points.len() {
        return points.to_vec();
    }
    let p0 = points[seg_idx];
    let p1 = points[seg_idx + 1];
    let is_horz = (p0[1] - p1[1]).abs() <= (p0[0] - p1[0]).abs();
    let val = if is_horz { target_pos[1] } else { target_pos[0] };
    let old_val = if is_horz { p0[1] } else { p0[0] };
    if (val - old_val).abs() < 0.01 {
        return points.to_vec();
    }

    let moved = |p: [f32; 2]| -> [f32; 2] {
        if is_horz {
            [p[0], val]
        } else {
            [val, p[1]]
        }
    };

    let mut out = Vec::with_capacity(points.len() + 2);
    let prev_perp = seg_idx > 0
        && if is_horz {
            (points[seg_idx - 1][0] - p0[0]).abs() < 0.05
        } else {
            (points[seg_idx - 1][1] - p0[1]).abs() < 0.05
        };
    if prev_perp {
        out.extend_from_slice(&points[..seg_idx]);
        out.push(moved(p0));
    } else {
        out.extend_from_slice(&points[..=seg_idx]);
        out.push(moved(p0));
    }

    let end_idx = seg_idx + 1;
    let next_perp = end_idx + 1 < points.len()
        && if is_horz {
            (points[end_idx + 1][0] - p1[0]).abs() < 0.05
        } else {
            (points[end_idx + 1][1] - p1[1]).abs() < 0.05
        };
    if next_perp {
        out.push(moved(p1));
        out.extend_from_slice(&points[(end_idx + 1)..]);
    } else {
        out.push(moved(p1));
        out.extend_from_slice(&points[end_idx..]);
    }

    simplify_orthogonal_path(out)
}

/// Wokwi-style segment split (double-click): inserts an orthogonal step/bend into `seg_idx`
/// around `pos` while keeping endpoints fixed and every segment orthogonal.
pub fn split_belt_segment(points: &[[f32; 2]], seg_idx: usize, pos: [f32; 2]) -> Vec<[f32; 2]> {
    if seg_idx + 1 >= points.len() {
        return points.to_vec();
    }
    let p0 = points[seg_idx];
    let p1 = points[seg_idx + 1];
    let is_horz = (p0[1] - p1[1]).abs() <= (p0[0] - p1[0]).abs();
    let len = if is_horz {
        (p1[0] - p0[0]).abs()
    } else {
        (p1[1] - p0[1]).abs()
    };
    if len < 1.2 {
        return points.to_vec();
    }

    let mut out = Vec::with_capacity(points.len() + 3);
    if is_horz {
        let lo = p0[0].min(p1[0]);
        let hi = p0[0].max(p1[0]);
        let sx = pos[0].clamp(lo + 0.5, hi - 0.5);
        let step = if pos[1] < p0[1] - 0.05 { -2.0 } else { 2.0 };
        let next_perp = seg_idx + 2 < points.len()
            && (points[seg_idx + 2][0] - p1[0]).abs() < 0.05;
        let prev_perp = seg_idx > 0 && (points[seg_idx - 1][0] - p0[0]).abs() < 0.05;

        if next_perp {
            out.extend_from_slice(&points[..=seg_idx]);
            out.push([sx, p0[1]]);
            out.push([sx, p0[1] + step]);
            out.push([p1[0], p0[1] + step]);
            out.extend_from_slice(&points[(seg_idx + 2)..]);
        } else if prev_perp {
            out.extend_from_slice(&points[..seg_idx]);
            out.push([p0[0], p0[1] + step]);
            out.push([sx, p0[1] + step]);
            out.push([sx, p1[1]]);
            out.extend_from_slice(&points[(seg_idx + 1)..]);
        } else {
            out.extend_from_slice(&points[..=seg_idx]);
            out.push([sx, p0[1]]);
            out.push([sx, p0[1] + step]);
            out.push([p1[0], p0[1] + step]);
            out.extend_from_slice(&points[(seg_idx + 1)..]);
        }
    } else {
        let lo = p0[1].min(p1[1]);
        let hi = p0[1].max(p1[1]);
        let sy = pos[1].clamp(lo + 0.5, hi - 0.5);
        let step = if pos[0] < p0[0] - 0.05 { -2.0 } else { 2.0 };
        let next_perp = seg_idx + 2 < points.len()
            && (points[seg_idx + 2][1] - p1[1]).abs() < 0.05;
        let prev_perp = seg_idx > 0 && (points[seg_idx - 1][1] - p0[1]).abs() < 0.05;

        if next_perp {
            out.extend_from_slice(&points[..=seg_idx]);
            out.push([p0[0], sy]);
            out.push([p0[0] + step, sy]);
            out.push([p0[0] + step, p1[1]]);
            out.extend_from_slice(&points[(seg_idx + 2)..]);
        } else if prev_perp {
            out.extend_from_slice(&points[..seg_idx]);
            out.push([p0[0] + step, p0[1]]);
            out.push([p0[0] + step, sy]);
            out.push([p1[0], sy]);
            out.extend_from_slice(&points[(seg_idx + 1)..]);
        } else {
            out.extend_from_slice(&points[..=seg_idx]);
            out.push([p0[0], sy]);
            out.push([p0[0] + step, sy]);
            out.push([p0[0] + step, p1[1]]);
            out.extend_from_slice(&points[(seg_idx + 1)..]);
        }
    }

    simplify_orthogonal_path(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint::Rotation;
    use crate::game_data::{BeltTier, BuildingKind};

    fn make_building(id: u64, kind: BuildingKind, x: f32, y: f32) -> PlacedBuilding {
        PlacedBuilding {
            id,
            kind,
            x,
            y,
            rotation: Rotation::Deg0,
            recipe: None,
            clock_pct: 100.0,
            node_purity: None,
        }
    }

    #[test]
    fn test_port_exits_forward_at_least_1m_before_turning() {
        let b1 = make_building(1, BuildingKind::Constructor, 10.0, 10.0);
        let start = PortAnchor::directed([10.0, 15.0], [0.0, 1.0]);
        let end = PortAnchor::free([22.0, 12.0]);

        let pts = route_belt(start, end, &[b1.clone()], &[], true);
        assert!(pts.len() >= 3);
        assert!((pts[1][0] - pts[0][0]).abs() < 0.05);
        assert!(pts[1][1] - pts[0][1] >= 1.0 - 0.01);
        for win in pts.windows(2) {
            assert!(!segment_clips_building(win[0], win[1], &b1));
        }
    }

    #[test]
    fn test_router_avoids_obstacle_machine() {
        let blocker = make_building(1, BuildingKind::Constructor, 20.0, 20.0);
        let start = PortAnchor::directed([20.0, 6.0], [0.0, 1.0]);
        let end = PortAnchor::directed([20.0, 34.0], [0.0, -1.0]);

        let pts = route_belt(start, end, &[blocker.clone()], &[], true);
        for win in pts.windows(2) {
            assert!(
                !segment_clips_building(win[0], win[1], &blocker),
                "Belt must not clip blocker machine: {:?}",
                pts
            );
        }
    }

    #[test]
    fn test_router_avoids_belt_overlap_when_detour_is_short() {
        let existing = BeltSegment {
            id: 99,
            tier: BeltTier::Mk1,
            points: vec![[10.0, 10.0], [10.0, 20.0]],
            from_building: None,
            from_port_idx: None,
            to_building: None,
            to_port_idx: None,
            rate_per_min: None,
            item: None,
        };
        let pts = route_belt(
            PortAnchor::free([10.0, 8.0]),
            PortAnchor::free([10.0, 22.0]),
            &[],
            &[existing],
            true,
        );
        let uses_side_lane = pts.iter().any(|p| (p[0] - 10.0).abs() > 0.5);
        assert!(uses_side_lane, "Should use parallel lane: {:?}", pts);
    }

    #[test]
    fn test_no_belt_overlap_forces_detour_around_long_belt() {
        let existing = BeltSegment {
            id: 99,
            tier: BeltTier::Mk1,
            points: vec![[-10.0, 15.0], [10.0, 15.0]],
            from_building: None,
            from_port_idx: None,
            to_building: None,
            to_port_idx: None,
            rate_per_min: None,
            item: None,
        };

        let pts_allow = route_belt(
            PortAnchor::free([0.0, 10.0]),
            PortAnchor::free([0.0, 20.0]),
            &[],
            std::slice::from_ref(&existing),
            true,
        );
        let b_allow = BeltSegment {
            id: 1,
            tier: BeltTier::Mk1,
            points: pts_allow,
            from_building: None,
            from_port_idx: None,
            to_building: None,
            to_port_idx: None,
            rate_per_min: None,
            item: None,
        };
        assert!(
            !find_belt_crossings(&[existing.clone(), b_allow]).is_empty(),
            "Compact mode should cross long horizontal belt"
        );

        let pts_strict = route_belt(
            PortAnchor::free([0.0, 10.0]),
            PortAnchor::free([0.0, 20.0]),
            &[],
            std::slice::from_ref(&existing),
            false,
        );
        let b_strict = BeltSegment {
            id: 2,
            tier: BeltTier::Mk1,
            points: pts_strict.clone(),
            from_building: None,
            from_port_idx: None,
            to_building: None,
            to_port_idx: None,
            rate_per_min: None,
            item: None,
        };
        assert!(
            find_belt_crossings(&[existing, b_strict]).is_empty(),
            "Strict no-overlap mode should route around long belt without crossing: {:?}",
            pts_strict
        );
    }

    #[test]
    fn test_reserved_port_stubs_prevent_blocking_other_ports() {
        let b_other = make_building(1, BuildingKind::Constructor, 10.0, 15.0);
        // Reserve 1m and 2m north of b_other's input port at (10, 10) facing North (0, -1)
        let other_port = PortAnchor::directed([10.0, 10.0], [0.0, -1.0]);
        let mut reserved = HashSet::new();
        for c in compute_port_stub_cells(other_port, std::slice::from_ref(&b_other)) {
            reserved.insert(c);
        }

        let pts = route_belt_with_reservations(
            PortAnchor::free([4.0, 9.0]),
            PortAnchor::free([16.0, 9.0]),
            &[b_other],
            &[],
            &reserved,
            false,
        );

        let b_new = BeltSegment {
            id: 2,
            tier: BeltTier::Mk1,
            points: pts.clone(),
            from_building: None,
            from_port_idx: None,
            to_building: None,
            to_port_idx: None,
            rate_per_min: None,
            item: None,
        };
        // Route must not pass through (10, 9) or (10, 8)
        let touches_stub = segment_touches_reserved([4.0, 9.0], [16.0, 9.0], &reserved, &HashSet::new());
        assert!(touches_stub);
        let grid_hit = b_new.points.windows(2).any(|w| {
            segment_touches_reserved(w[0], w[1], &reserved, &HashSet::new())
        });
        assert!(!grid_hit, "Belt must route around reserved port stub: {:?}", pts);
    }

    fn assert_orthogonal(pts: &[[f32; 2]]) {
        for w in pts.windows(2) {
            let dx = (w[0][0] - w[1][0]).abs();
            let dy = (w[0][1] - w[1][1]).abs();
            assert!(
                dx < 0.05 || dy < 0.05,
                "Non-orthogonal segment {:?} -> {:?} in {:?}",
                w[0],
                w[1],
                pts
            );
        }
    }

    #[test]
    fn test_wokwi_slide_segment_preserves_ports_and_orthogonality() {
        let initial = vec![[0.0, 0.0], [0.0, 6.0], [12.0, 6.0], [12.0, 14.0]];
        let slid = slide_belt_segment(&initial, 1, [6.0, 10.0]);
        assert_eq!(slid.first().copied(), Some([0.0, 0.0]));
        assert_eq!(slid.last().copied(), Some([12.0, 14.0]));
        assert_orthogonal(&slid);
        assert!(
            slid.iter().any(|p| (p[1] - 10.0).abs() < 0.05),
            "Middle segment should slide to y=10: {:?}",
            slid
        );

        // Sliding an end segment on a 2-point line adds perpendicular doglegs while keeping endpoints fixed
        let straight = vec![[0.0, 0.0], [10.0, 0.0]];
        let dogleg = slide_belt_segment(&straight, 0, [5.0, 4.0]);
        assert_eq!(dogleg.first().copied(), Some([0.0, 0.0]));
        assert_eq!(dogleg.last().copied(), Some([10.0, 0.0]));
        assert_orthogonal(&dogleg);
        assert_eq!(dogleg.len(), 4);
    }

    #[test]
    fn test_wokwi_split_segment_adds_editable_bend() {
        let initial = vec![[0.0, 0.0], [12.0, 0.0], [12.0, 10.0]];
        let split = split_belt_segment(&initial, 0, [6.0, 0.0]);
        assert_eq!(split.first().copied(), Some([0.0, 0.0]));
        assert_eq!(split.last().copied(), Some([12.0, 10.0]));
        assert_orthogonal(&split);
        assert!(
            split.len() > initial.len(),
            "Splitting should insert editable bends: {:?}",
            split
        );
    }

    #[test]
    fn test_router_giant_span_does_not_oom() {
        // Simulate a massive 10,000m x 2,000m blueprint with a central obstacle
        let buildings = vec![
            PlacedBuilding {
                id: 1,
                kind: BuildingKind::Constructor,
                x: 0.0,
                y: 0.0,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            },
            PlacedBuilding {
                id: 2,
                kind: BuildingKind::Constructor,
                x: 10_000.0,
                y: 2_000.0,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            },
            PlacedBuilding {
                id: 3,
                kind: BuildingKind::Assembler,
                x: 5_000.0,
                y: 1_000.0,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            },
        ];
        let start = PortAnchor::directed([0.0, 5.0], [0.0, 1.0]);
        let end = PortAnchor::directed([10_000.0, 1_995.0], [0.0, -1.0]);
        let pts = route_conduit(start, end, &buildings, &[], false);
        assert!(pts.len() >= 2);
        assert_orthogonal(&pts);
        for win in pts.windows(2) {
            assert!(!any_segment_clips_buildings(win[0], win[1], &buildings));
        }
    }

    #[test]
    fn test_splitter_horizontal_to_machine_north_is_single_clean_bend() {
        // Reproduces Concrete preset (SPL West/East -> Constructor North) and
        // Particle Accelerator manifold (SPL East -> PA North): must be 1 single 90° bend (3 pts),
        // never a 3-bend staircase.
        let buildings = vec![
            PlacedBuilding {
                id: 1,
                kind: BuildingKind::Splitter,
                x: 20.0,
                y: 34.0,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            },
            PlacedBuilding {
                id: 2,
                kind: BuildingKind::Constructor,
                x: 15.0,
                y: 45.0,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            },
            PlacedBuilding {
                id: 3,
                kind: BuildingKind::Constructor,
                x: 25.0,
                y: 45.0,
                rotation: Rotation::Deg0,
                recipe: None,
                clock_pct: 100.0,
                node_purity: None,
            },
        ];

        // West port of SPL -> North port of left Constructor
        let left_pts = route_conduit(
            PortAnchor::directed([18.0, 34.0], [-1.0, 0.0]),
            PortAnchor::directed([15.0, 40.0], [0.0, -1.0]),
            &buildings,
            &[],
            false,
        );
        assert_orthogonal(&left_pts);
        assert_eq!(
            left_pts.len(),
            3,
            "SPL West -> Constructor North must be a clean 1-bend L-path, got {:?}",
            left_pts
        );

        // East port of SPL -> North port of right Constructor
        let right_pts = route_conduit(
            PortAnchor::directed([22.0, 34.0], [1.0, 0.0]),
            PortAnchor::directed([25.0, 40.0], [0.0, -1.0]),
            &buildings,
            &[],
            false,
        );
        assert_orthogonal(&right_pts);
        assert_eq!(
            right_pts.len(),
            3,
            "SPL East -> Constructor North must be a clean 1-bend L-path, got {:?}",
            right_pts
        );
    }
}
