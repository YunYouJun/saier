use std::collections::HashMap;
use std::sync::Arc;

use egui::scroll_area::ScrollBarVisibility;
use egui::{
    Align2, Area, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, Frame,
    Id, LayerId, Margin, Order, Pos2, Rect, RichText, ScrollArea, Shadow, Shape, Stroke,
    TextureHandle, TextureOptions, Ui, Vec2, Visuals,
};

use saier_3d::{BuiltinModelKind, PosePreset, ShadingMode};
use saier_brush::BrushTextureKind;
use saier_scene::{BlendMode, NodeId, SelectionOp, SemanticRole};
use saier_studio::controller::{
    ActivePopover, ActiveTool, Reference3DTab, StudioAction, StudioController, StudioViewModel,
    CANVAS_H, CANVAS_W, NAV_SIZE, THUMB_SIZE,
};
use saier_studio::i18n::{self, Locale};
use saier_studio::keymap::KeymapPreset;
use saier_studio::theme::ThemeSpec;

use crate::ui_color_wheel::{render_color_popover, ColorWheelCache};
use crate::ui_icons::{decode_yunhui_icon_rgba, icon_pill_button, paint_icon, tool_icon, IconKind};

const BRAND_SIX_COLORS: [Color32; 6] = [
    Color32::from_rgb(0x25, 0x63, 0xeb),
    Color32::from_rgb(0x06, 0xb6, 0xd4),
    Color32::from_rgb(0x22, 0xc5, 0x5e),
    Color32::from_rgb(0xfa, 0xcc, 0x15),
    Color32::from_rgb(0xff, 0x6b, 0x4a),
    Color32::from_rgb(0xec, 0x48, 0x99),
];

const USER_BLEND_MODES: [BlendMode; 13] = [
    BlendMode::Normal,
    BlendMode::Multiply,
    BlendMode::Screen,
    BlendMode::Overlay,
    BlendMode::AddGlow,
    BlendMode::ShadeShine,
    BlendMode::Darken,
    BlendMode::Lighten,
    BlendMode::LinearBurn,
    BlendMode::ColorBurn,
    BlendMode::ColorDodge,
    BlendMode::SoftLight,
    BlendMode::HardLight,
];

const QUICK_STABILIZER_LEVELS: [u8; 9] = [0, 3, 5, 8, 12, 15, 17, 20, 22];

/// Persistent desktop UI state across frames (cached textures & brand icon).
#[derive(Default)]
pub struct UiRuntimeState {
    pub color_wheel: ColorWheelCache,
    pub brand_logo: Option<TextureHandle>,
    pub layer_thumbs: HashMap<NodeId, TextureHandle>,
    pub thumbs_rev: u64,
    pub navigator_tex: Option<TextureHandle>,
    pub navigator_rev: u64,
    pub ref3d_preview_tex: Option<TextureHandle>,
    pub ref3d_preview_rev: u64,
    pub external_model_path: String,
    pub applied_theme: Option<ThemeSpec>,
}

/// Syncs official YunHui brand logo, layer thumbnails, and Navigator texture when revisions advance.
pub fn sync_ui_textures(ctx: &egui::Context, state: &mut UiRuntimeState, ctrl: &StudioController) {
    if state.brand_logo.is_none() {
        if let Some((w, h, rgba)) = decode_yunhui_icon_rgba() {
            let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
            state.brand_logo =
                Some(ctx.load_texture("saier_brand_logo", img, TextureOptions::LINEAR));
        }
    }

    let rev = ctrl.thumbnails_revision();
    if rev != state.thumbs_rev {
        state.thumbs_rev = rev;
        let vm = ctrl.view_model();
        let active_ids: Vec<NodeId> = vm.layers.iter().map(|l| l.id).collect();
        state.layer_thumbs.retain(|id, _| active_ids.contains(id));

        for id in active_ids {
            let Some(rgba) = ctrl.layer_thumbnail_rgba(id) else {
                continue;
            };
            let expected = (THUMB_SIZE as usize) * (THUMB_SIZE as usize) * 4;
            if rgba.len() != expected {
                continue;
            }
            let img = ColorImage::from_rgba_unmultiplied([THUMB_SIZE as usize; 2], rgba);
            match state.layer_thumbs.get_mut(&id) {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    let tex = ctx.load_texture(
                        format!("layer_thumb_{}", id.0),
                        img,
                        TextureOptions::LINEAR,
                    );
                    state.layer_thumbs.insert(id, tex);
                }
            }
        }
    }

    let nav_rev = ctrl.navigator_revision();
    if state.navigator_tex.is_none() || nav_rev != state.navigator_rev {
        let nav_rgba = ctrl.navigator_rgba();
        let expected = (NAV_SIZE as usize) * (NAV_SIZE as usize) * 4;
        if nav_rgba.len() == expected {
            state.navigator_rev = nav_rev;
            let img = ColorImage::from_rgba_unmultiplied([NAV_SIZE as usize; 2], nav_rgba);
            match &mut state.navigator_tex {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    state.navigator_tex = Some(ctx.load_texture(
                        "saier_navigator_preview",
                        img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
        }
    }

    let ref_rev = ctrl.ref3d_preview_revision();
    if state.ref3d_preview_tex.is_none() || ref_rev != state.ref3d_preview_rev {
        let rgba = ctrl.ref3d_preview_rgba();
        if rgba.len() == 256 * 256 * 4 {
            state.ref3d_preview_rev = ref_rev;
            let img = ColorImage::from_rgba_unmultiplied([256, 256], rgba);
            match &mut state.ref3d_preview_tex {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    state.ref3d_preview_tex =
                        Some(ctx.load_texture("saier_ref3d_preview", img, TextureOptions::LINEAR));
                }
            }
        }
    }
}

struct ThemePalette {
    panel_bg: Color32,
    toolbar_bg: Color32,
    control_bg: Color32,
    control_hover: Color32,
    border: Color32,
    text_primary: Color32,
    text_muted: Color32,
    accent: Color32,
    accent_fill: Color32,
    panel_radius: u8,
    control_radius: u8,
    shadow: Shadow,
}

fn c32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

impl ThemePalette {
    fn from_spec(spec: &ThemeSpec) -> Self {
        Self {
            panel_bg: c32(spec.panel_bg),
            toolbar_bg: c32(spec.toolbar_bg),
            control_bg: c32(spec.control_bg),
            control_hover: c32(spec.control_hover),
            border: c32(spec.border),
            text_primary: c32(spec.text_primary),
            text_muted: c32(spec.text_muted),
            accent: c32(spec.accent),
            accent_fill: c32(spec.accent_fill),
            panel_radius: spec.panel_radius,
            control_radius: spec.control_radius,
            shadow: Shadow {
                offset: [0, 6],
                blur: spec.shadow_blur,
                spread: 0,
                color: c32(spec.shadow_color),
            },
        }
    }
}

/// Loads macOS system Latin + CJK + monospace fonts so Chinese & English UI and tabular numbers render cleanly.
pub fn install_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNS.ttf") {
        fonts.font_data.insert(
            "system_sans".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "system_sans".to_owned());
    }

    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/SFNSMono.ttf") {
        fonts.font_data.insert(
            "system_mono".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "system_mono".to_owned());
    }

    let cjk_candidates = [
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        "/System/Library/Fonts/PingFang.ttc",
        "/System/Library/Fonts/STHeiti Light.ttc",
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
    ];
    for path in cjk_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "system_cjk".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("system_cjk".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("system_cjk".to_owned());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

/// Applies the active [`ThemeSpec`] visual tokens onto `egui::Context`.
pub fn apply_theme(ctx: &egui::Context, spec: &ThemeSpec) {
    let p = ThemePalette::from_spec(spec);
    let mut visuals = if spec.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.window_fill = p.panel_bg;
    visuals.panel_fill = p.panel_bg;
    visuals.faint_bg_color = p.control_bg;
    visuals.extreme_bg_color = p.control_bg;
    visuals.window_corner_radius = CornerRadius::same(p.panel_radius);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_shadow = p.shadow;

    visuals.selection.bg_fill = p.accent_fill;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.control_bg;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(p.control_radius);

    visuals.widgets.inactive.bg_fill = p.control_bg;
    visuals.widgets.inactive.weak_bg_fill = p.control_bg;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(p.control_radius);

    visuals.widgets.hovered.bg_fill = p.control_hover;
    visuals.widgets.hovered.weak_bg_fill = p.control_hover;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(p.control_radius);

    visuals.widgets.active.bg_fill = p.accent_fill;
    visuals.widgets.active.weak_bg_fill = p.accent_fill;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(p.control_radius);

    ctx.set_visuals(visuals);
}

fn bar_frame(p: &ThemePalette, is_top: bool) -> Frame {
    Frame::new()
        .fill(p.toolbar_bg)
        .stroke(Stroke::new(1.0, p.border))
        .inner_margin(Margin::symmetric(10, if is_top { 5 } else { 3 }))
}

fn dock_frame(p: &ThemePalette, pad: i8) -> Frame {
    Frame::new()
        .fill(p.panel_bg)
        .stroke(Stroke::new(1.0, p.border))
        .inner_margin(Margin::same(pad))
}

fn floating_pill_frame(p: &ThemePalette, margin_xy: (i8, i8), radius: u8) -> Frame {
    Frame::new()
        .fill(p.panel_bg)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(radius))
        .shadow(p.shadow)
        .inner_margin(Margin::symmetric(margin_xy.0, margin_xy.1))
}

