use egui::{
    Color32, ColorImage, CornerRadius, Pos2, Rect, RichText, Stroke, TextureOptions, Ui, Vec2,
};

use saier_studio::controller::{StudioAction, StudioViewModel};
use saier_studio::scratchpad::ScratchpadState;

use crate::ui_icons::{paint_checker_circle, IconKind};
use crate::ui_kit::{card_frame, pill_button, stroke_subtle, ThemePalette};

const WHEEL_PX: usize = 384;
const RING_OUTER: f32 = 0.48;
const RING_INNER: f32 = 0.365;
const DISC_RADIUS: f32 = 0.32;

const ILLUSTRATION_SWATCHES: [[f32; 4]; 12] = [
    [0.09, 0.10, 0.14, 1.0],
    [0.98, 0.98, 0.98, 1.0],
    [0.145, 0.388, 0.922, 1.0],
    [0.024, 0.714, 0.831, 1.0],
    [0.133, 0.773, 0.369, 1.0],
    [0.980, 0.800, 0.082, 1.0],
    [1.000, 0.420, 0.290, 1.0],
    [0.925, 0.282, 0.600, 1.0],
    [0.545, 0.361, 0.965, 1.0],
    [0.961, 0.816, 0.729, 1.0],
    [0.643, 0.424, 0.357, 1.0],
    [0.376, 0.431, 0.545, 1.0],
];

/// Active sub-tab inside the docked Color panel.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ColorPanelTab {
    #[default]
    Wheel,
    Swatches,
    Scratchpad,
}

/// Cached Procreate Classic HSV ring + inner SV disc texture & drag state + Scratchpad.
#[derive(Default)]
pub struct ColorWheelCache {
    pub active_tab: ColorPanelTab,
    texture: Option<egui::TextureHandle>,
    last_hue_q: i32,
    dragging_ring: bool,
    dragging_disc: bool,
    scratchpad: ScratchpadState,
    scratchpad_tex: Option<egui::TextureHandle>,
    scratchpad_rev: u64,
}

#[must_use]
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor() as i32;
    let f = h - (i as f32);
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match i.rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

#[must_use]
pub fn rgb_to_hsv(r: f32, g: f32, b: f32) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let v = max;
    let s = if max > 1e-5 { d / max } else { 0.0 };
    let h = if d <= 1e-5 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
    } else if (max - g).abs() <= 1e-6 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    [h.clamp(0.0, 1.0), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0)]
}

