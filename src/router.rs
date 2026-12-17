use crate::blueprint::{BeltSegment, PlacedBuilding};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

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

/// Detects perpendicular crossings between distinct belts to highlight bridges on the canvas.
pub fn find_belt_crossings(belts: &[BeltSegment]) -> Vec<[f32; 2]> {
    let mut crossings = Vec::new();
    for i in 0..belts.len() {
        for j in (i + 1)..belts.len() {
            for w1 in belts[i].points.windows(2) {
                for w2 in belts[j].points.windows(2) {
                    if let Some(pt) = orthogonal_crossing(w1[0], w1[1], w2[0], w2[1]) {
                        crossings.push(pt);
                    }
                }
            }
        }
    }
    crossings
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

fn build_belt_grid_occupancy(belts: &[BeltSegment]) -> HashMap<(i32, i32), u8> {
    let mut map: HashMap<(i32, i32), u8> = HashMap::new();
    for belt in belts {
        for win in belt.points.windows(2) {
            let a = win[0];
            let b = win[1];
            let horz = (a[1] - b[1]).abs() < 0.25;
            let vert = (a[0] - b[0]).abs() < 0.25;
            if horz {
                let y = a[1].round() as i32;
                let x0 = a[0].min(b[0]).round() as i32;
                let x1 = a[0].max(b[0]).round() as i32;
                for x in x0..=x1 {
                    *map.entry((x, y)).or_insert(0) |= 1;
                }
            } else if vert {
                let x = a[0].round() as i32;
                let y0 = a[1].min(b[1]).round() as i32;
                let y1 = a[1].max(b[1]).round() as i32;
                for y in y0..=y1 {
                    *map.entry((x, y)).or_insert(0) |= 2;
                }
            }
        }
    }
    map
}

fn segment_touches_existing_belts(a: [f32; 2], b: [f32; 2], belts: &[BeltSegment]) -> bool {
    let a_horz = (a[1] - b[1]).abs() < 0.1;
    let a_vert = (a[0] - b[0]).abs() < 0.1;
    for belt in belts {
        for win in belt.points.windows(2) {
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

/// Routes an orthogonal belt between `start` and `end`, avoiding machine clipping,
/// enforcing a >= 1m straight stub at ports, and preferring parallel lanes over belt crossings unless much more compact.
pub fn route_belt(
    start: PortAnchor,
    end: PortAnchor,
    buildings: &[PlacedBuilding],
    existing_belts: &[BeltSegment],
) -> Vec<[f32; 2]> {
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
                && !segment_touches_existing_belts(start.pos, end.pos, existing_belts)
            {
                return vec![start.pos, end.pos];
            }
        }
    }

    let start_stub = compute_stub(start, buildings);
    let end_stub = compute_stub(end, buildings);

    let sx = start_stub[0].round() as i32;
    let sy = start_stub[1].round() as i32;
    let gx = end_stub[0].round() as i32;
    let gy = end_stub[1].round() as i32;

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
    min_x -= 14;
    max_x += 14;
    min_y -= 14;
    max_y += 14;

    let belt_occ = build_belt_grid_occupancy(existing_belts);
    let start_dir_idx = start.dir.and_then(dir_to_idx).unwrap_or(4);

    let mut open = BinaryHeap::new();
    let mut dist: HashMap<(i32, i32, u8), i32> = HashMap::new();
    let mut came_from: HashMap<(i32, i32, u8), (i32, i32, u8)> = HashMap::new();

    let h0 = ((sx - gx).abs() + (sy - gy).abs()) * 10;
    open.push(AStarNode {
        f: h0,
        g: 0,
        x: sx,
        y: sy,
        dir: start_dir_idx,
    });
    dist.insert((sx, sy, start_dir_idx), 0);

    const DIRS: [(i32, i32, u8); 4] = [
        (1, 0, 0),  // East
        (0, 1, 1),  // South
        (-1, 0, 2), // West
        (0, -1, 3), // North
    ];

    let mut goal_state: Option<(i32, i32, u8)> = None;
    let mut iterations = 0usize;

    while let Some(cur) = open.pop() {
        iterations += 1;
        if iterations > 45_000 {
            break;
        }
        if cur.x == gx && cur.y == gy {
            goal_state = Some((cur.x, cur.y, cur.dir));
            break;
        }
        if let Some(&best_g) = dist.get(&(cur.x, cur.y, cur.dir)) {
            if cur.g > best_g {
                continue;
            }
        }

        for (dx, dy, ndir) in DIRS {
            if cur.dir < 4 && ((cur.dir + 2) % 4) == ndir {
                continue;
            }
            let nx = cur.x + dx;
            let ny = cur.y + dy;
            if nx < min_x || nx > max_x || ny < min_y || ny > max_y {
                continue;
            }

            let is_goal = nx == gx && ny == gy;
            if !is_goal && is_point_inside_buildings(nx as f32, ny as f32, buildings, 0.05) {
                continue;
            }
            if any_segment_clips_buildings([cur.x as f32, cur.y as f32], [nx as f32, ny as f32], buildings) {
                continue;
            }

            let mut step_cost = 10_i32;
            if cur.dir != 4 && cur.dir != ndir {
                step_cost += 12;
            }

            if let Some(&occ) = belt_occ.get(&(nx, ny)) {
                let moving_horz = ndir == 0 || ndir == 2;
                if moving_horz {
                    if (occ & 1) != 0 {
                        step_cost += 95;
                    }
                    if (occ & 2) != 0 {
                        step_cost += 45;
                    }
                } else {
                    if (occ & 2) != 0 {
                        step_cost += 95;
                    }
                    if (occ & 1) != 0 {
                        step_cost += 45;
                    }
                }
            }

            if !is_goal && is_point_inside_buildings(nx as f32, ny as f32, buildings, 0.9) {
                step_cost += 2;
            }

            let ng = cur.g + step_cost;
            let key = (nx, ny, ndir);
            if dist.get(&key).map_or(true, |&prev| ng < prev) {
                dist.insert(key, ng);
                came_from.insert(key, (cur.x, cur.y, cur.dir));
                let h = ((nx - gx).abs() + (ny - gy).abs()) * 10;
                open.push(AStarNode {
                    f: ng + h,
                    g: ng,
                    x: nx,
                    y: ny,
                    dir: ndir,
                });
            }
        }
    }

    let mut raw_points: Vec<[f32; 2]> = Vec::new();
    raw_points.push(start.pos);
    if (start.pos[0] - start_stub[0]).abs() > 0.05 || (start.pos[1] - start_stub[1]).abs() > 0.05 {
        raw_points.push(start_stub);
    }

    if let Some(mut state) = goal_state {
        let mut grid_path = vec![[state.0 as f32, state.1 as f32]];
        while let Some(&prev) = came_from.get(&state) {
            grid_path.push([prev.0 as f32, prev.1 as f32]);
            state = prev;
        }
        grid_path.reverse();

        if let Some(&first_g) = grid_path.first() {
            if (start_stub[0] - first_g[0]).abs() > 0.05 && (start_stub[1] - first_g[1]).abs() > 0.05 {
                raw_points.push([first_g[0], start_stub[1]]);
            }
        }
        raw_points.extend(grid_path);
        if let Some(&last_g) = raw_points.last() {
            if (last_g[0] - end_stub[0]).abs() > 0.05 && (last_g[1] - end_stub[1]).abs() > 0.05 {
                raw_points.push([end_stub[0], last_g[1]]);
            }
        }
    } else {
        let mid_y = ((start_stub[1] + end_stub[1]) * 0.5).round();
        raw_points.push([start_stub[0], mid_y]);
        raw_points.push([end_stub[0], mid_y]);
    }

    if (end_stub[0] - end.pos[0]).abs() > 0.05 || (end_stub[1] - end.pos[1]).abs() > 0.05 {
        raw_points.push(end_stub);
    }
    raw_points.push(end.pos);

    simplify_orthogonal_path(raw_points)
}

fn simplify_orthogonal_path(pts: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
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

        let pts = route_belt(start, end, &[b1.clone()], &[]);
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

        let pts = route_belt(start, end, &[blocker.clone()], &[]);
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
            to_building: None,
            rate_per_min: None,
            item: None,
        };
        let pts = route_belt(
            PortAnchor::free([10.0, 8.0]),
            PortAnchor::free([10.0, 22.0]),
            &[],
            &[existing],
        );
        let uses_side_lane = pts.iter().any(|p| (p[0] - 10.0).abs() > 0.5);
        assert!(uses_side_lane, "Should use parallel lane: {:?}", pts);
    }
}