/// Renders the PC-native SAI2 / CSP docked Studio workspace and live canvas overlays.
pub fn render_ui(
    ui: &mut Ui,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
) -> Vec<StudioAction> {
    let ctx = ui.ctx().clone();
    if state.applied_theme.as_ref() != Some(&vm.active_theme) {
        apply_theme(&ctx, &vm.active_theme);
        state.applied_theme = Some(vm.active_theme.clone());
    }
    let p = ThemePalette::from_spec(&vm.active_theme);
    let mut actions = Vec::new();
    let loc = vm.locale;

    if vm.immersive_mode {
        let canvas_rect = ui.available_rect_before_wrap();
        draw_selection_overlay(&ctx, &p, vm, canvas_rect);
        draw_transform_overlay(&ctx, &p, vm, canvas_rect, &mut actions);
        draw_brush_cursor(&ctx, vm, canvas_rect);
        draw_stabilizer_guide(&ctx, &p, vm, canvas_rect);
        draw_eyedropper_loupe(&ctx, &p, vm);

        Area::new(Id::unique("immersive_exit_pill"))
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_TOP, Vec2::new(-16.0, 14.0))
            .show(&ctx, |ui| {
                floating_pill_frame(&p, (10, 6), 14).show(ui, |ui| {
                    if ui
                        .button(
                            RichText::new(loc.pick("退出沉浸 (Tab)", "Exit Immersive (Tab)"))
                                .size(12.0),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::ToggleImmersive);
                    }
                });
            });
        return actions;
    }

    // 1. Top Toolbar
    egui::Panel::top("saier_top_bar")
        .exact_size(40.0)
        .frame(bar_frame(&p, true))
        .show(ui, |ui| {
            render_top_toolbar(ui, &p, vm, state, &mut actions);
        });

    // 2. Bottom Compact Status Bar
    egui::Panel::bottom("saier_status_bar")
        .exact_size(24.0)
        .frame(bar_frame(&p, false))
        .show(ui, |ui| {
            render_bottom_status_bar(ui, &p, vm);
        });

    // 3. Far-Left CSP/SAI2 Vertical Tool Strip
    egui::Panel::left("saier_tool_strip")
        .exact_size(44.0)
        .frame(dock_frame(&p, 6))
        .show(ui, |ui| {
            render_left_tool_strip(ui, &p, vm, &mut actions);
        });

    // 4. Left Dock: SAI2 Color Wheel + Brush & Tool Properties
    if vm.show_left_dock {
        egui::Panel::left("saier_left_studio")
            .default_size(248.0)
            .min_size(224.0)
            .max_size(320.0)
            .resizable(true)
            .frame(dock_frame(&p, 8))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("left_dock_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let inner_w = ui.available_width();
                        render_color_popover(
                            ui,
                            &mut state.color_wheel,
                            vm,
                            (inner_w - 16.0).clamp(136.0, 210.0),
                            p.text_primary,
                            p.text_muted,
                            p.control_bg,
                            p.border,
                            p.accent,
                            &mut actions,
                        );
                        ui.add_space(4.0);
                        ui.separator();
                        ui.add_space(2.0);
                        render_brush_properties_section(ui, &p, vm, &mut actions);
                    });
            });
    }

    // 5. Right Dock: Live Navigator + SAI2/CSP Layer Manager
    if vm.show_right_dock {
        egui::Panel::right("saier_right_studio")
            .default_size(276.0)
            .min_size(248.0)
            .max_size(360.0)
            .resizable(true)
            .frame(dock_frame(&p, 8))
            .show(ui, |ui| {
                render_right_studio_panel(ui, &p, vm, state, &mut actions);
            });
    }

    // Exact central canvas rect after all docked panels reserve their bounds.
    let canvas_rect = ui.available_rect_before_wrap();

    // 6. Clipped Live Canvas Overlays
    draw_perspective_overlay(&ctx, &p, vm, canvas_rect);
    draw_selection_overlay(&ctx, &p, vm, canvas_rect);
    draw_transform_overlay(&ctx, &p, vm, canvas_rect, &mut actions);
    draw_brush_cursor(&ctx, vm, canvas_rect);
    draw_stabilizer_guide(&ctx, &p, vm, canvas_rect);
    draw_eyedropper_loupe(&ctx, &p, vm);

    // 7. Stacked Bottom Contextual Bars & Popover Menus
    let mut bottom_offset = -34.0_f32;
    if vm.free_transform_active {
        bottom_offset -= 44.0;
    }
    if vm.active_proposal_id.is_some() {
        render_ai_proposal_bar(&ctx, &p, vm, bottom_offset, &mut actions);
        bottom_offset -= 44.0;
    }
    if vm.replay_mode {
        render_replay_bar(&ctx, &p, vm, bottom_offset, &mut actions);
    }

    match vm.active_popover {
        ActivePopover::Actions => {
            render_actions_popover(&ctx, &p, vm, &mut actions);
        }
        ActivePopover::PluginsAndKeys => {
            render_plugins_keys_popover(&ctx, &p, vm, &mut actions);
        }
        ActivePopover::Reference3D => {
            render_reference_3d_popover(&ctx, &p, vm, state, &mut actions);
        }
        _ => {}
    }

    actions
}

fn render_top_toolbar(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let total_w = ui.available_width();
    let show_fps = total_w >= 620.0;
    let right_reserved = if show_fps { 256.0 } else { 206.0 };
    let left_w = (total_w - right_reserved - 8.0).max(80.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;

        // Bounded scrollable left tools & view group so it never collides with right controls.
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ScrollArea::horizontal()
                    .id_salt("top_bar_scroll")
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;

                            // Official YunHui Liquid Glass Brand Mark
                            if let Some(logo) = &state.brand_logo {
                                ui.add(egui::Image::new(logo).fit_to_exact_size(Vec2::splat(24.0)));
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.5;
                                let label_resp = ui.label(
                                    RichText::new(loc.app_name())
                                        .strong()
                                        .size(13.0)
                                        .color(p.text_primary),
                                );
                                let stripe_w = label_resp.rect.width().max(26.0);
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(stripe_w, 2.0),
                                    egui::Sense::hover(),
                                );
                                let seg_w = rect.width() / 6.0;
                                for (i, c) in BRAND_SIX_COLORS.iter().enumerate() {
                                    let seg = Rect::from_min_size(
                                        Pos2::new(rect.min.x + (i as f32) * seg_w, rect.min.y),
                                        Vec2::new(seg_w, 2.0),
                                    );
                                    ui.painter().rect_filled(seg, CornerRadius::ZERO, *c);
                                }
                            });

                            ui.separator();

                            if icon_pill_button(
                                ui,
                                Vec2::splat(25.0),
                                IconKind::Save,
                                false,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick(
                                    "快速保存 (saier-studio-project.saier)",
                                    "Quick Save (saier-studio-project.saier)",
                                ),
                            )
                            .clicked()
                            {
                                actions.push(StudioAction::SaveProject);
                            }

                            if ui
                                .button(
                                    RichText::new(loc.pick("文件·导出 ▾", "File & Export ▾"))
                                        .size(11.0),
                                )
                                .on_hover_text(loc.pick(
                                    "打开/保存工程 · PSD 互转 · 延时与轨迹视频导出",
                                    "Project Save/Load · PSD Import/Export · MP4 & PNG Export",
                                ))
                                .clicked()
                            {
                                actions.push(StudioAction::TogglePopover(ActivePopover::Actions));
                            }

                            if icon_pill_button(
                                ui,
                                Vec2::splat(25.0),
                                IconKind::Transform,
                                vm.free_transform_active,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick(
                                    "自由变换选区/当前图层 (Cmd/Ctrl+T)",
                                    "Free Transform (Cmd/Ctrl+T)",
                                ),
                            )
                            .clicked()
                            {
                                if vm.free_transform_active {
                                    actions.push(StudioAction::CommitFreeTransform);
                                } else {
                                    actions.push(StudioAction::BeginFreeTransform);
                                }
                            }

                            if icon_pill_button(
                                ui,
                                Vec2::splat(25.0),
                                IconKind::Undo,
                                false,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick("撤销 (Cmd/Ctrl+Z)", "Undo (Cmd/Ctrl+Z)"),
                            )
                            .clicked()
                            {
                                actions.push(StudioAction::Undo);
                            }
                            if icon_pill_button(
                                ui,
                                Vec2::splat(25.0),
                                IconKind::Redo,
                                false,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick("重做 (Cmd/Ctrl+Shift+Z)", "Redo (Cmd/Ctrl+Shift+Z)"),
                            )
                            .clicked()
                            {
                                actions.push(StudioAction::Redo);
                            }

                            ui.separator();

                            // Compact SAI2 Stabilizer ComboBox
                            ui.label(
                                RichText::new(loc.pick("抖动", "Stab"))
                                    .size(11.0)
                                    .color(p.text_muted),
                            );
                            egui::ComboBox::from_id_salt("top_stab_combo")
                                .width(64.0)
                                .selected_text(
                                    RichText::new(&vm.stabilizer_label)
                                        .monospace()
                                        .strong()
                                        .size(11.0)
                                        .color(p.accent),
                                )
                                .show_ui(ui, |ui| {
                                    for val in QUICK_STABILIZER_LEVELS {
                                        let lbl = saier_brush::Stabilizer::sai2_label(val);
                                        let mode_hint = if val == 0 {
                                            loc.pick("关闭", "Off")
                                        } else if val <= 15 {
                                            loc.pick("平滑", "Smooth")
                                        } else {
                                            loc.pick("牵引绳", "Pull-String")
                                        };
                                        if ui
                                            .selectable_label(
                                                vm.stabilizer_level == val,
                                                format!("{lbl} · {mode_hint}"),
                                            )
                                            .clicked()
                                        {
                                            actions.push(StudioAction::SetStabilizerLevel(val));
                                        }
                                    }
                                });

                            ui.separator();

                            // View controls
                            if ui
                                .button(
                                    RichText::new(format!("{:.0}%", vm.zoom * 100.0))
                                        .monospace()
                                        .size(11.0),
                                )
                                .on_hover_text(loc.pick(
                                    "重置视图居中与角度 (Cmd/Ctrl+0)",
                                    "Reset View & Center (Cmd/Ctrl+0)",
                                ))
                                .clicked()
                            {
                                actions.push(StudioAction::ResetView);
                            }
                            if icon_pill_button(
                                ui,
                                Vec2::splat(25.0),
                                IconKind::FlipH,
                                vm.flip_h,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick("水平镜像翻转画布 (H)", "Flip Canvas Horizontal (H)"),
                            )
                            .clicked()
                            {
                                actions.push(StudioAction::ToggleFlipHorizontal);
                            }
                            let deg = vm.rotation_rad.to_degrees().round();
                            if ui
                                .button(
                                    RichText::new(format!("{deg:+.0}°"))
                                        .monospace()
                                        .size(11.0)
                                        .color(if deg.abs() > 0.5 {
                                            p.accent
                                        } else {
                                            p.text_muted
                                        }),
                                )
                                .on_hover_text(loc.pick(
                                    "角度归零 (R) · Alt+空格+拖拽自由旋转",
                                    "Reset Angle (R) · Alt+Space+Drag to rotate",
                                ))
                                .clicked()
                            {
                                actions.push(StudioAction::ResetRotation);
                            }
                            if icon_pill_button(
                                ui,
                                Vec2::splat(25.0),
                                IconKind::Grid,
                                vm.show_grid,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick("参考网格开关", "Toggle Reference Grid"),
                            )
                            .clicked()
                            {
                                actions.push(StudioAction::ToggleGrid);
                            }
                            let persp_tip = if vm.perspective_overlay.available {
                                format!(
                                    "{} ({}pt · {:.0}mm)",
                                    loc.pick("透视辅助线开关", "Toggle Perspective Guide"),
                                    vm.perspective_overlay.point_count,
                                    vm.perspective_overlay.focal_length_mm
                                )
                            } else {
                                loc.pick(
                                    "生成 / 开关 3D 透视辅助线",
                                    "Generate / Toggle 3D Perspective Guide",
                                )
                                .to_owned()
                            };
                            if icon_pill_button(
                                ui,
                                Vec2::splat(25.0),
                                IconKind::Perspective,
                                vm.perspective_overlay.enabled && vm.perspective_overlay.available,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                &persp_tip,
                            )
                            .clicked()
                            {
                                actions.push(StudioAction::TogglePerspectiveGuide);
                            }
                            if icon_pill_button(
                                ui,
                                Vec2::splat(25.0),
                                IconKind::Cube3D,
                                vm.active_popover == ActivePopover::Reference3D,
                                if vm.blender_bridge.running {
                                    Color32::from_rgb(0x22, 0xc5, 0x5e)
                                } else {
                                    p.text_primary
                                },
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick(
                                    "3D 辅助参考 & Blender 5.2 实时桥接",
                                    "3D Reference Models & Blender 5.2 Live Bridge",
                                ),
                            )
                            .clicked()
                            {
                                actions
                                    .push(StudioAction::TogglePopover(ActivePopover::Reference3D));
                            }

                            ui.separator();

                            // Recording & Replay pill
                            ui.label(
                                RichText::new(format!("● {}", vm.timelapse_frames))
                                    .monospace()
                                    .size(11.0)
                                    .color(Color32::from_rgb(0xff, 0x6b, 0x4a)),
                            )
                            .on_hover_text(format!(
                                "{} {:.1} KB · {} {} ({:.2} KB zstd)",
                                loc.pick("延时", "Timelapse"),
                                (vm.timelapse_bytes as f64) / 1024.0,
                                loc.pick("轨迹", "Trajectory"),
                                vm.trajectory_strokes,
                                (vm.trajectory_compressed_bytes as f64) / 1024.0
                            ));
                            if ui
                                .selectable_label(
                                    vm.replay_mode,
                                    RichText::new(loc.pick("回放", "Replay")).size(11.0),
                                )
                                .on_hover_text(loc.pick(
                                    "在画布上逐笔预览绘制轨迹",
                                    "Preview stroke-by-stroke replay on canvas",
                                ))
                                .clicked()
                            {
                                actions.push(StudioAction::ToggleReplayMode);
                            }
                        });
                    });
            },
        );

        // Right-aligned Workspace, Locale, Theme & Settings cluster
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if show_fps {
                ui.label(
                    RichText::new(format!("{:.0} FPS", vm.fps))
                        .monospace()
                        .size(10.5)
                        .color(p.text_muted),
                )
                .on_hover_text(format!(
                    "{}: {:.2} ms",
                    loc.pick("P95 帧耗时", "P95 Frame Time"),
                    vm.p95_frame_ms
                ));
            }

            if icon_pill_button(
                ui,
                Vec2::splat(25.0),
                IconKind::Immersive,
                false,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("纯画布沉浸模式 (Tab)", "Immersive Mode (Tab)"),
            )
            .clicked()
            {
                actions.push(StudioAction::ToggleImmersive);
            }

            if icon_pill_button(
                ui,
                Vec2::splat(25.0),
                if vm.dark_theme {
                    IconKind::Sun
                } else {
                    IconKind::Moon
                },
                false,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("切换深浅主题", "Toggle Light / Dark Theme"),
            )
            .clicked()
            {
                actions.push(StudioAction::ToggleTheme);
            }

            if ui
                .button(
                    RichText::new(loc.short_badge())
                        .strong()
                        .size(10.5)
                        .color(p.accent),
                )
                .on_hover_text(loc.pick(
                    "切换界面语言 (中文 / English)",
                    "Switch UI Language (English / 中文)",
                ))
                .clicked()
            {
                actions.push(StudioAction::ToggleLocale);
            }

            if icon_pill_button(
                ui,
                Vec2::splat(25.0),
                IconKind::Plugins,
                vm.active_popover == ActivePopover::PluginsAndKeys,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick(
                    "设置 / 皮肤 / 快捷键 / 插件",
                    "Settings / Skins / Keymaps / Plugins",
                ),
            )
            .clicked()
            {
                actions.push(StudioAction::TogglePopover(ActivePopover::PluginsAndKeys));
            }

            if vm.active_proposal_id.is_none()
                && icon_pill_button(
                    ui,
                    Vec2::splat(25.0),
                    IconKind::Sparkles,
                    false,
                    p.accent,
                    p.control_hover,
                    p.accent_fill,
                    p.accent,
                    loc.pick("触发 AI 协同阴影提案", "Trigger Demo AI Shadow Proposal"),
                )
                .clicked()
            {
                actions.push(StudioAction::TriggerDemoAiProposal);
            }

            if icon_pill_button(
                ui,
                Vec2::splat(25.0),
                IconKind::PanelRight,
                vm.show_right_dock,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick(
                    "显示 / 隐藏右侧导航与图层面板 (F6)",
                    "Toggle Right Navigator & Layers Dock (F6)",
                ),
            )
            .clicked()
            {
                actions.push(StudioAction::ToggleRightDock);
            }

            if icon_pill_button(
                ui,
                Vec2::splat(25.0),
                IconKind::PanelLeft,
                vm.show_left_dock,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick(
                    "显示 / 隐藏左侧色盘与笔刷面板 (F5)",
                    "Toggle Left Color & Brush Dock (F5)",
                ),
            )
            .clicked()
            {
                actions.push(StudioAction::ToggleLeftDock);
            }
        });
    });
}