impl ColorWheelCache {
    fn ensure_texture(&mut self, ctx: &egui::Context, hue: f32) -> &egui::TextureHandle {
        let hue_q = (hue * 720.0).round() as i32;
        if self.texture.is_none() || self.last_hue_q != hue_q {
            let img = render_wheel_image(hue);
            match &mut self.texture {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ctx.load_texture(
                        "saier_procreate_color_wheel",
                        img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            self.last_hue_q = hue_q;
        }
        self.texture.as_ref().expect("wheel texture initialized")
    }
}

fn render_wheel_image(hue: f32) -> ColorImage {
    let mut pixels = vec![0u8; WHEEL_PX * WHEEL_PX * 4];
    let size_f = WHEEL_PX as f32;
    let aa = 1.35 / size_f;

    for py in 0..WHEEL_PX {
        let vy = ((py as f32 + 0.5) / size_f) - 0.5;
        for px in 0..WHEEL_PX {
            let ux = ((px as f32 + 0.5) / size_f) - 0.5;
            let r = ux.hypot(vy);
            let idx = (py * WHEEL_PX + px) * 4;

            if r >= RING_INNER - aa && r <= RING_OUTER + aa {
                let outer_a = ((RING_OUTER + aa - r) / (2.0 * aa)).clamp(0.0, 1.0);
                let inner_a = ((r - (RING_INNER - aa)) / (2.0 * aa)).clamp(0.0, 1.0);
                let alpha = outer_a.min(inner_a);
                let angle = vy.atan2(ux);
                let ring_h = (angle / std::f32::consts::TAU).rem_euclid(1.0);
                let rgb = hsv_to_rgb(ring_h, 1.0, 1.0);
                pixels[idx] = (rgb[0] * 255.0).round() as u8;
                pixels[idx + 1] = (rgb[1] * 255.0).round() as u8;
                pixels[idx + 2] = (rgb[2] * 255.0).round() as u8;
                pixels[idx + 3] = (alpha * 255.0).round() as u8;
            } else if r <= DISC_RADIUS + aa {
                let alpha = ((DISC_RADIUS + aa - r) / (2.0 * aa)).clamp(0.0, 1.0);
                let nx = (ux / DISC_RADIUS).clamp(-1.0, 1.0);
                let ny = (vy / DISC_RADIUS).clamp(-1.0, 1.0);
                let v = ((1.0 - ny) * 0.5).clamp(0.0, 1.0);
                let chord = (1.0 - ny * ny).max(1e-4).sqrt();
                let s = ((nx / chord) * 0.5 + 0.5).clamp(0.0, 1.0);
                let rgb = hsv_to_rgb(hue, s, v);
                pixels[idx] = (rgb[0] * 255.0).round() as u8;
                pixels[idx + 1] = (rgb[1] * 255.0).round() as u8;
                pixels[idx + 2] = (rgb[2] * 255.0).round() as u8;
                pixels[idx + 3] = (alpha * 255.0).round() as u8;
            }
        }
    }

    ColorImage::from_rgba_unmultiplied([WHEEL_PX, WHEEL_PX], &pixels)
}

fn render_fg_bg_strip(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    h: f32,
    s: f32,
    v: f32,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let border = p.border_subtle;
    let accent = p.accent;
    let text_muted = p.text_muted;

    ui.horizontal(|ui| {
        let fg_col = Color32::from_rgb(
            (vm.color[0] * 255.0).round() as u8,
            (vm.color[1] * 255.0).round() as u8,
            (vm.color[2] * 255.0).round() as u8,
        );
        let bg_col = Color32::from_rgb(
            (vm.secondary_color[0] * 255.0).round() as u8,
            (vm.secondary_color[1] * 255.0).round() as u8,
            (vm.secondary_color[2] * 255.0).round() as u8,
        );
        let (dual_rect, dual_resp) =
            ui.allocate_exact_size(Vec2::new(40.0, 26.0), egui::Sense::click());
        let bg_c = Pos2::new(dual_rect.min.x + 25.0, dual_rect.min.y + 15.0);
        let fg_c = Pos2::new(dual_rect.min.x + 13.0, dual_rect.min.y + 11.0);
        ui.painter().circle_filled(bg_c, 9.0, bg_col);
        ui.painter()
            .circle_stroke(bg_c, 9.0, Stroke::new(1.2, border));
        ui.painter().circle_filled(fg_c, 10.0, fg_col);
        ui.painter()
            .circle_stroke(fg_c, 10.0, Stroke::new(1.5, Color32::WHITE));
        if dual_resp
            .on_hover_text(loc.pick("切换前景色 / 背景色 (X)", "Swap FG / BG Colors (X)"))
            .clicked()
        {
            actions.push(StudioAction::SwapColors);
        }

        let (tr_rect, tr_resp) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
        paint_checker_circle(
            ui.painter(),
            tr_rect.center(),
            9.5,
            if vm.transparent_erase_mode {
                accent
            } else {
                p.border_control
            },
        );
        if vm.transparent_erase_mode {
            ui.painter()
                .circle_stroke(tr_rect.center(), 11.5, Stroke::new(1.6, accent));
        }
        if tr_resp
            .on_hover_text(loc.pick(
                "SAI2 透明色擦除 (C) · 用当前笔刷形状擦除",
                "Transparent Color Erase (C)",
            ))
            .clicked()
        {
            actions.push(StudioAction::ToggleTransparentColor);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let hex = format!(
                "#{:02X}{:02X}{:02X}",
                (vm.color[0] * 255.0).round() as u8,
                (vm.color[1] * 255.0).round() as u8,
                (vm.color[2] * 255.0).round() as u8,
            );
            let readout = format!(
                "H{:.0} S{:.0} V{:.0}  {hex}",
                h * 360.0,
                s * 100.0,
                v * 100.0
            );
            ui.label(
                RichText::new(readout)
                    .monospace()
                    .size(10.0)
                    .color(text_muted),
            );
        });
    });
}

/// Renders the segmented Color panel (Wheel / Swatches / Scratchpad) inside the dock.
pub(crate) fn render_color_popover(
    ui: &mut Ui,
    cache: &mut ColorWheelCache,
    vm: &StudioViewModel,
    wheel_size: f32,
    p: &ThemePalette,
    actions: &mut Vec<StudioAction>,
) {
    let text_primary = p.text_primary;
    let text_muted = p.text_muted;
    let border = p.border_subtle;
    let accent = p.accent;
    let [mut h, mut s, mut v] = rgb_to_hsv(vm.color[0], vm.color[1], vm.color[2]);

    let loc = vm.locale;
    let avail_w = ui.available_width();
    let tab_w = ((avail_w - 8.0) / 3.0).floor().max(52.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (tab, label) in [
            (ColorPanelTab::Wheel, loc.pick("色轮", "Wheel")),
            (ColorPanelTab::Swatches, loc.pick("色板", "Swatches")),
            (ColorPanelTab::Scratchpad, loc.pick("混色", "Mix")),
        ] {
            let active = cache.active_tab == tab;
            let btn = pill_button(
                RichText::new(label)
                    .size(10.5)
                    .color(if active { accent } else { text_primary }),
                p,
                active,
            )
            .min_size(Vec2::new(tab_w, 22.0));
            if ui.add(btn).clicked() {
                cache.active_tab = tab;
            }
        }
    });

