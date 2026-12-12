//! Interface do Android (mobile first): HUD de jogo por toque e o editor.
//!
//! Os widgets são do egui (layout, texto, sliders), desenhados pelo
//! [`crate::egui_painter::EguiPainter`]. No modo jogo o egui só **desenha**: os
//! toques são lidos direto do winit, porque o egui tem um único ponteiro e o
//! jogo precisa do joystick e do arrasto para virar ao mesmo tempo. No editor
//! (metade inferior) os toques vão para o egui.

use crate::egui_painter::EguiPainter;
use crate::terrain::scatter::SPECIES;
use crate::terrain::tuning::{self, Tuning};
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use winit::event::{Touch, TouchPhase, WindowEvent};
use winit::window::Window;

/// Aba do editor aberto na metade inferior.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    World,
    Nature,
}

/// Malhas já tesseladas e texturas novas de um quadro do egui.
pub struct Frame {
    prims: Vec<egui::ClippedPrimitive>,
    textures: egui::TexturesDelta,
    pixels_per_point: f32,
}

/// O que a interface pediu ao app neste quadro.
#[derive(Default)]
pub struct Actions {
    /// alternar andar/voar
    pub toggle_walk: bool,
    /// aplicar o rascunho do tuning e gerar o mundo de novo
    pub apply_tuning: bool,
    /// gerar a planta do preview (espécie/idade mudaram)
    pub regen_plant: bool,
}

/// Estado da interface mobile.
pub struct Hud {
    ctx: egui::Context,
    state: egui_winit::State,
    painter: EguiPainter,
    /// pixels físicos por ponto (do último quadro)
    ppp: f32,
    /// editor aberto (ocupa a metade inferior)
    pub editor: bool,
    /// estado do editor visto pelo app na última consulta
    editor_seen: bool,
    tab: Tab,

    // ---- HUD do jogo ----
    /// joystick: x = direita, y = frente (0..1)
    pub joy: [f32; 2],
    /// pular (andando) / subir (voando), segurado
    pub jump: bool,
    /// apertou "pular" neste quadro (o pulo é de impulso)
    pub jump_edge: bool,
    /// abaixar (andando) / descer (voando), segurado
    pub down: bool,
    /// pediu para alternar andar/voar (consumido pelo app)
    pub toggle_walk: bool,
    /// multiplicador de velocidade do movimento (o app usa em andar/voar)
    pub speed: f32,

    // geometria em pontos, do último quadro (para os toques)
    joy_center: Pos2,
    joy_radius: f32,
    btn_fly: Rect,
    btn_jump: Rect,
    btn_down: Rect,
    btn_edit: Rect,

    // toques em andamento (id do dedo)
    look: Option<(u64, Pos2)>,
    stick: Option<u64>,
    /// voar, pular, abaixar, editor
    held: [Option<u64>; 4],
    /// delta acumulado do arrasto para virar (consumido pelo app)
    look_delta: Vec2,

    // ---- editor ----
    /// rascunho dos parâmetros (aplicado no botão)
    pub draft: Tuning,
    /// espécie escolhida (índice em `plants()`)
    species: usize,
    age: f32,
    /// texto da última planta gerada
    pub plant_info: String,
    /// mundo sendo gerado em segundo plano
    pub busy: bool,
}

/// Espécies de planta (sem os animais), para o seletor da natureza.
fn plants() -> Vec<&'static crate::terrain::scatter::Species> {
    SPECIES
        .iter()
        .filter(|s| !matches!(s.kind, crate::terrain::scatter::Kind::Animal))
        .collect()
}

