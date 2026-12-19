use crate::blueprint::{
    list_saved_blueprints, load_blueprint, save_blueprint, BeltSegment, Blueprint, BlueprintStats,
    PipeSegment, PlacedBuilding, Rotation, WorldPort,
};
use crate::game_data::{
    default_recipe_for_item, recipe_by_id, recipes_for_building, BeltTier, BuildingKind,
    ItemCategory, ItemId, NodePurity, PipeTier, PortKind, PortMedium, FOUNDATION_SIZE_M,
};
use crate::icons::{IconCache, IconKey};
use crate::optimizer::{
    best_allowed_miner, preset_configs, solve_and_generate, solve_and_generate_with_progress,
    LayoutMode, OptimizationResult, OptimizerConfig, OptimizerProgress,
};
use crate::router::{
    find_conduit_collinear_overlaps, find_conduit_crossings, route_conduit, slide_belt_segment,
    split_belt_segment, PortAnchor,
};
use crate::updater::{
    cleanup_old_update_artifacts, spawn_self_update, spawn_update_check, UpdateCheckResult,
    UpdateInfo, UpdateInstallEvent, CURRENT_VERSION,
};
use eframe::egui::{
    self, Align2, Color32, FontId, Key, PointerButton, Pos2, Rect, Rounding, Sense, Stroke, Vec2,
};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;

enum OptimizerJobEvent {
    Progress(OptimizerProgress),
    Done(Result<OptimizationResult, String>),
}

struct BlueprintAnalysisCache {
    fingerprint: u64,
    stats: BlueprintStats,
    crossings: Vec<[f32; 2]>,
    stacked_count: usize,
    overlaps: HashSet<u64>,
    /// Merged rectangular foundation blocks `(fx0, fy0, fx1, fy1)` for ultra-fast zoomed-out rendering.
    foundation_rects: Vec<(i32, i32, i32, i32)>,
}

fn merge_foundation_rects(foundations: &HashSet<(i32, i32)>) -> Vec<(i32, i32, i32, i32)> {
    if foundations.is_empty() {
        return Vec::new();
    }
    let mut cells: Vec<(i32, i32)> = foundations.iter().map(|&(fx, fy)| (fy, fx)).collect();
    cells.sort_unstable();
    let mut h_runs: Vec<(i32, i32, i32)> = Vec::new();
    for (fy, fx) in cells {
        if let Some(last) = h_runs.last_mut() {
            if last.0 == fy && last.2 + 1 == fx {
                last.2 = fx;
                continue;
            }
        }
        h_runs.push((fy, fx, fx));
    }
    // Sort by (x0, x1, y) to merge identical horizontal spans vertically into rectangles
    h_runs.sort_unstable_by_key(|&(fy, x0, x1)| (x0, x1, fy));
    let mut rects: Vec<(i32, i32, i32, i32)> = Vec::new();
    for (fy, x0, x1) in h_runs {
        if let Some(last) = rects.last_mut() {
            if last.0 == x0 && last.2 == x1 && last.3 + 1 == fy {
                last.3 = fy;
                continue;
            }
        }
        rects.push((x0, fy, x1, fy));
    }
    rects
}

fn blueprint_fingerprint(bp: &Blueprint) -> u64 {
    let mut h = DefaultHasher::new();
    bp.foundations.len().hash(&mut h);
    bp.buildings.len().hash(&mut h);
    bp.belts.len().hash(&mut h);
    bp.pipes.len().hash(&mut h);
    for b in &bp.buildings {
        b.id.hash(&mut h);
        b.kind.hash(&mut h);
        b.x.to_bits().hash(&mut h);
        b.y.to_bits().hash(&mut h);
        b.rotation.hash(&mut h);
        b.recipe.hash(&mut h);
        b.clock_pct.to_bits().hash(&mut h);
        b.node_purity.hash(&mut h);
    }
    for belt in &bp.belts {
        belt.id.hash(&mut h);
        belt.tier.hash(&mut h);
        belt.points.len().hash(&mut h);
        for p in &belt.points {
            p[0].to_bits().hash(&mut h);
            p[1].to_bits().hash(&mut h);
        }
    }
    for pipe in &bp.pipes {
        pipe.id.hash(&mut h);
        pipe.tier.hash(&mut h);
        pipe.points.len().hash(&mut h);
        for p in &pipe.points {
            p[0].to_bits().hash(&mut h);
            p[1].to_bits().hash(&mut h);
        }
    }
    h.finish()
}

impl BlueprintAnalysisCache {
    fn compute(bp: &Blueprint) -> Self {
        let fingerprint = blueprint_fingerprint(bp);
        let stats = bp.compute_stats();
        let crossings = find_conduit_crossings(&bp.belts, &bp.pipes);
        let stacked_count = find_conduit_collinear_overlaps(&bp.belts, &bp.pipes).len();
        let overlaps = bp.find_overlapping_ids();
        let foundation_rects = merge_foundation_rects(&bp.foundations);
        Self {
            fingerprint,
            stats,
            crossings,
            stacked_count,
            overlaps,
            foundation_rects,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolMode {
    Select,
    Foundation,
    Build,
    Belt,
    Pipe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeftTab {
    Build,
    Optimizer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Selection {
    Building(u64),
    Belt(u64),
    Pipe(u64),
}

#[derive(Debug, Clone)]
enum ConduitDragMode {
    SlideSegment {
        id: u64,
        is_pipe: bool,
        orig_points: Vec<[f32; 2]>,
        orig_seg_idx: usize,
    },
    ReconnectEnd {
        id: u64,
        is_pipe: bool,
        is_start: bool,
    },
}

pub struct PlannerApp {
    blueprint: Blueprint,
    tool: ToolMode,
    left_tab: LeftTab,
    snap_m: f32,
    build_kind: BuildingKind,
    build_rotation: Rotation,
    belt_tier: BeltTier,
    belt_draft_anchors: Vec<PortAnchor>,
    belt_draft_from_building: Option<u64>,
    belt_draft_start_port: Option<usize>,

    pipe_tier: PipeTier,
    pipe_draft_anchors: Vec<PortAnchor>,
    pipe_draft_from_building: Option<u64>,
    pipe_draft_start_port: Option<usize>,

    selection: Option<Selection>,
    dragging_building_id: Option<u64>,
    conduit_drag_mode: Option<ConduitDragMode>,
    drag_offset: Vec2,
    hovered_legend_tier: Option<BeltTier>,
    hovered_legend_pipe_tier: Option<PipeTier>,

    // Camera: world center in meters and scale (pixels per meter)
    cam_center: Vec2,
    px_per_m: f32,
    needs_center_on_first_frame: bool,

    // Auto-Optimizer state
    opt_config: OptimizerConfig,
    opt_new_item: ItemId,
    opt_new_rate: f32,
    show_item_picker: bool,
    item_picker_query: String,
    item_picker_category: Option<ItemCategory>,
    item_picker_focus_search: bool,
    last_opt_result: Option<OptimizationResult>,
    opt_job_rx: Option<Receiver<OptimizerJobEvent>>,
    opt_job_cancel: Option<Arc<AtomicBool>>,
    opt_job_progress: Option<OptimizerProgress>,

    // Cached per-blueprint stats/crossings/overlaps (avoids O(N^2) work every frame)
    bp_cache: BlueprintAnalysisCache,

    // Save/load & status bar
    status_msg: Option<(String, bool)>,
    cursor_world_info: String,
    saved_files: Vec<PathBuf>,
    show_load_modal: bool,

    // Update checker & self-updater popup
    update_rx: Option<Receiver<UpdateCheckResult>>,
    update_checking: bool,
    manual_update_check: bool,
    available_update: Option<UpdateInfo>,
    show_update_popup: bool,
    update_install_rx: Option<Receiver<UpdateInstallEvent>>,
    update_install_stage: Option<String>,
    update_install_error: Option<String>,

    // Official game icons (on-demand download + local icons/ cache)
    icon_cache: IconCache,

    // Real-time conveyor & pipe flow simulator
    sim_playing: bool,
    sim_speed: f32,
    sim_time: f64,
}

impl PlannerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_ficsit_theme(&cc.egui_ctx);
        cleanup_old_update_artifacts();
        let opt_config = OptimizerConfig::default();
        let initial_opt = solve_and_generate(&opt_config).ok();
        let blueprint = initial_opt
            .as_ref()
            .map(|r| r.blueprint.clone())
            .unwrap_or_else(Blueprint::new_starter);

        let bp_cache = BlueprintAnalysisCache::compute(&blueprint);
        let update_rx = Some(spawn_update_check(cc.egui_ctx.clone()));

        Self {
            blueprint,
            tool: ToolMode::Select,
            left_tab: LeftTab::Optimizer,
            snap_m: 2.0,
            build_kind: BuildingKind::Constructor,
            build_rotation: Rotation::Deg0,
            belt_tier: BeltTier::Mk1,
            belt_draft_anchors: Vec::new(),
            belt_draft_from_building: None,
            belt_draft_start_port: None,
            pipe_tier: PipeTier::Mk1,
            pipe_draft_anchors: Vec::new(),
            pipe_draft_from_building: None,
            pipe_draft_start_port: None,
            selection: None,
            dragging_building_id: None,
            conduit_drag_mode: None,
            drag_offset: Vec2::ZERO,
            hovered_legend_tier: None,
            hovered_legend_pipe_tier: None,
            cam_center: Vec2::new(16.0, 24.0),
            px_per_m: 14.0,
            needs_center_on_first_frame: true,
            opt_config,
            opt_new_item: ItemId::IronPlate,
            opt_new_rate: 20.0,
            show_item_picker: false,
            item_picker_query: String::new(),
            item_picker_category: None,
            item_picker_focus_search: false,
            last_opt_result: initial_opt,
            opt_job_rx: None,
            opt_job_cancel: None,
            opt_job_progress: None,
            bp_cache,
            status_msg: Some((
                "Ready: starter Limestone -> Concrete blueprint loaded.".to_string(),
                false,
            )),
            cursor_world_info: "Cursor: —".to_string(),
            saved_files: list_saved_blueprints(),
            show_load_modal: false,
            update_rx,
            update_checking: true,
            manual_update_check: false,
            available_update: None,
            show_update_popup: false,
            update_install_rx: None,
            update_install_stage: None,
            update_install_error: None,
            icon_cache: IconCache::new(cc.egui_ctx.clone()),
            sim_playing: true,
            sim_speed: 1.0,
            sim_time: 0.0,
        }
    }

    fn world_to_screen(&self, canvas_rect: Rect, wx: f32, wy: f32) -> Pos2 {
        let c = canvas_rect.center();
        Pos2::new(
            c.x + (wx - self.cam_center.x) * self.px_per_m,
            c.y + (wy - self.cam_center.y) * self.px_per_m,
        )
    }

    fn screen_to_world(&self, canvas_rect: Rect, sp: Pos2) -> Vec2 {
        let c = canvas_rect.center();
        Vec2::new(
            self.cam_center.x + (sp.x - c.x) / self.px_per_m,
            self.cam_center.y + (sp.y - c.y) / self.px_per_m,
        )
    }

    fn snap_val(&self, v: f32) -> f32 {
        (v / self.snap_m).round() * self.snap_m
    }

    fn center_view_on_blueprint(&mut self, canvas_rect: Option<Rect>) {
        if let Some((min_x, min_y, max_x, max_y)) = self.blueprint.bounding_box_m() {
            self.cam_center = Vec2::new((min_x + max_x) * 0.5, (min_y + max_y) * 0.5);
            if let Some(rect) = canvas_rect {
                let bw = (max_x - min_x + 16.0).max(24.0);
                let bh = (max_y - min_y + 16.0).max(24.0);
                let sx = rect.width() / bw;
                let sy = rect.height() / bh;
                self.px_per_m = sx.min(sy).clamp(0.5, 26.0);
            }
        } else {
            self.cam_center = Vec2::new(12.0, 20.0);
            self.px_per_m = 14.0;
        }
    }

    fn find_port_with_index_near(
        &self,
        wx: f32,
        wy: f32,
        medium_filter: Option<PortMedium>,
    ) -> Option<(u64, usize, WorldPort)> {
        let threshold_m = (11.0 / self.px_per_m).clamp(0.75, 2.6);
        let mut best: Option<(f32, u64, usize, WorldPort)> = None;
        for b in &self.blueprint.buildings {
            for (pidx, p) in b.world_ports().into_iter().enumerate() {
                if let Some(m) = medium_filter {
                    if p.medium != m {
                        continue;
                    }
                }
                let d = ((p.x - wx).powi(2) + (p.y - wy).powi(2)).sqrt();
                if d <= threshold_m && best.as_ref().map_or(true, |(bd, _, _, _)| d < *bd) {
                    best = Some((d, b.id, pidx, p));
                }
            }
        }
        best.map(|(_, bid, pidx, port)| (bid, pidx, port))
    }

    fn find_port_near(&self, wx: f32, wy: f32) -> Option<(u64, WorldPort)> {
        self.find_port_with_index_near(wx, wy, None)
            .map(|(bid, _, port)| (bid, port))
    }

    fn snap_to_nearby_anchor(
        &self,
        wx: f32,
        wy: f32,
        medium: PortMedium,
    ) -> (PortAnchor, Option<(u64, usize)>) {
        if let Some((bid, pidx, port)) = self.find_port_with_index_near(wx, wy, Some(medium)) {
            (
                PortAnchor::directed([port.x, port.y], [port.dir_x, port.dir_y]),
                Some((bid, pidx)),
            )
        } else {
            (
                PortAnchor::free([self.snap_val(wx), self.snap_val(wy)]),
                None,
            )
        }
    }

    fn build_belt_polyline(&self, anchors: &[PortAnchor]) -> Vec<[f32; 2]> {
        if anchors.len() < 2 {
            return anchors.iter().map(|a| a.pos).collect();
        }
        let existing_paths: Vec<&[[f32; 2]]> = self
            .blueprint
            .belts
            .iter()
            .map(|b| b.points.as_slice())
            .chain(self.blueprint.pipes.iter().map(|p| p.points.as_slice()))
            .collect();
        let mut combined: Vec<[f32; 2]> = Vec::new();
        for win in anchors.windows(2) {
            let seg = route_conduit(
                win[0],
                win[1],
                &self.blueprint.buildings,
                &existing_paths,
                self.opt_config.allow_belt_overlap,
            );
            for pt in seg {
                if let Some(&last) = combined.last() {
                    if (last[0] - pt[0]).abs() < 0.05 && (last[1] - pt[1]).abs() < 0.05 {
                        continue;
                    }
                }
                combined.push(pt);
            }
        }
        combined
    }

    fn clear_belt_draft(&mut self) {
        self.belt_draft_anchors.clear();
        self.belt_draft_from_building = None;
        self.belt_draft_start_port = None;
        self.pipe_draft_anchors.clear();
        self.pipe_draft_from_building = None;
        self.pipe_draft_start_port = None;
    }

    fn trigger_manual_update_check(&mut self, ctx: &egui::Context) {
        if self.update_checking {
            return;
        }
        self.update_checking = true;
        self.manual_update_check = true;
        self.update_rx = Some(spawn_update_check(ctx.clone()));
        self.status_msg = Some(("Checking GitHub for updates...".to_string(), false));
    }

    fn poll_update_result(&mut self) {
        let Some(rx) = &self.update_rx else {
            return;
        };
        let Ok(result) = rx.try_recv() else {
            return;
        };
        self.update_checking = false;
        self.update_rx = None;
        match result {
            UpdateCheckResult::UpdateAvailable(info) => {
                self.status_msg = Some((
                    format!("New version v{} available!", info.version),
                    false,
                ));
                self.available_update = Some(info);
                self.show_update_popup = true;
            }
            UpdateCheckResult::UpToDate => {
                if self.manual_update_check {
                    self.status_msg = Some((
                        format!("You are on the latest version (v{}).", CURRENT_VERSION),
                        false,
                    ));
                }
            }
            UpdateCheckResult::Failed(err) => {
                if self.manual_update_check {
                    self.status_msg = Some((format!("Update check failed: {err}"), true));
                }
            }
        }
        self.manual_update_check = false;
    }

    fn poll_update_install(&mut self, ctx: &egui::Context) {
        let mut finished = false;
        let mut should_close = false;
        if let Some(rx) = &self.update_install_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    UpdateInstallEvent::Stage(msg) => {
                        self.update_install_stage = Some(msg);
                        self.update_install_error = None;
                    }
                    UpdateInstallEvent::Restarting => {
                        self.update_install_stage = Some("Restarting...".to_string());
                        finished = true;
                        should_close = true;
                    }
                    UpdateInstallEvent::Failed(err) => {
                        self.update_install_stage = None;
                        self.update_install_error = Some(err.clone());
                        self.status_msg = Some((format!("Auto-update failed: {err}"), true));
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.update_install_rx = None;
        }
        if should_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn ensure_blueprint_cache(&mut self) {
        let fp = blueprint_fingerprint(&self.blueprint);
        if fp != self.bp_cache.fingerprint {
            self.bp_cache = BlueprintAnalysisCache::compute(&self.blueprint);
        }
    }

    fn start_optimizer_job(&mut self, cfg: OptimizerConfig, ctx: &egui::Context) {
        if let Some(cancel) = &self.opt_job_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        self.opt_config = cfg.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel::<OptimizerJobEvent>();
        let ctx_bg = ctx.clone();

        self.opt_job_rx = Some(rx);
        self.opt_job_cancel = Some(cancel);
        self.opt_job_progress = Some(OptimizerProgress {
            fraction: 0.02,
            stage: "Starting factory optimizer...".to_string(),
            detail: cfg.name.clone(),
        });

        let spawn_res = thread::Builder::new()
            .name("factory-optimizer".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let res = solve_and_generate_with_progress(&cfg, &cancel_bg, &mut |prog| {
                    let _ = tx.send(OptimizerJobEvent::Progress(prog));
                    ctx_bg.request_repaint();
                });
                let _ = tx.send(OptimizerJobEvent::Done(res));
                ctx_bg.request_repaint();
            });

        if let Err(e) = spawn_res {
            self.opt_job_rx = None;
            self.opt_job_cancel = None;
            self.opt_job_progress = None;
            self.status_msg = Some((format!("Could not start optimizer thread: {e}"), true));
        }
    }

    fn cancel_optimizer_job(&mut self) {
        if let Some(cancel) = &self.opt_job_cancel {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(p) = &mut self.opt_job_progress {
            p.stage = "Cancelling...".to_string();
        }
    }

    fn poll_optimizer_job(&mut self) {
        let mut finished: Option<Result<OptimizationResult, String>> = None;
        if let Some(rx) = &self.opt_job_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    OptimizerJobEvent::Progress(p) => {
                        self.opt_job_progress = Some(p);
                    }
                    OptimizerJobEvent::Done(res) => {
                        finished = Some(res);
                    }
                }
            }
        }
        if let Some(res) = finished {
            self.opt_job_rx = None;
            self.opt_job_cancel = None;
            self.opt_job_progress = None;
            match res {
                Ok(opt_res) => {
                    self.blueprint = opt_res.blueprint.clone();
                    self.selection = None;
                    self.clear_belt_draft();
                    self.needs_center_on_first_frame = true;
                    let warn_count = opt_res.warnings.len();
                    self.status_msg = Some((
                        if warn_count == 0 {
                            format!(
                                "Factory '{}' generated ({:.1} MW, {} buildings).",
                                self.blueprint.name,
                                opt_res.total_power_mw,
                                self.blueprint.buildings.len()
                            )
                        } else {
                            format!(
                                "Factory '{}' generated with {} warning(s).",
                                self.blueprint.name, warn_count
                            )
                        },
                        false,
                    ));
                    self.last_opt_result = Some(opt_res);
                }
                Err(err) => {
                    let is_err = !err.to_ascii_lowercase().contains("cancelled");
                    self.status_msg = Some((err, is_err));
                }
            }
        }
    }
}

impl eframe::App for PlannerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.icon_cache.poll(ctx);
        self.poll_update_result();
        self.poll_update_install(ctx);
        self.poll_optimizer_job();
        self.ensure_blueprint_cache();
        self.handle_shortcuts(ctx);

        // Advance real-time conveyor & pipe flow simulator (zero CPU when paused)
        if self.sim_playing && (!self.blueprint.belts.is_empty() || !self.blueprint.pipes.is_empty())
        {
            let dt = (ctx.input(|i| i.unstable_dt) as f64).clamp(0.0, 0.1);
            self.sim_time += dt * (self.sim_speed as f64);
            for belt in &self.blueprint.belts {
                if let Some(it) = belt.item.or_else(|| self.infer_belt_item(belt)) {
                    let _ = self.icon_cache.get_or_request(IconKey::Item(it));
                }
            }
            for pipe in &self.blueprint.pipes {
                if let Some(fl) = pipe.fluid.or_else(|| self.infer_pipe_fluid(pipe)) {
                    let _ = self.icon_cache.get_or_request(IconKey::Item(fl));
                }
            }
            ctx.request_repaint();
        }