fn render_bottom_status_bar(ui: &mut Ui, p: &ThemePalette, vm: &StudioViewModel) {
    let loc = vm.locale;
    let total_w = ui.available_width();
    let show_hints = total_w >= 1040.0;
    let show_coords = total_w >= 560.0;
    let right_reserved = if show_hints {
        590.0
    } else if show_coords {
        310.0
    } else {
        110.0
    };
    let left_w = (total_w - right_reserved - 10.0).max(90.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;

        ui.allocate_ui_with_layout(
            Vec2::new(left_w, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(&vm.status_message)
                            .size(11.0)
                            .color(p.text_primary),
                    )
                    .truncate(),
                )
                .on_hover_text(&vm.status_message);

                if left_w > 240.0 {
                    if let Some(layer) = &vm.active_layer {
                        ui.separator();
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "{}: {} ({})",
                                    loc.pick("图层", "Layer"),
                                    layer.name,
                                    layer.kind_label
                                ))
                                .size(11.0)
                                .color(p.text_muted),
                            )
                            .truncate(),
                        );
                    }
                }
            },
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if show_hints {
                ui.label(
                    RichText::new(loc.pick(
                        "Tab 沉浸 · 空格平移 · Alt+空格旋转 · H 镜像",
                        "Tab Immersive · Space Pan · Alt+Space Rotate · H Flip",
                    ))
                    .size(10.5)
                    .color(p.text_muted),
                );
                ui.separator();
            }

            if show_coords {
                let coord_txt = match vm.cursor_doc_pos {
                    Some([dx, dy]) => format!("({dx:.0}, {dy:.0})"),
                    None => "(--, --)".to_owned(),
                };
                ui.label(
                    RichText::new(format!(
                        "{CANVAS_W}×{CANVAS_H} · {coord_txt} · {} ({}) · {} {}",
                        i18n::tool_label(loc, vm.tool),
                        vm.tool_shortcut(vm.tool),
                        loc.pick("抖动", "Stab"),
                        vm.stabilizer_label
                    ))
                    .monospace()
                    .size(10.5)
                    .color(p.text_muted),
                );
                ui.separator();
            }

            ui.label(
                RichText::new(format!(
                    "{} {} · {:.2} KB",
                    vm.trajectory_strokes,
                    loc.pick("笔", "strokes"),
                    (vm.trajectory_compressed_bytes as f64) / 1024.0
                ))
                .monospace()
                .size(10.5)
                .color(p.accent),
            );
        });
    });
}

fn render_left_tool_strip(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let bottom_reserved = 80.0;
    let scroll_h = (ui.available_height() - bottom_reserved).max(80.0);

    ScrollArea::vertical()
        .id_salt("tool_strip_scroll")
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .max_height(scroll_h)
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for &tool in &ActiveTool::ALL {
                    if tool == ActiveTool::SelectRect {
                        ui.add_space(2.0);
                        ui.separator();
                        ui.add_space(2.0);
                    }
                    let active = vm.tool == tool;
                    let (rect, resp) =
                        ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::click());
                    if active {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(7), p.accent_fill);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(7),
                            Stroke::new(1.0, p.accent),
                            egui::StrokeKind::Inside,
                        );
                        let indicator = Rect::from_min_size(
                            Pos2::new(rect.min.x + 1.0, rect.min.y + 5.0),
                            Vec2::new(2.5, rect.height() - 10.0),
                        );
                        ui.painter()
                            .rect_filled(indicator, CornerRadius::same(2), p.accent);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(7), p.control_hover);
                    }
                    paint_icon(
                        ui.painter(),
                        rect,
                        tool_icon(tool),
                        if active { p.accent } else { p.text_primary },
                        1.55,
                    );
                    let tip = format!(
                        "{} ({})",
                        i18n::tool_label(loc, tool),
                        vm.tool_shortcut(tool)
                    );
                    if resp.on_hover_text(tip).clicked() {
                        actions.push(StudioAction::SelectTool(tool));
                    }
                }
            });
        });

    ui.vertical_centered(|ui| {
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);

        // FG / BG Swatch + SAI2 Transparent Color button pinned at bottom of tool strip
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
            ui.allocate_exact_size(Vec2::splat(28.0), egui::Sense::click());
        let bg_c = Pos2::new(dual_rect.min.x + 19.0, dual_rect.min.y + 19.0);
        let fg_c = Pos2::new(dual_rect.min.x + 10.0, dual_rect.min.y + 10.0);
        ui.painter().circle_filled(bg_c, 7.0, bg_col);
        ui.painter()
            .circle_stroke(bg_c, 7.0, Stroke::new(1.0, p.border));
        ui.painter().circle_filled(fg_c, 8.0, fg_col);
        ui.painter()
            .circle_stroke(fg_c, 8.0, Stroke::new(1.3, Color32::WHITE));
        if dual_resp
            .on_hover_text(loc.pick("交换前景色 / 背景色 (X)", "Swap FG / BG Colors (X)"))
            .clicked()
        {
            actions.push(StudioAction::SwapColors);
        }

        if icon_pill_button(
            ui,
            Vec2::splat(28.0),
            IconKind::TransparentChecker,
            vm.transparent_erase_mode,
            p.text_primary,
            p.control_hover,
            p.accent_fill,
            p.accent,
            loc.pick("SAI2 透明色擦除 (C)", "Transparent Color Erase (C)"),
        )
        .clicked()
        {
            actions.push(StudioAction::ToggleTransparentColor);
        }
    });
}

