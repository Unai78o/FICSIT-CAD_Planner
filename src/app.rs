use crate::blueprint::{
    list_saved_blueprints, load_blueprint, save_blueprint, BeltSegment, Blueprint, PlacedBuilding,
    Rotation,
};
use crate::game_data::{
    recipe_by_id, recipes_for_building, BeltTier, BuildingKind, ItemId, NodePurity, PortKind,
    FOUNDATION_SIZE_M,
};
use crate::optimizer::{
    preset_configs, solve_and_generate, OptimizationResult, OptimizerConfig,
};
use eframe::egui::{
    self, Align2, Color32, FontId, Key, PointerButton, Pos2, Rect, Rounding, Sense, Stroke, Vec2,
};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolMode {
    Select,
    Foundation,
    Build,
    Belt,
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
}

pub struct PlannerApp {
    blueprint: Blueprint,
    tool: ToolMode,
    left_tab: LeftTab,
    snap_m: f32,
    build_kind: BuildingKind,
    build_rotation: Rotation,
    belt_tier: BeltTier,
    belt_draft_points: Vec<[f32; 2]>,
    belt_draft_from_building: Option<u64>,

    selection: Option<Selection>,
    dragging_building_id: Option<u64>,
    drag_offset: Vec2,

    // Cámara: posición del mundo en el centro del lienzo y escala (píxeles por metro)
    cam_center: Vec2,
    px_per_m: f32,
    needs_center_on_first_frame: bool,

    // Estado del Auto-Optimizador
    opt_config: OptimizerConfig,
    opt_new_item: ItemId,
    opt_new_rate: f32,
    last_opt_result: Option<OptimizationResult>,

    // Estado de guardado/carga y mensajes
    status_msg: Option<(String, bool)>,
    saved_files: Vec<PathBuf>,
    show_load_modal: bool,
}

impl PlannerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_ficsit_theme(&cc.egui_ctx);
        let opt_config = OptimizerConfig::default();
        let initial_opt = solve_and_generate(&opt_config).ok();
        let blueprint = initial_opt
            .as_ref()
            .map(|r| r.blueprint.clone())
            .unwrap_or_else(Blueprint::new_starter);

        Self {
            blueprint,
            tool: ToolMode::Select,
            left_tab: LeftTab::Optimizer,
            snap_m: 2.0,
            build_kind: BuildingKind::Constructor,
            build_rotation: Rotation::Deg0,
            belt_tier: BeltTier::Mk1,
            belt_draft_points: Vec::new(),
            belt_draft_from_building: None,
            selection: None,
            dragging_building_id: None,
            drag_offset: Vec2::ZERO,
            cam_center: Vec2::new(16.0, 24.0),
            px_per_m: 14.0,
            needs_center_on_first_frame: true,
            opt_config,
            opt_new_item: ItemId::IronPlate,
            opt_new_rate: 20.0,
            last_opt_result: initial_opt,
            status_msg: Some((
                "Prototipo listo: plano inicial de Caliza → Hormigón cargado.".to_string(),
                false,
            )),
            saved_files: list_saved_blueprints(),
            show_load_modal: false,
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
                self.px_per_m = sx.min(sy).clamp(4.0, 26.0);
            }
        } else {
            self.cam_center = Vec2::new(12.0, 20.0);
            self.px_per_m = 14.0;
        }
    }

    fn snap_to_nearby_port(&self, wx: f32, wy: f32) -> ([f32; 2], Option<u64>) {
        let threshold_m = 1.6;
        let mut best: Option<(f32, [f32; 2], u64)> = None;
        for b in &self.blueprint.buildings {
            for p in b.world_ports() {
                let d = ((p.x - wx).powi(2) + (p.y - wy).powi(2)).sqrt();
                if d <= threshold_m && best.as_ref().map_or(true, |(bd, _, _)| d < *bd) {
                    best = Some((d, [p.x, p.y], b.id));
                }
            }
        }
        if let Some((_, pt, bid)) = best {
            (pt, Some(bid))
        } else {
            ([self.snap_val(wx), self.snap_val(wy)], None)
        }
    }

    fn run_optimizer(&mut self, cfg: OptimizerConfig) {
        self.opt_config = cfg;
        match solve_and_generate(&self.opt_config) {
            Ok(res) => {
                self.blueprint = res.blueprint.clone();
                self.selection = None;
                self.belt_draft_points.clear();
                self.needs_center_on_first_frame = true;
                let warn_count = res.warnings.len();
                self.status_msg = Some((
                    if warn_count == 0 {
                        format!(
                            "Fábrica '{}' generada ({:.1} MW, {} edificios).",
                            self.blueprint.name,
                            res.total_power_mw,
                            self.blueprint.buildings.len()
                        )
                    } else {
                        format!(
                            "Fábrica '{}' generada con {} aviso(s).",
                            self.blueprint.name, warn_count
                        )
                    },
                    false,
                ));
                self.last_opt_result = Some(res);
            }
            Err(err) => {
                self.status_msg = Some((err, true));
            }
        }
    }
}