        // Top toolbar
        egui::TopBottomPanel::top("top_bar")
            .exact_height(46.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.heading(
                        egui::RichText::new("FICSIT CAD")
                            .strong()
                            .color(Color32::from_rgb(250, 149, 73)),
                    );
                    ui.separator();

                    ui.label("Blueprint:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.blueprint.name)
                            .desired_width(175.0),
                    );

                    if ui.button("Save").clicked() {
                        match save_blueprint(&self.blueprint) {
                            Ok(path) => {
                                self.saved_files = list_saved_blueprints();
                                self.status_msg =
                                    Some((format!("Saved to {}", path.display()), false));
                            }
                            Err(e) => self.status_msg = Some((e, true)),
                        }
                    }

                    if ui.button("Load").clicked() {
                        self.saved_files = list_saved_blueprints();
                        self.show_load_modal = !self.show_load_modal;
                    }

                    if ui.button("New").clicked() {
                        self.blueprint = Blueprint::new_starter();
                        self.selection = None;
                        self.clear_belt_draft();
                        self.needs_center_on_first_frame = true;
                        self.status_msg = Some(("Starter 3x5 platform created.".to_string(), false));
                    }

                    ui.separator();

                    // Tools
                    let tools = [
                        (ToolMode::Select, "Select [V]"),
                        (ToolMode::Foundation, "Foundations 8x8 [F]"),
                        (ToolMode::Build, "Build [B]"),
                        (ToolMode::Belt, "Belt [C]"),
                        (ToolMode::Pipe, "Pipe [P]"),
                    ];
                    for (mode, label) in tools {
                        let selected = self.tool == mode;
                        if ui.selectable_label(selected, label).clicked() {
                            if self.tool != mode {
                                self.clear_belt_draft();
                            }
                            self.tool = mode;
                        }
                    }

                    ui.separator();
                    ui.label("Snap:");
                    for &s in &[1.0_f32, 2.0, 4.0, 8.0] {
                        if ui
                            .selectable_label((self.snap_m - s).abs() < 0.01, format!("{s:.0}m"))
                            .clicked()
                        {
                            self.snap_m = s;
                        }
                    }

                    if ui.button("Center").clicked() {
                        self.needs_center_on_first_frame = true;
                    }

                    ui.separator();
                    let sim_btn = egui::Button::new(
                        egui::RichText::new(if self.sim_playing {
                            "Flow Sim: ON"
                        } else {
                            "Flow Sim: OFF"
                        })
                        .size(12.0)
                        .strong()
                        .color(if self.sim_playing {
                            Color32::from_rgb(16, 22, 18)
                        } else {
                            Color32::from_rgb(190, 202, 220)
                        }),
                    )
                    .fill(if self.sim_playing {
                        Color32::from_rgb(92, 214, 138)
                    } else {
                        Color32::from_rgb(42, 50, 64)
                    });
                    if ui
                        .add(sim_btn)
                        .on_hover_text(
                            "Toggle live animated item & liquid flow along conveyors and pipes",
                        )
                        .clicked()
                    {
                        self.sim_playing = !self.sim_playing;
                    }
                    if self.sim_playing {
                        for &(spd, lbl) in &[(0.5_f32, "0.5x"), (1.0, "1x"), (2.0, "2x")] {
                            if ui
                                .selectable_label((self.sim_speed - spd).abs() < 0.05, lbl)
                                .clicked()
                            {
                                self.sim_speed = spd;
                            }
                        }
                    }
                });
            });

        // Load JSON blueprint modal
        if self.show_load_modal {
            egui::Window::new("Load Saved Blueprint (.json)")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    if self.saved_files.is_empty() {
                        ui.label("No saved blueprints found in blueprints/ yet.");
                    } else {
                        for path in self.saved_files.clone() {
                            let label = path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("blueprint.json");
                            if ui.button(label).clicked() {
                                match load_blueprint(&path) {
                                    Ok(bp) => {
                                        self.blueprint = bp;
                                        self.selection = None;
                                        self.needs_center_on_first_frame = true;
                                        self.show_load_modal = false;
                                        self.status_msg =
                                            Some((format!("Blueprint '{label}' loaded."), false));
                                    }
                                    Err(e) => self.status_msg = Some((e, true)),
                                }
                            }
                        }
                    }
                    ui.separator();
                    if ui.button("Close").clicked() {
                        self.show_load_modal = false;
                    }
                });
        }

        // Searchable Material Picker modal (for Target Outputs)
        if self.show_item_picker {
            self.ui_item_picker_window(ctx);
        }

        // Update Available popup
        if self.show_update_popup {
            if let Some(info) = self.available_update.clone() {
                egui::Window::new("Update Available")
                    .collapsible(false)
                    .resizable(false)
                    .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                    .default_width(420.0)
                    .show(ctx, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "A new version of FICSIT CAD is available: v{}",
                                info.version
                            ))
                            .strong()
                            .size(15.0)
                            .color(Color32::from_rgb(250, 149, 73)),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "Current version: v{}  |  Release: {}",
                                CURRENT_VERSION, info.title
                            ))
                            .size(12.0)
                            .color(Color32::from_rgb(165, 178, 198)),
                        );

                        if !info.notes.trim().is_empty() {
                            ui.separator();
                            ui.label(egui::RichText::new("Release Notes:").strong());
                            egui::ScrollArea::vertical()
                                .max_height(180.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(&info.notes)
                                            .size(12.0)
                                            .color(Color32::from_rgb(218, 226, 238)),
                                    );
                                });
                        }

                        ui.separator();
                        let is_installing = self.update_install_rx.is_some();

                        if let Some(stage) = &self.update_install_stage {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    egui::RichText::new(stage)
                                        .strong()
                                        .color(Color32::from_rgb(125, 225, 255)),
                                );
                            });
                            ui.add_space(4.0);
                        } else if let Some(err) = &self.update_install_error {
                            ui.label(
                                egui::RichText::new(format!("Update failed: {err}"))
                                    .size(12.0)
                                    .color(Color32::from_rgb(245, 105, 105)),
                            );
                            ui.add_space(4.0);
                        } else {
                            ui.label(
                                egui::RichText::new(
                                    "Your saved blueprints/ and cached icons/ are preserved.",
                                )
                                .size(11.5)
                                .color(Color32::from_rgb(148, 162, 184)),
                            );
                            ui.add_space(4.0);
                        }

                        ui.horizontal(|ui| {
                            if let Some(dl_url) = &info.download_url {
                                let upd_btn = egui::Button::new(
                                    egui::RichText::new(if is_installing {
                                        "Updating..."
                                    } else {
                                        "Update & Restart"
                                    })
                                    .strong()
                                    .color(Color32::from_rgb(20, 20, 20)),
                                )
                                .fill(Color32::from_rgb(250, 149, 73));
                                if ui.add_enabled(!is_installing, upd_btn).clicked() {
                                    self.update_install_error = None;
                                    self.update_install_stage =
                                        Some(format!("Downloading v{}...", info.version));
                                    self.update_install_rx = Some(spawn_self_update(
                                        dl_url.clone(),
                                        info.version.clone(),
                                        ctx.clone(),
                                    ));
                                }

                                if self.update_install_error.is_some()
                                    && ui.button("Download ZIP Manually").clicked()
                                {
                                    ctx.open_url(egui::OpenUrl::new_tab(dl_url));
                                }
                            }

                            if ui
                                .add_enabled(!is_installing, egui::Button::new("Release Page"))
                                .clicked()
                            {
                                ctx.open_url(egui::OpenUrl::new_tab(&info.release_url));
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add_enabled(!is_installing, egui::Button::new("Later"))
                                        .clicked()
                                    {
                                        self.show_update_popup = false;
                                    }
                                },
                            );
                        });
                    });
            }
        }

        // Bottom bar status & coordinates (must be added before CentralPanel)
        egui::TopBottomPanel::bottom("bottom_bar")
            .exact_height(28.0)
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(info) = &self.available_update {
                        let upd_btn = egui::Button::new(
                            egui::RichText::new(format!("Update v{}", info.version))
                                .size(11.5)
                                .strong()
                                .color(Color32::from_rgb(20, 20, 20)),
                        )
                        .fill(Color32::from_rgb(250, 149, 73));
                        if ui.add(upd_btn).clicked() {
                            self.show_update_popup = true;
                        }
                    } else {
                        let lbl = if self.update_checking {
                            "Checking...".to_string()
                        } else {
                            format!("v{} · Check Updates", CURRENT_VERSION)
                        };
                        if ui.small_button(lbl).clicked() {
                            self.trigger_manual_update_check(ctx);
                        }
                    }
                    ui.separator();

                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(&self.cursor_world_info)
                                .monospace()
                                .size(12.0)
                                .color(Color32::from_rgb(165, 178, 198)),
                        );
                        ui.separator();
                        if let Some((msg, is_err)) = &self.status_msg {
                            let color = if *is_err {
                                Color32::from_rgb(245, 105, 105)
                            } else {
                                Color32::from_rgb(126, 214, 148)
                            };
                            ui.add(
                                egui::Label::new(egui::RichText::new(msg).size(12.0).color(color))
                                    .truncate(),
                            )
                            .on_hover_text(msg);
                        }
                    });
                });
            });

        // Left panel: Build palette / Auto-Optimizer
        egui::SidePanel::left("left_panel")
            .default_width(310.0)
            .min_width(275.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(self.left_tab == LeftTab::Optimizer, "Auto-Optimizer")
                        .clicked()
                    {
                        self.left_tab = LeftTab::Optimizer;
                    }
                    if ui
                        .selectable_label(self.left_tab == LeftTab::Build, "Build")
                        .clicked()
                    {
                        self.left_tab = LeftTab::Build;
                    }
                });
                ui.separator();

                egui::ScrollArea::vertical().show(ui, |ui| match self.left_tab {
                    LeftTab::Build => self.ui_build_tab(ui),
                    LeftTab::Optimizer => self.ui_optimizer_tab(ui),
                });
            });

        // Right panel: Inspector + Factory Summary + BOM
        egui::SidePanel::right("right_panel")
            .default_width(290.0)
            .min_width(250.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.ui_right_panel(ui);
                });
            });

        // Central Canvas
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(Color32::from_rgb(18, 22, 29)))
            .show(ctx, |ui| {
                let rect = ui.available_rect_before_wrap();
                if self.needs_center_on_first_frame {
                    self.center_view_on_blueprint(Some(rect));
                    self.needs_center_on_first_frame = false;
                }

                let response = ui.allocate_rect(rect, Sense::click_and_drag());
                let painter = ui.painter_at(rect);

                if let Some(hover) = response.hover_pos() {
                    let w = self.screen_to_world(rect, hover);
                    let (fx, fy) = Blueprint::world_to_foundation(w.x, w.y);
                    self.cursor_world_info = format!(
                        "X: {:.1}m  Y: {:.1}m  |  Foundation: (F{}, F{})  |  Zoom: {:.1} px/m",
                        w.x, w.y, fx, fy, self.px_per_m
                    );
                } else {
                    self.cursor_world_info = "Cursor: —".to_string();
                }

                self.handle_canvas_interaction(ctx, ui, rect, &response);
                self.draw_canvas(&painter, rect, response.hover_pos());
                self.ui_belt_legend_hud(ctx, rect);
                self.ui_optimizer_progress_hud(ctx, rect);
            });
    }
}