fn render_brush_properties_section(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let inner_w = ui.available_width();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(loc.pick("笔刷与工具", "Brush & Tool"))
                .strong()
                .size(12.5),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!(
                    "{} ({})",
                    i18n::tool_label(loc, vm.tool),
                    vm.tool_shortcut(vm.tool)
                ))
                .size(10.5)
                .color(p.accent),
            );
        });
    });
    ui.add_space(4.0);

    let preset_btn_w = ((inner_w - 10.0) / 3.0).floor().max(54.0);
    egui::Grid::new("sai2_brush_presets")
        .num_columns(3)
        .spacing([5.0, 5.0])
        .show(ui, |ui| {
            for (i, tool) in [
                ActiveTool::Pen,
                ActiveTool::Pencil,
                ActiveTool::Marker,
                ActiveTool::Watercolor,
                ActiveTool::Airbrush,
                ActiveTool::Smudge,
            ]
            .into_iter()
            .enumerate()
            {
                let active = vm.tool == tool;
                if ui
                    .add_sized(
                        [preset_btn_w, 25.0],
                        egui::Button::selectable(
                            active,
                            RichText::new(i18n::tool_label(loc, tool)).size(10.5),
                        ),
                    )
                    .clicked()
                {
                    actions.push(StudioAction::SelectTool(tool));
                }
                if i % 3 == 2 {
                    ui.end_row();
                }
            }
        });

    ui.add_space(6.0);

    // SAI2 Quick Brush Size Dot Matrix (2 / 4 / 8 / 16 / 32 / 64 px)
    ui.label(
        RichText::new(loc.pick("笔刷尺寸预设", "Quick Brush Sizes"))
            .size(10.5)
            .color(p.text_muted),
    );
    let dot_size = ((inner_w - 22.0) / 6.0).floor().clamp(24.0, 34.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (px, dot_r) in [
            (2.0_f32, 2.0_f32),
            (4.0, 3.0),
            (8.0, 4.2),
            (16.0, 6.0),
            (32.0, 7.8),
            (64.0, 9.6),
        ] {
            let active = (vm.brush_radius - px).abs() < 0.75;
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(dot_size), egui::Sense::click());
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(6),
                if active { p.accent_fill } else { p.control_bg },
            );
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0, if active { p.accent } else { p.border }),
                egui::StrokeKind::Inside,
            );
            ui.painter().circle_filled(
                rect.center(),
                dot_r.min(dot_size * 0.38),
                if active { p.accent } else { p.text_primary },
            );
            if resp.on_hover_text(format!("{px:.0} px")).clicked() {
                actions.push(StudioAction::SetRadius(px));
            }
        }
    });

    ui.add_space(4.0);

    ui.spacing_mut().slider_width = (inner_w - 6.0).max(120.0);

    let mut radius = vm.brush_radius;
    slider_row(
        ui,
        p,
        loc.pick("笔径", "Size"),
        &format!("{radius:.0} px"),
        &mut radius,
        1.0..=64.0,
        |v| actions.push(StudioAction::SetRadius(v)),
    );

    let mut opacity = vm.brush_opacity;
    slider_row(
        ui,
        p,
        loc.pick("不透明度", "Opacity"),
        &format!("{:.0}%", opacity * 100.0),
        &mut opacity,
        0.05..=1.0,
        |v| actions.push(StudioAction::SetOpacity(v)),
    );

    let mut hardness = vm.brush_hardness;
    slider_row(
        ui,
        p,
        loc.pick("边缘硬度", "Hardness"),
        &format!("{:.0}%", hardness * 100.0),
        &mut hardness,
        0.0..=1.0,
        |v| actions.push(StudioAction::SetHardness(v)),
    );

    let mode_tag = if vm.stabilizer_level == 0 {
        loc.pick("关闭", "Off")
    } else if vm.stabilizer_level <= 15 {
        loc.pick("加权平滑", "Weighted")
    } else {
        loc.pick("SAI2 牵引绳", "Pull-String")
    };
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(loc.pick("抖动修正", "Stabilizer"))
                .size(11.0)
                .color(p.text_muted),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{} · {mode_tag}", vm.stabilizer_label))
                    .monospace()
                    .size(10.5)
                    .color(p.accent),
            );
        });
    });
    let mut lvl = vm.stabilizer_level as f32;
    if ui
        .add(
            egui::Slider::new(&mut lvl, 0.0..=22.0)
                .step_by(1.0)
                .show_value(false),
        )
        .changed()
    {
        actions.push(StudioAction::SetStabilizerLevel(lvl.round() as u8));
    }

    if matches!(vm.tool, ActiveTool::Watercolor | ActiveTool::Smudge) {
        ui.add_space(4.0);
        ui.separator();
        ui.label(
            RichText::new(loc.pick("水彩混色参数", "Wet Mixing"))
                .size(11.0)
                .color(p.accent),
        );
        let mut dilution = vm.watercolor_dilution;
        slider_row(
            ui,
            p,
            loc.pick("水分稀释度", "Dilution"),
            &format!("{:.0}%", dilution * 100.0),
            &mut dilution,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetWatercolorDilution(v)),
        );
        let mut persist = vm.watercolor_persistence;
        slider_row(
            ui,
            p,
            loc.pick("色料滞留 (混色)", "Persistence"),
            &format!("{:.0}%", persist * 100.0),
            &mut persist,
            0.0..=0.98,
            |v| actions.push(StudioAction::SetWatercolorPersistence(v)),
        );
    }

    ui.add_space(4.0);
    ui.separator();
    ui.label(
        RichText::new(loc.pick("笔刷纸纹 / 材质", "Paper & Brush Texture"))
            .size(11.0)
            .color(p.text_muted),
    );
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        for &tex in &BrushTextureKind::ALL {
            let active = vm.brush_texture == tex;
            if ui
                .selectable_label(
                    active,
                    RichText::new(i18n::texture_label(loc, tex)).size(10.5),
                )
                .clicked()
            {
                actions.push(StudioAction::SetBrushTexture(tex));
            }
        }
    });
    if vm.brush_texture != BrushTextureKind::None {
        let mut ts = vm.brush_texture_strength;
        slider_row(
            ui,
            p,
            loc.pick("纹理凹凸强度", "Grain Depth"),
            &format!("{:.0}%", ts * 100.0),
            &mut ts,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetBrushTextureStrength(v)),
        );
    }

    ui.add_space(4.0);
    egui::CollapsingHeader::new(
        RichText::new(loc.pick("笔刷高级动态 & 分享包", "Brush Dynamics & Packages"))
            .size(11.0)
            .color(p.text_muted),
    )
    .default_open(false)
    .show(ui, |ui| {
        let mut roundness = vm.brush_roundness;
        slider_row(
            ui,
            p,
            loc.pick("笔尖圆度", "Roundness"),
            &format!("{:.0}%", roundness * 100.0),
            &mut roundness,
            0.1..=1.0,
            |v| actions.push(StudioAction::SetBrushRoundness(v)),
        );

        let mut deg = vm.brush_rotation.to_degrees();
        slider_row(
            ui,
            p,
            loc.pick("旋转角度", "Rotation"),
            &format!("{deg:.0}°"),
            &mut deg,
            -180.0..=180.0,
            |v| actions.push(StudioAction::SetBrushRotation(v.to_radians())),
        );

        let mut follow = vm.brush_angle_follow;
        if ui
            .checkbox(
                &mut follow,
                RichText::new(loc.pick("跟随行笔方向旋转", "Follow Stroke Angle")).size(10.5),
            )
            .changed()
        {
            actions.push(StudioAction::SetBrushAngleFollow(follow));
        }

        let mut scatter = vm.brush_scatter;
        slider_row(
            ui,
            p,
            loc.pick("散布", "Scatter"),
            &format!("{:.0}%", scatter * 100.0),
            &mut scatter,
            0.0..=2.0,
            |v| actions.push(StudioAction::SetBrushScatter(v)),
        );

        let mut size_jit = vm.brush_size_jitter;
        slider_row(
            ui,
            p,
            loc.pick("大小抖动", "Size Jitter"),
            &format!("{:.0}%", size_jit * 100.0),
            &mut size_jit,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetBrushSizeJitter(v)),
        );

        let mut angle_jit = vm.brush_angle_jitter;
        slider_row(
            ui,
            p,
            loc.pick("角度抖动", "Angle Jitter"),
            &format!("{:.0}%", angle_jit * 100.0),
            &mut angle_jit,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetBrushAngleJitter(v)),
        );

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            if ui
                .button(RichText::new(loc.pick("存为自定义预设", "Save Preset")).size(10.5))
                .clicked()
            {
                actions.push(StudioAction::SaveCustomBrushPreset);
            }
            if ui
                .button(
                    RichText::new(loc.pick("导出 .saierbrush", "Export .saierbrush")).size(10.5),
                )
                .clicked()
            {
                actions.push(StudioAction::ExportBrushPackage);
            }
            if ui
                .button(
                    RichText::new(loc.pick("导入 .saierbrush", "Import .saierbrush")).size(10.5),
                )
                .clicked()
            {
                actions.push(StudioAction::ImportBrushPackage);
            }
        });

        if !vm.custom_presets.is_empty() {
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for (id, name) in &vm.custom_presets {
                    let active = vm.active_custom_preset_id.as_deref() == Some(id.as_str());
                    if ui
                        .selectable_label(active, RichText::new(name).size(10.5))
                        .clicked()
                    {
                        actions.push(StudioAction::SelectCustomBrushPreset(id.clone()));
                    }
                }
            });
        }
    });

    if vm.tool.is_selection_tool() || vm.has_selection || vm.free_transform_active {
        ui.add_space(4.0);
        ui.separator();
        ui.label(
            RichText::new(loc.pick("选区与自由变换", "Selection & Transform"))
                .size(11.0)
                .color(p.accent),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for (op, label) in [
                (SelectionOp::Replace, loc.pick("替换", "Replace")),
                (SelectionOp::Add, loc.pick("加选", "Add")),
                (SelectionOp::Subtract, loc.pick("减选", "Subtract")),
            ] {
                if ui
                    .selectable_label(vm.selection_op == op, RichText::new(label).size(10.5))
                    .clicked()
                {
                    actions.push(StudioAction::SetSelectionOp(op));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            if ui
                .button(RichText::new(loc.pick("全选", "All")).size(10.5))
                .clicked()
            {
                actions.push(StudioAction::SelectAll);
            }
            if ui
                .button(RichText::new(loc.pick("反选", "Invert")).size(10.5))
                .clicked()
            {
                actions.push(StudioAction::InvertSelection);
            }
            if ui
                .button(RichText::new(loc.pick("取消", "Clear")).size(10.5))
                .clicked()
            {
                actions.push(StudioAction::Deselect);
            }
            if ui
                .button(RichText::new(loc.pick("自由变换 ⌘T", "Transform ⌘T")).size(10.5))
                .clicked()
            {
                actions.push(StudioAction::BeginFreeTransform);
            }
        });
    }
}