impl eframe::App for PlannerApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_shortcuts(ctx);

        // Barra superior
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

                    ui.label("Plano:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.blueprint.name)
                            .desired_width(175.0),
                    );

                    if ui.button("Guardar").clicked() {
                        match save_blueprint(&self.blueprint) {
                            Ok(path) => {
                                self.saved_files = list_saved_blueprints();
                                self.status_msg = Some((
                                    format!("Guardado en {}", path.display()),
                                    false,
                                ));
                            }
                            Err(e) => self.status_msg = Some((e, true)),
                        }
                    }

                    if ui.button("Cargar").clicked() {
                        self.saved_files = list_saved_blueprints();
                        self.show_load_modal = !self.show_load_modal;
                    }

                    if ui.button("Nuevo").clicked() {
                        self.blueprint = Blueprint::new_starter();
                        self.selection = None;
                        self.belt_draft_points.clear();
                        self.needs_center_on_first_frame = true;
                        self.status_msg = Some(("Plataforma inicial 3×5 creada.".to_string(), false));
                    }

                    ui.separator();

                    // Herramientas
                    let tools = [
                        (ToolMode::Select, "Seleccionar [V]"),
                        (ToolMode::Foundation, "Cimientos 8×8 [F]"),
                        (ToolMode::Build, "Construir [B]"),
                        (ToolMode::Belt, "Cinta [C]"),
                    ];
                    for (mode, label) in tools {
                        let selected = self.tool == mode;
                        if ui.selectable_label(selected, label).clicked() {
                            self.tool = mode;
                            if mode != ToolMode::Belt {
                                self.belt_draft_points.clear();
                            }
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

                    if ui.button("Centrar").clicked() {
                        self.needs_center_on_first_frame = true;
                    }
                });
            });

        // Modal ligero para cargar planos JSON guardados
        if self.show_load_modal {
            egui::Window::new("Cargar plano guardado (.json)")
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    if self.saved_files.is_empty() {
                        ui.label("Todavía no hay planos guardados en la carpeta blueprints/.");
                    } else {
                        for path in self.saved_files.clone() {
                            let label = path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("plano.json");
                            if ui.button(label).clicked() {
                                match load_blueprint(&path) {
                                    Ok(bp) => {
                                        self.blueprint = bp;
                                        self.selection = None;
                                        self.needs_center_on_first_frame = true;
                                        self.show_load_modal = false;
                                        self.status_msg =
                                            Some((format!("Plano '{label}' cargado."), false));
                                    }
                                    Err(e) => self.status_msg = Some((e, true)),
                                }
                            }
                        }
                    }
                    ui.separator();
                    if ui.button("Cerrar").clicked() {
                        self.show_load_modal = false;
                    }
                });
        }

        // Panel izquierdo: Paleta de Construcción / Auto-Optimizador
        egui::SidePanel::left("left_panel")
            .default_width(310.0)
            .min_width(275.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(self.left_tab == LeftTab::Optimizer, "Auto-Optimizador")
                        .clicked()
                    {
                        self.left_tab = LeftTab::Optimizer;
                    }
                    if ui
                        .selectable_label(self.left_tab == LeftTab::Build, "Construir")
                        .clicked()
                    {
                        self.left_tab = LeftTab::Build;
                    }
                });
                ui.separator();

                egui::ScrollArea::vertical().show(ui, |ui| {
                    match self.left_tab {
                        LeftTab::Build => self.ui_build_tab(ui),
                        LeftTab::Optimizer => self.ui_optimizer_tab(ui),
                    }
                });
            });

        // Panel derecho: Inspector + Estadísticas + BOM
        egui::SidePanel::right("right_panel")
            .default_width(290.0)
            .min_width(250.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    self.ui_right_panel(ui);
                });
            });

        // Barra inferior de estado y coordenadas
        let mut cursor_world_info = String::from("Cursor: —");

        // Lienzo Central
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
                    cursor_world_info = format!(
                        "X: {:.1}m  Y: {:.1}m  |  Cimiento: (F{}, F{})  |  Zoom: {:.0} px/m",
                        w.x, w.y, fx, fy, self.px_per_m
                    );
                }

                self.handle_canvas_interaction(ctx, ui, rect, &response);
                self.draw_canvas(&painter, rect, response.hover_pos());
            });

        egui::TopBottomPanel::bottom("bottom_bar")
            .exact_height(28.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new(cursor_world_info)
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
                        ui.label(egui::RichText::new(msg).size(12.0).color(color));
                    }
                });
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
                self.belt_draft_points.clear();
            } else if i.key_pressed(Key::F) {
                self.tool = ToolMode::Foundation;
                self.belt_draft_points.clear();
            } else if i.key_pressed(Key::B) {
                self.tool = ToolMode::Build;
                self.belt_draft_points.clear();
            } else if i.key_pressed(Key::C) {
                self.tool = ToolMode::Belt;
            } else if i.key_pressed(Key::R) {
                if let Some(Selection::Building(id)) = self.selection {
                    if let Some(b) = self.blueprint.buildings.iter_mut().find(|b| b.id == id) {
                        b.rotation = b.rotation.rotate_cw();
                    }
                } else {
                    self.build_rotation = self.build_rotation.rotate_cw();
                }
            } else if i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace) {
                if let Some(sel) = self.selection {
                    match sel {
                        Selection::Building(id) => self.blueprint.remove_building(id),
                        Selection::Belt(id) => self.blueprint.remove_belt(id),
                    }
                    self.selection = None;
                }
            } else if i.key_pressed(Key::Escape) {
                self.belt_draft_points.clear();
                self.belt_draft_from_building = None;
                self.selection = None;
            }
        });
    }

    fn ui_build_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Construcciones").strong());
        ui.label(
            egui::RichText::new("1 Cimiento = 8×8 m · Pulsa [R] para rotar")
                .size(11.5)
                .color(Color32::from_rgb(155, 168, 188)),
        );
        ui.add_space(4.0);

        for kind in BuildingKind::ALL_PLACEABLE {
            let (w, h) = kind.size_m();
            let mw = kind.base_power_mw();
            let mw_txt = if mw < 0.0 {
                format!("+{:.0} MW", -mw)
            } else if mw == 0.0 {
                "0 MW".to_string()
            } else {
                format!("{:.0} MW", mw)
            };
            let selected = self.tool == ToolMode::Build && self.build_kind == kind;
            let text = format!("{}  ({w:.0}×{h:.0}m · {mw_txt})", kind.label());
            if ui.selectable_label(selected, text).clicked() {
                self.build_kind = kind;
                self.tool = ToolMode::Build;
                self.belt_draft_points.clear();
            }
        }

        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!("Rotación: {}", self.build_rotation.label()));
            if ui.button("Rotar 90° [R]").clicked() {
                self.build_rotation = self.build_rotation.rotate_cw();
            }
        });

        ui.separator();
        ui.label(egui::RichText::new("Cintas Transportadoras").strong());
        for tier in BeltTier::ALL {
            let selected = self.tool == ToolMode::Belt && self.belt_tier == tier;
            if ui.selectable_label(selected, tier.label()).clicked() {
                self.belt_tier = tier;
                self.tool = ToolMode::Belt;
            }
        }
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Modo Cinta: clic izq. añade punto (se imanta a puertos); clic der. termina la cinta.")
                .size(11.5)
                .color(Color32::from_rgb(155, 168, 188)),
        );
        ui.label(
            egui::RichText::new("Modo Cimientos: clic izq. coloca bloque 8×8m; clic der. borra bloque.")
                .size(11.5)
                .color(Color32::from_rgb(155, 168, 188)),
        );
    }

    fn ui_optimizer_tab(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Presets Rápidos").strong());
        let presets = preset_configs(
            &self.opt_config.allowed_buildings,
            self.opt_config.node_purity,
            self.opt_config.max_belt,
            self.opt_config.underclock_symmetric,
        );
        for (label, cfg) in presets {
            if ui.button(label).clicked() {
                self.run_optimizer(cfg);
            }
        }

        ui.separator();
        ui.label(egui::RichText::new("1. Salidas deseadas (/min)").strong());

        let targets_len = self.opt_config.targets.len();
        let mut remove_idx: Option<usize> = None;
        for (idx, (item, rate)) in self.opt_config.targets.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(item.short_label());
                ui.add(
                    egui::DragValue::new(rate)
                        .speed(1.0)
                        .range(1.0..=1200.0)
                        .suffix("/m"),
                );
                if targets_len > 1 && trash_icon_button(ui, "Eliminar salida").clicked() {
                    remove_idx = Some(idx);
                }
            });
        }
        if let Some(i) = remove_idx {
            self.opt_config.targets.remove(i);
        }

        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("opt_new_item_combo")
                .width(140.0)
                .selected_text(self.opt_new_item.label())
                .show_ui(ui, |ui| {
                    for it in ItemId::ALL_CRAFTABLE {
                        ui.selectable_value(&mut self.opt_new_item, it, it.label());
                    }
                });
            ui.add(
                egui::DragValue::new(&mut self.opt_new_rate)
                    .speed(1.0)
                    .range(1.0..=600.0)
                    .suffix("/m"),
            );
            if ui.button("+").clicked() {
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
        ui.label(egui::RichText::new("2. Construcciones permitidas").strong());
        for kind in BuildingKind::OPTIMIZER_MACHINES {
            let mut enabled = self.opt_config.allowed_buildings.contains(&kind);
            if ui.checkbox(&mut enabled, kind.label()).changed() {
                if enabled {
                    self.opt_config.allowed_buildings.insert(kind);
                } else {
                    self.opt_config.allowed_buildings.remove(&kind);
                }
            }
        }

        ui.separator();
        ui.label(egui::RichText::new("3. Recursos y Eficiencia").strong());

        egui::ComboBox::from_id_salt("opt_purity_combo")
            .selected_text(format!("Nodo: {}", self.opt_config.node_purity.label()))
            .show_ui(ui, |ui| {
                for p in NodePurity::ALL {
                    ui.selectable_value(&mut self.opt_config.node_purity, p, p.label());
                }
            });

        egui::ComboBox::from_id_salt("opt_belt_combo")
            .selected_text(format!("Cinta máx: {}", self.opt_config.max_belt.short_label()))
            .show_ui(ui, |ui| {
                for b in BeltTier::ALL {
                    ui.selectable_value(&mut self.opt_config.max_belt, b, b.label());
                }
            });

        ui.checkbox(
            &mut self.opt_config.underclock_symmetric,
            "Underclock simétrico (mínimo MW)",
        );
        ui.checkbox(
            &mut self.opt_config.use_cast_screw,
            "Usar receta alt. Tornillo Fundido",
        );
        ui.checkbox(&mut self.opt_config.include_miners, "Incluir Miner Mk.1");
        ui.checkbox(
            &mut self.opt_config.include_containers,
            "Incluir Contenedores finales",
        );

        ui.add_space(6.0);
        let gen_btn = egui::Button::new(
            egui::RichText::new("Generar Fábrica Óptima")
                .strong()
                .color(Color32::from_rgb(20, 20, 20)),
        )
        .fill(Color32::from_rgb(250, 149, 73))
        .min_size(Vec2::new(ui.available_width(), 34.0));

        if ui.add(gen_btn).clicked() {
            let mut cfg = self.opt_config.clone();
            let title = cfg
                .targets
                .iter()
                .map(|(it, r)| format!("{:.0} {}", r, it.short_label()))
                .collect::<Vec<_>>()
                .join(" + ");
            cfg.name = format!("Óptima: {title}");
            self.run_optimizer(cfg);
        }

        if let Some(res) = &self.last_opt_result {
            ui.separator();
            ui.label(egui::RichText::new("Plan Calculado").strong());
            let saved_mw = (res.total_power_100_mw - res.total_power_mw).max(0.0);
            ui.label(format!(
                "Consumo: {:.1} MW (ahorro {:.1} MW vs 100%)",
                res.total_power_mw, saved_mw
            ));
            for (ore, rate) in &res.raw_inputs {
                ui.label(format!("• {}: {:.1}/min", ore.label(), rate));
            }
            ui.add_space(4.0);
            for st in &res.stages {
                ui.label(
                    egui::RichText::new(format!(
                        "{}× {} ({}) @ {:.1}% → {:.1} MW",
                        st.machine_count,
                        st.building.short_label(),
                        st.item.short_label(),
                        st.clock_pct,
                        st.power_mw
                    ))
                    .size(11.5),
                );
            }
            for w in &res.warnings {
                ui.label(
                    egui::RichText::new(format!("[Aviso] {w}"))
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
                    ui.label(egui::RichText::new(kind.label()).strong().size(15.0));
                    let (w, h) = kind.size_m();
                    ui.label(format!(
                        "Posición: ({:.1}m, {:.1}m) · Tamaño: {w:.0}×{h:.0} m",
                        self.blueprint.buildings[idx].x, self.blueprint.buildings[idx].y
                    ));

                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "Rotación: {}",
                            self.blueprint.buildings[idx].rotation.label()
                        ));
                        if ui.button("Rotar 90°").clicked() {
                            self.blueprint.buildings[idx].rotation =
                                self.blueprint.buildings[idx].rotation.rotate_cw();
                        }
                    });

                    if kind == BuildingKind::MinerMk1 {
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
                            .unwrap_or("Sin receta");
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
                            .text("% Reloj"),
                        );
                        let mw = self.blueprint.buildings[idx].effective_power_mw();
                        if mw >= 0.0 {
                            ui.label(format!("Consumo: {:.2} MW", mw));
                        } else {
                            ui.label(format!("Generación: {:.1} MW", -mw));
                        }
                    }

                    if let Some(rec_id) = self.blueprint.buildings[idx].recipe {
                        let rec = recipe_by_id(rec_id);
                        let scale = (self.blueprint.buildings[idx].clock_pct / 100.0)
                            * self.blueprint.buildings[idx].purity_multiplier();
                        for &(it, ir) in rec.inputs {
                            ui.label(format!("← {:.2}/m {}", ir * scale, it.label()));
                        }
                        ui.label(format!(
                            "→ {:.2}/m {}",
                            rec.output.1 * scale,
                            rec.output.0.label()
                        ));
                    }

                    ui.add_space(6.0);
                    if trash_text_button(ui, "Eliminar edificio [Supr]").clicked() {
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
                if let Some(belt) = self.blueprint.belts.iter_mut().find(|b| b.id == id) {
                    ui.label(egui::RichText::new("Cinta Transportadora").strong().size(15.0));
                    egui::ComboBox::from_id_salt("insp_belt_tier")
                        .selected_text(belt.tier.label())
                        .show_ui(ui, |ui| {
                            for t in BeltTier::ALL {
                                ui.selectable_value(&mut belt.tier, t, t.label());
                            }
                        });
                    if let Some(rate) = belt.rate_per_min {
                        let item_name = belt.item.map(|i| i.label()).unwrap_or("Ítem");
                        ui.label(format!("Flujo: {:.1}/min de {}", rate, item_name));
                    }
                    if trash_text_button(ui, "Eliminar cinta [Supr]").clicked() {
                        delete_me = true;
                    }
                }
                if delete_me {
                    self.blueprint.remove_belt(id);
                    self.selection = None;
                }
            }
            None => {
                ui.label(
                    egui::RichText::new("Haz clic en un edificio o cinta del plano para editarlo.")
                        .color(Color32::from_rgb(155, 168, 188)),
                );
            }
        }

        ui.separator();
        ui.label(egui::RichText::new("Resumen de Fábrica").strong());
        let stats = self.blueprint.compute_stats();
        ui.label(format!(
            "Cimientos: {} ({} m²)",
            stats.foundation_count,
            stats.foundation_count * 64
        ));
        ui.label(format!(
            "Edificios: {}  |  Cintas: {}",
            stats.building_count, stats.belt_count
        ));
        ui.label(format!(
            "Energía: {:.1} MW usados / {:.1} MW gen.",
            stats.consumed_mw, stats.generated_mw
        ));

        if !stats.item_balance.is_empty() {
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Balance Neto (/min):").strong());
            for (item, net) in &stats.item_balance {
                if net.abs() < 0.05 {
                    continue;
                }
                let color = if *net > 0.0 {
                    Color32::from_rgb(126, 214, 148)
                } else {
                    Color32::from_rgb(245, 175, 95)
                };
                ui.label(
                    egui::RichText::new(format!("{:+.1}/m {}", net, item.label()))
                        .size(12.0)
                        .color(color),
                );
            }
        }

        ui.separator();
        ui.label(egui::RichText::new("Materiales Totales (BOM)").strong());
        if stats.bom.is_empty() {
            ui.label("Plano vacío.");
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
        // Zoom hacia el cursor
        if response.hovered() {
            let scroll = ctx.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                if let Some(pointer) = response.hover_pos() {
                    let before = self.screen_to_world(rect, pointer);
                    let factor = (1.0 + scroll * 0.0018).clamp(0.75, 1.35);
                    self.px_per_m = (self.px_per_m * factor).clamp(4.0, 38.0);
                    let after = self.screen_to_world(rect, pointer);
                    self.cam_center += before - after;
                }
            }
        }

        // Paneo con botón central o botón derecho (en Seleccionar / Construir)
        let pan_with_right = matches!(self.tool, ToolMode::Select | ToolMode::Build)
            && response.dragged_by(PointerButton::Secondary);
        if response.dragged_by(PointerButton::Middle) || pan_with_right {
            let delta = response.drag_delta();
            self.cam_center -= delta / self.px_per_m;
        }

        // Clic derecho en Construir: rotar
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
                    if ui.input(|i| i.pointer.button_down(PointerButton::Primary)) && response.hovered()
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
                            node_purity: (self.build_kind == BuildingKind::MinerMk1)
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
                                "No se puede colocar: solapa con otro edificio.".to_string(),
                                true,
                            ));
                        }
                    }
                }
            }

            ToolMode::Belt => {
                if response.clicked_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
                        let (pt, bid) = self.snap_to_nearby_port(w.x, w.y);
                        if self.belt_draft_points.is_empty() {
                            self.belt_draft_from_building = bid;
                            self.belt_draft_points.push(pt);
                        } else {
                            let prev = *self.belt_draft_points.last().unwrap();
                            // Trazado ortogonal automático si difiere en ambos ejes
                            if (prev[0] - pt[0]).abs() > 0.2 && (prev[1] - pt[1]).abs() > 0.2 {
                                self.belt_draft_points.push([pt[0], prev[1]]);
                            }
                            self.belt_draft_points.push(pt);
                            if bid.is_some() && self.belt_draft_points.len() >= 2 {
                                let id = self.blueprint.alloc_id();
                                self.blueprint.belts.push(BeltSegment {
                                    id,
                                    tier: self.belt_tier,
                                    points: std::mem::take(&mut self.belt_draft_points),
                                    from_building: self.belt_draft_from_building.take(),
                                    to_building: bid,
                                    rate_per_min: None,
                                    item: None,
                                });
                                self.selection = Some(Selection::Belt(id));
                            }
                        }
                    }
                } else if response.secondary_clicked() {
                    if self.belt_draft_points.len() >= 2 {
                        let id = self.blueprint.alloc_id();
                        self.blueprint.belts.push(BeltSegment {
                            id,
                            tier: self.belt_tier,
                            points: std::mem::take(&mut self.belt_draft_points),
                            from_building: self.belt_draft_from_building.take(),
                            to_building: None,
                            rate_per_min: None,
                            item: None,
                        });
                        self.selection = Some(Selection::Belt(id));
                    } else {
                        self.belt_draft_points.clear();
                        self.belt_draft_from_building = None;
                    }
                }
            }

            ToolMode::Select => {
                if response.clicked_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
                        if let Some(b) = self
                            .blueprint
                            .buildings
                            .iter()
                            .rev()
                            .find(|b| b.contains_point(w.x, w.y))
                        {
                            self.selection = Some(Selection::Building(b.id));
                        } else if let Some(belt) = find_belt_near(&self.blueprint.belts, w.x, w.y, 1.2)
                        {
                            self.selection = Some(Selection::Belt(belt));
                        } else {
                            self.selection = None;
                        }
                    }
                }

                if response.drag_started_by(PointerButton::Primary) {
                    if let Some(w) = pointer_world {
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
                        }
                    }
                }

                if response.dragged_by(PointerButton::Primary) {
                    if let (Some(drag_id), Some(w)) = (self.dragging_building_id, pointer_world) {
                        let nx = self.snap_val(w.x + self.drag_offset.x);
                        let ny = self.snap_val(w.y + self.drag_offset.y);
                        if let Some(idx) =
                            self.blueprint.buildings.iter().position(|b| b.id == drag_id)
                        {
                            let mut test = self.blueprint.buildings[idx].clone();
                            test.x = nx;
                            test.y = ny;
                            if !self.blueprint.overlaps_any(&test, Some(drag_id)) {
                                self.blueprint.buildings[idx].x = nx;
                                self.blueprint.buildings[idx].y = ny;
                            }
                        }
                    }
                }

                if response.drag_stopped_by(PointerButton::Primary) {
                    self.dragging_building_id = None;
                }
            }
        }
    }

    fn draw_canvas(&self, painter: &egui::Painter, rect: Rect, hover_pos: Option<Pos2>) {
        // 1. Cuadrícula de cimientos 8×8m y subcuadrícula 2×2m
        let top_left_w = self.screen_to_world(rect, rect.min);
        let bot_right_w = self.screen_to_world(rect, rect.max);

        let fx0 = (top_left_w.x / FOUNDATION_SIZE_M).floor() as i32 - 1;
        let fy0 = (top_left_w.y / FOUNDATION_SIZE_M).floor() as i32 - 1;
        let fx1 = (bot_right_w.x / FOUNDATION_SIZE_M).ceil() as i32 + 1;
        let fy1 = (bot_right_w.y / FOUNDATION_SIZE_M).ceil() as i32 + 1;

        // Cimientos pintados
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

        // Subcuadrícula 2m cuando hay zoom suficiente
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

        // Líneas maestras de cimientos 8×8m
        let grid_stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(120, 140, 168, 52));
        for fx in fx0..=fx1 {
            let x = fx as f32 * FOUNDATION_SIZE_M;
            let a = self.world_to_screen(rect, x, top_left_w.y);
            let b = self.world_to_screen(rect, x, bot_right_w.y);
            painter.line_segment([a, b], grid_stroke);
        }
        for fy in fy0..=fy1 {
            let y = fy as f32 * FOUNDATION_SIZE_M;
            let a = self.world_to_screen(rect, top_left_w.x, y);
            let b = self.world_to_screen(rect, bot_right_w.x, y);
            painter.line_segment([a, b], grid_stroke);
        }

        // 2. Cintas existentes
        for belt in &self.blueprint.belts {
            let is_sel = self.selection == Some(Selection::Belt(belt.id));
            self.draw_belt(painter, rect, belt, is_sel);
        }

        // Borrador de cinta activa
        if self.tool == ToolMode::Belt && !self.belt_draft_points.is_empty() {
            let mut pts: Vec<Pos2> = self
                .belt_draft_points
                .iter()
                .map(|p| self.world_to_screen(rect, p[0], p[1]))
                .collect();
            if let Some(hp) = hover_pos {
                let w = self.screen_to_world(rect, hp);
                let (pt, _) = self.snap_to_nearby_port(w.x, w.y);
                let last = *self.belt_draft_points.last().unwrap();
                if (last[0] - pt[0]).abs() > 0.2 && (last[1] - pt[1]).abs() > 0.2 {
                    pts.push(self.world_to_screen(rect, pt[0], last[1]));
                }
                pts.push(self.world_to_screen(rect, pt[0], pt[1]));
            }
            for win in pts.windows(2) {
                painter.line_segment(
                    [win[0], win[1]],
                    Stroke::new(3.0_f32, Color32::from_rgba_unmultiplied(250, 149, 73, 180)),
                );
            }
        }

        // 3. Edificios colocados
        let overlaps = self.blueprint.find_overlapping_ids();
        for b in &self.blueprint.buildings {
            let is_sel = self.selection == Some(Selection::Building(b.id));
            let is_bad = overlaps.contains(&b.id);
            self.draw_building(painter, rect, b, is_sel, is_bad, false);
        }

        // 4. Previsualización fantasma según herramienta activa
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
                self.draw_building(painter, rect, &ghost, false, bad, true);
            }
        }
    }

    fn draw_belt(&self, painter: &egui::Painter, rect: Rect, belt: &BeltSegment, selected: bool) {
        if belt.points.len() < 2 {
            return;
        }
        let color = match belt.tier {
            BeltTier::Mk1 => Color32::from_rgb(92, 178, 250),
            BeltTier::Mk2 => Color32::from_rgb(88, 214, 141),
            BeltTier::Mk3 => Color32::from_rgb(245, 196, 81),
            BeltTier::Mk4 => Color32::from_rgb(196, 128, 245),
            BeltTier::Mk5 => Color32::from_rgb(245, 108, 122),
        };
        let width = (self.px_per_m * 0.28).clamp(2.5, 6.0);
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
        }

        for win in screen_pts.windows(2) {
            painter.line_segment([win[0], win[1]], Stroke::new(width, color));
            // Flecha direccional en el punto medio de segmentos largos
            let v = win[1] - win[0];
            let len = v.length();
            if len > 18.0 {
                let dir = v / len;
                let perp = Vec2::new(-dir.y, dir.x);
                let mid = win[0] + v * 0.5;
                let tip = mid + dir * 5.0;
                let b1 = mid - dir * 4.0 + perp * 4.0;
                let b2 = mid - dir * 4.0 - perp * 4.0;
                painter.add(egui::Shape::convex_polygon(
                    vec![tip, b1, b2],
                    color,
                    Stroke::NONE,
                ));
            }
        }

        if let Some(rate) = belt.rate_per_min {
            if self.px_per_m >= 8.0 {
                let mid_idx = screen_pts.len() / 2;
                let p = if screen_pts.len() == 2 {
                    screen_pts[0] + (screen_pts[1] - screen_pts[0]) * 0.5
                } else {
                    screen_pts[mid_idx]
                };
                let label = format!("{:.0}/m", rate);
                let bg = Rect::from_center_size(p, Vec2::new(34.0, 15.0));
                painter.rect(
                    bg,
                    Rounding::same(3.0),
                    Color32::from_rgb(18, 22, 29),
                    Stroke::new(1.0_f32, color),
                );
                painter.text(
                    p,
                    Align2::CENTER_CENTER,
                    label,
                    FontId::monospace(10.5),
                    Color32::from_rgb(235, 240, 248),
                );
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
    ) {
        let (x0, y0, x1, y1) = b.bounds();
        let min_s = self.world_to_screen(rect, x0, y0);
        let max_s = self.world_to_screen(rect, x1, y1);
        let b_rect = Rect::from_min_max(min_s, max_s);

        let base_color = match b.kind {
            BuildingKind::MinerMk1 => Color32::from_rgb(214, 134, 52),
            BuildingKind::Smelter | BuildingKind::Foundry => Color32::from_rgb(196, 86, 68),
            BuildingKind::Constructor => Color32::from_rgb(66, 130, 198),
            BuildingKind::Assembler => Color32::from_rgb(118, 96, 204),
            BuildingKind::Splitter => Color32::from_rgb(56, 168, 168),
            BuildingKind::Merger => Color32::from_rgb(176, 108, 186),
            BuildingKind::StorageContainer => Color32::from_rgb(76, 164, 104),
            BuildingKind::BiomassBurner => Color32::from_rgb(154, 178, 62),
            BuildingKind::PowerPoleMk1 => Color32::from_rgb(232, 196, 68),
        };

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
            Rounding::same(4.0),
            fill,
            Stroke::new(if selected || invalid { 2.4_f32 } else { 1.4_f32 }, border_color),
        );

        // Puertos
        let port_r = (self.px_per_m * 0.22).clamp(2.5, 4.5);
        for p in b.world_ports() {
            let sp = self.world_to_screen(rect, p.x, p.y);
            let p_col = match p.kind {
                PortKind::Input => Color32::from_rgb(88, 224, 130),
                PortKind::Output => Color32::from_rgb(250, 152, 68),
            };
            painter.circle_filled(sp, port_r, p_col);
        }

        // Etiquetas dentro del edificio
        if self.px_per_m >= 6.5 {
            let center = b_rect.center();
            let font_size = (self.px_per_m * 0.85).clamp(10.0, 13.5);
            if matches!(b.kind, BuildingKind::Splitter | BuildingKind::Merger | BuildingKind::PowerPoleMk1) {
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
                    painter.text(
                        center + Vec2::new(0.0, font_size * 0.55),
                        Align2::CENTER_CENTER,
                        format!("{} {:.0}%", rec.output.0.short_label(), b.clock_pct),
                        FontId::monospace((font_size - 1.5).max(9.5)),
                        Color32::from_rgb(235, 242, 250),
                    );
                }
            }
        }
    }
}