impl Hud {
    /// Cria o contexto do egui, o tradutor de eventos do winit e o painter.
    pub fn new(window: &Window, device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let ctx = egui::Context::default();
        ctx.set_visuals(egui::Visuals::dark());
        // celular: fonte e espaçamento maiores
        ctx.style_mut_of(egui::Theme::Dark, |st| {
            st.spacing.item_spacing = Vec2::new(8.0, 10.0);
            st.spacing.button_padding = Vec2::new(14.0, 10.0);
            st.text_styles.insert(egui::TextStyle::Body, FontId::proportional(18.0));
            st.text_styles.insert(egui::TextStyle::Button, FontId::proportional(18.0));
        });
        let state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            Some(device.limits().max_texture_dimension_2d as usize),
        );
        let painter = EguiPainter::new(device, format);
        Self {
            ctx,
            state,
            painter,
            ppp: window.scale_factor() as f32,
            editor: false,
            editor_seen: false,
            tab: Tab::World,
            joy: [0.0; 2],
            jump: false,
            jump_edge: false,
            down: false,
            toggle_walk: false,
            // o mundo do celular tem células grandes: 5x é o mínimo confortável
            speed: 5.0,
            joy_center: Pos2::ZERO,
            joy_radius: 80.0,
            btn_fly: Rect::NOTHING,
            btn_jump: Rect::NOTHING,
            btn_down: Rect::NOTHING,
            btn_edit: Rect::NOTHING,
            look: None,
            stick: None,
            held: [None; 4],
            look_delta: Vec2::ZERO,
            draft: tuning::tun().clone(),
            species: 0,
            age: 40.0,
            plant_info: String::new(),
            busy: false,
        }
    }

    /// Nome da espécie escolhida no editor de natureza.
    pub fn species_name(&self) -> &'static str {
        plants().get(self.species).map(|s| s.name).unwrap_or("CommonTree")
    }

    /// Idade escolhida no editor de natureza.
    pub fn age(&self) -> f32 {
        self.age
    }

    /// O mostrador da metade de cima deve mostrar a planta (aba Natureza)?
    pub fn plant_preview(&self) -> bool {
        self.editor && self.tab == Tab::Nature
    }

    /// Se o editor abriu/fechou desde a última consulta, devolve o estado atual
    /// (o app troca a orientação da tela: jogo em paisagem, editor em retrato).
    pub fn editor_changed(&mut self) -> Option<bool> {
        let changed = self.editor != self.editor_seen;
        self.editor_seen = self.editor;
        changed.then_some(self.editor)
    }

    /// Repassa um evento do winit ao egui (só no editor, onde há widgets).
    pub fn on_event(&mut self, window: &Window, event: &WindowEvent) {
        if self.editor {
            let _ = self.state.on_window_event(window, event);
        }
    }

    /// Um dedo na tela: no jogo alimenta o HUD; no editor vai para o egui.
    pub fn touch(&mut self, t: &Touch) {
        let pos = Pos2::new(t.location.x as f32 / self.ppp, t.location.y as f32 / self.ppp);
        match t.phase {
            TouchPhase::Started => self.touch_start(t.id, pos),
            TouchPhase::Moved => self.touch_move(t.id, pos),
            TouchPhase::Ended | TouchPhase::Cancelled => self.touch_end(t.id),
        }
    }

    fn touch_start(&mut self, id: u64, pos: Pos2) {
        if self.editor {
            return;
        }
        for (i, r) in [self.btn_fly, self.btn_jump, self.btn_down, self.btn_edit].into_iter().enumerate() {
            if r.contains(pos) {
                self.held[i] = Some(id);
                match i {
                    0 => self.toggle_walk = true,
                    1 => {
                        self.jump = true;
                        self.jump_edge = true;
                    }
                    2 => self.down = true,
                    _ => {}
                }
                return;
            }
        }
        if pos.distance(self.joy_center) <= self.joy_radius * 1.25 {
            self.stick = Some(id);
            self.stick_to(pos);
            return;
        }
        self.look = Some((id, pos));
    }

    fn touch_move(&mut self, id: u64, pos: Pos2) {
        if let Some((lid, last)) = self.look {
            if lid == id {
                self.look_delta += Vec2::new(pos.x - last.x, pos.y - last.y);
                self.look = Some((id, pos));
            }
        }
        if self.stick == Some(id) {
            self.stick_to(pos);
        }
    }

    fn touch_end(&mut self, id: u64) {
        if self.look.is_some_and(|(lid, _)| lid == id) {
            self.look = None;
        }
        if self.stick == Some(id) {
            self.stick = None;
            self.joy = [0.0; 2];
        }
        let mut opened = false;
        for (i, h) in self.held.iter_mut().enumerate() {
            if h.take_if(|h| *h == id).is_some() {
                match i {
                    1 => self.jump = false,
                    2 => self.down = false,
                    3 => opened = true,
                    _ => {}
                }
            }
        }
        if opened {
            self.editor = true;
            self.release_all();
        }
    }

    /// Solta todos os controles (usado ao abrir o editor).
    fn release_all(&mut self) {
        self.joy = [0.0; 2];
        self.jump = false;
        self.down = false;
        self.stick = None;
        self.look = None;
        self.held = [None; 4];
        self.look_delta = Vec2::ZERO;
    }

    /// Leva o joystick para `pos` (limitado ao raio) e atualiza o vetor.
    fn stick_to(&mut self, pos: Pos2) {
        let off = pos - self.joy_center;
        let len = off.length();
        let c = if len > self.joy_radius { off * (self.joy_radius / len) } else { off };
        self.joy = [c.x / self.joy_radius, -c.y / self.joy_radius];
    }

    /// Delta do arrasto para virar (em radianos) e zera o acumulado.
    pub fn take_look(&mut self) -> Vec2 {
        let d = Vec2::new(self.look_delta.x * 0.006, self.look_delta.y * 0.006);
        self.look_delta = Vec2::ZERO;
        d
    }

    /// Roda o egui por um quadro e devolve as malhas para desenhar.
    pub fn run(&mut self, window: &Window, walking: bool) -> (Frame, Actions) {
        self.ppp = egui_winit::pixels_per_point(&self.ctx, window);
        let mut actions = Actions::default();
        let raw = self.state.take_egui_input(window);
        let ctx = self.ctx.clone();
        let out = ctx.run_ui(raw, |ui| self.ui(ui, walking, &mut actions));
        self.state.handle_platform_output(window, out.platform_output);
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        let frame = Frame {
            prims,
            textures: out.textures_delta,
            pixels_per_point: out.pixels_per_point,
        };
        (frame, actions)
    }

    /// Desenha o quadro do egui por cima do 3D.
    pub fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &Frame,
        screen: [u32; 2],
    ) {
        self.painter.update_textures(device, queue, &frame.textures);
        let free = frame.textures.free.iter().copied().collect::<Vec<_>>();
        self.painter
            .paint(device, queue, pass, &frame.prims, screen, frame.pixels_per_point, &free);
    }

    /// Monta a UI do quadro: HUD do jogo ou o editor.
    fn ui(&mut self, root: &mut egui::Ui, walking: bool, actions: &mut Actions) {
        let screen = root.max_rect();
        if !self.editor {
            self.game_hud(root.ctx(), screen, walking);
            return;
        }
        egui::Panel::bottom("editor")
            .exact_size((screen.height() * 0.5).floor())
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, Tab::World, "Mundo");
                    if ui.selectable_value(&mut self.tab, Tab::Nature, "Natureza").clicked() {
                        actions.regen_plant = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Fechar").clicked() {
                            self.editor = false;
                        }
                    });
                });
                ui.add(
                    egui::Slider::new(&mut self.speed, 0.5..=20.0)
                        .text("velocidade")
                        .suffix("x"),
                );
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                    Tab::World => self.world_tab(ui, actions),
                    Tab::Nature => self.nature_tab(ui, actions),
                });
            });
    }

    /// HUD do jogo: joystick, botões e atalho do editor (só desenho).
    fn game_hud(&mut self, ctx: &egui::Context, screen: Rect, walking: bool) {
        let (w, h) = (screen.width(), screen.height());
        let r = (h * 0.14).clamp(60.0, 110.0);
        self.joy_radius = r;
        self.joy_center = Pos2::new(r + 40.0, h - r - 40.0);

        let bw = (w * 0.16).clamp(90.0, 130.0);
        let bh = (h * 0.12).clamp(56.0, 80.0);
        let gap = 12.0;
        let right = w - 30.0;
        let bottom = h - 30.0;
        self.btn_jump = Rect::from_min_size(Pos2::new(right - bw, bottom - bh), Vec2::new(bw, bh));
        self.btn_down = Rect::from_min_size(Pos2::new(right - 2.0 * bw - gap, bottom - bh), Vec2::new(bw, bh));
        self.btn_fly = Rect::from_min_size(Pos2::new(right - bw, bottom - 2.0 * bh - gap), Vec2::new(bw, bh));
        self.btn_edit = Rect::from_min_size(Pos2::new(right - 100.0, 16.0), Vec2::new(100.0, 44.0));

        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("hud")));
        // joystick
        p.circle_filled(self.joy_center, r, Color32::from_black_alpha(60));
        p.circle_stroke(self.joy_center, r, Stroke::new(2.0, Color32::from_white_alpha(130)));
        let knob = self.joy_center + Vec2::new(self.joy[0], -self.joy[1]) * r;
        p.circle_filled(knob, r * 0.36, Color32::from_white_alpha(190));

        self.button(&p, self.btn_fly, if walking { "Voar" } else { "Andar" }, self.held[0].is_some());
        self.button(&p, self.btn_jump, if walking { "Pular" } else { "Subir" }, self.jump);
        self.button(&p, self.btn_down, if walking { "Abaixar" } else { "Descer" }, self.down);
        self.button(&p, self.btn_edit, "Editor", self.held[3].is_some());
    }

    /// Botão do HUD: retângulo arredondado com rótulo.
    fn button(&self, p: &egui::Painter, r: Rect, label: &str, pressed: bool) {
        let fill = if pressed {
            Color32::from_rgba_unmultiplied(80, 150, 90, 220)
        } else {
            Color32::from_black_alpha(110)
        };
        p.rect_filled(r, 16.0, fill);
        p.rect_stroke(r, 16.0, Stroke::new(2.0, Color32::from_white_alpha(150)), egui::StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(20.0), Color32::WHITE);
    }

    /// Aba "Mundo": sliders de todos os parâmetros do gerador, por grupo.
    fn world_tab(&mut self, ui: &mut egui::Ui, actions: &mut Actions) {
        let default = Tuning::default();
        let mut groups: Vec<&'static str> = Vec::new();
        for sp in tuning::specs() {
            if !groups.contains(&sp.group) {
                groups.push(sp.group);
            }
        }
        for g in groups {
            egui::CollapsingHeader::new(g).show(ui, |ui| {
                for sp in tuning::specs().iter().filter(|s| s.group == g) {
                    let Some(cur) = self.draft.get(sp.key) else { continue };
                    let dflt = default.get(sp.key).unwrap_or_default();
                    let label = sp.key.replace('_', " ");
                    ui.horizontal(|ui| {
                        ui.set_min_width(ui.available_width() * 0.35);
                        ui.label(&label);
                        match sp.kind {
                            "f32" => {
                                let mut v: f32 = cur.parse().unwrap_or(0.0);
                                let d: f32 = dflt.parse().unwrap_or(1.0);
                                let hi = if d.abs() > 0.0 { d.abs() * 2.0 } else { 1.0 };
                                if ui
                                    .add(egui::Slider::new(&mut v, 0.0..=hi).clamping(egui::SliderClamping::Never))
                                    .changed()
                                {
                                    let _ = self.draft.set(sp.key, &v.to_string());
                                }
                            }
                            "u32" => {
                                let mut v: u32 = cur.parse().unwrap_or(0);
                                let d: u32 = dflt.parse().unwrap_or(0);
                                let hi = (d * 2).max(10);
                                if ui
                                    .add(egui::Slider::new(&mut v, 0..=hi).clamping(egui::SliderClamping::Never))
                                    .changed()
                                {
                                    let _ = self.draft.set(sp.key, &v.to_string());
                                }
                            }
                            _ => {
                                let mut v: usize = cur.parse().unwrap_or(0);
                                let d: usize = dflt.parse().unwrap_or(0);
                                let hi = (d * 2).max(10);
                                if ui
                                    .add(egui::Slider::new(&mut v, 0..=hi).clamping(egui::SliderClamping::Never))
                                    .changed()
                                {
                                    let _ = self.draft.set(sp.key, &v.to_string());
                                }
                            }
                        }
                    });
                }
            });
        }
        ui.separator();
        ui.add_enabled_ui(!self.busy, |ui| {
            if ui.button("Aplicar e gerar mundo").clicked() {
                actions.apply_tuning = true;
            }
        });
        if self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("gerando o mundo...");
            });
        }
        if ui.button("Voltar aos padrões").clicked() {
            self.draft = Tuning::default();
        }
    }

    /// Aba "Natureza": espécie e idade da planta do preview.
    fn nature_tab(&mut self, ui: &mut egui::Ui, actions: &mut Actions) {
        let list = plants();
        ui.horizontal(|ui| {
            ui.label("Espécie");
            let atual = list.get(self.species).map(|s| s.name).unwrap_or("");
            egui::ComboBox::from_id_salt("species")
                .selected_text(atual)
                .show_ui(ui, |ui| {
                    for (i, sp) in list.iter().enumerate() {
                        if ui.selectable_value(&mut self.species, i, sp.name).changed() {
                            actions.regen_plant = true;
                        }
                    }
                });
        });
        let r = ui.add(egui::Slider::new(&mut self.age, 1.0..=120.0).text("idade (anos)"));
        // crescer uma árvore custa: regenera ao soltar o slider, não a cada quadro
        if r.drag_stopped() || (r.changed() && !r.dragged()) {
            actions.regen_plant = true;
        }
        if ui.button("Gerar de novo").clicked() {
            actions.regen_plant = true;
        }
        if !self.plant_info.is_empty() {
            ui.label(&self.plant_info);
        }
    }
}