fn render_right_studio_panel(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let inner_w = ui.available_width();

    // 1. Live Interactive Navigator Section
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(loc.pick("导航器", "Navigator"))
                .strong()
                .size(12.5),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let deg = vm.rotation_rad.to_degrees().round();
            let flag = match (vm.flip_h, deg.abs() > 0.5) {
                (true, true) => format!("{} · {deg:+.0}°", loc.pick("镜像", "Flip")),
                (true, false) => loc.pick("已水平镜像", "Flipped H").to_owned(),
                (false, true) => format!("{} {deg:+.0}°", loc.pick("旋转", "Rot")),
                (false, false) => format!("{CANVAS_W}×{CANVAS_H}"),
            };
            ui.label(
                RichText::new(flag)
                    .monospace()
                    .size(10.5)
                    .color(p.text_muted),
            );
        });
    });

    let nav_size = (inner_w * 0.46).clamp(96.0, 128.0);
    ui.vertical_centered(|ui| {
        Frame::new()
            .fill(Color32::from_rgb(0x16, 0x18, 0x1c))
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(5))
            .show(ui, |ui| {
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::splat(nav_size), egui::Sense::click_and_drag());
                if let Some(tex) = &state.navigator_tex {
                    ui.painter().image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(4),
                    Stroke::new(1.0, p.border),
                    egui::StrokeKind::Inside,
                );
                if (resp.clicked() || resp.dragged()) && rect.width() > 1.0 && rect.height() > 1.0 {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let u = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                        let v = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                        actions.push(StudioAction::PanToDocPoint(
                            u * (CANVAS_W as f32),
                            v * (CANVAS_H as f32),
                        ));
                    }
                }
                resp.on_hover_text(
                    loc.pick("点击或拖拽画布缩略图快速定位", "Click or drag to pan"),
                );
            });
    });

    ui.add_space(4.0);
    // Two compact rows for Navigator controls so nothing overflows even at min dock width
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if ui
            .button("-")
            .on_hover_text(loc.pick("缩小视图", "Zoom Out"))
            .clicked()
        {
            actions.push(StudioAction::ZoomBy(0.85));
        }
        if ui
            .button(
                RichText::new(format!("{:.0}%", vm.zoom * 100.0))
                    .monospace()
                    .size(10.5),
            )
            .on_hover_text(loc.pick("居中复位 (Cmd/Ctrl+0)", "Center & Reset (Cmd/Ctrl+0)"))
            .clicked()
        {
            actions.push(StudioAction::ResetView);
        }
        if ui
            .button("+")
            .on_hover_text(loc.pick("放大视图", "Zoom In"))
            .clicked()
        {
            actions.push(StudioAction::ZoomBy(1.18));
        }
        if icon_pill_button(
            ui,
            Vec2::splat(24.0),
            IconKind::FlipH,
            vm.flip_h,
            p.text_primary,
            p.control_hover,
            p.accent_fill,
            p.accent,
            loc.pick("水平镜像 (H)", "Flip Horizontal (H)"),
        )
        .clicked()
        {
            actions.push(StudioAction::ToggleFlipHorizontal);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            if ui.button("+15°").clicked() {
                actions.push(StudioAction::RotateBy(15.0_f32.to_radians()));
            }
            if ui
                .button("0°")
                .on_hover_text(loc.pick("角度归零 (R)", "Reset Angle (R)"))
                .clicked()
            {
                actions.push(StudioAction::ResetRotation);
            }
            if ui.button("-15°").clicked() {
                actions.push(StudioAction::RotateBy(-15.0_f32.to_radians()));
            }
        });
    });

    ui.add_space(4.0);
    ui.separator();
    ui.add_space(2.0);

    // 2. SAI2 / CSP Layer Manager Section
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(loc.pick("图层", "Layers"))
                .strong()
                .size(12.5),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_pill_button(
                ui,
                Vec2::splat(24.0),
                IconKind::Folder,
                false,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("新建图层组", "New Layer Group"),
            )
            .clicked()
            {
                actions.push(StudioAction::AddGroupLayer);
            }
            if ui
                .button(RichText::new(loc.pick("+ 矢量", "+ Vec")).size(10.5))
                .on_hover_text(loc.pick("新建矢量图层", "New Vector Layer"))
                .clicked()
            {
                actions.push(StudioAction::AddVectorLayer);
            }
            if ui
                .button(RichText::new(loc.pick("+ 栅格", "+ Raster")).size(10.5))
                .on_hover_text(loc.pick("新建栅格图层", "New Raster Layer"))
                .clicked()
            {
                actions.push(StudioAction::AddRasterLayer);
            }
        });
    });

    if let Some(active) = &vm.active_layer {
        ui.spacing_mut().slider_width = (inner_w - 6.0).max(120.0);
        let mut op = active.opacity;
        slider_row(
            ui,
            p,
            loc.pick("图层不透明度", "Layer Opacity"),
            &format!("{:.0}%", op * 100.0),
            &mut op,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetLayerOpacity(active.id, v)),
        );

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(loc.pick("混合模式", "Blend"))
                    .size(11.0)
                    .color(p.text_muted),
            );
            let combo_w = (ui.available_width() - 4.0).max(96.0);
            egui::ComboBox::from_id_salt("layer_blend_combo")
                .width(combo_w)
                .selected_text(RichText::new(i18n::blend_label(loc, active.blend_mode)).size(11.0))
                .show_ui(ui, |ui| {
                    for mode in USER_BLEND_MODES {
                        if ui
                            .selectable_label(
                                active.blend_mode == mode,
                                i18n::blend_label(loc, mode),
                            )
                            .clicked()
                        {
                            actions.push(StudioAction::SetLayerBlendMode(active.id, mode));
                        }
                    }
                });
        });

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
            let mut clip = active.clipping_mask;
            if ui
                .checkbox(
                    &mut clip,
                    RichText::new(loc.pick("剪贴蒙版", "Clip")).size(10.5),
                )
                .on_hover_text(loc.pick("剪贴至下方图层轮廓", "Clip to layer below"))
                .changed()
            {
                actions.push(StudioAction::SetLayerClipping(active.id, clip));
            }
            let mut lock_a = active.lock_alpha;
            if ui
                .checkbox(
                    &mut lock_a,
                    RichText::new(loc.pick("保护透明", "Lock α")).size(10.5),
                )
                .on_hover_text(loc.pick("保护不透明区域不被涂出", "Lock transparent pixels"))
                .changed()
            {
                actions.push(StudioAction::SetLayerLockAlpha(active.id, lock_a));
            }
            let is_line = active.role == SemanticRole::LineArt;
            if ui
                .selectable_label(
                    is_line,
                    RichText::new(loc.pick("参考线稿", "Ref Line")).size(10.5),
                )
                .on_hover_text(loc.pick(
                    "设为油漆桶 / 魔棒封闭参考图层",
                    "Use as Flood Fill / Magic Wand reference layer",
                ))
                .clicked()
            {
                let next_role = if is_line {
                    SemanticRole::Unspecified
                } else {
                    SemanticRole::LineArt
                };
                actions.push(StudioAction::SetLayerRole(active.id, next_role));
            }
        });
    }

    ui.add_space(4.0);

    // Reserve height for bottom layer actions bar so it never clips off-screen
    let bottom_actions_h = if vm.active_layer.is_some() { 36.0 } else { 4.0 };
    let list_max_h = (ui.available_height() - bottom_actions_h).max(88.0);

    ScrollArea::vertical()
        .id_salt("layers_list_scroll")
        .max_height(list_max_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for layer in &vm.layers {
                let row_fill = if layer.is_active {
                    p.accent_fill
                } else {
                    p.control_bg
                };
                Frame::new()
                    .fill(row_fill)
                    .stroke(Stroke::new(
                        1.0,
                        if layer.is_active { p.accent } else { p.border },
                    ))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(6, 5))
                    .show(ui, |ui| {
                        let row_w = ui.available_width();
                        let text_w = (row_w - 30.0 - 24.0 - 24.0).max(60.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (t_rect, t_resp) =
                                ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::click());
                            ui.painter().rect_filled(
                                t_rect,
                                CornerRadius::same(5),
                                Color32::from_rgb(235, 237, 242),
                            );
                            if let Some(tex) = state.layer_thumbs.get(&layer.id) {
                                ui.painter().image(
                                    tex.id(),
                                    t_rect.shrink(1.0),
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else if layer.is_group {
                                paint_icon(
                                    ui.painter(),
                                    t_rect,
                                    IconKind::Folder,
                                    p.text_muted,
                                    1.4,
                                );
                            }
                            ui.painter().rect_stroke(
                                t_rect,
                                CornerRadius::same(5),
                                Stroke::new(1.0, p.border),
                                egui::StrokeKind::Inside,
                            );
                            if t_resp.clicked() {
                                actions.push(StudioAction::SelectLayer(layer.id));
                            }

                            ui.allocate_ui(Vec2::new(text_w, 30.0), |ui| {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    ui.horizontal(|ui| {
                                        if layer.clipping_mask {
                                            ui.label(RichText::new("↳").color(p.accent).size(11.0));
                                        }
                                        if ui
                                            .add(
                                                egui::Label::new(
                                                    RichText::new(&layer.name)
                                                        .size(11.5)
                                                        .color(p.text_primary),
                                                )
                                                .truncate()
                                                .sense(egui::Sense::click()),
                                            )
                                            .on_hover_text(&layer.name)
                                            .clicked()
                                        {
                                            actions.push(StudioAction::SelectLayer(layer.id));
                                        }
                                    });
                                    let role_tag = i18n::role_label(loc, layer.role);
                                    let lock_tag = if layer.lock_alpha {
                                        loc.pick(" · 锁透", " · Lockα")
                                    } else {
                                        ""
                                    };
                                    let subtitle = if role_tag.is_empty() {
                                        format!(
                                            "{} · {} · {:.0}%{}",
                                            layer.kind_label,
                                            i18n::blend_label(loc, layer.blend_mode),
                                            layer.opacity * 100.0,
                                            lock_tag
                                        )
                                    } else {
                                        format!(
                                            "{} · {} · {}{}",
                                            role_tag,
                                            i18n::blend_label(loc, layer.blend_mode),
                                            layer.kind_label,
                                            lock_tag
                                        )
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(subtitle).size(9.5).color(p.text_muted),
                                        )
                                        .truncate(),
                                    );
                                });
                            });

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if icon_pill_button(
                                        ui,
                                        Vec2::splat(22.0),
                                        if layer.visible {
                                            IconKind::Eye
                                        } else {
                                            IconKind::EyeOff
                                        },
                                        false,
                                        if layer.visible {
                                            p.text_primary
                                        } else {
                                            p.text_muted
                                        },
                                        p.control_hover,
                                        p.accent_fill,
                                        p.accent,
                                        loc.pick("显示 / 隐藏图层", "Toggle Visibility"),
                                    )
                                    .clicked()
                                    {
                                        actions.push(StudioAction::SetLayerVisible(
                                            layer.id,
                                            !layer.visible,
                                        ));
                                    }
                                },
                            );
                        });
                    });
            }
        });

    if let Some(active) = &vm.active_layer {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if icon_pill_button(
                ui,
                Vec2::splat(26.0),
                IconKind::ArrowUp,
                false,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("上移图层", "Move Layer Up"),
            )
            .clicked()
            {
                actions.push(StudioAction::MoveLayerUp(active.id));
            }
            if icon_pill_button(
                ui,
                Vec2::splat(26.0),
                IconKind::ArrowDown,
                false,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("下移图层", "Move Layer Down"),
            )
            .clicked()
            {
                actions.push(StudioAction::MoveLayerDown(active.id));
            }
            if icon_pill_button(
                ui,
                Vec2::splat(26.0),
                IconKind::MergeDown,
                false,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("向下合并图层", "Merge Down"),
            )
            .clicked()
            {
                actions.push(StudioAction::MergeLayerDown(active.id));
            }
            if icon_pill_button(
                ui,
                Vec2::splat(26.0),
                IconKind::ClearLayer,
                false,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("清空当前图层 (Delete)", "Clear Layer (Delete)"),
            )
            .clicked()
            {
                actions.push(StudioAction::ClearLayer(active.id));
            }
            if icon_pill_button(
                ui,
                Vec2::splat(26.0),
                IconKind::Trash,
                false,
                Color32::from_rgb(0xef, 0x44, 0x44),
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("删除当前图层", "Delete Layer"),
            )
            .clicked()
            {
                actions.push(StudioAction::DeleteLayer(active.id));
            }
        });
    }
}

fn slider_row(
    ui: &mut Ui,
    p: &ThemePalette,
    label: &str,
    value_text: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    mut on_change: impl FnMut(f32),
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(11.0).color(p.text_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(value_text)
                    .monospace()
                    .size(11.0)
                    .color(p.text_primary),
            );
        });
    });
    if ui
        .add(egui::Slider::new(val, range).show_value(false))
        .changed()
    {
        on_change(*val);
    }
}

fn draw_brush_cursor(ctx: &egui::Context, vm: &StudioViewModel, canvas_rect: Rect) {
    if ctx.egui_wants_pointer_input() || ctx.is_pointer_over_egui() || vm.eyedropper_loupe.is_some()
    {
        return;
    }
    let Some([cx, cy]) = vm.cursor_screen_pos else {
        return;
    };
    let pos = Pos2::new(cx, cy);
    if !canvas_rect.contains(pos) {
        return;
    }

    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_brush_cursor"),
        ))
        .with_clip_rect(canvas_rect);
    let radius = (vm.brush_radius * vm.zoom).max(3.0);

    if vm.transparent_erase_mode {
        painter.circle_stroke(
            pos,
            radius + 1.0,
            Stroke::new(1.6, Color32::from_rgba_unmultiplied(245, 158, 11, 210)),
        );
        painter.circle_stroke(
            pos,
            (radius - 1.2).max(1.5),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 210)),
        );
    } else {
        painter.circle_stroke(
            pos,
            radius + 0.75,
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(15, 18, 24, 180)),
        );
        painter.circle_stroke(
            pos,
            radius,
            Stroke::new(1.2, Color32::from_rgba_unmultiplied(255, 255, 255, 230)),
        );
        painter.circle_filled(pos, 1.5, Color32::from_rgba_unmultiplied(96, 165, 250, 220));
    }
}

fn draw_stabilizer_guide(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
) {
    let Some(([ix, iy], [rx, ry])) = vm.stabilizer_guide_screen else {
        return;
    };
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_stabilizer_guide"),
        ))
        .with_clip_rect(canvas_rect);
    let ink = Pos2::new(ix, iy);
    let raw = Pos2::new(rx, ry);
    painter.line_segment(
        [ink, raw],
        Stroke::new(1.4, Color32::from_rgba_unmultiplied(96, 165, 250, 210)),
    );
    painter.circle_filled(ink, 3.0, p.accent);
    painter.circle_stroke(raw, 2.5, Stroke::new(1.0, Color32::from_white_alpha(190)));
}

fn draw_eyedropper_loupe(ctx: &egui::Context, p: &ThemePalette, vm: &StudioViewModel) {
    let Some(([lx, ly], sampled)) = vm.eyedropper_loupe else {
        return;
    };
    let painter = ctx.layer_painter(LayerId::new(
        Order::Foreground,
        Id::unique("saier_eyedropper_loupe"),
    ));
    let screen = ctx.content_rect();
    let center = Pos2::new(
        lx.clamp(
            screen.min.x + 36.0,
            (screen.max.x - 36.0).max(screen.min.x + 36.0),
        ),
        (ly - 42.0).max(screen.min.y + 36.0),
    );
    let sample_col = Color32::from_rgb(
        (sampled[0] * 255.0).round() as u8,
        (sampled[1] * 255.0).round() as u8,
        (sampled[2] * 255.0).round() as u8,
    );
    let r = 24.0;
    painter.circle_filled(center, r, sample_col);
    painter.circle_stroke(center, r + 2.5, Stroke::new(3.0, Color32::WHITE));
    painter.circle_stroke(
        center,
        r + 4.0,
        Stroke::new(1.2, Color32::from_black_alpha(150)),
    );
    painter.circle_stroke(Pos2::new(lx, ly), 6.0, Stroke::new(1.5, Color32::WHITE));
    let hex = format!(
        "#{:02X}{:02X}{:02X}",
        sample_col.r(),
        sample_col.g(),
        sample_col.b()
    );
    painter.text(
        Pos2::new(center.x, center.y + r + 14.0),
        Align2::CENTER_TOP,
        hex,
        egui::FontId::monospace(11.0),
        p.text_primary,
    );
}