impl PlannerApp {
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            if i.key_pressed(Key::V) {
                self.tool = ToolMode::Select;
                self.clear_belt_draft();
            } else if i.key_pressed(Key::F) {
                self.tool = ToolMode::Foundation;
                self.clear_belt_draft();
            } else if i.key_pressed(Key::B) {
                self.tool = ToolMode::Build;
                self.clear_belt_draft();
            } else if i.key_pressed(Key::C) {
                if self.tool != ToolMode::Belt {
                    self.clear_belt_draft();
                }
                self.tool = ToolMode::Belt;
            } else if i.key_pressed(Key::P) {
                if self.tool != ToolMode::Pipe {
                    self.clear_belt_draft();
                }
                self.tool = ToolMode::Pipe;
            } else if i.key_pressed(Key::R) {
                if let Some(Selection::Building(id)) = self.selection {
                    if let Some(b) = self.blueprint.buildings.iter_mut().find(|b| b.id == id) {
                        b.rotation = b.rotation.rotate_cw();
                    }
                    self.blueprint
                        .reroute_connected_belts(id, self.opt_config.allow_belt_overlap);
                } else {
                    self.build_rotation = self.build_rotation.rotate_cw();
                }
            } else if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                if let Some(sel) = self.selection {
                    match sel {
                        Selection::Building(id) => self.blueprint.remove_building(id),
                        Selection::Belt(id) => self.blueprint.remove_belt(id),
                        Selection::Pipe(id) => self.blueprint.remove_pipe(id),
                    }
                    self.selection = None;
                }
            } else if i.key_pressed(Key::Escape) {
                self.clear_belt_draft();
                self.selection = None;
                self.dragging_building_id = None;
                self.conduit_drag_mode = None;
                self.show_item_picker = false;
                self.tool = ToolMode::Select;
            }
        });
    }

    fn ui_build_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Buildings").strong());
        ui.label(
            egui::RichText::new("1 Foundation = 8×8 m · Press [R] to rotate")
                .size(11.5)
                .color(Color32::from_rgb(155, 168, 188)),
        );
        ui.add_space(4.0);

        let categories: [(&str, &[BuildingKind], bool); 5] = [
            ("Extraction (All Tiers)", &BuildingKind::EXTRACTION_BUILDINGS, true),
            ("Production (All Tiers)", &BuildingKind::PRODUCTION_BUILDINGS, true),
            ("Pipe Logistics & Storage", &BuildingKind::PIPE_LOGISTICS_BUILDINGS, true),
            ("Belt Logistics & Storage", &BuildingKind::BELT_LOGISTICS_BUILDINGS, false),
            ("Power", &BuildingKind::POWER_BUILDINGS, false),
        ];

        for (title, list, default_open) in categories {
            egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                .default_open(default_open)
                .show(ui, |ui| {
                    for &kind in list {
                        let selected = self.tool == ToolMode::Build && self.build_kind == kind;
                        if building_palette_row(ui, kind, selected, &mut self.icon_cache).clicked()
                        {
                            self.build_kind = kind;
                            self.tool = ToolMode::Build;
                            self.clear_belt_draft();
                        }
                    }
                });
        }

        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!("Rotation: {}", self.build_rotation.label()));
            if ui.button("Rotate 90° [R]").clicked() {
                self.build_rotation = self.build_rotation.rotate_cw();
            }
        });

        ui.separator();
        ui.label(egui::RichText::new("Conveyor Belts [C]").strong());
        for tier in BeltTier::ALL {
            let selected = self.tool == ToolMode::Belt && self.belt_tier == tier;
            if ui
                .selectable_label(
                    selected,
                    egui::RichText::new(tier.label()).color(belt_color(tier)),
                )
                .clicked()
            {
                self.belt_tier = tier;
                self.tool = ToolMode::Belt;
            }
        }

        ui.separator();
        ui.label(
            egui::RichText::new("Pipelines [P]")
                .strong()
                .color(Color32::from_rgb(78, 212, 240)),
        );
        for tier in PipeTier::ALL {
            let selected = self.tool == ToolMode::Pipe && self.pipe_tier == tier;
            if ui
                .selectable_label(
                    selected,
                    egui::RichText::new(tier.label()).color(pipe_color(tier)),
                )
                .clicked()
            {
                self.pipe_tier = tier;
                self.tool = ToolMode::Pipe;
            }
        }
        ui.add_space(4.0);
        ui.checkbox(
            &mut self.opt_config.allow_belt_overlap,
            "Allow conveyor/pipe overlap & bridges",
        )
        .on_hover_text("When unchecked, conduits route around existing lines without crossings.");
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Belt [C] / Pipe [P]: left-click adds waypoint (snaps to matching ports); right-click finishes.")
                .size(11.5)
                .color(Color32::from_rgb(155, 168, 188)),
        );
        ui.label(
            egui::RichText::new("Select [V]: click any belt/pipe port to start routing; drag segments to slide; double-click to bend.")
                .size(11.5)
                .color(Color32::from_rgb(155, 168, 188)),
        );
    }

    fn ui_optimizer_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Quick Presets").strong());
        let presets = preset_configs(
            &self.opt_config.allowed_buildings,
            self.opt_config.node_purity,
            self.opt_config.max_belt,
            self.opt_config.max_pipe,
            self.opt_config.underclock_symmetric,
            self.opt_config.use_overclock,
            self.opt_config.max_power_shards,
            self.opt_config.allow_belt_overlap,
            self.opt_config.layout_mode,
        );
        let is_generating = self.opt_job_rx.is_some();
        for (label, cfg) in presets {
            if ui.add_enabled(!is_generating, egui::Button::new(label)).clicked() {
                let ctx = ui.ctx().clone();
                self.start_optimizer_job(cfg, &ctx);
            }
        }

        ui.separator();
        ui.label(egui::RichText::new("1. Target Outputs (/min)").strong());

        let targets_len = self.opt_config.targets.len();
        let mut remove_idx: Option<usize> = None;
        for (idx, (item, rate)) in self.opt_config.targets.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::hover());
                let tex = if ui.is_rect_visible(icon_rect) {
                    self.icon_cache.get_or_request(IconKey::Item(*item))
                } else {
                    None
                };
                paint_item_icon(ui.painter(), icon_rect, *item, tex);
                ui.label(item.short_label()).on_hover_text(item.label());
                ui.add(
                    egui::DragValue::new(rate)
                        .speed(1.0)
                        .range(1.0..=1200.0)
                        .suffix(item.unit_suffix()),
                );
                if targets_len > 1 && trash_icon_button(ui, "Remove output").clicked() {
                    remove_idx = Some(idx);
                }
            });
        }
        if let Some(i) = remove_idx {
            self.opt_config.targets.remove(i);
        }

        ui.horizontal(|ui| {
            let trigger_tex = self
                .icon_cache
                .get_or_request(IconKey::Item(self.opt_new_item));
            if item_picker_trigger_button(ui, self.opt_new_item, trigger_tex, 152.0).clicked() {
                self.show_item_picker = !self.show_item_picker;
                if self.show_item_picker {
                    self.item_picker_focus_search = true;
                }
            }
            ui.add(
                egui::DragValue::new(&mut self.opt_new_rate)
                    .speed(1.0)
                    .range(1.0..=600.0)
                    .suffix(self.opt_new_item.unit_suffix()),
            );
            if ui.button("+").on_hover_text("Add target output").clicked() {
                if let Some(existing) = self
                    .opt_config
                    .targets
                    .iter_mut()
                    .find(|(it, _)| *it == self.opt_new_item)
                {
                    existing.1 += self.opt_new_rate;
                } else {
                    self.opt_config
                        .targets
                        .push((self.opt_new_item, self.opt_new_rate));
                }
            }
        });

        ui.separator();
        ui.label(egui::RichText::new("2. Allowed Buildings").strong());
        egui::CollapsingHeader::new("Extraction")
            .default_open(true)
            .show(ui, |ui| {
                for kind in BuildingKind::OPTIMIZER_EXTRACTION {
                    let mut enabled = self.opt_config.allowed_buildings.contains(&kind);
                    ui.horizontal(|ui| {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                        let tex = if ui.is_rect_visible(icon_rect) {
                            self.icon_cache.get_or_request(IconKey::Building(kind))
                        } else {
                            None
                        };
                        paint_building_icon(ui.painter(), icon_rect, kind, tex);
                        if ui.checkbox(&mut enabled, kind.label()).changed() {
                            if enabled {
                                self.opt_config.allowed_buildings.insert(kind);
                                if kind.is_miner() {
                                    let miner_rate =
                                        self.opt_config.node_purity.extractor_rate(kind);
                                    let min_belt = BeltTier::min_for_rate(miner_rate);
                                    if self.opt_config.max_belt < min_belt {
                                        self.opt_config.max_belt = min_belt;
                                    }
                                }
                            } else {
                                self.opt_config.allowed_buildings.remove(&kind);
                            }
                        }
                    });
                }
            });
        egui::CollapsingHeader::new("Production")
            .default_open(true)
            .show(ui, |ui| {
                for kind in BuildingKind::PRODUCTION_BUILDINGS {
                    let mut enabled = self.opt_config.allowed_buildings.contains(&kind);
                    ui.horizontal(|ui| {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::new(18.0, 18.0), Sense::hover());
                        let tex = if ui.is_rect_visible(icon_rect) {
                            self.icon_cache.get_or_request(IconKey::Building(kind))
                        } else {
                            None
                        };
                        paint_building_icon(ui.painter(), icon_rect, kind, tex);
                        if ui.checkbox(&mut enabled, kind.label()).changed() {
                            if enabled {
                                self.opt_config.allowed_buildings.insert(kind);
                                if kind.is_miner() {
                                    let miner_rate =
                                        self.opt_config.node_purity.extractor_rate(kind);
                                    let min_belt = BeltTier::min_for_rate(miner_rate);
                                    if self.opt_config.max_belt < min_belt {
                                        self.opt_config.max_belt = min_belt;
                                    }
                                }
                            } else {
                                self.opt_config.allowed_buildings.remove(&kind);
                            }
                        }
                    });
                }
            });

        ui.separator();
        ui.label(egui::RichText::new("3. Resources & Efficiency").strong());

        egui::ComboBox::from_id_salt("opt_purity_combo")
            .selected_text(format!("Node: {}", self.opt_config.node_purity.label()))
            .show_ui(ui, |ui| {
                for p in NodePurity::ALL {
                    ui.selectable_value(&mut self.opt_config.node_purity, p, p.label());
                }
            });

        egui::ComboBox::from_id_salt("opt_belt_combo")
            .selected_text(format!("Max Belt: {}", self.opt_config.max_belt.short_label()))
            .show_ui(ui, |ui| {
                for b in BeltTier::ALL {
                    ui.selectable_value(&mut self.opt_config.max_belt, b, b.label());
                }
            });

        if let Some(active_miner) = best_allowed_miner(&self.opt_config.allowed_buildings) {
            let miner_out = self.opt_config.node_purity.extractor_rate(active_miner);
            let belt_cap = self.opt_config.max_belt.capacity_per_min();
            if miner_out > belt_cap + 0.01 {
                let needed = BeltTier::min_for_rate(miner_out);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} ({:.0}/m) capped by {} ({:.0}/m)",
                            active_miner.short_label(),
                            miner_out,
                            self.opt_config.max_belt.short_label(),
                            belt_cap
                        ))
                        .size(11.0)
                        .color(Color32::from_rgb(245, 185, 80)),
                    );
                    if ui
                        .small_button(format!("Set {}", needed.short_label()))
                        .clicked()
                    {
                        self.opt_config.max_belt = needed;
                    }
                });
            }
        }

        egui::ComboBox::from_id_salt("opt_pipe_combo")
            .selected_text(format!("Max Pipe: {}", self.opt_config.max_pipe.short_label()))
            .show_ui(ui, |ui| {
                for p in PipeTier::ALL {
                    ui.selectable_value(&mut self.opt_config.max_pipe, p, p.label());
                }
            });

        egui::ComboBox::from_id_salt("opt_layout_combo")
            .selected_text(format!(
                "Layout: {}",
                self.opt_config.layout_mode.short_label()
            ))
            .show_ui(ui, |ui| {
                for m in LayoutMode::ALL {
                    ui.selectable_value(&mut self.opt_config.layout_mode, m, m.label());
                }
            });

        ui.checkbox(
            &mut self.opt_config.underclock_symmetric,
            "Symmetric underclock (minimum MW)",
        );
        ui.checkbox(
            &mut self.opt_config.allow_belt_overlap,
            "Allow conveyor overlap / bridges",
        )
        .on_hover_text("When checked, allows overhead belt crossings when much more compact. Uncheck to force flat non-crossing lanes.");
        ui.checkbox(
            &mut self.opt_config.use_overclock,
            "Enable Overclocking (Miners first)",
        );
        if self.opt_config.use_overclock {
            ui.indent("oc_indent", |ui| {
                let mut limit_shards = self.opt_config.max_power_shards.is_some();
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut limit_shards, "Limit Power Shards").changed() {
                        self.opt_config.max_power_shards = if limit_shards { Some(6) } else { None };
                    }
                    if let Some(ref mut max_s) = self.opt_config.max_power_shards {
                        ui.add(
                            egui::DragValue::new(max_s)
                                .speed(0.2)
                                .range(1..=100)
                                .suffix(" shards"),
                        );
                    }
                });
                ui.label(
                    egui::RichText::new("Priority: Miners first (capped by max belt), then production.")
                        .size(11.0)
                        .color(Color32::from_rgb(155, 168, 188)),
                );
                if let Some(active_miner) =
                    best_allowed_miner(&self.opt_config.allowed_buildings)
                {
                    let miner_out = self.opt_config.node_purity.extractor_rate(active_miner);
                    let belt_cap = self.opt_config.max_belt.capacity_per_min();
                    let max_oc = ((belt_cap / miner_out) * 100.0).clamp(1.0, 250.0);
                    if max_oc < 249.99 {
                        let oc_belt = BeltTier::min_for_rate(miner_out * 2.5);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} OC capped at {:.0}% by {} belt",
                                    active_miner.short_label(),
                                    max_oc,
                                    self.opt_config.max_belt.short_label()
                                ))
                                .size(11.0)
                                .color(Color32::from_rgb(245, 185, 80)),
                            );
                            if ui
                                .small_button(format!("Set {} (250% OC)", oc_belt.short_label()))
                                .clicked()
                            {
                                self.opt_config.max_belt = oc_belt;
                            }
                        });
                    }
                }
            });
        }
        ui.checkbox(
            &mut self.opt_config.use_cast_screw,
            "Use alternate Cast Screw recipe",
        );
        ui.checkbox(
            &mut self.opt_config.include_miners,
            "Include Extractors (Miners / Pumps)",
        );
        ui.checkbox(
            &mut self.opt_config.include_containers,
            "Include output Storage Containers",
        );

        ui.add_space(6.0);
        let is_generating = self.opt_job_rx.is_some();
        let gen_btn = egui::Button::new(
            egui::RichText::new(if is_generating {
                "Generating Factory..."
            } else {
                "Generate Optimal Factory"
            })
            .strong()
            .color(Color32::from_rgb(20, 20, 20)),
        )
        .fill(Color32::from_rgb(250, 149, 73))
        .min_size(Vec2::new(ui.available_width(), 34.0));

        if ui.add_enabled(!is_generating, gen_btn).clicked() {
            let mut cfg = self.opt_config.clone();
            let title = cfg
                .targets
                .iter()
                .map(|(it, r)| format!("{:.0} {}", r, it.short_label()))
                .collect::<Vec<_>>()
                .join(" + ");
            cfg.name = format!("Optimal: {title}");
            let ctx = ui.ctx().clone();
            self.start_optimizer_job(cfg, &ctx);
        }

        if let Some(prog) = self.opt_job_progress.clone() {
            ui.add_space(6.0);
            ui.add(
                egui::ProgressBar::new(prog.fraction.clamp(0.0, 1.0))
                    .show_percentage()
                    .animate(true),
            );
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(&prog.stage)
                            .size(11.5)
                            .strong()
                            .color(Color32::from_rgb(125, 225, 255)),
                    );
                    if !prog.detail.is_empty() {
                        ui.label(
                            egui::RichText::new(&prog.detail)
                                .size(11.0)
                                .color(Color32::from_rgb(165, 178, 198)),
                        );
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Cancel").clicked() {
                        self.cancel_optimizer_job();
                    }
                });
            });
        }

        if let Some(res) = &self.last_opt_result {
            ui.separator();
            ui.label(egui::RichText::new("Calculated Plan").strong());
            let saved_mw = (res.total_power_100_mw - res.total_power_mw).max(0.0);
            ui.label(format!(
                "Power: {:.1} MW (saves {:.1} MW vs 100%)",
                res.total_power_mw, saved_mw
            ));
            if res.total_power_shards > 0 {
                ui.label(
                    egui::RichText::new(format!("Power Shards: {}", res.total_power_shards))
                        .color(Color32::from_rgb(125, 225, 255)),
                );
            }
            for (ore, rate) in &res.raw_inputs {
                ui.label(format!("- {}: {:.1}{}", ore.label(), rate, ore.unit_suffix()));
            }
            ui.add_space(4.0);
            for st in &res.stages {
                let first_clk = st.machine_clocks.first().copied().unwrap_or(st.clock_pct);
                let all_same = st
                    .machine_clocks
                    .iter()
                    .all(|&c| (c - first_clk).abs() < 0.2);
                let clk_str = if all_same {
                    format!("{:.1}%", st.clock_pct)
                } else {
                    st.machine_clocks
                        .iter()
                        .map(|c| format!("{:.0}%", c))
                        .collect::<Vec<_>>()
                        .join("/")
                };
                let shard_note = if st.power_shards > 0 {
                    format!(" [{} sh]", st.power_shards)
                } else {
                    String::new()
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{}x {} ({}) @ {}{} -> {:.1} MW",
                        st.machine_count,
                        st.building.short_label(),
                        st.item.short_label(),
                        clk_str,
                        shard_note,
                        st.power_mw
                    ))
                    .size(11.5),
                );
            }
            for w in &res.warnings {
                ui.label(
                    egui::RichText::new(format!("[Warning] {w}"))
                        .size(11.5)
                        .color(Color32::from_rgb(245, 185, 80)),
                );
            }
        }
    }

    fn ui_right_panel(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Inspector").strong());
        ui.separator();

        match self.selection {
            Some(Selection::Building(id)) => {
                let mut delete_me = false;
                if let Some(idx) = self.blueprint.buildings.iter().position(|b| b.id == id) {
                    let kind = self.blueprint.buildings[idx].kind;
                    let (w, h) = kind.size_m();
                    ui.horizontal(|ui| {
                        let (icon_box, _) =
                            ui.allocate_exact_size(Vec2::new(34.0, 34.0), Sense::hover());
                        ui.painter().rect(
                            icon_box,
                            Rounding::same(5.0),
                            Color32::from_rgb(20, 25, 34),
                            Stroke::new(1.0_f32, Color32::from_rgb(62, 74, 94)),
                        );
                        let tex = self.icon_cache.get_or_request(IconKey::Building(kind));
                        paint_building_icon(ui.painter(), icon_box.shrink(2.0), kind, tex);
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(kind.label()).strong().size(15.0));
                            ui.label(
                                egui::RichText::new(format!(
                                    "Pos: ({:.1}m, {:.1}m) · {w:.0}×{h:.0} m",
                                    self.blueprint.buildings[idx].x,
                                    self.blueprint.buildings[idx].y
                                ))
                                .size(11.5)
                                .color(Color32::from_rgb(165, 178, 198)),
                            );
                        });
                    });

                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "Rotation: {}",
                            self.blueprint.buildings[idx].rotation.label()
                        ));
                        if ui.button("Rotate 90°").clicked() {
                            self.blueprint.buildings[idx].rotation =
                                self.blueprint.buildings[idx].rotation.rotate_cw();
                            self.blueprint
                                .reroute_connected_belts(id, self.opt_config.allow_belt_overlap);
                        }
                    });

                    if kind.uses_node_purity() {
                        let mut purity = self.blueprint.buildings[idx]
                            .node_purity
                            .unwrap_or(NodePurity::Normal);
                        egui::ComboBox::from_id_salt("insp_purity")
                            .selected_text(purity.label())
                            .show_ui(ui, |ui| {
                                for p in NodePurity::ALL {
                                    ui.selectable_value(&mut purity, p, p.label());
                                }
                            });
                        self.blueprint.buildings[idx].node_purity = Some(purity);
                    }

                    if kind.supports_recipes() {
                        let available = recipes_for_building(kind);
                        let current_label = self.blueprint.buildings[idx]
                            .recipe
                            .map(|r| recipe_by_id(r).label)
                            .unwrap_or("No recipe");
                        egui::ComboBox::from_id_salt("insp_recipe")
                            .width(240.0)
                            .selected_text(current_label)
                            .show_ui(ui, |ui| {
                                for r in available {
                                    ui.selectable_value(
                                        &mut self.blueprint.buildings[idx].recipe,
                                        Some(r.id),
                                        r.label,
                                    );
                                }
                            });
                    }

                    if kind.base_power_mw() != 0.0 {
                        ui.add(
                            egui::Slider::new(
                                &mut self.blueprint.buildings[idx].clock_pct,
                                1.0..=250.0,
                            )
                            .text("% Clock"),
                        );
                        let mw = self.blueprint.buildings[idx].effective_power_mw();
                        if mw >= 0.0 {
                            ui.label(format!("Power draw: {:.2} MW", mw));
                        } else {
                            ui.label(format!("Power gen: {:.1} MW", -mw));
                        }
                    }

                    if let Some(rec_id) = self.blueprint.buildings[idx].recipe {
                        let rec = recipe_by_id(rec_id);
                        let scale = (self.blueprint.buildings[idx].clock_pct / 100.0)
                            * self.blueprint.buildings[idx].purity_multiplier();
                        for &(it, ir) in rec.inputs {
                            ui.horizontal(|ui| {
                                let (ir_rect, _) =
                                    ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                                let tex = self.icon_cache.get_or_request(IconKey::Item(it));
                                paint_item_icon(ui.painter(), ir_rect, it, tex);
                                ui.label(format!(
                                    "<- {:.2}{} {}",
                                    ir * scale,
                                    it.unit_suffix(),
                                    it.label()
                                ));
                            });
                        }
                        ui.horizontal(|ui| {
                            let (out_rect, _) =
                                ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                            let tex = self.icon_cache.get_or_request(IconKey::Item(rec.output.0));
                            paint_item_icon(ui.painter(), out_rect, rec.output.0, tex);
                            ui.label(format!(
                                "-> {:.2}{} {}",
                                rec.output.1 * scale,
                                rec.output.0.unit_suffix(),
                                rec.output.0.label()
                            ));
                        });
                        if let Some((byp_it, byp_r)) = rec.byproduct {
                            ui.horizontal(|ui| {
                                let (byp_rect, _) =
                                    ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                                let tex = self.icon_cache.get_or_request(IconKey::Item(byp_it));
                                paint_item_icon(ui.painter(), byp_rect, byp_it, tex);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "+ {:.2}{} {} (byproduct)",
                                        byp_r * scale,
                                        byp_it.unit_suffix(),
                                        byp_it.label()
                                    ))
                                    .size(11.5)
                                    .color(Color32::from_rgb(130, 210, 240)),
                                );
                            });
                        }
                    }

                    ui.add_space(6.0);
                    if trash_text_button(ui, "Delete building [Del]").clicked() {
                        delete_me = true;
                    }
                }
                if delete_me {
                    self.blueprint.remove_building(id);
                    self.selection = None;
                }
            }
            Some(Selection::Belt(id)) => {
                let mut delete_me = false;
                let mut reroute_me = false;
                if let Some(belt_idx) = self.blueprint.belts.iter().position(|b| b.id == id) {
                    let from_name = self.blueprint.belts[belt_idx].from_building.and_then(|bid| {
                        self.blueprint
                            .buildings
                            .iter()
                            .find(|b| b.id == bid)
                            .map(|b| b.kind.label().to_string())
                    });
                    let to_name = self.blueprint.belts[belt_idx].to_building.and_then(|bid| {
                        self.blueprint
                            .buildings
                            .iter()
                            .find(|b| b.id == bid)
                            .map(|b| b.kind.label().to_string())
                    });
                    let belt = &mut self.blueprint.belts[belt_idx];
                    ui.label(egui::RichText::new("Conveyor Belt").strong().size(15.0));
                    ui.horizontal(|ui| {
                        for t in BeltTier::ALL {
                            let c = belt_color(t);
                            let selected_t = belt.tier == t;
                            let btn = egui::Button::new(
                                egui::RichText::new(t.short_label())
                                    .size(11.5)
                                    .strong()
                                    .color(if selected_t {
                                        Color32::from_rgb(16, 20, 26)
                                    } else {
                                        c
                                    }),
                            )
                            .fill(if selected_t {
                                c
                            } else {
                                Color32::from_rgb(36, 43, 55)
                            })
                            .stroke(Stroke::new(1.0_f32, c));
                            if ui.add(btn).clicked() {
                                belt.tier = t;
                            }
                        }
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "Capacity: {:.0}/min ({})",
                            belt.tier.capacity_per_min(),
                            belt.tier.label()
                        ))
                        .size(12.0)
                        .color(belt_color(belt.tier)),
                    );
                    if let Some(rate) = belt.rate_per_min {
                        let item_name = belt.item.map(|i| i.label()).unwrap_or("Item");
                        let cap = belt.tier.capacity_per_min();
                        let pct = (rate / cap) * 100.0;
                        let load_color = if rate > cap + 0.05 {
                            Color32::from_rgb(245, 105, 105)
                        } else {
                            Color32::from_rgb(195, 212, 232)
                        };
                        ui.label(
                            egui::RichText::new(format!(
                                "Flow: {:.1}/min {} ({:.0}% load)",
                                rate, item_name, pct
                            ))
                            .size(12.0)
                            .color(load_color),
                        );
                    }
                    ui.label(
                        egui::RichText::new(format!(
                            "From: {} -> To: {}",
                            from_name.as_deref().unwrap_or("Free point"),
                            to_name.as_deref().unwrap_or("Free point")
                        ))
                        .size(11.5)
                        .color(Color32::from_rgb(155, 168, 188)),
                    );
                    ui.label(
                        egui::RichText::new(
                            "Wokwi edit: drag segment to slide · double-click to add bend · drag ends to reconnect",
                        )
                        .size(11.0)
                        .color(Color32::from_rgb(138, 152, 174)),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("Auto Re-route").clicked() {
                            reroute_me = true;
                        }
                        if trash_text_button(ui, "Delete belt [Del]").clicked() {
                            delete_me = true;
                        }
                    });
                }
                if reroute_me {
                    self.reroute_single_belt(id);
                }
                if delete_me {
                    self.blueprint.remove_belt(id);
                    self.selection = None;
                }
            }
            Some(Selection::Pipe(id)) => {
                let mut delete_me = false;
                let mut reroute_me = false;
                if let Some(pipe_idx) = self.blueprint.pipes.iter().position(|p| p.id == id) {
                    let from_name = self.blueprint.pipes[pipe_idx].from_building.and_then(|bid| {
                        self.blueprint
                            .buildings
                            .iter()
                            .find(|b| b.id == bid)
                            .map(|b| b.kind.label().to_string())
                    });
                    let to_name = self.blueprint.pipes[pipe_idx].to_building.and_then(|bid| {
                        self.blueprint
                            .buildings
                            .iter()
                            .find(|b| b.id == bid)
                            .map(|b| b.kind.label().to_string())
                    });
                    let pipe = &mut self.blueprint.pipes[pipe_idx];
                    ui.label(
                        egui::RichText::new("Pipeline")
                            .strong()
                            .size(15.0)
                            .color(pipe_color(pipe.tier)),
                    );
                    ui.horizontal(|ui| {
                        for t in PipeTier::ALL {
                            let c = pipe_color(t);
                            let selected_t = pipe.tier == t;
                            let btn = egui::Button::new(
                                egui::RichText::new(t.short_label())
                                    .size(12.0)
                                    .strong()
                                    .color(if selected_t {
                                        Color32::from_rgb(16, 20, 26)
                                    } else {
                                        c
                                    }),
                            )
                            .fill(if selected_t {
                                c
                            } else {
                                Color32::from_rgb(36, 43, 55)
                            })
                            .stroke(Stroke::new(1.2_f32, c));
                            if ui.add(btn).clicked() {
                                pipe.tier = t;
                            }
                        }
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "Capacity: {:.0} m³/min ({})",
                            pipe.tier.capacity_per_min(),
                            pipe.tier.label()
                        ))
                        .size(12.0)
                        .color(pipe_color(pipe.tier)),
                    );
                    if let Some(rate) = pipe.rate_per_min {
                        let fluid_name = pipe.fluid.map(|i| i.label()).unwrap_or("Fluid");
                        let cap = pipe.tier.capacity_per_min();
                        let pct = (rate / cap) * 100.0;
                        let load_color = if rate > cap + 0.05 {
                            Color32::from_rgb(245, 105, 105)
                        } else {
                            Color32::from_rgb(185, 226, 245)
                        };
                        ui.label(
                            egui::RichText::new(format!(
                                "Flow: {:.1} m³/min {} ({:.0}% load)",
                                rate, fluid_name, pct
                            ))
                            .size(12.0)
                            .color(load_color),
                        );
                    }
                    ui.label(
                        egui::RichText::new(format!(
                            "From: {} -> To: {}",
                            from_name.as_deref().unwrap_or("Free point"),
                            to_name.as_deref().unwrap_or("Free point")
                        ))
                        .size(11.5)
                        .color(Color32::from_rgb(155, 168, 188)),
                    );
                    ui.label(
                        egui::RichText::new(
                            "Wokwi edit: drag segment to slide · double-click to add bend · drag ends to reconnect",
                        )
                        .size(11.0)
                        .color(Color32::from_rgb(138, 152, 174)),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.button("Auto Re-route").clicked() {
                            reroute_me = true;
                        }
                        if trash_text_button(ui, "Delete pipe [Del]").clicked() {
                            delete_me = true;
                        }
                    });
                }
                if reroute_me {
                    self.reroute_single_pipe(id);
                }
                if delete_me {
                    self.blueprint.remove_pipe(id);
                    self.selection = None;
                }
            }
            None => {
                ui.label(
                    egui::RichText::new("Click a building, belt, or pipe on the canvas to inspect it.")
                        .color(Color32::from_rgb(155, 168, 188)),
                );
            }
        }

        ui.separator();
        ui.label(egui::RichText::new("Factory Summary").strong());
        let stats = &self.bp_cache.stats;
        ui.label(format!(
            "Foundations: {} ({} m2)",
            stats.foundation_count,
            stats.foundation_count * 64
        ));
        ui.label(format!(
            "Buildings: {}  |  Belts: {}  |  Pipes: {}",
            stats.building_count, stats.belt_count, stats.pipe_count
        ));
        ui.label(format!(
            "Power: {:.1} MW used / {:.1} MW gen.",
            stats.consumed_mw, stats.generated_mw
        ));
        let crossings_count = self.bp_cache.crossings.len();
        let stacked_count = self.bp_cache.stacked_count;
        let route_col = if stacked_count == 0 {
            Color32::from_rgb(126, 214, 148)
        } else {
            Color32::from_rgb(245, 105, 105)
        };
        ui.label(
            egui::RichText::new(format!(
                "Bridges: {}  |  Stacked overlaps: {}",
                crossings_count, stacked_count
            ))
            .size(12.0)
            .color(route_col),
        )
        .on_hover_text("Uncheck 'Allow conveyor/pipe overlap' to generate 0-bridge planar layouts.");

        if !stats.item_consumption.is_empty() {
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Material Consumption (/min):").strong());
            for (item, rate) in &stats.item_consumption {
                if *rate < 0.05 {
                    continue;
                }
                let col = if item.is_fluid() {
                    Color32::from_rgb(95, 210, 240)
                } else if item.is_raw_ore() {
                    Color32::from_rgb(250, 195, 110)
                } else {
                    Color32::from_rgb(185, 200, 222)
                };
                ui.horizontal(|ui| {
                    let (ic_rect, _) =
                        ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                    let tex = if ui.is_rect_visible(ic_rect) {
                        self.icon_cache.get_or_request(IconKey::Item(*item))
                    } else {
                        None
                    };
                    paint_item_icon(ui.painter(), ic_rect, *item, tex);
                    ui.label(
                        egui::RichText::new(format!(
                            "{:.1}{} {}",
                            rate,
                            item.unit_suffix(),
                            item.label()
                        ))
                        .size(12.0)
                        .color(col),
                    );
                });
            }
        }

        if !stats.item_balance.is_empty() {
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Net Output / Deficit (/min):").strong());
            for (item, net) in &stats.item_balance {
                if net.abs() < 0.05 {
                    continue;
                }
                let color = if *net > 0.0 {
                    Color32::from_rgb(126, 214, 148)
                } else {
                    Color32::from_rgb(245, 175, 95)
                };
                ui.horizontal(|ui| {
                    let (ic_rect, _) =
                        ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
                    let tex = if ui.is_rect_visible(ic_rect) {
                        self.icon_cache.get_or_request(IconKey::Item(*item))
                    } else {
                        None
                    };
                    paint_item_icon(ui.painter(), ic_rect, *item, tex);
                    ui.label(
                        egui::RichText::new(format!(
                            "{:+.1}{} {}",
                            net,
                            item.unit_suffix(),
                            item.label()
                        ))
                        .size(12.0)
                        .color(color),
                    );
                });
            }
        }

        ui.separator();
        ui.label(egui::RichText::new("Total Bill of Materials (BOM)").strong());
        if stats.bom.is_empty() {
            ui.label("Empty blueprint.");
        } else {
            for (mat, qty) in &stats.bom {
                ui.horizontal(|ui| {
                    ui.label(mat);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(format!("{qty}")).monospace().strong());
                    });
                });
            }
        }
    }

    fn handle_canvas_interaction(
        &mut self,
        ctx: &egui::Context,
        ui: &egui::Ui,
        rect: Rect,
        response: &egui::Response,
    ) {
        // Zoom toward cursor
        if response.hovered() {
            let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                if let Some(pointer) = response.hover_pos() {
                    let before = self.screen_to_world(rect, pointer);
                    let factor = (1.0 + scroll * 0.0018).clamp(0.75, 1.35);
                    self.px_per_m = (self.px_per_m * factor).clamp(0.5, 42.0);
                    let after = self.screen_to_world(rect, pointer);
                    self.cam_center += before - after;
                }
            }
        }

        // Pan with middle mouse or right-drag (in Select / Build)
        let pan_with_right = matches!(self.tool, ToolMode::Select | ToolMode::Build)
            && response.dragged_by(PointerButton::Secondary);
        if response.dragged_by(PointerButton::Middle) || pan_with_right {
            let delta = response.drag_delta();
            self.cam_center -= delta / self.px_per_m;
        }

        // Right-click in Build mode rotates 90 deg
        if self.tool == ToolMode::Build && response.secondary_clicked() {
            self.build_rotation = self.build_rotation.rotate_cw();
        }

        let pointer_world = response
            .hover_pos()
            .map(|p| self.screen_to_world(rect, p));

        match self.tool {
            ToolMode::Foundation => {
                if let Some(w) = pointer_world {
                    let cell = Blueprint::world_to_foundation(w.x, w.y);
                    if ui.input(|i| i.pointer.button_down(PointerButton::Primary))
                        && response.hovered()
                    {
                        self.blueprint.foundations.insert(cell);
                    } else if ui.input(|i| i.pointer.button_down(PointerButton::Secondary))
                        && response.hovered()
                    {
                        self.blueprint.foundations.remove(&cell);
                    }
                }
            }

            ToolMode::Build => {
                if response.clicked_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
                        let sx = self.snap_val(w.x);
                        let sy = self.snap_val(w.y);
                        let default_rec = recipes_for_building(self.build_kind)
                            .first()
                            .map(|r| r.id);
                        let candidate = PlacedBuilding {
                            id: 0,
                            kind: self.build_kind,
                            x: sx,
                            y: sy,
                            rotation: self.build_rotation,
                            recipe: default_rec,
                            clock_pct: 100.0,
                            node_purity: self
                                .build_kind
                                .uses_node_purity()
                                .then_some(NodePurity::Normal),
                        };
                        if !self.blueprint.overlaps_any(&candidate, None) {
                            let id = self.blueprint.alloc_id();
                            let mut placed = candidate;
                            placed.id = id;
                            self.blueprint.buildings.push(placed);
                            self.selection = Some(Selection::Building(id));
                        } else {
                            self.status_msg = Some((
                                "Cannot place here: overlaps another building.".to_string(),
                                true,
                            ));
                        }
                    }
                }
            }

            ToolMode::Belt => {
                if response.clicked_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
                        let (anchor, target) =
                            self.snap_to_nearby_anchor(w.x, w.y, PortMedium::Belt);
                        if self.belt_draft_anchors.is_empty() {
                            self.belt_draft_from_building = target.map(|(bid, _)| bid);
                            self.belt_draft_start_port = target.map(|(_, pidx)| pidx);
                            self.belt_draft_anchors.push(anchor);
                        } else {
                            self.belt_draft_anchors.push(anchor);
                            if target.is_some() && self.belt_draft_anchors.len() >= 2 {
                                let points = self.build_belt_polyline(&self.belt_draft_anchors);
                                let id = self.blueprint.alloc_id();
                                self.blueprint.belts.push(BeltSegment {
                                    id,
                                    tier: self.belt_tier,
                                    points,
                                    from_building: self.belt_draft_from_building.take(),
                                    from_port_idx: self.belt_draft_start_port.take(),
                                    to_building: target.map(|(bid, _)| bid),
                                    to_port_idx: target.map(|(_, pidx)| pidx),
                                    rate_per_min: None,
                                    item: None,
                                });
                                self.clear_belt_draft();
                                self.selection = Some(Selection::Belt(id));
                            }
                        }
                    }
                } else if response.secondary_clicked() {
                    if self.belt_draft_anchors.len() >= 2 {
                        let points = self.build_belt_polyline(&self.belt_draft_anchors);
                        let id = self.blueprint.alloc_id();
                        self.blueprint.belts.push(BeltSegment {
                            id,
                            tier: self.belt_tier,
                            points,
                            from_building: self.belt_draft_from_building.take(),
                            from_port_idx: self.belt_draft_start_port.take(),
                            to_building: None,
                            to_port_idx: None,
                            rate_per_min: None,
                            item: None,
                        });
                        self.clear_belt_draft();
                        self.selection = Some(Selection::Belt(id));
                    } else {
                        self.clear_belt_draft();
                    }
                }
            }

            ToolMode::Pipe => {
                if response.clicked_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
                        let (anchor, target) =
                            self.snap_to_nearby_anchor(w.x, w.y, PortMedium::Pipe);
                        if self.pipe_draft_anchors.is_empty() {
                            self.pipe_draft_from_building = target.map(|(bid, _)| bid);
                            self.pipe_draft_start_port = target.map(|(_, pidx)| pidx);
                            self.pipe_draft_anchors.push(anchor);
                        } else {
                            self.pipe_draft_anchors.push(anchor);
                            if target.is_some() && self.pipe_draft_anchors.len() >= 2 {
                                let points = self.build_belt_polyline(&self.pipe_draft_anchors);
                                let id = self.blueprint.alloc_id();
                                self.blueprint.pipes.push(PipeSegment {
                                    id,
                                    tier: self.pipe_tier,
                                    points,
                                    from_building: self.pipe_draft_from_building.take(),
                                    from_port_idx: self.pipe_draft_start_port.take(),
                                    to_building: target.map(|(bid, _)| bid),
                                    to_port_idx: target.map(|(_, pidx)| pidx),
                                    rate_per_min: None,
                                    fluid: None,
                                });
                                self.clear_belt_draft();
                                self.selection = Some(Selection::Pipe(id));
                            }
                        }
                    }
                } else if response.secondary_clicked() {
                    if self.pipe_draft_anchors.len() >= 2 {
                        let points = self.build_belt_polyline(&self.pipe_draft_anchors);
                        let id = self.blueprint.alloc_id();
                        self.blueprint.pipes.push(PipeSegment {
                            id,
                            tier: self.pipe_tier,
                            points,
                            from_building: self.pipe_draft_from_building.take(),
                            from_port_idx: self.pipe_draft_start_port.take(),
                            to_building: None,
                            to_port_idx: None,
                            rate_per_min: None,
                            fluid: None,
                        });
                        self.clear_belt_draft();
                        self.selection = Some(Selection::Pipe(id));
                    } else {
                        self.clear_belt_draft();
                    }
                }
            }

            ToolMode::Select => {
                let hit_tol_m = (10.0 / self.px_per_m).clamp(0.65, 2.2);
                let end_tol_m = (12.0 / self.px_per_m).clamp(0.85, 2.6);

                if response.double_clicked_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
                        let over_building = self
                            .blueprint
                            .buildings
                            .iter()
                            .any(|b| b.contains_point(w.x, w.y));
                        if !over_building {
                            let sx = self.snap_val(w.x);
                            let sy = self.snap_val(w.y);
                            if let Some((pipe_id, seg_idx)) =
                                find_pipe_segment_near(&self.blueprint.pipes, w.x, w.y, hit_tol_m)
                            {
                                if let Some(pipe) =
                                    self.blueprint.pipes.iter_mut().find(|p| p.id == pipe_id)
                                {
                                    pipe.points = split_belt_segment(&pipe.points, seg_idx, [sx, sy]);
                                    self.selection = Some(Selection::Pipe(pipe_id));
                                    self.status_msg = Some((
                                        "Inserted pipe bend (drag any segment to slide).".to_string(),
                                        false,
                                    ));
                                }
                            } else if let Some((belt_id, seg_idx)) =
                                find_belt_segment_near(&self.blueprint.belts, w.x, w.y, hit_tol_m)
                            {
                                if let Some(belt) =
                                    self.blueprint.belts.iter_mut().find(|b| b.id == belt_id)
                                {
                                    belt.points = split_belt_segment(&belt.points, seg_idx, [sx, sy]);
                                    self.selection = Some(Selection::Belt(belt_id));
                                    self.status_msg = Some((
                                        "Inserted belt bend (drag any segment to slide).".to_string(),
                                        false,
                                    ));
                                }
                            }
                        }
                    }
                } else if response.clicked_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
                        let clicked_selected_conduit_handle = match self.selection {
                            Some(Selection::Belt(sel_id)) => self
                                .blueprint
                                .belts
                                .iter()
                                .find(|b| b.id == sel_id)
                                .map_or(false, |b| {
                                    points_endpoint_near(&b.points, w.x, w.y, end_tol_m).is_some()
                                        || find_belt_segment_near(
                                            std::slice::from_ref(b),
                                            w.x,
                                            w.y,
                                            hit_tol_m,
                                        )
                                        .is_some()
                                }),
                            Some(Selection::Pipe(sel_id)) => self
                                .blueprint
                                .pipes
                                .iter()
                                .find(|p| p.id == sel_id)
                                .map_or(false, |p| {
                                    points_endpoint_near(&p.points, w.x, w.y, end_tol_m).is_some()
                                        || find_pipe_segment_near(
                                            std::slice::from_ref(p),
                                            w.x,
                                            w.y,
                                            hit_tol_m,
                                        )
                                        .is_some()
                                }),
                            _ => false,
                        };

                        if !clicked_selected_conduit_handle {
                            if let Some((bid, pidx, port)) =
                                self.find_port_with_index_near(w.x, w.y, None)
                            {
                                self.clear_belt_draft();
                                self.selection = None;
                                match port.medium {
                                    PortMedium::Belt => {
                                        self.tool = ToolMode::Belt;
                                        self.belt_draft_from_building = Some(bid);
                                        self.belt_draft_start_port = Some(pidx);
                                        self.belt_draft_anchors = vec![PortAnchor::directed(
                                            [port.x, port.y],
                                            [port.dir_x, port.dir_y],
                                        )];
                                        self.status_msg = Some((
                                            format!(
                                                "Belt ({}) started from port. Click destination or press [Esc] to cancel.",
                                                self.belt_tier.short_label()
                                            ),
                                            false,
                                        ));
                                    }
                                    PortMedium::Pipe => {
                                        self.tool = ToolMode::Pipe;
                                        self.pipe_draft_from_building = Some(bid);
                                        self.pipe_draft_start_port = Some(pidx);
                                        self.pipe_draft_anchors = vec![PortAnchor::directed(
                                            [port.x, port.y],
                                            [port.dir_x, port.dir_y],
                                        )];
                                        self.status_msg = Some((
                                            format!(
                                                "Pipeline ({}) started from pipe port. Click destination or press [Esc] to cancel.",
                                                self.pipe_tier.short_label()
                                            ),
                                            false,
                                        ));
                                    }
                                }
                            } else if let Some(b) = self
                                .blueprint
                                .buildings
                                .iter()
                                .rev()
                                .find(|b| b.contains_point(w.x, w.y))
                            {
                                self.selection = Some(Selection::Building(b.id));
                            } else if let Some(pipe_id) =
                                find_pipe_near(&self.blueprint.pipes, w.x, w.y, hit_tol_m)
                            {
                                self.selection = Some(Selection::Pipe(pipe_id));
                            } else if let Some(belt_id) =
                                find_belt_near(&self.blueprint.belts, w.x, w.y, hit_tol_m)
                            {
                                self.selection = Some(Selection::Belt(belt_id));
                            } else {
                                self.selection = None;
                            }
                        }
                    }
                }

                if response.drag_started_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
                        let mut started_conduit_drag = false;
                        match self.selection {
                            Some(Selection::Belt(sel_id)) => {
                                if let Some(belt) =
                                    self.blueprint.belts.iter().find(|b| b.id == sel_id)
                                {
                                    if let Some(is_start) =
                                        points_endpoint_near(&belt.points, w.x, w.y, end_tol_m)
                                    {
                                        self.conduit_drag_mode =
                                            Some(ConduitDragMode::ReconnectEnd {
                                                id: sel_id,
                                                is_pipe: false,
                                                is_start,
                                            });
                                        started_conduit_drag = true;
                                    } else if let Some((_, seg_idx)) = find_belt_segment_near(
                                        std::slice::from_ref(belt),
                                        w.x,
                                        w.y,
                                        hit_tol_m,
                                    ) {
                                        self.conduit_drag_mode =
                                            Some(ConduitDragMode::SlideSegment {
                                                id: sel_id,
                                                is_pipe: false,
                                                orig_points: belt.points.clone(),
                                                orig_seg_idx: seg_idx,
                                            });
                                        started_conduit_drag = true;
                                    }
                                }
                            }
                            Some(Selection::Pipe(sel_id)) => {
                                if let Some(pipe) =
                                    self.blueprint.pipes.iter().find(|p| p.id == sel_id)
                                {
                                    if let Some(is_start) =
                                        points_endpoint_near(&pipe.points, w.x, w.y, end_tol_m)
                                    {
                                        self.conduit_drag_mode =
                                            Some(ConduitDragMode::ReconnectEnd {
                                                id: sel_id,
                                                is_pipe: true,
                                                is_start,
                                            });
                                        started_conduit_drag = true;
                                    } else if let Some((_, seg_idx)) = find_pipe_segment_near(
                                        std::slice::from_ref(pipe),
                                        w.x,
                                        w.y,
                                        hit_tol_m,
                                    ) {
                                        self.conduit_drag_mode =
                                            Some(ConduitDragMode::SlideSegment {
                                                id: sel_id,
                                                is_pipe: true,
                                                orig_points: pipe.points.clone(),
                                                orig_seg_idx: seg_idx,
                                            });
                                        started_conduit_drag = true;
                                    }
                                }
                            }
                            _ => {}
                        }

                        if !started_conduit_drag && self.find_port_near(w.x, w.y).is_none() {
                            if let Some(b) = self
                                .blueprint
                                .buildings
                                .iter()
                                .rev()
                                .find(|b| b.contains_point(w.x, w.y))
                            {
                                self.dragging_building_id = Some(b.id);
                                self.selection = Some(Selection::Building(b.id));
                                self.drag_offset = Vec2::new(b.x - w.x, b.y - w.y);
                            } else if let Some((pipe_id, seg_idx)) =
                                find_pipe_segment_near(&self.blueprint.pipes, w.x, w.y, hit_tol_m)
                            {
                                if let Some(pipe) =
                                    self.blueprint.pipes.iter().find(|p| p.id == pipe_id)
                                {
                                    self.selection = Some(Selection::Pipe(pipe_id));
                                    self.conduit_drag_mode = Some(ConduitDragMode::SlideSegment {
                                        id: pipe_id,
                                        is_pipe: true,
                                        orig_points: pipe.points.clone(),
                                        orig_seg_idx: seg_idx,
                                    });
                                }
                            } else if let Some((belt_id, seg_idx)) =
                                find_belt_segment_near(&self.blueprint.belts, w.x, w.y, hit_tol_m)
                            {
                                if let Some(belt) =
                                    self.blueprint.belts.iter().find(|b| b.id == belt_id)
                                {
                                    self.selection = Some(Selection::Belt(belt_id));
                                    self.conduit_drag_mode = Some(ConduitDragMode::SlideSegment {
                                        id: belt_id,
                                        is_pipe: false,
                                        orig_points: belt.points.clone(),
                                        orig_seg_idx: seg_idx,
                                    });
                                }
                            }
                        }
                    }
                }

                if response.dragged_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
                        match self.conduit_drag_mode.clone() {
                            Some(ConduitDragMode::SlideSegment {
                                id,
                                is_pipe,
                                orig_points,
                                orig_seg_idx,
                            }) => {
                                let nx = self.snap_val(w.x);
                                let ny = self.snap_val(w.y);
                                let slid = slide_belt_segment(&orig_points, orig_seg_idx, [nx, ny]);
                                if is_pipe {
                                    if let Some(pipe) =
                                        self.blueprint.pipes.iter_mut().find(|p| p.id == id)
                                    {
                                        pipe.points = slid;
                                    }
                                } else if let Some(belt) =
                                    self.blueprint.belts.iter_mut().find(|b| b.id == id)
                                {
                                    belt.points = slid;
                                }
                            }
                            Some(ConduitDragMode::ReconnectEnd {
                                id,
                                is_pipe,
                                is_start,
                            }) => {
                                if is_pipe {
                                    self.reconnect_pipe_endpoint(id, is_start, w.x, w.y);
                                } else {
                                    self.reconnect_belt_endpoint(id, is_start, w.x, w.y);
                                }
                            }
                            None => {
                                if let Some(drag_id) = self.dragging_building_id {
                                    let nx = self.snap_val(w.x + self.drag_offset.x);
                                    let ny = self.snap_val(w.y + self.drag_offset.y);
                                    if let Some(idx) = self
                                        .blueprint
                                        .buildings
                                        .iter()
                                        .position(|b| b.id == drag_id)
                                    {
                                        let changed =
                                            (self.blueprint.buildings[idx].x - nx).abs() > 0.01
                                                || (self.blueprint.buildings[idx].y - ny).abs()
                                                    > 0.01;
                                        if changed {
                                            let mut test = self.blueprint.buildings[idx].clone();
                                            test.x = nx;
                                            test.y = ny;
                                            if !self.blueprint.overlaps_any(&test, Some(drag_id)) {
                                                self.blueprint.buildings[idx].x = nx;
                                                self.blueprint.buildings[idx].y = ny;
                                                self.blueprint.reroute_connected_belts(
                                                    drag_id,
                                                    self.opt_config.allow_belt_overlap,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                if response.drag_stopped_by(PointerButton::Primary) {
                    self.dragging_building_id = None;
                    self.conduit_drag_mode = None;
                }
            }
        }
    }

    fn draw_canvas(&self, painter: &egui::Painter, rect: Rect, hover_pos: Option<Pos2>) {
        // 1. 8x8m foundation grid & 2x2m sub-grid
        let top_left_w = self.screen_to_world(rect, rect.min);
        let bot_right_w = self.screen_to_world(rect, rect.max);

        let fx0 = (top_left_w.x / FOUNDATION_SIZE_M).floor() as i32 - 1;
        let fy0 = (top_left_w.y / FOUNDATION_SIZE_M).floor() as i32 - 1;
        let fx1 = (bot_right_w.x / FOUNDATION_SIZE_M).ceil() as i32 + 1;
        let fy1 = (bot_right_w.y / FOUNDATION_SIZE_M).ceil() as i32 + 1;

        if self.px_per_m < 2.0 {
            for &(rx0, ry0, rx1, ry1) in &self.bp_cache.foundation_rects {
                if rx1 < fx0 || rx0 > fx1 || ry1 < fy0 || ry0 > fy1 {
                    continue;
                }
                let (x0, y0, _, _) = Blueprint::foundation_rect_m(rx0, ry0);
                let (_, _, x1, y1) = Blueprint::foundation_rect_m(rx1, ry1);
                let p0 = self.world_to_screen(rect, x0, y0);
                let p1 = self.world_to_screen(rect, x1, y1);
                painter.rect_filled(
                    Rect::from_min_max(p0, p1),
                    Rounding::ZERO,
                    Color32::from_rgb(38, 46, 58),
                );
            }
        } else {
            for &(fx, fy) in &self.blueprint.foundations {
                if fx < fx0 || fx > fx1 || fy < fy0 || fy > fy1 {
                    continue;
                }
                let (x0, y0, x1, y1) = Blueprint::foundation_rect_m(fx, fy);
                let p0 = self.world_to_screen(rect, x0, y0);
                let p1 = self.world_to_screen(rect, x1, y1);
                let f_rect = Rect::from_min_max(p0, p1);
                painter.rect(
                    f_rect,
                    Rounding::same(2.0),
                    Color32::from_rgb(38, 46, 58),
                    Stroke::new(1.2_f32, Color32::from_rgb(76, 90, 110)),
                );
                if self.px_per_m >= 9.0 {
                    painter.text(
                        p0 + Vec2::new(4.0, 3.0),
                        Align2::LEFT_TOP,
                        format!("F{},{}", fx, fy),
                        FontId::monospace(10.5),
                        Color32::from_rgb(105, 120, 142),
                    );
                }
            }
        }

        if self.px_per_m >= 12.0 {
            let sx0 = (top_left_w.x / 2.0).floor() as i32;
            let sy0 = (top_left_w.y / 2.0).floor() as i32;
            let sx1 = (bot_right_w.x / 2.0).ceil() as i32;
            let sy1 = (bot_right_w.y / 2.0).ceil() as i32;
            let sub_stroke = Stroke::new(0.6_f32, Color32::from_rgba_unmultiplied(120, 140, 165, 22));
            for gx in sx0..=sx1 {
                let x = gx as f32 * 2.0;
                let a = self.world_to_screen(rect, x, top_left_w.y);
                let b = self.world_to_screen(rect, x, bot_right_w.y);
                painter.line_segment([a, b], sub_stroke);
            }
            for gy in sy0..=sy1 {
                let y = gy as f32 * 2.0;
                let a = self.world_to_screen(rect, top_left_w.x, y);
                let b = self.world_to_screen(rect, bot_right_w.x, y);
                painter.line_segment([a, b], sub_stroke);
            }
        }

        let grid_step_f: i32 = if self.px_per_m < 1.0 {
            4
        } else if self.px_per_m < 2.0 {
            2
        } else {
            1
        };
        let gx0 = fx0.div_euclid(grid_step_f) * grid_step_f;
        let gy0 = fy0.div_euclid(grid_step_f) * grid_step_f;
        let grid_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(120, 140, 168, 52));
        for fx in (gx0..=fx1).step_by(grid_step_f as usize) {
            let x = fx as f32 * FOUNDATION_SIZE_M;
            let a = self.world_to_screen(rect, x, top_left_w.y);
            let b = self.world_to_screen(rect, x, bot_right_w.y);
            painter.line_segment([a, b], grid_stroke);
        }
        for fy in (gy0..=fy1).step_by(grid_step_f as usize) {
            let y = fy as f32 * FOUNDATION_SIZE_M;
            let a = self.world_to_screen(rect, top_left_w.x, y);
            let b = self.world_to_screen(rect, bot_right_w.x, y);
            painter.line_segment([a, b], grid_stroke);
        }

        // 2. Existing belts & pipes + overhead bridge markers (viewport-culled)
        let view_min_x = top_left_w.x - 16.0;
        let view_max_x = bot_right_w.x + 16.0;
        let view_min_y = top_left_w.y - 16.0;
        let view_max_y = bot_right_w.y + 16.0;
        let path_visible = |pts: &[[f32; 2]]| -> bool {
            pts.windows(2).any(|w| {
                let x0 = w[0][0].min(w[1][0]);
                let x1 = w[0][0].max(w[1][0]);
                let y0 = w[0][1].min(w[1][1]);
                let y1 = w[0][1].max(w[1][1]);
                x1 >= view_min_x && x0 <= view_max_x && y1 >= view_min_y && y0 <= view_max_y
            })
        };
        for belt in &self.blueprint.belts {
            if !path_visible(&belt.points) {
                continue;
            }
            let is_sel = self.selection == Some(Selection::Belt(belt.id));
            self.draw_belt(painter, rect, belt, is_sel);
        }
        for pipe in &self.blueprint.pipes {
            if !path_visible(&pipe.points) {
                continue;
            }
            let is_sel = self.selection == Some(Selection::Pipe(pipe.id));
            self.draw_pipe(painter, rect, pipe, is_sel);
        }

        for &crossing in &self.bp_cache.crossings {
            if crossing[0] < view_min_x
                || crossing[0] > view_max_x
                || crossing[1] < view_min_y
                || crossing[1] > view_max_y
            {
                continue;
            }
            let sp = self.world_to_screen(rect, crossing[0], crossing[1]);
            painter.circle_filled(sp, 4.0, Color32::from_rgb(18, 22, 29));
            painter.circle_stroke(
                sp,
                4.0,
                Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(175, 192, 215, 180)),
            );
        }

        // Active belt draft preview
        if self.tool == ToolMode::Belt && !self.belt_draft_anchors.is_empty() {
            let mut preview_anchors = self.belt_draft_anchors.clone();
            if let Some(hp) = hover_pos {
                let w = self.screen_to_world(rect, hp);
                let (cursor_anchor, _) = self.snap_to_nearby_anchor(w.x, w.y, PortMedium::Belt);
                preview_anchors.push(cursor_anchor);
            }
            let routed = self.build_belt_polyline(&preview_anchors);
            let pts: Vec<Pos2> = routed
                .iter()
                .map(|p| self.world_to_screen(rect, p[0], p[1]))
                .collect();
            for win in pts.windows(2) {
                painter.line_segment(
                    [win[0], win[1]],
                    Stroke::new(3.0_f32, Color32::from_rgba_unmultiplied(250, 149, 73, 195)),
                );
            }
        }

        // Active pipe draft preview (tubular cyan casing)
        if self.tool == ToolMode::Pipe && !self.pipe_draft_anchors.is_empty() {
            let mut preview_anchors = self.pipe_draft_anchors.clone();
            if let Some(hp) = hover_pos {
                let w = self.screen_to_world(rect, hp);
                let (cursor_anchor, _) = self.snap_to_nearby_anchor(w.x, w.y, PortMedium::Pipe);
                preview_anchors.push(cursor_anchor);
            }
            let routed = self.build_belt_polyline(&preview_anchors);
            let pts: Vec<Pos2> = routed
                .iter()
                .map(|p| self.world_to_screen(rect, p[0], p[1]))
                .collect();
            let p_col = pipe_color(self.pipe_tier);
            for win in pts.windows(2) {
                painter.line_segment(
                    [win[0], win[1]],
                    Stroke::new(6.0_f32, Color32::from_rgba_unmultiplied(14, 24, 34, 210)),
                );
                painter.line_segment(
                    [win[0], win[1]],
                    Stroke::new(
                        3.6_f32,
                        Color32::from_rgba_unmultiplied(p_col.r(), p_col.g(), p_col.b(), 215),
                    ),
                );
                painter.line_segment(
                    [win[0], win[1]],
                    Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(235, 252, 255, 175)),
                );
            }
        }

        // 3. Placed buildings
        let hovered_port = if matches!(self.tool, ToolMode::Select | ToolMode::Belt | ToolMode::Pipe)
        {
            let filter = match self.tool {
                ToolMode::Belt => Some(PortMedium::Belt),
                ToolMode::Pipe => Some(PortMedium::Pipe),
                _ => None,
            };
            hover_pos.and_then(|hp| {
                let w = self.screen_to_world(rect, hp);
                self.find_port_with_index_near(w.x, w.y, filter)
                    .map(|(bid, _, p)| (bid, p))
            })
        } else {
            None
        };
        let overlaps = &self.bp_cache.overlaps;
        for b in &self.blueprint.buildings {
            let (bx0, by0, bx1, by1) = b.bounds();
            if bx1 < view_min_x || bx0 > view_max_x || by1 < view_min_y || by0 > view_max_y {
                continue;
            }
            let is_sel = self.selection == Some(Selection::Building(b.id));
            let is_bad = overlaps.contains(&b.id);
            let port_hl = hovered_port
                .as_ref()
                .and_then(|(bid, p)| (*bid == b.id).then_some(*p));
            self.draw_building(painter, rect, b, is_sel, is_bad, false, port_hl);
        }

        // 4. Ghost placement preview
        if let Some(hp) = hover_pos {
            let w = self.screen_to_world(rect, hp);
            if self.tool == ToolMode::Foundation {
                let (fx, fy) = Blueprint::world_to_foundation(w.x, w.y);
                let (x0, y0, x1, y1) = Blueprint::foundation_rect_m(fx, fy);
                let r = Rect::from_min_max(
                    self.world_to_screen(rect, x0, y0),
                    self.world_to_screen(rect, x1, y1),
                );
                painter.rect_stroke(
                    r,
                    Rounding::same(2.0),
                    Stroke::new(2.0_f32, Color32::from_rgb(250, 149, 73)),
                );
            } else if self.tool == ToolMode::Build {
                let sx = self.snap_val(w.x);
                let sy = self.snap_val(w.y);
                let ghost = PlacedBuilding {
                    id: 0,
                    kind: self.build_kind,
                    x: sx,
                    y: sy,
                    rotation: self.build_rotation,
                    recipe: None,
                    clock_pct: 100.0,
                    node_purity: None,
                };
                let bad = self.blueprint.overlaps_any(&ghost, None);
                self.draw_building(painter, rect, &ghost, false, bad, true, None);
            }
        }

        // 5. Hover belt / pipe tooltip (tier, capacity, load & Wokwi edit hint)
        if self.conduit_drag_mode.is_none() && self.dragging_building_id.is_none() {
            if let Some(hp) = hover_pos {
                let w = self.screen_to_world(rect, hp);
                let over_building = self
                    .blueprint
                    .buildings
                    .iter()
                    .any(|b| b.contains_point(w.x, w.y));
                let hit_tol_m = (10.0 / self.px_per_m).clamp(0.6, 2.0);
                if !over_building {
                    if let Some(pipe_id) = find_pipe_near(&self.blueprint.pipes, w.x, w.y, hit_tol_m)
                    {
                        if let Some(pipe) = self.blueprint.pipes.iter().find(|p| p.id == pipe_id) {
                            self.draw_pipe_hover_tooltip(painter, rect, hp, pipe);
                        }
                    } else if let Some(belt_id) =
                        find_belt_near(&self.blueprint.belts, w.x, w.y, hit_tol_m)
                    {
                        if let Some(belt) = self.blueprint.belts.iter().find(|b| b.id == belt_id) {
                            self.draw_belt_hover_tooltip(painter, rect, hp, belt);
                        }
                    }
                }
            }
        }
    }

    fn ui_optimizer_progress_hud(&mut self, ctx: &egui::Context, canvas_rect: Rect) {
        let Some(prog) = self.opt_job_progress.clone() else {
            return;
        };
        egui::Area::new(egui::Id::new("optimizer_progress_hud"))
            .fixed_pos(Pos2::new(canvas_rect.center().x, canvas_rect.min.y + 16.0))
            .pivot(Align2::CENTER_TOP)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(20, 26, 36, 240))
                    .stroke(Stroke::new(1.4_f32, Color32::from_rgb(250, 149, 73)))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                    .show(ui, |ui| {
                        ui.set_min_width(300.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new(&prog.stage)
                                    .strong()
                                    .size(13.0)
                                    .color(Color32::from_rgb(250, 195, 110)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("Cancel").clicked() {
                                        self.cancel_optimizer_job();
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                        ui.add(
                            egui::ProgressBar::new(prog.fraction.clamp(0.0, 1.0))
                                .show_percentage()
                                .animate(true),
                        );
                        if !prog.detail.is_empty() {
                            ui.add_space(2.0);
                            ui.label(
                                egui::RichText::new(&prog.detail)
                                    .size(11.5)
                                    .color(Color32::from_rgb(175, 190, 212)),
                            );
                        }
                    });
            });
    }

    fn ui_belt_legend_hud(&mut self, ctx: &egui::Context, canvas_rect: Rect) {
        self.hovered_legend_tier = None;
        self.hovered_legend_pipe_tier = None;
        egui::Area::new(egui::Id::new("belt_tier_legend_hud"))
            .fixed_pos(Pos2::new(canvas_rect.max.x - 10.0, canvas_rect.min.y + 10.0))
            .pivot(Align2::RIGHT_TOP)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(Color32::from_rgba_unmultiplied(20, 25, 33, 224))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(60, 72, 90)))
                    .rounding(Rounding::same(6.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("Conveyors & Pipes (click: brush · hover: highlight)")
                                .size(10.5)
                                .color(Color32::from_rgb(160, 174, 196)),
                        );
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for t in BeltTier::ALL {
                                let c = belt_color(t);
                                let active = self.tool == ToolMode::Belt && self.belt_tier == t;
                                let chevrons = match t {
                                    BeltTier::Mk1 => ">",
                                    BeltTier::Mk2 | BeltTier::Mk3 => ">>",
                                    BeltTier::Mk4 | BeltTier::Mk5 | BeltTier::Mk6 => ">>>",
                                };
                                let label = format!(
                                    "{} {} {:.0}",
                                    chevrons,
                                    t.short_label(),
                                    t.capacity_per_min()
                                );
                                let btn = egui::Button::new(
                                    egui::RichText::new(label)
                                        .size(10.5)
                                        .strong()
                                        .color(if active {
                                            Color32::from_rgb(16, 20, 26)
                                        } else {
                                            c
                                        }),
                                )
                                .fill(if active {
                                    c
                                } else {
                                    Color32::from_rgb(30, 36, 46)
                                })
                                .stroke(Stroke::new(1.2_f32, c))
                                .rounding(Rounding::same(4.0));
                                let resp = ui.add(btn);
                                if resp.hovered() {
                                    self.hovered_legend_tier = Some(t);
                                }
                                if resp.clicked() {
                                    self.belt_tier = t;
                                    self.tool = ToolMode::Belt;
                                }
                            }
                        });
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            ui.label(
                                egui::RichText::new("Pipes:")
                                    .size(10.5)
                                    .color(Color32::from_rgb(140, 196, 224)),
                            );
                            for pt in PipeTier::ALL {
                                let active = self.tool == ToolMode::Pipe && self.pipe_tier == pt;
                                let resp = pipe_hud_button(ui, pt, active);
                                if resp.hovered() {
                                    self.hovered_legend_pipe_tier = Some(pt);
                                }
                                if resp.clicked() {
                                    self.pipe_tier = pt;
                                    self.tool = ToolMode::Pipe;
                                }
                            }
                        });
                    });
            });
    }

    fn ui_item_picker_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_item_picker;
        let mut chosen: Option<(ItemId, bool)> = None;
        let shift_held = ctx.input(|i| i.modifiers.shift);
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            open = false;
        }

        egui::Window::new("Select Target Material")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(480.0)
            .default_height(460.0)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Search:")
                            .strong()
                            .color(Color32::from_rgb(200, 212, 230)),
                    );
                    let search_resp = ui.add(
                        egui::TextEdit::singleline(&mut self.item_picker_query)
                            .hint_text("Type name, fluid, or machine (e.g. plastic, blender)...")
                            .desired_width(ui.available_width() - 56.0),
                    );
                    if self.item_picker_focus_search {
                        search_resp.request_focus();
                        self.item_picker_focus_search = false;
                    }
                    if ui.button("Clear").clicked() {
                        self.item_picker_query.clear();
                        search_resp.request_focus();
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    if ui
                        .selectable_label(self.item_picker_category.is_none(), "All")
                        .clicked()
                    {
                        self.item_picker_category = None;
                    }
                    for cat in ItemCategory::ALL {
                        let sel = self.item_picker_category == Some(cat);
                        if ui.selectable_label(sel, cat.label()).clicked() {
                            self.item_picker_category = Some(cat);
                        }
                    }
                });

                ui.label(
                    egui::RichText::new("Click a material to select it · Shift+Click to add it and keep picking")
                        .size(11.0)
                        .color(Color32::from_rgb(142, 158, 180)),
                );
                ui.separator();

                let q = self.item_picker_query.trim().to_lowercase();
                let filtered: Vec<ItemId> = ItemId::ALL_CRAFTABLE
                    .iter()
                    .copied()
                    .filter(|&it| {
                        if let Some(cat) = self.item_picker_category {
                            if it.category() != cat {
                                return false;
                            }
                        }
                        if q.is_empty() {
                            return true;
                        }
                        let bld_name = default_recipe_for_item(it, self.opt_config.use_cast_screw)
                            .map(|r| r.building.label())
                            .unwrap_or("");
                        it.label().to_lowercase().contains(&q)
                            || it.short_label().to_lowercase().contains(&q)
                            || it.category().label().to_lowercase().contains(&q)
                            || bld_name.to_lowercase().contains(&q)
                            || (it.is_fluid() && "fluid pipe liquid gas".contains(&q))
                    })
                    .collect();

                if filtered.is_empty() {
                    ui.add_space(16.0);
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            egui::RichText::new("No matching materials found.")
                                .color(Color32::from_rgb(165, 178, 198)),
                        );
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(340.0)
                        .show(ui, |ui| {
                            let avail_w = ui.available_width();
                            let cols = if avail_w >= 410.0 { 2 } else { 1 };
                            let card_w = ((avail_w - 8.0 * (cols as f32 - 1.0)) / cols as f32)
                                .max(180.0);

                            for row in filtered.chunks(cols) {
                                ui.horizontal(|ui| {
                                    for &item in row {
                                        let is_cur = self.opt_new_item == item;
                                        let bld_lbl = default_recipe_for_item(
                                            item,
                                            self.opt_config.use_cast_screw,
                                        )
                                        .map(|r| r.building.short_label())
                                        .unwrap_or("Craft");
                                        let sub = if item.is_fluid() {
                                            format!("{bld_lbl} · Fluid (m³/m)")
                                        } else {
                                            format!("{bld_lbl} · {}", item.category().label())
                                        };
                                        if item_picker_card(
                                            ui,
                                            item,
                                            &sub,
                                            is_cur,
                                            card_w,
                                            &mut self.icon_cache,
                                        )
                                        .clicked()
                                        {
                                            chosen = Some((item, shift_held));
                                        }
                                    }
                                });
                                ui.add_space(4.0);
                            }
                        });
                }
            });

        if let Some((item, add_now)) = chosen {
            self.opt_new_item = item;
            if add_now {
                if let Some(existing) = self
                    .opt_config
                    .targets
                    .iter_mut()
                    .find(|(it, _)| *it == item)
                {
                    existing.1 += self.opt_new_rate;
                } else {
                    self.opt_config.targets.push((item, self.opt_new_rate));
                }
                self.status_msg = Some((
                    format!(
                        "Added {:.0}{} {} to Target Outputs.",
                        self.opt_new_rate,
                        item.unit_suffix(),
                        item.label()
                    ),
                    false,
                ));
            } else {
                open = false;
            }
        }
        self.show_item_picker = open;
    }

    fn reroute_single_belt(&mut self, belt_id: u64) {
        self.blueprint.repair_belt_port_links();
        let Some(idx) = self.blueprint.belts.iter().position(|b| b.id == belt_id) else {
            return;
        };
        let belt = self.blueprint.belts[idx].clone();
        if belt.points.len() < 2 {
            return;
        }
        let start_anchor = match (belt.from_building, belt.from_port_idx) {
            (Some(bid), Some(pidx)) => self
                .blueprint
                .get_world_port(bid, pidx)
                .map(|wp| PortAnchor::directed([wp.x, wp.y], [wp.dir_x, wp.dir_y]))
                .unwrap_or_else(|| PortAnchor::free(belt.points[0])),
            _ => PortAnchor::free(belt.points[0]),
        };
        let end_anchor = match (belt.to_building, belt.to_port_idx) {
            (Some(bid), Some(pidx)) => self
                .blueprint
                .get_world_port(bid, pidx)
                .map(|wp| PortAnchor::directed([wp.x, wp.y], [wp.dir_x, wp.dir_y]))
                .unwrap_or_else(|| PortAnchor::free(*belt.points.last().unwrap())),
            _ => PortAnchor::free(*belt.points.last().unwrap()),
        };
        let other_paths: Vec<Vec<[f32; 2]>> = self
            .blueprint
            .belts
            .iter()
            .filter(|b| b.id != belt_id)
            .map(|b| b.points.clone())
            .chain(self.blueprint.pipes.iter().map(|p| p.points.clone()))
            .collect();
        let path_refs: Vec<&[[f32; 2]]> = other_paths.iter().map(|v| v.as_slice()).collect();
        self.blueprint.belts[idx].points = route_conduit(
            start_anchor,
            end_anchor,
            &self.blueprint.buildings,
            &path_refs,
            self.opt_config.allow_belt_overlap,
        );
    }

    fn reroute_single_pipe(&mut self, pipe_id: u64) {
        self.blueprint.repair_belt_port_links();
        let Some(idx) = self.blueprint.pipes.iter().position(|p| p.id == pipe_id) else {
            return;
        };
        let pipe = self.blueprint.pipes[idx].clone();
        if pipe.points.len() < 2 {
            return;
        }
        let start_anchor = match (pipe.from_building, pipe.from_port_idx) {
            (Some(bid), Some(pidx)) => self
                .blueprint
                .get_world_port(bid, pidx)
                .map(|wp| PortAnchor::directed([wp.x, wp.y], [wp.dir_x, wp.dir_y]))
                .unwrap_or_else(|| PortAnchor::free(pipe.points[0])),
            _ => PortAnchor::free(pipe.points[0]),
        };
        let end_anchor = match (pipe.to_building, pipe.to_port_idx) {
            (Some(bid), Some(pidx)) => self
                .blueprint
                .get_world_port(bid, pidx)
                .map(|wp| PortAnchor::directed([wp.x, wp.y], [wp.dir_x, wp.dir_y]))
                .unwrap_or_else(|| PortAnchor::free(*pipe.points.last().unwrap())),
            _ => PortAnchor::free(*pipe.points.last().unwrap()),
        };
        let other_paths: Vec<Vec<[f32; 2]>> = self
            .blueprint
            .belts
            .iter()
            .map(|b| b.points.clone())
            .chain(
                self.blueprint
                    .pipes
                    .iter()
                    .filter(|p| p.id != pipe_id)
                    .map(|p| p.points.clone()),
            )
            .collect();
        let path_refs: Vec<&[[f32; 2]]> = other_paths.iter().map(|v| v.as_slice()).collect();
        self.blueprint.pipes[idx].points = route_conduit(
            start_anchor,
            end_anchor,
            &self.blueprint.buildings,
            &path_refs,
            self.opt_config.allow_belt_overlap,
        );
    }

    fn reconnect_belt_endpoint(&mut self, belt_id: u64, is_start: bool, wx: f32, wy: f32) {
        self.blueprint.repair_belt_port_links();
        let (new_anchor, target) = self.snap_to_nearby_anchor(wx, wy, PortMedium::Belt);
        let Some(idx) = self.blueprint.belts.iter().position(|b| b.id == belt_id) else {
            return;
        };

        if is_start {
            self.blueprint.belts[idx].from_building = target.map(|(bid, _)| bid);
            self.blueprint.belts[idx].from_port_idx = target.map(|(_, pidx)| pidx);
        } else {
            self.blueprint.belts[idx].to_building = target.map(|(bid, _)| bid);
            self.blueprint.belts[idx].to_port_idx = target.map(|(_, pidx)| pidx);
        }

        let belt = self.blueprint.belts[idx].clone();
        let start_anchor = if is_start {
            new_anchor
        } else {
            match (belt.from_building, belt.from_port_idx) {
                (Some(bid), Some(pidx)) => self
                    .blueprint
                    .get_world_port(bid, pidx)
                    .map(|wp| PortAnchor::directed([wp.x, wp.y], [wp.dir_x, wp.dir_y]))
                    .unwrap_or_else(|| PortAnchor::free(belt.points[0])),
                _ => PortAnchor::free(belt.points[0]),
            }
        };
        let end_anchor = if !is_start {
            new_anchor
        } else {
            match (belt.to_building, belt.to_port_idx) {
                (Some(bid), Some(pidx)) => self
                    .blueprint
                    .get_world_port(bid, pidx)
                    .map(|wp| PortAnchor::directed([wp.x, wp.y], [wp.dir_x, wp.dir_y]))
                    .unwrap_or_else(|| PortAnchor::free(*belt.points.last().unwrap())),
                _ => PortAnchor::free(*belt.points.last().unwrap()),
            }
        };

        let other_paths: Vec<Vec<[f32; 2]>> = self
            .blueprint
            .belts
            .iter()
            .filter(|b| b.id != belt_id)
            .map(|b| b.points.clone())
            .chain(self.blueprint.pipes.iter().map(|p| p.points.clone()))
            .collect();
        let path_refs: Vec<&[[f32; 2]]> = other_paths.iter().map(|v| v.as_slice()).collect();
        self.blueprint.belts[idx].points = route_conduit(
            start_anchor,
            end_anchor,
            &self.blueprint.buildings,
            &path_refs,
            self.opt_config.allow_belt_overlap,
        );
    }

    fn reconnect_pipe_endpoint(&mut self, pipe_id: u64, is_start: bool, wx: f32, wy: f32) {
        self.blueprint.repair_belt_port_links();
        let (new_anchor, target) = self.snap_to_nearby_anchor(wx, wy, PortMedium::Pipe);
        let Some(idx) = self.blueprint.pipes.iter().position(|p| p.id == pipe_id) else {
            return;
        };

        if is_start {
            self.blueprint.pipes[idx].from_building = target.map(|(bid, _)| bid);
            self.blueprint.pipes[idx].from_port_idx = target.map(|(_, pidx)| pidx);
        } else {
            self.blueprint.pipes[idx].to_building = target.map(|(bid, _)| bid);
            self.blueprint.pipes[idx].to_port_idx = target.map(|(_, pidx)| pidx);
        }

        let pipe = self.blueprint.pipes[idx].clone();
        let start_anchor = if is_start {
            new_anchor
        } else {
            match (pipe.from_building, pipe.from_port_idx) {
                (Some(bid), Some(pidx)) => self
                    .blueprint
                    .get_world_port(bid, pidx)
                    .map(|wp| PortAnchor::directed([wp.x, wp.y], [wp.dir_x, wp.dir_y]))
                    .unwrap_or_else(|| PortAnchor::free(pipe.points[0])),
                _ => PortAnchor::free(pipe.points[0]),
            }
        };
        let end_anchor = if !is_start {
            new_anchor
        } else {
            match (pipe.to_building, pipe.to_port_idx) {
                (Some(bid), Some(pidx)) => self
                    .blueprint
                    .get_world_port(bid, pidx)
                    .map(|wp| PortAnchor::directed([wp.x, wp.y], [wp.dir_x, wp.dir_y]))
                    .unwrap_or_else(|| PortAnchor::free(*pipe.points.last().unwrap())),
                _ => PortAnchor::free(*pipe.points.last().unwrap()),
            }
        };

        let other_paths: Vec<Vec<[f32; 2]>> = self
            .blueprint
            .belts
            .iter()
            .map(|b| b.points.clone())
            .chain(
                self.blueprint
                    .pipes
                    .iter()
                    .filter(|p| p.id != pipe_id)
                    .map(|p| p.points.clone()),
            )
            .collect();
        let path_refs: Vec<&[[f32; 2]]> = other_paths.iter().map(|v| v.as_slice()).collect();
        self.blueprint.pipes[idx].points = route_conduit(
            start_anchor,
            end_anchor,
            &self.blueprint.buildings,
            &path_refs,
            self.opt_config.allow_belt_overlap,
        );
    }

    fn draw_pipe_hover_tooltip(
        &self,
        painter: &egui::Painter,
        canvas_rect: Rect,
        cursor: Pos2,
        pipe: &PipeSegment,
    ) {
        let color = pipe_color(pipe.tier);
        let cap = pipe.tier.capacity_per_min();
        let line1 = format!("{} · {:.0} m³/min max", pipe.tier.short_label(), cap);
        let line2 = if let Some(rate) = pipe.rate_per_min {
            let fluid_name = pipe.fluid.map(|i| i.label()).unwrap_or("Fluid");
            let pct = (rate / cap) * 100.0;
            format!("{}: {:.1} m³/min ({:.0}% load)", fluid_name, rate, pct)
        } else {
            "Manual pipeline (no auto-rate)".to_string()
        };
        let line3 = "Drag segment: slide · Double-click: bend · Drag ends: reconnect";

        let box_w = 328.0_f32;
        let box_h = 58.0_f32;
        let mut min_x = cursor.x + 14.0;
        let mut min_y = cursor.y + 14.0;
        if min_x + box_w > canvas_rect.max.x - 8.0 {
            min_x = (cursor.x - box_w - 10.0).max(canvas_rect.min.x + 8.0);
        }
        if min_y + box_h > canvas_rect.max.y - 8.0 {
            min_y = (cursor.y - box_h - 10.0).max(canvas_rect.min.y + 8.0);
        }
        let tip_rect = Rect::from_min_size(Pos2::new(min_x, min_y), Vec2::new(box_w, box_h));
        painter.rect(
            tip_rect,
            Rounding::same(7.0),
            Color32::from_rgba_unmultiplied(14, 22, 32, 242),
            Stroke::new(1.4_f32, color),
        );
        painter.text(
            Pos2::new(tip_rect.min.x + 8.0, tip_rect.min.y + 8.0),
            Align2::LEFT_TOP,
            line1,
            FontId::proportional(12.5),
            color,
        );
        painter.text(
            Pos2::new(tip_rect.min.x + 8.0, tip_rect.min.y + 24.0),
            Align2::LEFT_TOP,
            line2,
            FontId::monospace(11.5),
            Color32::from_rgb(224, 244, 252),
        );
        painter.text(
            Pos2::new(tip_rect.min.x + 8.0, tip_rect.min.y + 40.0),
            Align2::LEFT_TOP,
            line3,
            FontId::proportional(10.5),
            Color32::from_rgb(150, 175, 196),
        );
    }

    fn draw_belt_hover_tooltip(
        &self,
        painter: &egui::Painter,
        canvas_rect: Rect,
        cursor: Pos2,
        belt: &BeltSegment,
    ) {
        let color = belt_color(belt.tier);
        let cap = belt.tier.capacity_per_min();
        let line1 = format!("{} Conveyor · {:.0}/min max", belt.tier.short_label(), cap);
        let line2 = if let Some(rate) = belt.rate_per_min {
            let item_name = belt.item.map(|i| i.label()).unwrap_or("Items");
            let pct = (rate / cap) * 100.0;
            format!("{}: {:.1}/min ({:.0}% load)", item_name, rate, pct)
        } else {
            "Manual belt (no auto-rate)".to_string()
        };
        let line3 = "Drag segment: slide · Double-click: bend · Drag ends: reconnect";

        let box_w = 322.0_f32;
        let box_h = 58.0_f32;
        let mut min_x = cursor.x + 14.0;
        let mut min_y = cursor.y + 14.0;
        if min_x + box_w > canvas_rect.max.x - 8.0 {
            min_x = (cursor.x - box_w - 10.0).max(canvas_rect.min.x + 8.0);
        }
        if min_y + box_h > canvas_rect.max.y - 8.0 {
            min_y = (cursor.y - box_h - 10.0).max(canvas_rect.min.y + 8.0);
        }
        let tip_rect = Rect::from_min_size(Pos2::new(min_x, min_y), Vec2::new(box_w, box_h));
        painter.rect(
            tip_rect,
            Rounding::same(5.0),
            Color32::from_rgba_unmultiplied(16, 20, 28, 240),
            Stroke::new(1.2_f32, color),
        );
        painter.text(
            Pos2::new(tip_rect.min.x + 8.0, tip_rect.min.y + 8.0),
            Align2::LEFT_TOP,
            line1,
            FontId::proportional(12.5),
            color,
        );
        painter.text(
            Pos2::new(tip_rect.min.x + 8.0, tip_rect.min.y + 24.0),
            Align2::LEFT_TOP,
            line2,
            FontId::monospace(11.5),
            Color32::from_rgb(230, 238, 248),
        );
        painter.text(
            Pos2::new(tip_rect.min.x + 8.0, tip_rect.min.y + 40.0),
            Align2::LEFT_TOP,
            line3,
            FontId::proportional(10.5),
            Color32::from_rgb(150, 165, 186),
        );
    }

    fn draw_belt(&self, painter: &egui::Painter, rect: Rect, belt: &BeltSegment, selected: bool) {
        if belt.points.len() < 2 {
            return;
        }
        let base_color = belt_color(belt.tier);
        let legend_match = self.hovered_legend_tier == Some(belt.tier);
        let dimmed = (self.hovered_legend_tier.is_some() || self.hovered_legend_pipe_tier.is_some())
            && !legend_match
            && !selected;
        let color = if dimmed {
            Color32::from_rgba_unmultiplied(base_color.r(), base_color.g(), base_color.b(), 65)
        } else {
            base_color
        };

        let tier_mult = match belt.tier {
            BeltTier::Mk1 => 0.24,
            BeltTier::Mk2 => 0.28,
            BeltTier::Mk3 => 0.32,
            BeltTier::Mk4 => 0.36,
            BeltTier::Mk5 => 0.40,
            BeltTier::Mk6 => 0.44,
        };
        let width = (self.px_per_m * tier_mult).clamp(1.3, 8.0);
        let screen_pts: Vec<Pos2> = belt
            .points
            .iter()
            .map(|p| self.world_to_screen(rect, p[0], p[1]))
            .collect();

        if selected {
            for win in screen_pts.windows(2) {
                painter.line_segment(
                    [win[0], win[1]],
                    Stroke::new(width + 4.0, Color32::from_rgb(255, 255, 255)),
                );
            }
        } else if legend_match {
            for win in screen_pts.windows(2) {
                painter.line_segment(
                    [win[0], win[1]],
                    Stroke::new(
                        width + 4.5,
                        Color32::from_rgba_unmultiplied(
                            base_color.r(),
                            base_color.g(),
                            base_color.b(),
                            110,
                        ),
                    ),
                );
            }
        }

        let chevron_count = match belt.tier {
            BeltTier::Mk1 => 1usize,
            BeltTier::Mk2 | BeltTier::Mk3 => 2usize,
            BeltTier::Mk4 | BeltTier::Mk5 | BeltTier::Mk6 => 3usize,
        };

        let mut best_seg_len = 0.0_f32;
        let mut best_seg_mid = screen_pts[0];
        for win in screen_pts.windows(2) {
            painter.line_segment([win[0], win[1]], Stroke::new(width, color));
            let v = win[1] - win[0];
            let len = v.length();
            let mid = win[0] + v * 0.5;
            if len > best_seg_len {
                best_seg_len = len;
                best_seg_mid = mid;
            }
            if len > 20.0 {
                let dir = v / len;
                let perp = Vec2::new(-dir.y, dir.x);
                let spacing = 6.5_f32;
                let start_off = -0.5 * (chevron_count as f32 - 1.0) * spacing;
                for ci in 0..chevron_count {
                    let c = mid + dir * (start_off + ci as f32 * spacing);
                    let tip = c + dir * 4.5;
                    let b1 = c - dir * 3.5 + perp * 3.8;
                    let b2 = c - dir * 3.5 - perp * 3.8;
                    painter.add(egui::Shape::convex_polygon(
                        vec![tip, b1, b2],
                        color,
                        Stroke::NONE,
                    ));
                }
            }
        }

        if self.sim_playing {
            self.draw_belt_flow_items(painter, rect, belt, dimmed);
        }

        if self.px_per_m >= 8.0 && (best_seg_len >= 26.0 || belt.rate_per_min.is_some()) {
            let label = if let Some(rate) = belt.rate_per_min {
                format!("{} · {:.0}/m", belt.tier.short_label(), rate)
            } else {
                belt.tier.short_label().to_string()
            };
            let badge_w = if belt.rate_per_min.is_some() { 68.0 } else { 38.0 };
            let bg = Rect::from_center_size(best_seg_mid, Vec2::new(badge_w, 15.0));
            painter.rect(
                bg,
                Rounding::same(3.0),
                Color32::from_rgba_unmultiplied(18, 22, 29, if dimmed { 110 } else { 235 }),
                Stroke::new(1.0_f32, color),
            );
            painter.text(
                best_seg_mid,
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(10.0),
                if dimmed {
                    Color32::from_rgba_unmultiplied(235, 240, 248, 90)
                } else {
                    Color32::from_rgb(235, 240, 248)
                },
            );
        }

        if selected {
            // Segment midpoint drag handles
            for win in screen_pts.windows(2) {
                let v = win[1] - win[0];
                let len = v.length();
                if len >= 18.0 {
                    let mid = win[0] + v * 0.5;
                    let dir = v / len;
                    let perp = Vec2::new(-dir.y, dir.x);
                    painter.circle_filled(mid, 4.2, Color32::from_rgb(250, 149, 73));
                    painter.circle_stroke(
                        mid,
                        4.2,
                        Stroke::new(1.2_f32, Color32::from_rgb(16, 20, 26)),
                    );
                    painter.line_segment(
                        [mid - perp * 5.5, mid + perp * 5.5],
                        Stroke::new(1.5_f32, Color32::WHITE),
                    );
                }
            }

            // Bend vertex handles
            for p in screen_pts.iter().skip(1).take(screen_pts.len().saturating_sub(2)) {
                painter.circle_filled(*p, 3.2, Color32::WHITE);
                painter.circle_stroke(*p, 3.2, Stroke::new(1.0_f32, Color32::from_rgb(20, 24, 32)));
            }

            // Reconnectable endpoint handles
            for end_pt in [screen_pts[0], *screen_pts.last().unwrap()] {
                painter.circle_filled(end_pt, 5.5, Color32::from_rgb(255, 255, 255));
                painter.circle_stroke(
                    end_pt,
                    5.5,
                    Stroke::new(2.0_f32, Color32::from_rgb(250, 149, 73)),
                );
            }
        }
    }

    fn draw_pipe(&self, painter: &egui::Painter, rect: Rect, pipe: &PipeSegment, selected: bool) {
        if pipe.points.len() < 2 {
            return;
        }
        let base_color = pipe_color(pipe.tier);
        let legend_match = self.hovered_legend_pipe_tier == Some(pipe.tier);
        let dimmed = (self.hovered_legend_tier.is_some() || self.hovered_legend_pipe_tier.is_some())
            && !legend_match
            && !selected;
        let alpha = if dimmed { 70 } else { 255 };
        let body_color = Color32::from_rgba_unmultiplied(
            base_color.r(),
            base_color.g(),
            base_color.b(),
            alpha,
        );
        let casing_color = Color32::from_rgba_unmultiplied(12, 22, 32, if dimmed { 90 } else { 245 });
        let highlight_color =
            Color32::from_rgba_unmultiplied(230, 250, 255, if dimmed { 40 } else { 155 });
        let flange_color = match pipe.tier {
            PipeTier::Mk1 => Color32::from_rgba_unmultiplied(228, 146, 82, alpha),
            PipeTier::Mk2 => Color32::from_rgba_unmultiplied(195, 240, 255, alpha),
        };

        let pipe_mult = match pipe.tier {
            PipeTier::Mk1 => 0.42,
            PipeTier::Mk2 => 0.50,
        };
        let width = (self.px_per_m * pipe_mult).clamp(2.8, 10.5);
        let casing_w = width + 3.2;
        let screen_pts: Vec<Pos2> = pipe
            .points
            .iter()
            .map(|p| self.world_to_screen(rect, p[0], p[1]))
            .collect();

        if selected {
            for win in screen_pts.windows(2) {
                painter.line_segment(
                    [win[0], win[1]],
                    Stroke::new(casing_w + 4.0, Color32::from_rgb(255, 255, 255)),
                );
            }
        } else if legend_match {
            for win in screen_pts.windows(2) {
                painter.line_segment(
                    [win[0], win[1]],
                    Stroke::new(
                        casing_w + 5.0,
                        Color32::from_rgba_unmultiplied(
                            base_color.r(),
                            base_color.g(),
                            base_color.b(),
                            120,
                        ),
                    ),
                );
            }
        }

        // 1. Dark outer metallic pipe casing + rounded elbow fittings
        for win in screen_pts.windows(2) {
            painter.line_segment([win[0], win[1]], Stroke::new(casing_w, casing_color));
        }
        for &pt in &screen_pts {
            painter.circle_filled(pt, casing_w * 0.5, casing_color);
        }

        // 2. Main tubular pipe body + rounded inner elbows
        let mut best_seg_len = 0.0_f32;
        let mut best_seg_mid = screen_pts[0];
        for win in screen_pts.windows(2) {
            painter.line_segment([win[0], win[1]], Stroke::new(width, body_color));
            let v = win[1] - win[0];
            let len = v.length();
            if len > best_seg_len {
                best_seg_len = len;
                best_seg_mid = win[0] + v * 0.5;
            }
        }
        for &pt in &screen_pts {
            painter.circle_filled(pt, width * 0.5, body_color);
        }

        // 3. Center specular highlight stripe (cylindrical 3D tube sheen)
        let sheen_w = (width * 0.28).max(1.0);
        for win in screen_pts.windows(2) {
            painter.line_segment([win[0], win[1]], Stroke::new(sheen_w, highlight_color));
        }

        // 4. Metallic pipe flange rings along straight runs (1 ring = Mk.1, 2 rings = Mk.2)
        if self.px_per_m >= 3.0 {
            let flange_half = casing_w * 0.58;
            let ring_stroke = Stroke::new((width * 0.28).clamp(1.3, 2.4), flange_color);
            for win in screen_pts.windows(2) {
                let v = win[1] - win[0];
                let len = v.length();
                if len < 18.0 {
                    continue;
                }
                let dir = v / len;
                let perp = Vec2::new(-dir.y, dir.x);
                let step = 30.0_f32;
                let count = ((len / step).floor() as usize).max(1);
                for ci in 1..=count {
                    let t = (ci as f32) / (count as f32 + 1.0);
                    let c = win[0] + v * t;
                    match pipe.tier {
                        PipeTier::Mk1 => {
                            painter.line_segment(
                                [c - perp * flange_half, c + perp * flange_half],
                                ring_stroke,
                            );
                        }
                        PipeTier::Mk2 => {
                            let c1 = c - dir * 2.2;
                            let c2 = c + dir * 2.2;
                            painter.line_segment(
                                [c1 - perp * flange_half, c1 + perp * flange_half],
                                ring_stroke,
                            );
                            painter.line_segment(
                                [c2 - perp * flange_half, c2 + perp * flange_half],
                                ring_stroke,
                            );
                        }
                    }
                }
            }
        }

        if self.sim_playing {
            self.draw_pipe_flow_simulation(painter, rect, pipe, width, dimmed);
        }

        // 5. Rounded fluid badge
        if self.px_per_m >= 7.5 && (best_seg_len >= 28.0 || pipe.rate_per_min.is_some()) {
            let label = if let Some(rate) = pipe.rate_per_min {
                format!("{} · {:.0} m³", pipe.tier.badge_label(), rate)
            } else {
                pipe.tier.badge_label().to_string()
            };
            let badge_w = if pipe.rate_per_min.is_some() { 82.0 } else { 44.0 };
            let bg = Rect::from_center_size(best_seg_mid, Vec2::new(badge_w, 16.0));
            painter.rect(
                bg,
                Rounding::same(8.0),
                Color32::from_rgba_unmultiplied(12, 24, 36, if dimmed { 110 } else { 242 }),
                Stroke::new(1.2_f32, body_color),
            );
            painter.text(
                best_seg_mid,
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(10.0),
                if dimmed {
                    Color32::from_rgba_unmultiplied(220, 245, 255, 90)
                } else {
                    Color32::from_rgb(224, 246, 255)
                },
            );
        }

        // 6. Wokwi handles when selected
        if selected {
            for win in screen_pts.windows(2) {
                let v = win[1] - win[0];
                let len = v.length();
                if len >= 18.0 {
                    let mid = win[0] + v * 0.5;
                    let dir = v / len;
                    let perp = Vec2::new(-dir.y, dir.x);
                    painter.circle_filled(mid, 4.4, Color32::from_rgb(250, 149, 73));
                    painter.circle_stroke(
                        mid,
                        4.4,
                        Stroke::new(1.2_f32, Color32::from_rgb(16, 20, 26)),
                    );
                    painter.line_segment(
                        [mid - perp * 5.8, mid + perp * 5.8],
                        Stroke::new(1.5_f32, Color32::WHITE),
                    );
                }
            }
            for p in screen_pts.iter().skip(1).take(screen_pts.len().saturating_sub(2)) {
                painter.circle_filled(*p, 3.4, Color32::WHITE);
                painter.circle_stroke(*p, 3.4, Stroke::new(1.0_f32, Color32::from_rgb(16, 24, 34)));
            }
            for end_pt in [screen_pts[0], *screen_pts.last().unwrap()] {
                painter.circle_filled(end_pt, 5.8, Color32::from_rgb(255, 255, 255));
                painter.circle_stroke(
                    end_pt,
                    5.8,
                    Stroke::new(2.2_f32, Color32::from_rgb(42, 198, 224)),
                );
            }
        }
    }

    fn infer_belt_item(&self, belt: &BeltSegment) -> Option<ItemId> {
        let from_id = belt.from_building?;
        let b = self.blueprint.buildings.iter().find(|b| b.id == from_id)?;
        let rec_id = b.recipe?;
        let rec = recipe_by_id(rec_id);
        if !rec.output.0.is_fluid() {
            return Some(rec.output.0);
        }
        rec.byproduct
            .filter(|(it, _)| !it.is_fluid())
            .map(|(it, _)| it)
    }

    fn infer_pipe_fluid(&self, pipe: &PipeSegment) -> Option<ItemId> {
        let from_id = pipe.from_building?;
        let b = self.blueprint.buildings.iter().find(|b| b.id == from_id)?;
        let rec_id = b.recipe?;
        let rec = recipe_by_id(rec_id);
        if rec.output.0.is_fluid() {
            return Some(rec.output.0);
        }
        rec.byproduct
            .filter(|(it, _)| it.is_fluid())
            .map(|(it, _)| it)
    }

    fn draw_belt_flow_items(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        belt: &BeltSegment,
        dimmed: bool,
    ) {
        let total_len = polyline_length(&belt.points);
        if total_len < 1.2 {
            return;
        }
        let item_opt = belt.item.or_else(|| self.infer_belt_item(belt));
        let speed_m_s: f32 = match belt.tier {
            BeltTier::Mk1 => 2.2,
            BeltTier::Mk2 => 3.4,
            BeltTier::Mk3 => 5.0,
            BeltTier::Mk4 => 6.8,
            BeltTier::Mk5 => 9.0,
            BeltTier::Mk6 => 11.5,
        };
        let load = belt
            .rate_per_min
            .map(|r| (r / belt.tier.capacity_per_min()).clamp(0.18, 1.0))
            .unwrap_or(0.65);
        let base_spacing = (2.1 / load.sqrt()).clamp(1.75, 5.2);
        let min_screen_px = if self.px_per_m >= 5.0 { 16.0 } else { 9.0 };
        let spacing = base_spacing.max(min_screen_px / self.px_per_m.max(0.5));

        let offset = ((self.sim_time as f32 * speed_m_s) % spacing + spacing) % spacing;
        let clip = rect.expand(22.0);
        let alpha = if dimmed { 75 } else { 245 };

        let mut d = 0.55 + offset;
        while d < total_len - 0.55 {
            if let Some(wpos) = sample_polyline_at(&belt.points, d) {
                let sp = self.world_to_screen(rect, wpos[0], wpos[1]);
                if clip.contains(sp) {
                    if let Some(item) = item_opt {
                        if self.px_per_m >= 4.8 {
                            let icon_sz = (self.px_per_m * 0.92).clamp(9.0, 18.0);
                            let r_bg = icon_sz * 0.56;
                            painter.circle_filled(
                                sp,
                                r_bg,
                                Color32::from_rgba_unmultiplied(15, 20, 28, alpha),
                            );
                            painter.circle_stroke(
                                sp,
                                r_bg,
                                Stroke::new(
                                    0.9_f32,
                                    Color32::from_rgba_unmultiplied(
                                        210,
                                        224,
                                        242,
                                        if dimmed { 40 } else { 150 },
                                    ),
                                ),
                            );
                            let icon_rect = Rect::from_center_size(sp, Vec2::splat(icon_sz));
                            if let Some(tex_id) = self.icon_cache.get_loaded(IconKey::Item(item)) {
                                painter.image(
                                    tex_id,
                                    icon_rect,
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                                );
                            } else {
                                draw_item_icon(painter, icon_rect, item);
                            }
                        } else {
                            let col = item_flow_dot_color(item);
                            let r = (self.px_per_m * 0.42).clamp(1.7, 3.2);
                            painter.circle_filled(
                                sp,
                                r,
                                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha),
                            );
                        }
                    } else {
                        let col = belt_color(belt.tier);
                        let r = (self.px_per_m * 0.28).clamp(1.8, 3.8);
                        painter.circle_filled(
                            sp,
                            r,
                            Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha),
                        );
                    }
                }
            }
            d += spacing;
        }
    }

    fn draw_pipe_flow_simulation(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        pipe: &PipeSegment,
        pipe_width: f32,
        dimmed: bool,
    ) {
        let total_len = polyline_length(&pipe.points);
        if total_len < 1.2 {
            return;
        }
        let fluid_opt = pipe.fluid.or_else(|| self.infer_pipe_fluid(pipe));
        let fl_col = fluid_opt
            .map(fluid_flow_color)
            .unwrap_or_else(|| Color32::from_rgb(86, 218, 250));
        let load = pipe
            .rate_per_min
            .map(|r| (r / pipe.tier.capacity_per_min()).clamp(0.2, 1.0))
            .unwrap_or(0.7);
        let base_speed = match pipe.tier {
            PipeTier::Mk1 => 3.2_f32,
            PipeTier::Mk2 => 5.6_f32,
        };
        let speed = base_speed * (0.45 + 0.55 * load);
        let clip = rect.expand(24.0);
        let alpha = if dimmed { 70 } else { 235 };

        // 1. Animated flowing liquid slugs inside the pipe tube
        let slug_spacing = (4.2_f32).max(16.0 / self.px_per_m.max(0.5));
        let slug_len = (slug_spacing * (0.36 + 0.16 * load)).clamp(0.9, 2.8);
        let slug_offset =
            ((self.sim_time as f32 * speed) % slug_spacing + slug_spacing) % slug_spacing;
        let liquid_w = (pipe_width * 0.72).max(2.0);
        let sheen_w = (pipe_width * 0.28).max(1.0);
        let liquid_col = Color32::from_rgba_unmultiplied(fl_col.r(), fl_col.g(), fl_col.b(), alpha);
        let sheen_col =
            Color32::from_rgba_unmultiplied(245, 252, 255, if dimmed { 40 } else { 190 });

        let mut d = slug_offset;
        while d < total_len {
            let s0 = (d - slug_len * 0.5).max(0.3);
            let s1 = (d + slug_len * 0.5).min(total_len - 0.3);
            if s1 > s0 + 0.15 {
                if let (Some(w0), Some(w1)) = (
                    sample_polyline_at(&pipe.points, s0),
                    sample_polyline_at(&pipe.points, s1),
                ) {
                    let p0 = self.world_to_screen(rect, w0[0], w0[1]);
                    let p1 = self.world_to_screen(rect, w1[0], w1[1]);
                    if clip.contains(p0) || clip.contains(p1) {
                        painter.line_segment([p0, p1], Stroke::new(liquid_w, liquid_col));
                        painter.circle_filled(p0, liquid_w * 0.48, liquid_col);
                        painter.circle_filled(p1, liquid_w * 0.48, liquid_col);
                        painter.line_segment([p0, p1], Stroke::new(sheen_w, sheen_col));
                    }
                }
            }
            d += slug_spacing;
        }

        // 2. Mini real fluid icons gliding along the pipeline in glass indicator bubbles
        if let Some(fluid) = fluid_opt {
            if self.px_per_m >= 4.8 {
                let icon_spacing = (6.8_f32).max(38.0 / self.px_per_m.max(0.5));
                let icon_offset = ((self.sim_time as f32 * speed) % icon_spacing + icon_spacing)
                    % icon_spacing;
                let icon_sz = (self.px_per_m * 0.90).clamp(9.5, 17.5);
                let r_bg = icon_sz * 0.58;
                let mut di = 0.8 + icon_offset;
                while di < total_len - 0.8 {
                    if let Some(wpos) = sample_polyline_at(&pipe.points, di) {
                        let sp = self.world_to_screen(rect, wpos[0], wpos[1]);
                        if clip.contains(sp) {
                            painter.circle_filled(
                                sp,
                                r_bg,
                                Color32::from_rgba_unmultiplied(12, 22, 32, alpha),
                            );
                            painter.circle_stroke(sp, r_bg, Stroke::new(1.3_f32, liquid_col));
                            let icon_rect = Rect::from_center_size(sp, Vec2::splat(icon_sz));
                            if let Some(tex_id) = self.icon_cache.get_loaded(IconKey::Item(fluid)) {
                                painter.image(
                                    tex_id,
                                    icon_rect,
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                                );
                            } else {
                                draw_item_icon(painter, icon_rect, fluid);
                            }
                        }
                    }
                    di += icon_spacing;
                }
            }
        }
    }

    fn draw_building(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        b: &PlacedBuilding,
        selected: bool,
        invalid: bool,
        ghost: bool,
        hovered_port: Option<WorldPort>,
    ) {
        let (x0, y0, x1, y1) = b.bounds();
        let min_s = self.world_to_screen(rect, x0, y0);
        let max_s = self.world_to_screen(rect, x1, y1);
        let b_rect = Rect::from_min_max(min_s, max_s);

        let base_color = building_color(b.kind);

        let fill = if ghost {
            Color32::from_rgba_unmultiplied(base_color.r(), base_color.g(), base_color.b(), 70)
        } else {
            Color32::from_rgba_unmultiplied(base_color.r(), base_color.g(), base_color.b(), 155)
        };

        let border_color = if invalid {
            Color32::from_rgb(245, 75, 75)
        } else if selected {
            Color32::from_rgb(255, 255, 255)
        } else {
            base_color
        };

        painter.rect(
            b_rect,
            Rounding::same(if self.px_per_m < 2.5 { 1.5 } else { 4.0 }),
            fill,
            Stroke::new(
                if selected || invalid {
                    2.4_f32
                } else if self.px_per_m < 2.5 {
                    0.8_f32
                } else {
                    1.4_f32
                },
                border_color,
            ),
        );

        if self.px_per_m >= 2.2 || selected || hovered_port.is_some() {
            let port_r = (self.px_per_m * 0.22).clamp(1.6, 4.5);
            for p in b.world_ports() {
                let sp = self.world_to_screen(rect, p.x, p.y);
                match p.medium {
                    PortMedium::Belt => {
                        let p_col = match p.kind {
                            PortKind::Input => Color32::from_rgb(88, 224, 130),
                            PortKind::Output | PortKind::Bidirectional => {
                                Color32::from_rgb(250, 152, 68)
                            }
                        };
                        painter.circle_filled(sp, port_r, p_col);
                    }
                    PortMedium::Pipe => {
                        // Hollow metallic ring flange clearly marking a Pipe port
                        let ring_col = match p.kind {
                            PortKind::Input => Color32::from_rgb(56, 214, 245),
                            PortKind::Output => Color32::from_rgb(104, 164, 255),
                            PortKind::Bidirectional => Color32::from_rgb(72, 224, 232),
                        };
                        painter.circle_filled(sp, port_r + 0.6, Color32::from_rgb(14, 24, 34));
                        painter.circle_stroke(sp, port_r + 0.6, Stroke::new(1.8_f32, ring_col));
                    }
                }
                if let Some(hp) = hovered_port {
                    if (hp.x - p.x).abs() < 0.05 && (hp.y - p.y).abs() < 0.05 {
                        painter.circle_stroke(
                            sp,
                            port_r + 3.2,
                            Stroke::new(1.8_f32, Color32::WHITE),
                        );
                    }
                }
            }
        }

        if self.px_per_m >= 6.5 {
            let center = b_rect.center();
            let font_size = (self.px_per_m * 0.85).clamp(10.0, 13.5);
            if matches!(
                b.kind,
                BuildingKind::Splitter
                    | BuildingKind::Merger
                    | BuildingKind::PipelineJunctionCross
                    | BuildingKind::PipelinePumpMk1
                    | BuildingKind::PipelinePumpMk2
                    | BuildingKind::PowerPoleMk1
            ) {
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    b.kind.short_label(),
                    FontId::proportional(font_size),
                    Color32::WHITE,
                );
            } else {
                painter.text(
                    center - Vec2::new(0.0, font_size * 0.65),
                    Align2::CENTER_CENTER,
                    b.kind.short_label(),
                    FontId::proportional(font_size),
                    Color32::WHITE,
                );
                if let Some(rec_id) = b.recipe {
                    let rec = recipe_by_id(rec_id);
                    let clk_color = if b.clock_pct > 100.01 {
                        Color32::from_rgb(125, 225, 255)
                    } else {
                        Color32::from_rgb(235, 242, 250)
                    };
                    painter.text(
                        center + Vec2::new(0.0, font_size * 0.55),
                        Align2::CENTER_CENTER,
                        format!("{} {:.0}%", rec.output.0.short_label(), b.clock_pct),
                        FontId::monospace((font_size - 1.5).max(9.5)),
                        clk_color,
                    );
                }
            }
        }
    }
}