    ui.add_space(4.0);
    let _ = IconKind::TransparentChecker;

    match cache.active_tab {
        ColorPanelTab::Wheel => {
            // Classic Hue Ring + Inner SV Disc centered in the docked slot
            let wheel_size = wheel_size
                .min((avail_w - 8.0).max(116.0))
                .clamp(116.0, 188.0);
            let mut wheel_rect = Rect::NOTHING;
            let mut resp_opt = None;
            ui.vertical_centered(|ui| {
                let (r, resp) =
                    ui.allocate_exact_size(Vec2::splat(wheel_size), egui::Sense::click_and_drag());
                wheel_rect = r;
                resp_opt = Some(resp);
            });
            let resp = resp_opt.expect("wheel response");
            let tex_id = cache.ensure_texture(ui.ctx(), h).id();
            ui.painter().image(
                tex_id,
                wheel_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );

            if resp.drag_started() || resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let dx = (pos.x - wheel_rect.center().x) / wheel_size;
                    let dy = (pos.y - wheel_rect.center().y) / wheel_size;
                    let r = dx.hypot(dy);
                    if r >= (RING_INNER + DISC_RADIUS) * 0.5 {
                        cache.dragging_ring = true;
                        cache.dragging_disc = false;
                    } else {
                        cache.dragging_disc = true;
                        cache.dragging_ring = false;
                    }
                }
            }
            if resp.drag_stopped() {
                cache.dragging_ring = false;
                cache.dragging_disc = false;
            }