fn render_replay_bar(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    offset_y: f32,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    Area::new(Id::unique("saier_replay_scrubber"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, offset_y))
        .show(ctx, |ui| {
            floating_pill_frame(p, (12, 7), 12).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(
                        RichText::new(format!(
                            "{} · {} {}",
                            loc.pick("轨迹回放", "Replay"),
                            vm.trajectory_strokes,
                            loc.pick("笔", "strokes")
                        ))
                        .strong()
                        .size(11.5)
                        .color(p.accent),
                    );
                    let play_label = if vm.replay_playing {
                        loc.pick("暂停", "Pause")
                    } else {
                        loc.pick("播放", "Play")
                    };
                    if ui.button(play_label).clicked() {
                        actions.push(StudioAction::ToggleReplayPlaying);
                    }
                    let mut prog = vm.replay_progress;
                    if ui
                        .add(egui::Slider::new(&mut prog, 0.0..=1.0).show_value(false))
                        .changed()
                    {
                        actions.push(StudioAction::SetReplayProgress(prog));
                    }
                    ui.label(
                        RichText::new(format!("{:.0}%", vm.replay_progress * 100.0))
                            .monospace()
                            .size(11.0)
                            .color(p.text_muted),
                    );
                    if ui.button(loc.pick("退出回放", "Exit")).clicked() {
                        actions.push(StudioAction::ToggleReplayMode);
                    }
                });
            });
        });
}

fn render_ai_proposal_bar(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    offset_y: f32,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    Area::new(Id::unique("saier_ai_proposal_bar"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, offset_y))
        .show(ctx, |ui| {
            floating_pill_frame(p, (14, 7), 12).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(
                        RichText::new(loc.pick("✨ AI 提案待验收", "✨ AI Proposal"))
                            .strong()
                            .color(p.accent),
                    );

                    ui.separator();

                    if ui
                        .selectable_label(!vm.proposal_split_mode, loc.pick("叠加对比", "Overlay"))
                        .clicked()
                    {
                        actions.push(StudioAction::ProposalSetSplitMode(false));
                    }
                    if ui
                        .selectable_label(vm.proposal_split_mode, loc.pick("分屏卷帘", "Split"))
                        .clicked()
                    {
                        actions.push(StudioAction::ProposalSetSplitMode(true));
                    }

                    if vm.proposal_split_mode {
                        let mut sx = vm.proposal_split_x;
                        if ui
                            .add(egui::Slider::new(&mut sx, 0.05..=0.95).show_value(false))
                            .changed()
                        {
                            actions.push(StudioAction::ProposalSetSplitX(sx));
                        }
                    } else {
                        let mut alpha = vm.proposal_opacity;
                        if ui
                            .add(egui::Slider::new(&mut alpha, 0.0..=1.0).show_value(false))
                            .changed()
                        {
                            actions.push(StudioAction::ProposalSetOpacity(alpha));
                        }
                    }

                    ui.separator();

                    let accept_btn = egui::Button::new(
                        RichText::new(loc.pick("采纳 (Enter)", "Accept (Enter)"))
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(Color32::from_rgb(0x25, 0x63, 0xeb));
                    if ui.add(accept_btn).clicked() {
                        actions.push(StudioAction::ProposalAccept);
                    }
                    if ui.button(loc.pick("分叉草稿", "Fork")).clicked() {
                        actions.push(StudioAction::ProposalFork);
                    }
                    if ui.button(loc.pick("放弃 (Esc)", "Discard (Esc)")).clicked() {
                        actions.push(StudioAction::ProposalReject);
                    }
                });
            });
        });
}

fn draw_selection_overlay(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
) {
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_selection_overlay"),
        ))
        .with_clip_rect(canvas_rect);

    if !vm.selection_segments_screen.is_empty() {
        let phase = (ctx.input(|i| i.time) * 8.0) as usize;
        for (idx, &(a, b)) in vm.selection_segments_screen.iter().enumerate() {
            let white = (idx + phase).is_multiple_of(2);
            let col = if white {
                Color32::from_white_alpha(235)
            } else {
                Color32::from_black_alpha(220)
            };
            painter.line_segment(
                [Pos2::new(a[0], a[1]), Pos2::new(b[0], b[1])],
                Stroke::new(1.4, col),
            );
        }
    }

    if let Some(quad) = vm.active_rect_preview_screen {
        let pts: Vec<Pos2> = quad.iter().map(|&[x, y]| Pos2::new(x, y)).collect();
        painter.add(Shape::closed_line(pts, Stroke::new(1.5, p.accent)));
    }
    if vm.active_lasso_preview_screen.len() >= 2 {
        let pts: Vec<Pos2> = vm
            .active_lasso_preview_screen
            .iter()
            .map(|&[x, y]| Pos2::new(x, y))
            .collect();
        painter.add(Shape::line(pts, Stroke::new(1.5, p.accent)));
    }
}

fn draw_transform_overlay(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
    actions: &mut Vec<StudioAction>,
) {
    if !vm.free_transform_active {
        return;
    }
    let loc = vm.locale;
    if let Some(corners) = vm.transform_corners_screen {
        let painter = ctx
            .layer_painter(LayerId::new(
                Order::Foreground,
                Id::unique("saier_transform_overlay"),
            ))
            .with_clip_rect(canvas_rect);
        let pts: Vec<Pos2> = corners.iter().map(|&[x, y]| Pos2::new(x, y)).collect();
        painter.add(Shape::closed_line(pts.clone(), Stroke::new(1.8, p.accent)));

        let top_mid = Pos2::new((pts[0].x + pts[1].x) * 0.5, (pts[0].y + pts[1].y) * 0.5);
        if let Some([rx, ry]) = vm.transform_rotate_knob_screen {
            let knob = Pos2::new(rx, ry);
            painter.line_segment([top_mid, knob], Stroke::new(1.5, p.accent));
            painter.circle_filled(knob, 5.5, Color32::WHITE);
            painter.circle_stroke(knob, 5.5, Stroke::new(1.8, p.accent));
        }
        for pt in pts {
            let r = Rect::from_center_size(pt, Vec2::splat(9.0));
            painter.rect_filled(r, CornerRadius::same(2), Color32::WHITE);
            painter.rect_stroke(
                r,
                CornerRadius::same(2),
                Stroke::new(1.6, p.accent),
                egui::StrokeKind::Inside,
            );
        }
    }

    Area::new(Id::unique("saier_free_transform_bar"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -34.0))
        .show(ctx, |ui| {
            floating_pill_frame(p, (14, 7), 12).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(loc.pick("自由变换", "Free Transform"))
                            .strong()
                            .color(p.accent),
                    );
                    if let Some(summary) = &vm.transform_summary {
                        ui.label(
                            RichText::new(summary)
                                .monospace()
                                .size(11.0)
                                .color(p.text_muted),
                        );
                    }
                    ui.separator();
                    if ui.button("-15°").clicked() {
                        actions.push(StudioAction::TransformRotateBy(-15.0_f32.to_radians()));
                    }
                    if ui.button("+15°").clicked() {
                        actions.push(StudioAction::TransformRotateBy(15.0_f32.to_radians()));
                    }
                    if ui.button(loc.pick("缩小", "Shrink")).clicked() {
                        actions.push(StudioAction::TransformScaleBy(0.9));
                    }
                    if ui.button(loc.pick("放大", "Grow")).clicked() {
                        actions.push(StudioAction::TransformScaleBy(1.1));
                    }
                    let apply_btn = egui::Button::new(
                        RichText::new(loc.pick("确认 (Enter)", "Apply (Enter)"))
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(p.accent);
                    if ui.add(apply_btn).clicked() {
                        actions.push(StudioAction::CommitFreeTransform);
                    }
                    if ui.button(loc.pick("取消 (Esc)", "Cancel (Esc)")).clicked() {
                        actions.push(StudioAction::CancelFreeTransform);
                    }
                });
            });
        });
}

fn render_actions_popover(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    let pop_w = (screen.width() - 32.0).clamp(240.0, 290.0);

    Area::new(Id::unique("saier_actions_popover"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::LEFT_TOP, Vec2::new(64.0, 46.0))
        .show(ctx, |ui| {
            floating_pill_frame(p, (14, 12), 12).show(ui, |ui| {
                ui.set_width(pop_w);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(loc.pick("工程文件与导出", "Project & Export"))
                            .strong()
                            .size(13.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("✕").clicked() {
                            actions.push(StudioAction::ClosePopovers);
                        }
                    });
                });
                ui.separator();

                ui.label(
                    RichText::new(loc.pick("原生工程 (.saier)", "Native Project (.saier)"))
                        .size(11.0)
                        .color(p.accent),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                    if ui
                        .button(loc.pick("保存工程 (⌘S)", "Save Project (⌘S)"))
                        .on_hover_text("saier-studio-project.saier")
                        .clicked()
                    {
                        actions.push(StudioAction::SaveProject);
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .button(loc.pick("打开工程 (⌘O)", "Open Project (⌘O)"))
                        .on_hover_text("saier-studio-project.saier")
                        .clicked()
                    {
                        actions.push(StudioAction::LoadProject);
                        actions.push(StudioAction::ClosePopovers);
                    }
                });

                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new(loc.pick("Adobe PSD 多图层互通", "Adobe PSD Interchange"))
                        .size(11.0)
                        .color(p.accent),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                    if ui
                        .button(loc.pick("导出标准 PSD", "Export .psd"))
                        .on_hover_text("saier-studio-export.psd")
                        .clicked()
                    {
                        actions.push(StudioAction::ExportPsd);
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .button(loc.pick("导入 PSD", "Import .psd"))
                        .on_hover_text("saier-studio-export.psd")
                        .clicked()
                    {
                        actions.push(StudioAction::ImportPsd);
                        actions.push(StudioAction::ClosePopovers);
                    }
                });

                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new(loc.pick("延时摄影与轨迹视频", "Timelapse & Replay Export"))
                        .size(11.0)
                        .color(p.accent),
                );
                ui.label(
                    RichText::new(format!(
                        "{}: {} ({:.1} KB) · {}: {} ({:.2} KB)",
                        loc.pick("延时", "Frames"),
                        vm.timelapse_frames,
                        (vm.timelapse_bytes as f64) / 1024.0,
                        loc.pick("轨迹", "Strokes"),
                        vm.trajectory_strokes,
                        (vm.trajectory_compressed_bytes as f64) / 1024.0,
                    ))
                    .monospace()
                    .size(10.0)
                    .color(p.text_muted),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                    if ui
                        .button(loc.pick("导出 30s MP4", "30s Timelapse MP4"))
                        .on_hover_text("saier-timelapse-30s.mp4")
                        .clicked()
                    {
                        actions.push(StudioAction::ExportTimelapseMp430s);
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .button(loc.pick("导出轨迹 MP4", "Trajectory MP4"))
                        .on_hover_text("saier-trajectory-replay.mp4")
                        .clicked()
                    {
                        actions.push(StudioAction::ExportTrajectoryMp4);
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .button(loc.pick("PNG 帧序列", "PNG Sequence"))
                        .on_hover_text("saier-timelapse-export/")
                        .clicked()
                    {
                        actions.push(StudioAction::ExportTimelapse);
                        actions.push(StudioAction::ClosePopovers);
                    }
                });
            });
        });
}