fn polyline_length(pts: &[[f32; 2]]) -> f32 {
    let mut sum = 0.0_f32;
    for win in pts.windows(2) {
        let dx = win[1][0] - win[0][0];
        let dy = win[1][1] - win[0][1];
        sum += (dx * dx + dy * dy).sqrt();
    }
    sum
}

fn sample_polyline_at(pts: &[[f32; 2]], dist: f32) -> Option<[f32; 2]> {
    if pts.len() < 2 {
        return None;
    }
    let mut rem = dist.max(0.0);
    for win in pts.windows(2) {
        let dx = win[1][0] - win[0][0];
        let dy = win[1][1] - win[0][1];
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-4 {
            continue;
        }
        if rem <= len {
            let t = rem / len;
            return Some([win[0][0] + dx * t, win[0][1] + dy * t]);
        }
        rem -= len;
    }
    pts.last().copied()
}

fn fluid_flow_color(item: ItemId) -> Color32 {
    match item {
        ItemId::Water => Color32::from_rgb(66, 198, 255),
        ItemId::CrudeOil => Color32::from_rgb(86, 82, 108),
        ItemId::HeavyOilResidue => Color32::from_rgb(184, 78, 232),
        ItemId::Fuel => Color32::from_rgb(252, 168, 56),
        ItemId::Turbofuel => Color32::from_rgb(242, 74, 78),
        ItemId::AluminaSolution => Color32::from_rgb(218, 236, 248),
        ItemId::SulfuricAcid => Color32::from_rgb(242, 230, 68),
        ItemId::NitricAcid => Color32::from_rgb(210, 244, 166),
        ItemId::NitrogenGas => Color32::from_rgb(180, 238, 255),
        ItemId::ExcitedPhotonicMatter => Color32::from_rgb(88, 246, 255),
        ItemId::DarkMatterResidue => Color32::from_rgb(174, 82, 252),
        _ => Color32::from_rgb(86, 218, 250),
    }
}