fn find_belt_near(belts: &[BeltSegment], wx: f32, wy: f32, max_dist: f32) -> Option<u64> {
    let p = Vec2::new(wx, wy);
    for belt in belts {
        for win in belt.points.windows(2) {
            let a = Vec2::new(win[0][0], win[0][1]);
            let b = Vec2::new(win[1][0], win[1][1]);
            if dist_point_to_segment(p, a, b) <= max_dist {
                return Some(belt.id);
            }
        }
    }
    None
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
    // Asa superior
    let h0 = center + Vec2::new(-2.0, -3.5);
    let h1 = center + Vec2::new(-2.0, -5.2);
    let h2 = center + Vec2::new(2.0, -5.2);
    let h3 = center + Vec2::new(2.0, -3.5);
    painter.line_segment([h0, h1], stroke);
    painter.line_segment([h1, h2], stroke);
    painter.line_segment([h2, h3], stroke);

    // Tapa
    painter.line_segment(
        [center + Vec2::new(-5.2, -3.3), center + Vec2::new(5.2, -3.3)],
        stroke,
    );

    // Cuerpo de la papelera
    let tl = center + Vec2::new(-4.0, -3.3);
    let bl = center + Vec2::new(-3.2, 5.2);
    let br = center + Vec2::new(3.2, 5.2);
    let tr = center + Vec2::new(4.0, -3.3);
    painter.line_segment([tl, bl], stroke);
    painter.line_segment([bl, br], stroke);
    painter.line_segment([br, tr], stroke);

    // Líneas interiores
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