fn render_plugins_keys_popover(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    let pop_w = (screen.width() - 32.0).clamp(260.0, 352.0);
    let pop_h = (screen.height() - 108.0).clamp(220.0, 480.0);

    Area::new(Id::unique("saier_plugins_keys_popover"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::RIGHT_TOP, Vec2::new(-16.0, 48.0))
        .show(ctx, |ui| {
            floating_pill_frame(p, (14, 12), 12).show(ui, |ui| {
                ui.set_width(pop_w);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(loc.pick(
                            "语言 · 皮肤 · 快捷键 · 插件",
                            "Language · Skins · Keymap · Plugins",
                        ))
                        .strong()
                        .size(13.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("✕").clicked() {
                            actions.push(StudioAction::ClosePopovers);
                        }
                    });
                });
                ui.separator();

                ScrollArea::vertical()
                    .id_salt("plugins_keys_scroll")
                    .max_height(pop_h)
                    .show(ui, |ui| {
                        // 0. UI Language
                        ui.label(
                            RichText::new(
                                loc.pick(
                                    "界面语言 (默认跟随系统)",
                                    "Language (Auto System Default)",
                                ),
                            )
                            .size(11.5)
                            .color(p.accent),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                            for candidate in [Locale::ZhCn, Locale::En] {
                                if ui
                                    .selectable_label(
                                        vm.locale == candidate,
                                        RichText::new(candidate.label()).size(11.0),
                                    )
                                    .clicked()
                                {
                                    actions.push(StudioAction::SetLocale(candidate));
                                }
                            }
                        });

                        ui.add_space(6.0);
                        ui.separator();

                        // 1. Themes / Skins
                        ui.label(
                            RichText::new(
                                loc.pick(
                                    "界面皮肤 (支持 JSON 扩展)",
                                    "UI Themes (JSON Extensible)",
                                ),
                            )
                            .size(11.5)
                            .color(p.accent),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                            for (id, name, _dark) in &vm.available_themes {
                                let active = vm.active_theme.id == *id;
                                if ui
                                    .selectable_label(active, RichText::new(name).size(11.0))
                                    .clicked()
                                {
                                    actions.push(StudioAction::SelectTheme(id.clone()));
                                }
                            }
                        });

                        ui.add_space(6.0);
                        ui.separator();

                        // 2. Keymap Presets
                        ui.label(
                            RichText::new(loc.pick("快捷键迁移方案", "Shortcut Keymap Preset"))
                                .size(11.5)
                                .color(p.accent),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                            for &preset in &KeymapPreset::ALL {
                                if ui
                                    .selectable_label(
                                        vm.keymap_preset == preset,
                                        RichText::new(i18n::keymap_preset_label(loc, preset))
                                            .size(11.0),
                                    )
                                    .clicked()
                                {
                                    actions.push(StudioAction::SetKeymapPreset(preset));
                                }
                            }
                        });
                        ui.add_space(4.0);
                        Frame::new()
                            .fill(p.control_bg)
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(6))
                            .show(ui, |ui| {
                                egui::Grid::new("saier_keymap_preview")
                                    .num_columns(2)
                                    .spacing([10.0, 3.0])
                                    .show(ui, |ui| {
                                        for (chord, desc) in vm.keymap_bindings.iter().take(14) {
                                            ui.label(
                                                RichText::new(chord)
                                                    .monospace()
                                                    .strong()
                                                    .size(10.5)
                                                    .color(p.accent),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(desc)
                                                        .size(10.5)
                                                        .color(p.text_muted),
                                                )
                                                .truncate(),
                                            );
                                            ui.end_row();
                                        }
                                    });
                            });

                        ui.add_space(6.0);
                        ui.separator();

                        // 3. Plugins
                        ui.label(
                            RichText::new(loc.pick("内置插件扩展机制", "Extensions & Filters"))
                                .size(11.5)
                                .color(p.accent),
                        );
                        for (manifest, enabled) in &vm.plugins {
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(p.control_bg)
                                .stroke(Stroke::new(1.0, p.border))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&manifest.name).strong().size(11.5),
                                            )
                                            .truncate(),
                                        );
                                        ui.label(
                                            RichText::new(format!("v{}", manifest.version))
                                                .monospace()
                                                .size(10.0)
                                                .color(p.text_muted),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let mut on = *enabled;
                                                if ui
                                                    .checkbox(&mut on, loc.pick("启用", "Enable"))
                                                    .changed()
                                                {
                                                    actions.push(
                                                        StudioAction::TogglePluginEnabled(
                                                            manifest.id.clone(),
                                                        ),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                    ui.label(
                                        RichText::new(&manifest.description)
                                            .size(10.5)
                                            .color(p.text_muted),
                                    );
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for act in &manifest.actions {
                                            if ui
                                                .add_enabled(
                                                    *enabled,
                                                    egui::Button::new(
                                                        RichText::new(&act.label).size(10.5),
                                                    ),
                                                )
                                                .on_hover_text(&act.description)
                                                .clicked()
                                            {
                                                actions.push(StudioAction::RunPluginAction {
                                                    plugin_id: manifest.id.clone(),
                                                    action_id: act.id.clone(),
                                                });
                                            }
                                        }
                                    });
                                });
                        }
                    });
            });
        });
}

fn draw_perspective_overlay(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
) {
    let persp = &vm.perspective_overlay;
    if !persp.enabled || !persp.available {
        return;
    }

    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_perspective_overlay"),
        ))
        .with_clip_rect(canvas_rect);

    let alpha_u8 = (persp.opacity.clamp(0.1, 1.0) * 200.0).round() as u8;
    let ray_alpha = (persp.opacity.clamp(0.1, 1.0) * 115.0).round() as u8;

    for &(axis, a, b) in &persp.rays_screen {
        let color = match axis {
            'X' => Color32::from_rgba_unmultiplied(244, 96, 96, ray_alpha),
            'Y' => Color32::from_rgba_unmultiplied(74, 212, 132, ray_alpha),
            _ => Color32::from_rgba_unmultiplied(96, 165, 250, ray_alpha),
        };
        painter.line_segment(
            [Pos2::new(a[0], a[1]), Pos2::new(b[0], b[1])],
            Stroke::new(1.0, color),
        );
    }

    if let Some((h0, h1)) = persp.horizon_screen {
        let horizon_col = Color32::from_rgba_unmultiplied(34, 211, 238, alpha_u8);
        painter.line_segment(
            [Pos2::new(h0[0], h0[1]), Pos2::new(h1[0], h1[1])],
            Stroke::new(1.6, horizon_col),
        );
        let label_pos = Pos2::new(
            ((h0[0] + h1[0]) * 0.5).clamp(canvas_rect.min.x + 40.0, canvas_rect.max.x - 40.0),
            ((h0[1] + h1[1]) * 0.5 - 12.0)
                .clamp(canvas_rect.min.y + 14.0, canvas_rect.max.y - 14.0),
        );
        painter.text(
            label_pos,
            Align2::CENTER_CENTER,
            format!(
                "{} · {}pt · {:.0}mm",
                vm.locale.pick("地平线", "Horizon"),
                persp.point_count,
                persp.focal_length_mm
            ),
            egui::FontId::proportional(10.5),
            horizon_col,
        );
    }

    for &(axis, pos, _in_canvas) in &persp.vanishing_points_screen {
        let center = Pos2::new(pos[0], pos[1]);
        if !canvas_rect.expand(48.0).contains(center) {
            continue;
        }
        let col = match axis {
            'X' => Color32::from_rgba_unmultiplied(244, 96, 96, alpha_u8),
            'Y' => Color32::from_rgba_unmultiplied(74, 212, 132, alpha_u8),
            _ => Color32::from_rgba_unmultiplied(96, 165, 250, alpha_u8),
        };
        painter.circle_filled(center, 4.5, col);
        painter.circle_stroke(center, 7.5, Stroke::new(1.3, p.text_primary));
        painter.text(
            Pos2::new(center.x + 12.0, center.y - 10.0),
            Align2::LEFT_CENTER,
            format!("VP-{axis}"),
            egui::FontId::monospace(10.0),
            col,
        );
    }
}