fn item_flow_dot_color(item: ItemId) -> Color32 {
    match item {
        ItemId::IronOre | ItemId::IronIngot | ItemId::IronPlate | ItemId::IronRod => {
            Color32::from_rgb(200, 212, 228)
        }
        ItemId::CopperOre | ItemId::CopperIngot | ItemId::Wire | ItemId::CopperSheet => {
            Color32::from_rgb(242, 148, 84)
        }
        ItemId::Limestone | ItemId::Concrete => Color32::from_rgb(198, 198, 188),
        ItemId::Coal | ItemId::SteelIngot | ItemId::SteelBeam | ItemId::SteelPipe => {
            Color32::from_rgb(122, 136, 156)
        }
        ItemId::CateriumOre | ItemId::CateriumIngot | ItemId::Quickwire => {
            Color32::from_rgb(248, 212, 78)
        }
        ItemId::Screw | ItemId::Plastic => Color32::from_rgb(82, 178, 252),
        ItemId::CircuitBoard | ItemId::AILimiter | ItemId::Battery => {
            Color32::from_rgb(86, 218, 134)
        }
        ItemId::ReinforcedIronPlate | ItemId::Rotor | ItemId::Motor | ItemId::SmartPlating => {
            Color32::from_rgb(250, 164, 82)
        }
        ItemId::RawQuartz | ItemId::QuartzCrystal | ItemId::CrystalOscillator => {
            Color32::from_rgb(238, 162, 245)
        }
        ItemId::SAM | ItemId::ReanimatedSAM | ItemId::DarkMatterCrystal => {
            Color32::from_rgb(186, 98, 250)
        }
        _ => Color32::from_rgb(225, 232, 244),
    }
}