            if (resp.dragged() || resp.clicked()) && (cache.dragging_ring || cache.dragging_disc) {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let dx = (pos.x - wheel_rect.center().x) / wheel_size;
                    let dy = (pos.y - wheel_rect.center().y) / wheel_size;
                    if cache.dragging_ring {
                        h = (dy.atan2(dx) / std::f32::consts::TAU).rem_euclid(1.0);
                    } else {
                        let r = dx.hypot(dy);
                        let scale = if r > DISC_RADIUS {
                            DISC_RADIUS / r
                        } else {
                            1.0
                        };
                        let nx = (dx * scale / DISC_RADIUS).clamp(-1.0, 1.0);
                        let ny = (dy * scale / DISC_RADIUS).clamp(-1.0, 1.0);
                        v = ((1.0 - ny) * 0.5).clamp(0.0, 1.0);
                        let chord = (1.0 - ny * ny).max(1e-4).sqrt();
                        s = ((nx / chord) * 0.5 + 0.5).clamp(0.0, 1.0);
                    }
                    let rgb = hsv_to_rgb(h, s, v);
                    actions.push(StudioAction::SetColor([rgb[0], rgb[1], rgb[2], 1.0]));
                }
            }

            // Ring selector dot
            let ring_mid = (RING_INNER + RING_OUTER) * 0.5 * wheel_size;
            let angle = h * std::f32::consts::TAU;
            let ring_dot = Pos2::new(
                wheel_rect.center().x + angle.cos() * ring_mid,
                wheel_rect.center().y + angle.sin() * ring_mid,
            );
            ui.painter()
                .circle_stroke(ring_dot, 6.0, Stroke::new(2.0, Color32::WHITE));
            ui.painter().circle_stroke(
                ring_dot,
                7.2,
                Stroke::new(1.0, Color32::from_black_alpha(150)),
            );

            // Disc selector dot
            let ny = 1.0 - 2.0 * v;
            let chord = (1.0 - ny * ny).max(0.0).sqrt();
            let nx = (2.0 * s - 1.0) * chord;
            let disc_dot = Pos2::new(
                wheel_rect.center().x + nx * DISC_RADIUS * wheel_size,
                wheel_rect.center().y + ny * DISC_RADIUS * wheel_size,
            );
            let dot_fill = Color32::from_rgb(
                (vm.color[0] * 255.0).round() as u8,
                (vm.color[1] * 255.0).round() as u8,
                (vm.color[2] * 255.0).round() as u8,
            );
            ui.painter().circle_filled(disc_dot, 6.0, dot_fill);
            ui.painter()
                .circle_stroke(disc_dot, 6.5, Stroke::new(2.0, Color32::WHITE));
            ui.painter().circle_stroke(
                disc_dot,
                7.6,
                Stroke::new(1.0, Color32::from_black_alpha(150)),
            );

            ui.add_space(4.0);
            render_fg_bg_strip(ui, p, vm, h, s, v, actions);

            ui.add_space(2.0);
            egui::CollapsingHeader::new(
                RichText::new(loc.pick("精确数值 (HSV / RGB)", "Exact Values (HSV / RGB)"))
                    .size(10.5)
                    .color(text_muted),
            )
            .id_salt("color_numeric_sliders")
            .default_open(false)
            .show(ui, |ui| {
                let mut h_deg = h * 360.0;
                let mut s_pct = s * 100.0;
                let mut v_pct = v * 100.0;
                let mut hsv_changed = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().slider_width = 48.0;
                    hsv_changed |= ui
                        .add(
                            egui::DragValue::new(&mut h_deg)
                                .range(0.0..=359.0)
                                .max_decimals(0)
                                .prefix("H "),
                        )
                        .changed();
                    hsv_changed |= ui
                        .add(
                            egui::DragValue::new(&mut s_pct)
                                .range(0.0..=100.0)
                                .max_decimals(0)
                                .prefix("S "),
                        )
                        .changed();
                    hsv_changed |= ui
                        .add(
                            egui::DragValue::new(&mut v_pct)
                                .range(0.0..=100.0)
                                .max_decimals(0)
                                .prefix("V "),
                        )
                        .changed();
                });
                if hsv_changed {
                    let rgb = hsv_to_rgb(
                        (h_deg / 360.0).rem_euclid(1.0),
                        (s_pct / 100.0).clamp(0.0, 1.0),
                        (v_pct / 100.0).clamp(0.0, 1.0),
                    );
                    actions.push(StudioAction::SetColor([rgb[0], rgb[1], rgb[2], 1.0]));
                }
                let mut r_u8 = (vm.color[0] * 255.0).round() as u8;
                let mut g_u8 = (vm.color[1] * 255.0).round() as u8;
                let mut b_u8 = (vm.color[2] * 255.0).round() as u8;
                let mut rgb_changed = false;
                ui.horizontal(|ui| {
                    rgb_changed |= ui
                        .add(egui::DragValue::new(&mut r_u8).range(0..=255).prefix("R "))
                        .changed();
                    rgb_changed |= ui
                        .add(egui::DragValue::new(&mut g_u8).range(0..=255).prefix("G "))
                        .changed();
                    rgb_changed |= ui
                        .add(egui::DragValue::new(&mut b_u8).range(0..=255).prefix("B "))
                        .changed();
                });
                if rgb_changed {
                    actions.push(StudioAction::SetColor([
                        f32::from(r_u8) / 255.0,
                        f32::from(g_u8) / 255.0,
                        f32::from(b_u8) / 255.0,
                        1.0,
                    ]));
                }
            });
        }
        ColorPanelTab::Swatches => {
            render_fg_bg_strip(ui, p, vm, h, s, v, actions);
            ui.add_space(4.0);

            // Curated Swatch Grid (6 x 2), dynamically fitted to dock width
            let swatch_outer_w = (ui.available_width() - 12.0).max(120.0);
            let swatch_cell = ((swatch_outer_w - 25.0) / 6.0).floor().clamp(16.0, 24.0);
            let swatch_r = (swatch_cell * 0.41).clamp(6.5, 10.0);
            card_frame(p, 6).show(ui, |ui| {
                egui::Grid::new("procreate_swatches")
                    .num_columns(6)
                    .spacing([5.0, 5.0])
                    .show(ui, |ui| {
                        for (i, sw) in ILLUSTRATION_SWATCHES.iter().enumerate() {
                            let c = Color32::from_rgb(
                                (sw[0] * 255.0).round() as u8,
                                (sw[1] * 255.0).round() as u8,
                                (sw[2] * 255.0).round() as u8,
                            );
                            let (r, resp) = ui.allocate_exact_size(
                                Vec2::splat(swatch_cell),
                                egui::Sense::click(),
                            );
                            ui.painter().circle_filled(r.center(), swatch_r, c);
                            ui.painter().circle_stroke(
                                r.center(),
                                swatch_r,
                                Stroke::new(0.75, border),
                            );
                            let is_cur = (vm.color[0] - sw[0]).abs() < 0.02
                                && (vm.color[1] - sw[1]).abs() < 0.02
                                && (vm.color[2] - sw[2]).abs() < 0.02
                                && !vm.transparent_erase_mode;
                            if is_cur {
                                ui.painter().circle_stroke(
                                    r.center(),
                                    swatch_r + 1.5,
                                    Stroke::new(1.6, accent),
                                );
                            }
                            if resp.clicked() {
                                actions.push(StudioAction::SetColor(*sw));
                            }
                            if i % 6 == 5 {
                                ui.end_row();
                            }
                        }
                    });
            });

            if !vm.recent_colors.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(loc.pick("最近使用", "Recent"))
                        .size(10.5)
                        .color(text_muted),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    for sw in vm.recent_colors.iter().take(7) {
                        let c = Color32::from_rgb(
                            (sw[0] * 255.0).round() as u8,
                            (sw[1] * 255.0).round() as u8,
                            (sw[2] * 255.0).round() as u8,
                        );
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::click());
                        ui.painter().circle_filled(r.center(), 8.5, c);
                        ui.painter()
                            .circle_stroke(r.center(), 8.5, Stroke::new(0.8, border));
                        if resp.clicked() {
                            actions.push(StudioAction::SetColor(*sw));
                        }
                    }
                });
            }

            // User Saved Swatches (+ add / right-click remove)
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(loc.pick("自定义色板", "Custom Swatches"))
                        .size(10.5)
                        .color(text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .small_button("+")
                        .on_hover_text(loc.pick("保存当前前景色", "Save Foreground Color"))
                        .clicked()
                    {
                        actions.push(StudioAction::AddUserSwatch(vm.color));
                    }
                });
            });
            if !vm.user_swatches.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (idx, sw) in vm.user_swatches.iter().enumerate() {
                        let c = Color32::from_rgb(
                            (sw[0] * 255.0).round() as u8,
                            (sw[1] * 255.0).round() as u8,
                            (sw[2] * 255.0).round() as u8,
                        );
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::click());
                        ui.painter().circle_filled(r.center(), 7.5, c);
                        ui.painter()
                            .circle_stroke(r.center(), 7.5, Stroke::new(0.8, border));
                        if resp.clicked() {
                            actions.push(StudioAction::SetColor(*sw));
                        }
                        if resp.secondary_clicked() {
                            actions.push(StudioAction::RemoveUserSwatch(idx));
                        }
                    }
                });
            }
        }
        ColorPanelTab::Scratchpad => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(loc.pick("混色草稿纸", "Scratchpad"))
                        .size(10.5)
                        .color(text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(loc.pick("清空", "Clear")).clicked() {
                        cache.scratchpad.clear();
                    }
                });
            });
            if cache.scratchpad_tex.is_none() || cache.scratchpad_rev != cache.scratchpad.revision()
            {
                cache.scratchpad_rev = cache.scratchpad.revision();
                let img = ColorImage::from_rgba_unmultiplied(
                    [
                        cache.scratchpad.width() as usize,
                        cache.scratchpad.height() as usize,
                    ],
                    cache.scratchpad.rgba(),
                );
                if let Some(tex) = &mut cache.scratchpad_tex {
                    tex.set(img, TextureOptions::LINEAR);
                } else {
                    cache.scratchpad_tex = Some(ui.ctx().load_texture(
                        "saier_scratchpad",
                        img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            let pad_w = (ui.available_width() - 4.0).clamp(120.0, 260.0);
            let pad_h = (pad_w
                * (cache.scratchpad.height() as f32 / cache.scratchpad.width() as f32))
                .clamp(108.0, 196.0);
            let (pad_rect, pad_resp) =
                ui.allocate_exact_size(Vec2::new(pad_w, pad_h), egui::Sense::click_and_drag());
            if let Some(tex) = &cache.scratchpad_tex {
                ui.painter().image(
                    tex.id(),
                    pad_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            ui.painter().rect_stroke(
                pad_rect,
                CornerRadius::same(4),
                stroke_subtle(p, ui.ctx().pixels_per_point()),
                egui::StrokeKind::Inside,
            );
            if let Some(pos) = pad_resp.interact_pointer_pos() {
                let sx = ((pos.x - pad_rect.min.x) / pad_rect.width().max(1.0))
                    * cache.scratchpad.width() as f32;
                let sy = ((pos.y - pad_rect.min.y) / pad_rect.height().max(1.0))
                    * cache.scratchpad.height() as f32;
                let modifiers = ui.input(|i| i.modifiers);
                if pad_resp.secondary_clicked() || (pad_resp.clicked() && modifiers.alt) {
                    if let Some(col) = cache.scratchpad.sample_color(sx, sy) {
                        actions.push(StudioAction::SetColor(col));
                    }
                } else if pad_resp.dragged() || pad_resp.clicked() {
                    if modifiers.shift {
                        cache.scratchpad.smudge_dab(sx, sy, 10.0, 0.55);
                    } else {
                        cache.scratchpad.paint_dab(sx, sy, 7.0, vm.color);
                    }
                }
            }
            ui.add_space(3.0);
            ui.label(
                RichText::new(loc.pick(
                    "左键混色 · Shift 涂抹 · 右键/Alt 吸色",
                    "Left mix · Shift smudge · Right/Alt pick",
                ))
                .size(9.5)
                .color(text_muted),
            );
            ui.add_space(4.0);
            render_fg_bg_strip(ui, p, vm, h, s, v, actions);
        }
    }
}