fn render_reference_3d_popover(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    let pop_w = (screen.width() - 32.0).clamp(320.0, 440.0);
    let pop_h = (screen.height() - 108.0).clamp(280.0, 560.0);

    Area::new(Id::unique("saier_reference_3d_popover"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 46.0))
        .show(ctx, |ui| {
            floating_pill_frame(p, (14, 12), 12).show(ui, |ui| {
                ui.set_width(pop_w);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(loc.pick(
                            "3D 辅助参考 · Blender 5.2 实时桥接",
                            "3D Reference · Blender 5.2 Live Bridge",
                        ))
                        .strong()
                        .size(13.0),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("✕").clicked() {
                            actions.push(StudioAction::ClosePopovers);
                        }
                    });
                });
                ui.add_space(4.0);

                ui.horizontal(|ui| {
                    if ui
                        .selectable_label(
                            vm.ref3d.tab == Reference3DTab::BlenderBridge,
                            RichText::new(loc.pick("Blender 实时联动", "Blender Bridge"))
                                .size(11.5),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::SetRef3DTab(Reference3DTab::BlenderBridge));
                    }
                    if ui
                        .selectable_label(
                            vm.ref3d.tab == Reference3DTab::Models3D,
                            RichText::new(loc.pick("3D 场景与可动人偶", "3D Models & Pose"))
                                .size(11.5),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::SetRef3DTab(Reference3DTab::Models3D));
                    }
                });
                ui.separator();

                ScrollArea::vertical()
                    .id_salt("saier_ref3d_scroll")
                    .max_height(pop_h)
                    .show(ui, |ui| match vm.ref3d.tab {
                        Reference3DTab::BlenderBridge => {
                            let b = &vm.blender_bridge;
                            Frame::new()
                                .fill(p.control_bg)
                                .stroke(Stroke::new(1.0, p.border))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let dot_col = if b.running {
                                            Color32::from_rgb(0x22, 0xc5, 0x5e)
                                        } else {
                                            Color32::from_rgb(0x94, 0xa3, 0xb8)
                                        };
                                        let (dot_rect, _) = ui.allocate_exact_size(
                                            Vec2::splat(10.0),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            dot_rect.center(),
                                            4.5,
                                            dot_col,
                                        );
                                        ui.label(
                                            RichText::new(format!("127.0.0.1:{}", b.port))
                                                .monospace()
                                                .strong()
                                                .size(12.0),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let lbl = if b.running {
                                                    loc.pick("暂停桥接", "Pause")
                                                } else {
                                                    loc.pick("启动桥接", "Start")
                                                };
                                                if ui.button(lbl).clicked() {
                                                    actions.push(StudioAction::ToggleBridgeServer);
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(&b.status_note)
                                            .size(11.0)
                                            .color(p.text_muted),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "{}: {} · {}: {} · {}: {}",
                                            loc.pick("同步次数", "Syncs"),
                                            b.sync_count,
                                            loc.pick("参考层", "Pass Layers"),
                                            b.active_pass_layers,
                                            loc.pick("场景", "Scene"),
                                            b.last_scene.as_deref().unwrap_or("-")
                                        ))
                                        .size(10.5)
                                        .color(p.text_muted),
                                    );
                                });

                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(loc.pick("参考图层与透视尺管理", "Layers & Perspective"))
                                    .size(11.5)
                                    .color(p.accent),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                                if ui
                                    .button(loc.pick("固化为普通图层", "Freeze Layers"))
                                    .on_hover_text(loc.pick(
                                        "切断同步覆盖，保留当前 Blender 参考层继续细画",
                                        "Detach Blender sync slot so future pushes create new layers",
                                    ))
                                    .clicked()
                                {
                                    actions.push(StudioAction::FreezeBlenderLayers);
                                }
                                if ui
                                    .button(loc.pick("清除 Blender 层", "Clear Blender Layers"))
                                    .clicked()
                                {
                                    actions.push(StudioAction::ClearBlenderLayers);
                                }
                                if ui
                                    .selectable_label(
                                        vm.perspective_overlay.enabled,
                                        loc.pick("显示透视尺", "Perspective Guide"),
                                    )
                                    .clicked()
                                {
                                    actions.push(StudioAction::TogglePerspectiveGuide);
                                }
                            });

                            let mut persp_op = vm.perspective_overlay.opacity;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(loc.pick("透视线透明度", "Guide Opacity"))
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                                if ui
                                    .add(egui::Slider::new(&mut persp_op, 0.1..=1.0).show_value(false))
                                    .changed()
                                {
                                    actions.push(StudioAction::SetPerspectiveGuideOpacity(persp_op));
                                }
                            });

                            ui.add_space(8.0);
                            Frame::new()
                                .fill(p.control_bg)
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(loc.pick(
                                            "Blender 5.2 LTS 扩展安装与联动",
                                            "Blender 5.2 LTS Extension Setup",
                                        ))
                                        .strong()
                                        .size(11.0),
                                    );
                                    ui.label(
                                        RichText::new(loc.pick(
                                            "1. 在 Blender 打开 Preferences → Get Extensions → Install from Disk，选择本仓 addons/blender-saier-bridge 打包后的 zip。\n2. 在 3D 视口按 N 打开 Saier 面板：支持「视口抓帧 / 正式渲染 + 线稿白底透传 + Live Sync 停手自动跟拍」。\n3. 点击「Pull from Saier」可将当前画布回传 Blender 作为相机背景、对齐参考面或相机投射贴图。",
                                            "1. In Blender 5.2 LTS open Preferences -> Get Extensions -> Install from Disk and pick the packaged zip from addons/blender-saier-bridge.\n2. Press N in 3D View -> Saier tab: Push Viewport/Render + Line Art + Live Sync debounce.\n3. Use Pull from Saier to send canvas pixels back as Camera Background, Ref Plane, or Camera Projection.",
                                        ))
                                        .size(10.5)
                                        .color(p.text_muted),
                                    );
                                });
                        }
                        Reference3DTab::Models3D => {
                            let r = &vm.ref3d;
                            ui.label(
                                RichText::new(loc.pick("内置模型 / 场景块", "Built-in Models & Scenes"))
                                    .size(11.5)
                                    .color(p.accent),
                            );
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                                for kind in BuiltinModelKind::ALL {
                                    let lbl = match (kind, loc) {
                                        (BuiltinModelKind::Mannequin, Locale::ZhCn) => "可动人偶",
                                        (BuiltinModelKind::Mannequin, Locale::En) => "Mannequin",
                                        (BuiltinModelKind::InteriorRoom, Locale::ZhCn) => "室内房间",
                                        (BuiltinModelKind::InteriorRoom, Locale::En) => "Room",
                                        (BuiltinModelKind::StreetCorner, Locale::ZhCn) => "街角透视",
                                        (BuiltinModelKind::StreetCorner, Locale::En) => "Street",
                                        (BuiltinModelKind::StillLifePrimitives, Locale::ZhCn) => "石膏静物",
                                        (BuiltinModelKind::StillLifePrimitives, Locale::En) => "Still Life",
                                    };
                                    let active = r.external_model_name.is_none() && r.builtin_kind == kind;
                                    if ui.selectable_label(active, RichText::new(lbl).size(11.0)).clicked() {
                                        actions.push(StudioAction::SelectBuiltin3DModel(kind));
                                    }
                                }
                            });

                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.external_model_path)
                                        .desired_width(pop_w - 96.0)
                                        .hint_text(loc.pick(
                                            "外部模型路径 (.obj / .glb / .gltf / .vrm)",
                                            "Model path (.obj / .glb / .gltf / .vrm)",
                                        )),
                                );
                                if ui.button(loc.pick("载入", "Load")).clicked() {
                                    actions.push(StudioAction::LoadExternal3DModel(
                                        state.external_model_path.clone(),
                                    ));
                                }
                            });

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                Frame::new()
                                    .fill(Color32::from_rgb(30, 34, 42))
                                    .stroke(Stroke::new(1.0, p.border))
                                    .corner_radius(CornerRadius::same(8))
                                    .show(ui, |ui| {
                                        let view_size = Vec2::splat(176.0);
                                        let (rect, resp) =
                                            ui.allocate_exact_size(view_size, egui::Sense::drag());
                                        if let Some(tex) = &state.ref3d_preview_tex {
                                            ui.painter().image(
                                                tex.id(),
                                                rect,
                                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                                Color32::WHITE,
                                            );
                                        }
                                        if resp.dragged() {
                                            let delta = resp.drag_delta();
                                            if delta.length_sq() > 0.0 {
                                                actions.push(StudioAction::OrbitRef3D {
                                                    dyaw_rad: -delta.x * 0.015,
                                                    dpitch_rad: delta.y * 0.012,
                                                });
                                            }
                                        }
                                        resp.on_hover_text(loc.pick(
                                            "拖拽旋转视角",
                                            "Drag to orbit 3D reference camera",
                                        ));
                                    });

                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(loc.pick("渲染风格", "Shading"))
                                            .size(11.0)
                                            .color(p.accent),
                                    );
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                                        for sh in ShadingMode::ALL {
                                            let lbl = match (sh, loc) {
                                                (ShadingMode::Clay, Locale::ZhCn) => "素模",
                                                (ShadingMode::Clay, Locale::En) => "Clay",
                                                (ShadingMode::CelToon, Locale::ZhCn) => "二分",
                                                (ShadingMode::CelToon, Locale::En) => "Cel",
                                                (ShadingMode::LineArt, Locale::ZhCn) => "线稿",
                                                (ShadingMode::LineArt, Locale::En) => "Line",
                                                (ShadingMode::Normal, Locale::ZhCn) => "法线",
                                                (ShadingMode::Normal, Locale::En) => "Norm",
                                            };
                                            if ui
                                                .selectable_label(r.shading == sh, lbl)
                                                .clicked()
                                            {
                                                actions.push(StudioAction::SetRef3DShading(sh));
                                            }
                                        }
                                    });

                                    let mut dist = r.distance;
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(loc.pick("视距", "Dist")).size(10.5));
                                        if ui
                                            .add(egui::Slider::new(&mut dist, 1.4..=8.0).show_value(false))
                                            .changed()
                                        {
                                            actions.push(StudioAction::SetRef3DDistance(dist));
                                        }
                                    });

                                    let mut fl = r.focal_length_mm;
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("{} {:.0}mm", loc.pick("焦距", "Lens"), fl))
                                                .size(10.5),
                                        );
                                        if ui
                                            .add(egui::Slider::new(&mut fl, 18.0..=120.0).show_value(false))
                                            .changed()
                                        {
                                            actions.push(StudioAction::SetRef3DFocalLength(fl));
                                        }
                                    });

                                    let mut az = r.light_azimuth_deg;
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(loc.pick("光向", "Light")).size(10.5));
                                        if ui
                                            .add(egui::Slider::new(&mut az, -180.0..=180.0).show_value(false))
                                            .changed()
                                        {
                                            actions.push(StudioAction::SetRef3DLight {
                                                azimuth_deg: az,
                                                elevation_deg: r.light_elevation_deg,
                                            });
                                        }
                                    });

                                    ui.horizontal(|ui| {
                                        if ui
                                            .selectable_label(
                                                r.show_ground_grid,
                                                loc.pick("地面网格", "Grid"),
                                            )
                                            .clicked()
                                        {
                                            actions.push(StudioAction::ToggleRef3DGroundGrid);
                                        }
                                        if ui.button(loc.pick("重置机位", "Reset")).clicked() {
                                            actions.push(StudioAction::ResetRef3DCamera);
                                        }
                                    });

                                    ui.label(
                                        RichText::new(format!(
                                            "{} tris{}",
                                            r.triangle_count,
                                            if r.humanoid_bones_count > 0 {
                                                format!(" · {} bones", r.humanoid_bones_count)
                                            } else {
                                                String::new()
                                            }
                                        ))
                                        .size(10.0)
                                        .color(p.text_muted),
                                    );
                                });
                            });

                            if r.external_model_name.is_none()
                                && r.builtin_kind == BuiltinModelKind::Mannequin
                            {
                                ui.add_space(6.0);
                                ui.separator();
                                ui.label(
                                    RichText::new(loc.pick("人偶姿势与比例", "Mannequin Pose & Proportions"))
                                        .size(11.5)
                                        .color(p.accent),
                                );
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                                    for preset in PosePreset::ALL {
                                        let lbl = match (preset, loc) {
                                            (PosePreset::Neutral, Locale::ZhCn) => "标准站姿",
                                            (PosePreset::Neutral, Locale::En) => "Neutral",
                                            (PosePreset::Contrapposto, Locale::ZhCn) => "重心微倾",
                                            (PosePreset::Contrapposto, Locale::En) => "Contrapposto",
                                            (PosePreset::ActionPunch, Locale::ZhCn) => "出拳动态",
                                            (PosePreset::ActionPunch, Locale::En) => "Action",
                                            (PosePreset::Sitting, Locale::ZhCn) => "坐姿",
                                            (PosePreset::Sitting, Locale::En) => "Sitting",
                                            (PosePreset::DynamicJump, Locale::ZhCn) => "跃起",
                                            (PosePreset::DynamicJump, Locale::En) => "Jump",
                                            (PosePreset::LookBack, Locale::ZhCn) => "回眸",
                                            (PosePreset::LookBack, Locale::En) => "Look Back",
                                        };
                                        if ui.button(RichText::new(lbl).size(10.5)).clicked() {
                                            actions.push(StudioAction::ApplyMannequinPosePreset(
                                                preset,
                                            ));
                                        }
                                    }
                                });

                                let mut pose = r.pose.clone();
                                let mut pose_changed = false;
                                egui::Grid::new("saier_mannequin_joints")
                                    .num_columns(2)
                                    .spacing([8.0, 3.0])
                                    .show(ui, |ui| {
                                        pose_changed |= pose_slider_row(
                                            ui,
                                            loc.pick("头身比", "Head Ratio"),
                                            &mut pose.head_ratio,
                                            5.0..=8.5,
                                        );
                                        pose_changed |= pose_slider_row(
                                            ui,
                                            loc.pick("头部左右", "Head Yaw"),
                                            &mut pose.head_yaw_deg,
                                            -70.0..=70.0,
                                        );
                                        pose_changed |= pose_slider_row(
                                            ui,
                                            loc.pick("躯干扭转", "Torso Twist"),
                                            &mut pose.torso_twist_deg,
                                            -45.0..=45.0,
                                        );
                                        pose_changed |= pose_slider_row(
                                            ui,
                                            loc.pick("左臂抬起", "L Arm Raise"),
                                            &mut pose.left_arm_raise_deg,
                                            -50.0..=155.0,
                                        );
                                        pose_changed |= pose_slider_row(
                                            ui,
                                            loc.pick("右臂抬起", "R Arm Raise"),
                                            &mut pose.right_arm_raise_deg,
                                            -50.0..=155.0,
                                        );
                                        pose_changed |= pose_slider_row(
                                            ui,
                                            loc.pick("左腿跨步", "L Leg Stride"),
                                            &mut pose.left_leg_stride_deg,
                                            -55.0..=95.0,
                                        );
                                        pose_changed |= pose_slider_row(
                                            ui,
                                            loc.pick("右腿跨步", "R Leg Stride"),
                                            &mut pose.right_leg_stride_deg,
                                            -55.0..=95.0,
                                        );
                                    });
                                if pose_changed {
                                    actions.push(StudioAction::SetMannequinPose(pose));
                                }
                            }

                            ui.add_space(6.0);
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                                if ui
                                    .button(
                                        RichText::new(loc.pick("同步到画布参考层", "Sync to Canvas"))
                                            .strong(),
                                    )
                                    .clicked()
                                {
                                    actions.push(StudioAction::SyncRef3DToCanvas);
                                }
                                if ui
                                    .button(loc.pick("烘焙透明线稿图层", "Bake Line Art Layer"))
                                    .clicked()
                                {
                                    actions.push(StudioAction::BakeRef3DLineArtLayer);
                                }
                                let mut live = r.live_canvas_sync;
                                if ui
                                    .checkbox(
                                        &mut live,
                                        loc.pick("拖拽实时更新画布", "Live Canvas"),
                                    )
                                    .changed()
                                {
                                    actions.push(StudioAction::ToggleRef3DLiveCanvas);
                                }
                            });
                        }
                    });
            });
        });
}

fn pose_slider_row(
    ui: &mut Ui,
    label: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    ui.label(RichText::new(label).size(10.5));
    let changed = ui
        .add(egui::Slider::new(val, range).show_value(false))
        .changed();
    ui.end_row();
    changed
}