fn belt_color(tier: BeltTier) -> Color32 {
    match tier {
        BeltTier::Mk1 => Color32::from_rgb(92, 178, 250),
        BeltTier::Mk2 => Color32::from_rgb(88, 214, 141),
        BeltTier::Mk3 => Color32::from_rgb(245, 196, 81),
        BeltTier::Mk4 => Color32::from_rgb(196, 128, 245),
        BeltTier::Mk5 => Color32::from_rgb(245, 108, 122),
        BeltTier::Mk6 => Color32::from_rgb(255, 224, 138),
    }
}

fn pipe_color(tier: PipeTier) -> Color32 {
    match tier {
        PipeTier::Mk1 => Color32::from_rgb(42, 198, 224),
        PipeTier::Mk2 => Color32::from_rgb(78, 152, 255),
    }
}

fn find_belt_near(belts: &[BeltSegment], wx: f32, wy: f32, max_dist: f32) -> Option<u64> {
    find_belt_segment_near(belts, wx, wy, max_dist).map(|(id, _)| id)
}

fn find_belt_segment_near(
    belts: &[BeltSegment],
    wx: f32,
    wy: f32,
    max_dist: f32,
) -> Option<(u64, usize)> {
    let p = Vec2::new(wx, wy);
    let mut best: Option<(f32, u64, usize)> = None;
    for belt in belts {
        for (idx, win) in belt.points.windows(2).enumerate() {
            let a = Vec2::new(win[0][0], win[0][1]);
            let b = Vec2::new(win[1][0], win[1][1]);
            let d = dist_point_to_segment(p, a, b);
            if d <= max_dist && best.as_ref().map_or(true, |(bd, _, _)| d < *bd) {
                best = Some((d, belt.id, idx));
            }
        }
    }
    best.map(|(_, id, idx)| (id, idx))
}

fn find_pipe_near(pipes: &[PipeSegment], wx: f32, wy: f32, max_dist: f32) -> Option<u64> {
    find_pipe_segment_near(pipes, wx, wy, max_dist).map(|(id, _)| id)
}

fn find_pipe_segment_near(
    pipes: &[PipeSegment],
    wx: f32,
    wy: f32,
    max_dist: f32,
) -> Option<(u64, usize)> {
    let p = Vec2::new(wx, wy);
    let mut best: Option<(f32, u64, usize)> = None;
    for pipe in pipes {
        for (idx, win) in pipe.points.windows(2).enumerate() {
            let a = Vec2::new(win[0][0], win[0][1]);
            let b = Vec2::new(win[1][0], win[1][1]);
            let d = dist_point_to_segment(p, a, b);
            if d <= max_dist && best.as_ref().map_or(true, |(bd, _, _)| d < *bd) {
                best = Some((d, pipe.id, idx));
            }
        }
    }
    best.map(|(_, id, idx)| (id, idx))
}

fn points_endpoint_near(points: &[[f32; 2]], wx: f32, wy: f32, max_dist: f32) -> Option<bool> {
    let first = points.first()?;
    let last = points.last()?;
    let d_start = ((first[0] - wx).powi(2) + (first[1] - wy).powi(2)).sqrt();
    let d_end = ((last[0] - wx).powi(2) + (last[1] - wy).powi(2)).sqrt();
    if d_start <= max_dist && d_start <= d_end {
        Some(true)
    } else if d_end <= max_dist {
        Some(false)
    } else {
        None
    }
}

fn dist_point_to_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 0.0001 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let proj = a + ab * t;
    (p - proj).length()
}

fn draw_trash_icon(painter: &egui::Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    let h0 = center + Vec2::new(-2.0, -3.5);
    let h1 = center + Vec2::new(-2.0, -5.2);
    let h2 = center + Vec2::new(2.0, -5.2);
    let h3 = center + Vec2::new(2.0, -3.5);
    painter.line_segment([h0, h1], stroke);
    painter.line_segment([h1, h2], stroke);
    painter.line_segment([h2, h3], stroke);

    painter.line_segment(
        [center + Vec2::new(-5.2, -3.3), center + Vec2::new(5.2, -3.3)],
        stroke,
    );

    let tl = center + Vec2::new(-4.0, -3.3);
    let bl = center + Vec2::new(-3.2, 5.2);
    let br = center + Vec2::new(3.2, 5.2);
    let tr = center + Vec2::new(4.0, -3.3);
    painter.line_segment([tl, bl], stroke);
    painter.line_segment([bl, br], stroke);
    painter.line_segment([br, tr], stroke);

    painter.line_segment(
        [center + Vec2::new(-1.3, -1.2), center + Vec2::new(-1.1, 3.4)],
        Stroke::new(1.1_f32, color),
    );
    painter.line_segment(
        [center + Vec2::new(1.3, -1.2), center + Vec2::new(1.1, 3.4)],
        Stroke::new(1.1_f32, color),
    );
}

fn trash_icon_button(ui: &mut egui::Ui, tooltip: &str) -> egui::Response {
    let desired = Vec2::new(22.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let fill = if response.hovered() {
            Color32::from_rgb(95, 42, 46)
        } else {
            visuals.bg_fill
        };
        let border = if response.hovered() {
            Stroke::new(1.0_f32, Color32::from_rgb(235, 105, 105))
        } else {
            visuals.bg_stroke
        };
        ui.painter().rect(rect, Rounding::same(4.0), fill, border);
        let icon_color = if response.hovered() {
            Color32::from_rgb(255, 145, 145)
        } else {
            Color32::from_rgb(210, 218, 230)
        };
        draw_trash_icon(ui.painter(), rect.center(), icon_color);
    }
    response.on_hover_text(tooltip)
}

fn trash_text_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let font = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, Color32::WHITE);
    let desired = Vec2::new(galley.size().x + 34.0, 24.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let fill = if response.hovered() {
            Color32::from_rgb(95, 42, 46)
        } else {
            visuals.bg_fill
        };
        let border = if response.hovered() {
            Stroke::new(1.0_f32, Color32::from_rgb(235, 105, 105))
        } else {
            visuals.bg_stroke
        };
        ui.painter().rect(rect, Rounding::same(4.0), fill, border);
        let icon_color = if response.hovered() {
            Color32::from_rgb(255, 145, 145)
        } else {
            Color32::from_rgb(220, 226, 236)
        };
        let icon_center = Pos2::new(rect.min.x + 13.0, rect.center().y);
        draw_trash_icon(ui.painter(), icon_center, icon_color);
        let text_pos = Pos2::new(rect.min.x + 24.0, rect.center().y);
        ui.painter().text(
            text_pos,
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            visuals.text_color(),
        );
    }
    response
}

fn pipe_hud_button(ui: &mut egui::Ui, tier: PipeTier, active: bool) -> egui::Response {
    let c = pipe_color(tier);
    let text = format!("{} {:.0} m³", tier.short_label(), tier.capacity_per_min());
    let font = FontId::proportional(10.5);
    let galley = ui
        .painter()
        .layout_no_wrap(text.clone(), font.clone(), Color32::WHITE);
    let icon_w = 20.0_f32;
    let desired = Vec2::new(icon_w + galley.size().x + 16.0, 21.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if active {
            c
        } else if response.hovered() {
            Color32::from_rgb(30, 48, 62)
        } else {
            Color32::from_rgb(20, 32, 42)
        };
        let painter = ui.painter();
        painter.rect(rect, Rounding::same(8.0), fill, Stroke::new(1.3_f32, c));

        // Mini tubular pipe icon with 1 copper ring (Mk.1) or 2 bright rings (Mk.2)
        let cy = rect.center().y;
        let x0 = rect.min.x + 6.0;
        let x1 = x0 + 14.0;
        let casing_col = Color32::from_rgb(12, 22, 32);
        let tube_col = if active {
            Color32::from_rgb(24, 52, 72)
        } else {
            c
        };
        painter.line_segment([Pos2::new(x0, cy), Pos2::new(x1, cy)], Stroke::new(6.2_f32, casing_col));
        painter.line_segment([Pos2::new(x0, cy), Pos2::new(x1, cy)], Stroke::new(3.8_f32, tube_col));
        painter.line_segment(
            [Pos2::new(x0, cy - 0.5), Pos2::new(x1, cy - 0.5)],
            Stroke::new(1.1_f32, Color32::from_rgba_unmultiplied(230, 250, 255, 190)),
        );
        let mid_x = (x0 + x1) * 0.5;
        match tier {
            PipeTier::Mk1 => {
                painter.line_segment(
                    [Pos2::new(mid_x, cy - 4.0), Pos2::new(mid_x, cy + 4.0)],
                    Stroke::new(1.8_f32, Color32::from_rgb(232, 152, 86)),
                );
            }
            PipeTier::Mk2 => {
                for dx in [-2.2_f32, 2.2_f32] {
                    painter.line_segment(
                        [Pos2::new(mid_x + dx, cy - 4.0), Pos2::new(mid_x + dx, cy + 4.0)],
                        Stroke::new(1.6_f32, Color32::from_rgb(210, 245, 255)),
                    );
                }
            }
        }

        let txt_col = if active {
            Color32::from_rgb(14, 22, 30)
        } else {
            c
        };
        painter.text(
            Pos2::new(x1 + 5.0, cy),
            Align2::LEFT_CENTER,
            text,
            font,
            txt_col,
        );
    }
    response
}

fn building_color(kind: BuildingKind) -> Color32 {
    match kind {
        BuildingKind::MinerMk1 => Color32::from_rgb(214, 134, 52),
        BuildingKind::MinerMk2 => Color32::from_rgb(232, 158, 56),
        BuildingKind::MinerMk3 => Color32::from_rgb(245, 192, 68),
        BuildingKind::WaterExtractor => Color32::from_rgb(46, 152, 214),
        BuildingKind::OilExtractor => Color32::from_rgb(64, 92, 128),
        BuildingKind::ResourceWellPressurizer => Color32::from_rgb(84, 148, 178),
        BuildingKind::ResourceWellExtractor => Color32::from_rgb(56, 178, 196),
        BuildingKind::Smelter | BuildingKind::Foundry => Color32::from_rgb(196, 86, 68),
        BuildingKind::Constructor => Color32::from_rgb(66, 130, 198),
        BuildingKind::Assembler => Color32::from_rgb(118, 96, 204),
        BuildingKind::Manufacturer => Color32::from_rgb(156, 88, 208),
        BuildingKind::Packager => Color32::from_rgb(84, 168, 142),
        BuildingKind::Refinery => Color32::from_rgb(198, 114, 72),
        BuildingKind::Blender => Color32::from_rgb(72, 166, 196),
        BuildingKind::ParticleAccelerator => Color32::from_rgb(176, 84, 156),
        BuildingKind::Converter => Color32::from_rgb(142, 112, 224),
        BuildingKind::QuantumEncoder => Color32::from_rgb(96, 196, 232),
        BuildingKind::Splitter => Color32::from_rgb(56, 168, 168),
        BuildingKind::Merger => Color32::from_rgb(176, 108, 186),
        BuildingKind::StorageContainer | BuildingKind::IndustrialStorageContainer => {
            Color32::from_rgb(76, 164, 104)
        }
        BuildingKind::PipelineJunctionCross => Color32::from_rgb(44, 184, 212),
        BuildingKind::PipelinePumpMk1 => Color32::from_rgb(64, 168, 214),
        BuildingKind::PipelinePumpMk2 => Color32::from_rgb(86, 142, 245),
        BuildingKind::FluidBuffer | BuildingKind::IndustrialFluidBuffer => {
            Color32::from_rgb(48, 138, 184)
        }
        BuildingKind::BiomassBurner => Color32::from_rgb(154, 178, 62),
        BuildingKind::PowerPoleMk1 => Color32::from_rgb(232, 196, 68),
    }
}

fn paint_item_icon(
    painter: &egui::Painter,
    rect: Rect,
    item: ItemId,
    tex: Option<egui::TextureId>,
) {
    if let Some(tex_id) = tex {
        painter.image(
            tex_id,
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        draw_item_icon(painter, rect, item);
    }
}

fn paint_building_icon(
    painter: &egui::Painter,
    rect: Rect,
    kind: BuildingKind,
    tex: Option<egui::TextureId>,
) {
    if let Some(tex_id) = tex {
        painter.image(
            tex_id,
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let c = building_color(kind);
        painter.rect(
            rect.shrink(1.5),
            Rounding::same(3.0),
            Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 185),
            Stroke::new(1.0_f32, c),
        );
    }
}

fn building_palette_row(
    ui: &mut egui::Ui,
    kind: BuildingKind,
    selected: bool,
    icon_cache: &mut IconCache,
) -> egui::Response {
    let width = ui.available_width().max(180.0);
    let desired = Vec2::new(width, 28.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let tex = icon_cache.get_or_request(IconKey::Building(kind));
        let painter = ui.painter();
        let fill = if selected {
            Color32::from_rgb(250, 149, 73)
        } else if response.hovered() {
            Color32::from_rgb(48, 58, 74)
        } else {
            Color32::from_rgb(31, 38, 49)
        };
        let border = if selected {
            Stroke::new(1.2_f32, Color32::from_rgb(255, 200, 130))
        } else if response.hovered() {
            Stroke::new(1.0_f32, Color32::from_rgb(95, 114, 142))
        } else {
            Stroke::new(0.8_f32, Color32::from_rgb(44, 53, 68))
        };
        painter.rect(rect, Rounding::same(4.0), fill, border);

        let icon_box = Rect::from_min_size(
            Pos2::new(rect.min.x + 3.0, rect.center().y - 11.0),
            Vec2::new(22.0, 22.0),
        );
        painter.rect(
            icon_box,
            Rounding::same(3.5),
            Color32::from_rgb(20, 25, 34),
            Stroke::new(0.7_f32, Color32::from_rgb(56, 68, 86)),
        );
        paint_building_icon(painter, icon_box.shrink(1.0), kind, tex);

        let (w, h) = kind.size_m();
        let mw = kind.base_power_mw();
        let mw_txt = if mw < 0.0 {
            format!("+{:.0}MW", -mw)
        } else if mw == 0.0 {
            "0MW".to_string()
        } else {
            format!("{:.0}MW", mw)
        };
        let meta = format!("{w:.0}×{h:.0}m · {mw_txt}");

        let meta_col = if selected {
            Color32::from_rgb(38, 28, 18)
        } else {
            Color32::from_rgb(142, 156, 178)
        };
        let meta_galley =
            painter.layout_no_wrap(meta.clone(), FontId::proportional(10.5), meta_col);
        let meta_w = meta_galley.size().x;
        let meta_x = rect.max.x - 6.0;

        let name_x = icon_box.max.x + 6.0;
        let name_max_x = (meta_x - meta_w - 6.0).max(name_x + 30.0);
        let name_clip = Rect::from_min_max(
            Pos2::new(name_x, rect.min.y),
            Pos2::new(name_max_x, rect.max.y),
        );
        painter.with_clip_rect(name_clip).text(
            Pos2::new(name_x, rect.center().y),
            Align2::LEFT_CENTER,
            kind.label(),
            FontId::proportional(12.2),
            if selected {
                Color32::from_rgb(18, 20, 24)
            } else {
                Color32::from_rgb(230, 236, 246)
            },
        );
        painter.text(
            Pos2::new(meta_x, rect.center().y),
            Align2::RIGHT_CENTER,
            meta,
            FontId::proportional(10.5),
            meta_col,
        );
    }
    response
}

fn item_picker_trigger_button(
    ui: &mut egui::Ui,
    item: ItemId,
    tex: Option<egui::TextureId>,
    width: f32,
) -> egui::Response {
    let desired = Vec2::new(width, 24.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let painter = ui.painter();
        let fill = if response.hovered() {
            Color32::from_rgb(54, 65, 82)
        } else {
            Color32::from_rgb(40, 48, 62)
        };
        let border = if response.hovered() {
            Stroke::new(1.2_f32, Color32::from_rgb(250, 149, 73))
        } else {
            visuals.bg_stroke
        };
        painter.rect(rect, Rounding::same(4.0), fill, border);

        let icon_rect = Rect::from_min_size(
            Pos2::new(rect.min.x + 4.0, rect.center().y - 9.0),
            Vec2::new(18.0, 18.0),
        );
        paint_item_icon(painter, icon_rect, item, tex);

        let text_max_w = (rect.width() - 38.0).max(20.0);
        let text_clip = Rect::from_min_max(
            Pos2::new(rect.min.x + 25.0, rect.min.y),
            Pos2::new(rect.min.x + 25.0 + text_max_w, rect.max.y),
        );
        painter.with_clip_rect(text_clip).text(
            Pos2::new(rect.min.x + 25.0, rect.center().y),
            Align2::LEFT_CENTER,
            item.label(),
            FontId::proportional(12.0),
            Color32::from_rgb(232, 238, 248),
        );

        // Clean vector down-arrow chevron (no font glyph issues)
        let ax = rect.max.x - 10.0;
        let ay = rect.center().y;
        painter.add(egui::Shape::convex_polygon(
            vec![
                Pos2::new(ax - 3.5, ay - 2.0),
                Pos2::new(ax + 3.5, ay - 2.0),
                Pos2::new(ax, ay + 2.8),
            ],
            Color32::from_rgb(175, 190, 210),
            Stroke::NONE,
        ));
    }
    response.on_hover_text("Click to search & pick a target material")
}

fn item_picker_card(
    ui: &mut egui::Ui,
    item: ItemId,
    subtitle: &str,
    selected: bool,
    width: f32,
    icon_cache: &mut IconCache,
) -> egui::Response {
    let desired = Vec2::new(width, 40.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let tex = icon_cache.get_or_request(IconKey::Item(item));
        let painter = ui.painter();
        let fill = if selected {
            Color32::from_rgb(56, 68, 86)
        } else if response.hovered() {
            Color32::from_rgb(46, 56, 72)
        } else {
            Color32::from_rgb(33, 40, 52)
        };
        let border = if selected {
            Stroke::new(1.5_f32, Color32::from_rgb(250, 149, 73))
        } else if response.hovered() {
            Stroke::new(1.2_f32, Color32::from_rgb(120, 146, 180))
        } else {
            Stroke::new(1.0_f32, Color32::from_rgb(52, 62, 78))
        };
        painter.rect(rect, Rounding::same(5.0), fill, border);

        let icon_box = Rect::from_min_size(
            Pos2::new(rect.min.x + 6.0, rect.center().y - 14.0),
            Vec2::new(28.0, 28.0),
        );
        painter.rect(
            icon_box,
            Rounding::same(4.0),
            Color32::from_rgb(20, 25, 34),
            Stroke::new(0.8_f32, Color32::from_rgb(58, 70, 88)),
        );
        paint_item_icon(painter, icon_box.shrink(1.5), item, tex);

        let tx = icon_box.max.x + 8.0;
        let clip = Rect::from_min_max(Pos2::new(tx, rect.min.y), Pos2::new(rect.max.x - 4.0, rect.max.y));
        let cp = painter.with_clip_rect(clip);
        cp.text(
            Pos2::new(tx, rect.min.y + 13.0),
            Align2::LEFT_CENTER,
            item.label(),
            FontId::proportional(12.5),
            if selected {
                Color32::from_rgb(255, 224, 178)
            } else {
                Color32::from_rgb(232, 238, 248)
            },
        );
        cp.text(
            Pos2::new(tx, rect.min.y + 28.0),
            Align2::LEFT_CENTER,
            subtitle,
            FontId::proportional(10.5),
            if item.is_fluid() {
                Color32::from_rgb(95, 210, 240)
            } else {
                Color32::from_rgb(148, 162, 184)
            },
        );
    }
    response
}

fn draw_item_icon(painter: &egui::Painter, rect: Rect, item: ItemId) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    let dark = Color32::from_rgb(18, 22, 30);

    // Helper closures for common Satisfactory item silhouettes
    let draw_ingot = |main_col: Color32, hi_col: Color32| {
        let poly = vec![
            Pos2::new(c.x - r * 0.85, c.y + r * 0.45),
            Pos2::new(c.x - r * 0.55, c.y - r * 0.45),
            Pos2::new(c.x + r * 0.55, c.y - r * 0.45),
            Pos2::new(c.x + r * 0.85, c.y + r * 0.45),
        ];
        painter.add(egui::Shape::convex_polygon(
            poly,
            main_col,
            Stroke::new(1.0_f32, dark),
        ));
        painter.line_segment(
            [
                Pos2::new(c.x - r * 0.45, c.y - r * 0.22),
                Pos2::new(c.x + r * 0.45, c.y - r * 0.22),
            ],
            Stroke::new(1.4_f32, hi_col),
        );
    };

    let draw_droplet = |col: Color32, sheen: Color32| {
        let top = Pos2::new(c.x, c.y - r * 0.88);
        let left = Pos2::new(c.x - r * 0.62, c.y + r * 0.18);
        let right = Pos2::new(c.x + r * 0.62, c.y + r * 0.18);
        painter.add(egui::Shape::convex_polygon(
            vec![top, right, left],
            col,
            Stroke::NONE,
        ));
        painter.circle_filled(Pos2::new(c.x, c.y + r * 0.24), r * 0.62, col);
        painter.circle_filled(Pos2::new(c.x - r * 0.2, c.y + r * 0.12), r * 0.2, sheen);
    };

    let draw_plate = |col: Color32, bolted: bool| {
        let pr = Rect::from_center_size(c, Vec2::new(r * 1.55, r * 1.35));
        painter.rect(pr, Rounding::same(2.0), col, Stroke::new(1.0_f32, dark));
        painter.line_segment(
            [
                Pos2::new(pr.min.x + 2.0, pr.min.y + 2.0),
                Pos2::new(pr.max.x - 2.0, pr.min.y + 2.0),
            ],
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 110)),
        );
        if bolted {
            for (dx, dy) in [(-0.48_f32, -0.38), (0.48, -0.38), (-0.48, 0.38), (0.48, 0.38)] {
                painter.circle_filled(
                    Pos2::new(c.x + dx * r, c.y + dy * r),
                    (r * 0.14).max(1.2),
                    Color32::from_rgb(45, 52, 64),
                );
            }
        }
    };

    let draw_coil = |col: Color32| {
        painter.circle_stroke(c, r * 0.68, Stroke::new((r * 0.28).max(1.6), col));
        painter.circle_stroke(c, r * 0.32, Stroke::new(1.0_f32, dark));
    };

    let draw_frame = |col: Color32, heavy: bool| {
        let outer = Rect::from_center_size(c, Vec2::new(r * 1.45, r * 1.45));
        let sw = if heavy { 2.2_f32 } else { 1.4_f32 };
        painter.rect_stroke(outer, Rounding::same(1.5), Stroke::new(sw, col));
        painter.line_segment([outer.min, outer.max], Stroke::new(1.0_f32, col));
        painter.line_segment(
            [
                Pos2::new(outer.max.x, outer.min.y),
                Pos2::new(outer.min.x, outer.max.y),
            ],
            Stroke::new(1.0_f32, col),
        );
    };

    let draw_crystal = |col: Color32, hi: Color32| {
        let poly = vec![
            Pos2::new(c.x, c.y - r * 0.88),
            Pos2::new(c.x + r * 0.68, c.y),
            Pos2::new(c.x, c.y + r * 0.88),
            Pos2::new(c.x - r * 0.68, c.y),
        ];
        painter.add(egui::Shape::convex_polygon(
            poly,
            col,
            Stroke::new(1.0_f32, hi),
        ));
    };

    match item {
        // Ingots
        ItemId::IronIngot => draw_ingot(Color32::from_rgb(180, 190, 205), Color32::WHITE),
        ItemId::CopperIngot => draw_ingot(Color32::from_rgb(218, 128, 72), Color32::from_rgb(255, 204, 165)),
        ItemId::SteelIngot => draw_ingot(Color32::from_rgb(98, 108, 124), Color32::from_rgb(175, 188, 206)),
        ItemId::CateriumIngot => draw_ingot(Color32::from_rgb(235, 194, 68), Color32::from_rgb(255, 240, 165)),
        ItemId::AluminumIngot => draw_ingot(Color32::from_rgb(196, 218, 238), Color32::WHITE),
        ItemId::FicsiteIngot => draw_ingot(Color32::from_rgb(220, 122, 232), Color32::from_rgb(255, 215, 140)),

        // Fluids & Gases
        ItemId::Water => draw_droplet(Color32::from_rgb(56, 178, 242), Color32::from_rgb(210, 245, 255)),
        ItemId::CrudeOil => draw_droplet(Color32::from_rgb(52, 56, 68), Color32::from_rgb(125, 134, 152)),
        ItemId::HeavyOilResidue => draw_droplet(Color32::from_rgb(154, 72, 186), Color32::from_rgb(225, 175, 245)),
        ItemId::Fuel => draw_droplet(Color32::from_rgb(242, 154, 52), Color32::from_rgb(255, 226, 165)),
        ItemId::Turbofuel => draw_droplet(Color32::from_rgb(224, 66, 66), Color32::from_rgb(255, 178, 165)),
        ItemId::AluminaSolution => draw_droplet(Color32::from_rgb(206, 224, 236), Color32::WHITE),
        ItemId::SulfuricAcid => draw_droplet(Color32::from_rgb(232, 214, 64), Color32::from_rgb(255, 250, 185)),
        ItemId::NitricAcid => draw_droplet(Color32::from_rgb(212, 236, 175), Color32::WHITE),
        ItemId::NitrogenGas => {
            painter.circle_filled(Pos2::new(c.x - r * 0.25, c.y + r * 0.1), r * 0.45, Color32::from_rgb(155, 218, 235));
            painter.circle_filled(Pos2::new(c.x + r * 0.28, c.y + r * 0.1), r * 0.42, Color32::from_rgb(155, 218, 235));
            painter.circle_filled(Pos2::new(c.x, c.y - r * 0.2), r * 0.48, Color32::from_rgb(190, 236, 248));
        }
        ItemId::ExcitedPhotonicMatter => {
            painter.circle_filled(c, r * 0.72, Color32::from_rgb(52, 224, 250));
            painter.circle_filled(c, r * 0.36, Color32::WHITE);
        }
        ItemId::DarkMatterResidue => {
            painter.circle_filled(c, r * 0.75, Color32::from_rgb(122, 48, 198));
            painter.circle_stroke(c, r * 0.75, Stroke::new(1.4_f32, Color32::from_rgb(232, 130, 255)));
        }

        // Packaged fluids / Canister
        ItemId::EmptyCanister => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.1, r * 1.55));
            painter.rect(b, Rounding::same(3.0), Color32::from_rgb(190, 202, 216), Stroke::new(1.0_f32, dark));
        }
        ItemId::PackagedWater => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.1, r * 1.55));
            painter.rect(b, Rounding::same(3.0), Color32::from_rgb(66, 178, 240), Stroke::new(1.0_f32, Color32::WHITE));
        }
        ItemId::PackagedFuel => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.1, r * 1.55));
            painter.rect(b, Rounding::same(3.0), Color32::from_rgb(242, 152, 54), Stroke::new(1.0_f32, Color32::WHITE));
        }

        // Plates, sheets, concrete, beams
        ItemId::Concrete => draw_plate(Color32::from_rgb(156, 158, 154), false),
        ItemId::IronPlate => draw_plate(Color32::from_rgb(174, 186, 204), false),
        ItemId::ReinforcedIronPlate => draw_plate(Color32::from_rgb(138, 162, 196), true),
        ItemId::CopperSheet => draw_plate(Color32::from_rgb(218, 128, 72), false),
        ItemId::AlcladAluminumSheet => draw_plate(Color32::from_rgb(208, 224, 238), true),
        ItemId::AluminumCasing => draw_plate(Color32::from_rgb(172, 196, 216), true),
        ItemId::SteelBeam => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.65, r * 0.72));
            painter.rect(b, Rounding::same(1.0), Color32::from_rgb(96, 108, 126), Stroke::new(1.0_f32, dark));
            painter.line_segment([Pos2::new(b.min.x, c.y), Pos2::new(b.max.x, c.y)], Stroke::new(1.4_f32, Color32::from_rgb(168, 182, 200)));
        }
        ItemId::EncasedIndustrialBeam => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.65, r * 1.05));
            painter.rect(b, Rounding::same(1.5), Color32::from_rgb(156, 158, 152), Stroke::new(1.2_f32, Color32::from_rgb(86, 98, 114)));
            painter.line_segment([Pos2::new(b.min.x + 2.0, c.y), Pos2::new(b.max.x - 2.0, c.y)], Stroke::new(2.0_f32, Color32::from_rgb(76, 86, 102)));
        }

        // Rods, Pipes, Screws, Wire, Cable
        ItemId::IronRod => {
            painter.line_segment(
                [Pos2::new(c.x - r * 0.65, c.y + r * 0.65), Pos2::new(c.x + r * 0.65, c.y - r * 0.65)],
                Stroke::new((r * 0.45).max(2.6), Color32::from_rgb(176, 188, 206)),
            );
        }
        ItemId::SteelPipe => {
            painter.circle_stroke(c, r * 0.62, Stroke::new((r * 0.32).max(2.0), Color32::from_rgb(112, 126, 146)));
        }
        ItemId::Screw => {
            painter.line_segment(
                [Pos2::new(c.x - r * 0.5, c.y - r * 0.45), Pos2::new(c.x + r * 0.5, c.y - r * 0.45)],
                Stroke::new(2.2_f32, Color32::from_rgb(96, 178, 245)),
            );
            painter.line_segment(
                [Pos2::new(c.x, c.y - r * 0.4), Pos2::new(c.x, c.y + r * 0.7)],
                Stroke::new(2.0_f32, Color32::from_rgb(178, 206, 232)),
            );
        }
        ItemId::Wire => draw_coil(Color32::from_rgb(224, 134, 72)),
        ItemId::Cable => draw_coil(Color32::from_rgb(74, 84, 102)),
        ItemId::Quickwire => draw_coil(Color32::from_rgb(242, 204, 76)),

        // Plastic, Rubber, Coke, Scrap, Powder, Silica
        ItemId::Plastic => draw_plate(Color32::from_rgb(56, 146, 232), false),
        ItemId::Rubber => draw_plate(Color32::from_rgb(56, 62, 74), false),
        ItemId::PetroleumCoke => {
            painter.circle_filled(c, r * 0.65, Color32::from_rgb(62, 64, 72));
            painter.circle_filled(Pos2::new(c.x + r * 0.2, c.y - r * 0.2), r * 0.25, Color32::from_rgb(115, 118, 128));
        }
        ItemId::AluminumScrap => draw_plate(Color32::from_rgb(198, 212, 224), false),
        ItemId::CopperPowder => {
            painter.circle_filled(Pos2::new(c.x, c.y + r * 0.2), r * 0.68, Color32::from_rgb(218, 126, 68));
        }
        ItemId::Silica => draw_crystal(Color32::from_rgb(226, 228, 232), Color32::WHITE),
        ItemId::QuartzCrystal => draw_crystal(Color32::from_rgb(232, 168, 214), Color32::from_rgb(255, 225, 246)),
        ItemId::ReanimatedSAM => draw_crystal(Color32::from_rgb(164, 82, 224), Color32::from_rgb(232, 168, 255)),

        // Mechanical Parts
        ItemId::Rotor => {
            painter.circle_filled(c, r * 0.45, Color32::from_rgb(172, 186, 206));
            for i in 0..4 {
                let a = i as f32 * std::f32::consts::FRAC_PI_2;
                let dir = Vec2::new(a.cos(), a.sin());
                painter.line_segment([c, c + dir * (r * 0.85)], Stroke::new(2.0_f32, Color32::from_rgb(235, 166, 78)));
            }
        }
        ItemId::Stator => {
            painter.circle_stroke(c, r * 0.65, Stroke::new(2.2_f32, Color32::from_rgb(138, 152, 174)));
            painter.circle_stroke(c, r * 0.35, Stroke::new(1.8_f32, Color32::from_rgb(224, 134, 72)));
        }
        ItemId::Motor => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.45, r * 1.25));
            painter.rect(b, Rounding::same(3.0), Color32::from_rgb(92, 114, 146), Stroke::new(1.2_f32, Color32::from_rgb(245, 156, 72)));
            painter.circle_filled(c, r * 0.3, Color32::from_rgb(245, 156, 72));
        }
        ItemId::ModularFrame => draw_frame(Color32::from_rgb(182, 198, 220), false),
        ItemId::HeavyModularFrame => draw_frame(Color32::from_rgb(132, 148, 172), true),
        ItemId::FusedModularFrame => draw_frame(Color32::from_rgb(245, 204, 96), true),
        ItemId::SmartPlating => draw_plate(Color32::from_rgb(232, 142, 64), true),
        ItemId::HeatSink => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.5, r * 1.35));
            painter.rect(b, Rounding::same(2.0), Color32::from_rgb(196, 134, 82), Stroke::new(1.0_f32, dark));
            for dx in [-0.35_f32, 0.0, 0.35] {
                painter.line_segment(
                    [Pos2::new(c.x + dx * r, b.min.y + 1.5), Pos2::new(c.x + dx * r, b.max.y - 1.5)],
                    Stroke::new(1.2_f32, Color32::from_rgb(232, 240, 248)),
                );
            }
        }
        ItemId::CoolingSystem => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.5, r * 1.35));
            painter.rect(b, Rounding::same(2.5), Color32::from_rgb(56, 168, 204), Stroke::new(1.2_f32, Color32::from_rgb(195, 240, 255)));
            painter.circle_stroke(c, r * 0.36, Stroke::new(1.4_f32, Color32::WHITE));
        }
        ItemId::Battery => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.25, r * 1.5));
            painter.rect(b, Rounding::same(2.0), Color32::from_rgb(84, 196, 126), Stroke::new(1.1_f32, Color32::WHITE));
            painter.line_segment(
                [Pos2::new(c.x - r * 0.25, c.y), Pos2::new(c.x + r * 0.25, c.y)],
                Stroke::new(1.6_f32, Color32::from_rgb(255, 232, 110)),
            );
        }

        // Electronics
        ItemId::CircuitBoard => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.55, r * 1.25));
            painter.rect(b, Rounding::same(1.5), Color32::from_rgb(46, 148, 86), Stroke::new(1.0_f32, Color32::from_rgb(232, 196, 84)));
            painter.circle_filled(Pos2::new(c.x - r * 0.25, c.y), r * 0.2, Color32::from_rgb(30, 36, 46));
        }
        ItemId::AILimiter => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.4, r * 1.4));
            painter.rect(b, Rounding::same(2.0), Color32::from_rgb(46, 148, 86), Stroke::new(1.4_f32, Color32::from_rgb(242, 204, 72)));
            painter.circle_filled(c, r * 0.32, Color32::from_rgb(242, 204, 72));
        }
        ItemId::ElectromagneticControlRod => {
            painter.line_segment(
                [Pos2::new(c.x - r * 0.65, c.y + r * 0.65), Pos2::new(c.x + r * 0.65, c.y - r * 0.65)],
                Stroke::new((r * 0.42).max(2.4), Color32::from_rgb(88, 196, 245)),
            );
        }
        ItemId::AutomatedWiring => draw_coil(Color32::from_rgb(138, 214, 152)),
        ItemId::Computer => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.55, r * 1.35));
            painter.rect(b, Rounding::same(2.0), Color32::from_rgb(206, 202, 188), Stroke::new(1.0_f32, dark));
            let scr = Rect::from_center_size(Pos2::new(c.x, c.y - r * 0.12), Vec2::new(r * 1.05, r * 0.68));
            painter.rect_filled(scr, Rounding::same(1.0), Color32::from_rgb(46, 178, 196));
        }
        ItemId::HighSpeedConnector => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.5, r * 1.15));
            painter.rect(b, Rounding::same(2.0), Color32::from_rgb(235, 196, 68), Stroke::new(1.0_f32, dark));
        }
        ItemId::Supercomputer => {
            let b = Rect::from_center_size(c, Vec2::new(r * 1.55, r * 1.45));
            painter.rect(b, Rounding::same(2.0), Color32::from_rgb(66, 78, 98), Stroke::new(1.2_f32, Color32::from_rgb(250, 154, 72)));
            let scr = Rect::from_center_size(Pos2::new(c.x, c.y - r * 0.12), Vec2::new(r * 1.0, r * 0.62));
            painter.rect_filled(scr, Rounding::same(1.0), Color32::from_rgb(92, 224, 250));
        }
        ItemId::CrystalOscillator => draw_crystal(Color32::from_rgb(198, 138, 245), Color32::from_rgb(245, 220, 255)),

        // Late-Game
        ItemId::Diamonds => draw_crystal(Color32::from_rgb(168, 232, 255), Color32::WHITE),
        ItemId::TimeCrystal => draw_crystal(Color32::from_rgb(122, 186, 255), Color32::from_rgb(235, 248, 255)),
        ItemId::DarkMatterCrystal => draw_crystal(Color32::from_rgb(142, 62, 218), Color32::from_rgb(232, 152, 255)),
        ItemId::NuclearPasta => {
            painter.circle_filled(c, r * 0.72, Color32::from_rgb(238, 156, 76));
            painter.circle_stroke(c, r * 0.78, Stroke::new(1.3_f32, Color32::from_rgb(255, 232, 152)));
        }
        ItemId::SuperpositionOscillator | ItemId::NeuralQuantumProcessor | ItemId::AIExpansionServer => {
            painter.circle_stroke(c, r * 0.74, Stroke::new(1.6_f32, Color32::from_rgb(84, 218, 250)));
            painter.circle_filled(c, r * 0.36, Color32::from_rgb(210, 128, 255));
        }

        // Raw ores fallback
        _ => {
            painter.circle_filled(c, r * 0.65, Color32::from_rgb(196, 158, 114));
            painter.circle_stroke(c, r * 0.65, Stroke::new(1.0_f32, dark));
        }
    }
}

fn apply_ficsit_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = Color32::from_rgb(24, 29, 37);
    visuals.window_fill = Color32::from_rgb(28, 34, 44);
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(32, 39, 50);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(42, 50, 64);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(56, 67, 84);
    visuals.widgets.active.bg_fill = Color32::from_rgb(250, 149, 73);
    visuals.selection.bg_fill = Color32::from_rgb(250, 149, 73);
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::from_rgb(20, 20, 20));
    ctx.set_visuals(visuals);
}
