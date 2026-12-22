use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use egui::scroll_area::ScrollBarVisibility;
use egui::{
    Align2, Area, Color32, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, Vec2,
};

use saier_brush::{GlobalPressureCurve, PressureCurvePreset};
use saier_scene::builtin_print_templates;
use saier_studio::controller::{ActivePopover, RecentArtworkView, StudioAction, StudioViewModel};
use saier_studio::i18n::{self, Locale};
use saier_studio::keymap::{KeyCommand, KeymapPreset};
use saier_studio::native_dialog::pick_open_file;
use saier_studio::platform_ux::clamp_modal_height;
use saier_studio::prefs::{PenButtonAction, WorkspacePreset};
use saier_studio::theme::ThemeSpec;

use crate::ui_egui::{pen_button_action_label, UiRuntimeState, BRAND_SIX_COLORS};
use crate::ui_icons::IconKind;
use crate::ui_kit::{
    action_row_button, dialog_button, modal_card_frame_padded, paint_glyph, pill_button,
    preset_tile_button, snap_stroke_width, stroke_subtle, studio_button, studio_combo,
    studio_icon_button, studio_search_field, title_text, toggle_switch, ButtonSize, ButtonVariant,
    DialogButtonKind, GlyphKind, StudioButton, ThemePalette, DIALOG_BUTTON_HEIGHT,
};

const CANVAS_PRESETS: &[(u32, u32, &str, &str)] = &[
    (1024, 1024, "正方形草图", "Square Sketch"),
    (2048, 2048, "高清方图", "HD Square"),
    (2480, 3508, "A4 竖版插画", "A4 Portrait"),
    (2560, 1440, "2K 横版壁纸", "2K Landscape"),
];

pub(crate) fn format_relative_time(now_secs: u64, ts_secs: u64, loc: Locale) -> String {
    if ts_secs == 0 || now_secs < ts_secs {
        return String::new();
    }
    let delta = now_secs - ts_secs;
    if delta < 60 {
        return loc.pick("刚刚", "Just now").to_owned();
    }
    if delta < 3600 {
        let mins = delta / 60;
        return match loc {
            Locale::ZhCn => format!("{mins} 分钟前"),
            Locale::En => format!("{mins}m ago"),
        };
    }
    if delta < 86_400 {
        let hours = delta / 3600;
        return match loc {
            Locale::ZhCn => format!("{hours} 小时前"),
            Locale::En => format!("{hours}h ago"),
        };
    }
    let days = delta / 86_400;
    if days < 30 {
        return match loc {
            Locale::ZhCn => format!("{days} 天前"),
            Locale::En => format!("{days}d ago"),
        };
    }
    let months = days / 30;
    match loc {
        Locale::ZhCn => format!("{months} 个月前"),
        Locale::En => format!("{months}mo ago"),
    }
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn render_modal_scrim(
    ctx: &egui::Context,
    p: &ThemePalette,
    id: &str,
    actions: &mut Vec<StudioAction>,
) {
    let screen = ctx.content_rect();
    Area::new(Id::unique(id))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(rect, CornerRadius::ZERO, p.scrim);
            if resp.clicked() {
                actions.push(StudioAction::ClosePopovers);
            }
        });
}

fn render_brand_stripe(ui: &mut egui::Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(36.0), 2.5), Sense::hover());
    let seg_w = rect.width() / 6.0;
    for (i, c) in BRAND_SIX_COLORS.iter().enumerate() {
        let seg = Rect::from_min_size(
            Pos2::new(rect.min.x + (i as f32) * seg_w, rect.min.y),
            Vec2::new(seg_w, 2.5),
        );
        ui.painter().rect_filled(seg, CornerRadius::ZERO, *c);
    }
}

fn workspace_preset_label(loc: Locale, preset: WorkspacePreset) -> (&'static str, &'static str) {
    match preset {
        WorkspacePreset::Sai2Classic => (
            loc.pick("SAI2 经典双侧", "SAI2 Classic"),
            loc.pick(
                "左色轮笔刷 · 右导航图层",
                "Color/Brush left · Nav/Layers right",
            ),
        ),
        WorkspacePreset::Sai2DualLeft => (
            loc.pick("SAI2 现代双左列", "SAI2 Dual Left"),
            loc.pick(
                "最左导航图层 · 内左色彩笔刷",
                "Nav/Layers far-left · Color/Brush inner-left",
            ),
        ),
        WorkspacePreset::CspDualLeft => (
            loc.pick("CSP 左双栏", "CSP Dual Left"),
            loc.pick(
                "面板集中左侧 · 右侧全开",
                "All panels left · Open right canvas",
            ),
        ),
        WorkspacePreset::LeftHanded => (
            loc.pick("左手模式", "Left-Handed"),
            loc.pick(
                "工具与笔刷右置 · 方便左手执笔",
                "Tools on right for left-handed grip",
            ),
        ),
        WorkspacePreset::MinimalFocus => (
            loc.pick("极简专注", "Minimal Focus"),
            loc.pick(
                "收起双侧面板 · 最大化画布",
                "Side docks hidden · Max canvas area",
            ),
        ),
    }
}

/// First-run 3-step onboarding wizard (`ActivePopover::Onboarding`).
pub(crate) fn render_onboarding_modal(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    render_modal_scrim(ctx, p, "saier_onboarding_scrim", actions);

    let loc = vm.locale;
    let screen = ctx.content_rect();
    let modal_w = (screen.width() - 48.0).clamp(480.0, 690.0);
    let body_max_h = clamp_modal_height(screen.height(), 210.0, 240.0, 440.0);
    let step = vm.onboarding_step.min(2);

    Area::new(Id::unique("saier_onboarding_modal"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            modal_card_frame_padded(p, (20, 16)).show(ui, |ui| {
                ui.set_width(modal_w);

                // Header
                ui.horizontal(|ui| {
                    if let Some(logo) = &state.brand_logo {
                        ui.add(egui::Image::new(logo).fit_to_exact_size(Vec2::splat(36.0)));
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            title_text(
                                ui.ctx(),
                                loc.pick(
                                    "欢迎使用云绘 · 快速配置工作台",
                                    "Welcome to Saier Studio · Quick Setup",
                                ),
                                15.5,
                            )
                            .color(p.text_primary),
                        );
                        ui.label(
                            RichText::new(loc.pick(
                                "30 秒调整绘画习惯，之后可随时在菜单栏「帮助」或设置中修改",
                                "Tune your painting setup in 30 seconds — changeable anytime in Help & Preferences",
                            ))
                            .size(11.0)
                            .color(p.text_muted),
                        );
                        render_brand_stripe(ui, 120.0);
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
                        if ui
                            .button(RichText::new(loc.pick("跳过引导", "Skip")).size(11.5))
                            .clicked()
                        {
                            actions.push(StudioAction::CompleteOnboarding);
                        }
                    });
                });

                ui.add_space(8.0);

                // Step indicator pills
                let step_titles = [
                    loc.pick("1. 习惯与布局", "1. Habits & Layout"),
                    loc.pick("2. 数位笔与手势", "2. Tablet & Gestures"),
                    loc.pick("3. 开始创作", "3. Start Creating"),
                ];
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let pill_w = ((modal_w - 12.0) / 3.0).max(120.0);
                    for (idx, title) in step_titles.iter().enumerate() {
                        let active = usize::from(step) == idx;
                        let text_color = if active { p.accent } else { p.text_muted };
                        let btn = pill_button(
                            RichText::new(*title).size(11.5).strong().color(text_color),
                            p,
                            active,
                        )
                        .min_size(Vec2::new(pill_w, 28.0));
                        if ui.add(btn).clicked() {
                            actions.push(StudioAction::SetOnboardingStep(idx as u8));
                        }
                    }
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                // Step body
                ScrollArea::vertical()
                    .id_salt("onboarding_body_scroll")
                    .max_height(body_max_h)
                    .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
                    .show(ui, |ui| {
                        ui.set_min_width(modal_w - 8.0);
                        match step {
                            0 => render_onboarding_step_habits(ui, p, vm, actions),
                            1 => render_onboarding_step_tablet(ui, p, vm, actions),
                            _ => render_onboarding_step_start(ui, p, vm, actions),
                        }
                    });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                // Footer navigation
                ui.horizontal(|ui| {
                    if step > 0
                        && ui
                            .button(RichText::new(loc.pick("← 上一步", "← Back")).size(12.0))
                            .clicked()
                    {
                        actions.push(StudioAction::SetOnboardingStep(step - 1));
                    }
                    ui.label(
                        RichText::new(format!("{} / 3", step + 1))
                            .monospace()
                            .size(11.0)
                            .color(p.text_muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if step < 2 {
                            let next_btn = egui::Button::new(
                                RichText::new(loc.pick("下一步 →", "Next →"))
                                    .strong()
                                    .size(12.0)
                                    .color(Color32::WHITE),
                            )
                            .fill(p.accent)
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(104.0, 30.0));
                            if ui.add(next_btn).clicked() {
                                actions.push(StudioAction::SetOnboardingStep(step + 1));
                            }
                        } else {
                            let finish_btn = egui::Button::new(
                                RichText::new(loc.pick("开始绘画", "Start Painting"))
                                    .strong()
                                    .size(12.0)
                                    .color(Color32::WHITE),
                            )
                            .fill(p.accent)
                            .corner_radius(CornerRadius::same(7))
                            .min_size(Vec2::new(118.0, 30.0));
                            if ui.add(finish_btn).clicked() {
                                actions.push(StudioAction::CompleteOnboarding);
                            }
                        }
                    });
                });
            });
        });
}

fn render_onboarding_step_habits(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;

    // Language & Theme row
    ui.columns(2, |cols| {
        cols[0].group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(loc.pick("界面语言 / Language", "Language"))
                    .strong()
                    .size(12.0),
            );
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for candidate in [Locale::ZhCn, Locale::En] {
                    let active = vm.locale == candidate;
                    if ui
                        .selectable_label(active, RichText::new(candidate.label()).size(12.0))
                        .clicked()
                    {
                        actions.push(StudioAction::SetLocale(candidate));
                    }
                }
            });
        });

        cols[1].group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(loc.pick("界面皮肤 / Theme", "Theme Skin"))
                    .strong()
                    .size(12.0),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                for (id, name, is_dark) in vm.available_themes.iter().take(4) {
                    let active = vm.active_theme.id == *id;
                    let swatch_rgba = if *is_dark {
                        ThemeSpec::saier_dark().panel_bg
                    } else {
                        ThemeSpec::saier_light().panel_bg
                    };
                    let swatch = Color32::from_rgba_unmultiplied(
                        swatch_rgba[0],
                        swatch_rgba[1],
                        swatch_rgba[2],
                        swatch_rgba[3],
                    );
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(3), swatch);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(3),
                            stroke_subtle(p, ui.ctx().pixels_per_point()),
                            egui::StrokeKind::Inside,
                        );
                        if ui
                            .selectable_label(active, RichText::new(name).size(11.5))
                            .clicked()
                        {
                            actions.push(StudioAction::SelectTheme(id.clone()));
                        }
                    });
                }
            });
        });
    });

    ui.add_space(8.0);

    // Keymap migration presets
    ui.label(
        RichText::new(loc.pick(
            "快捷键迁移方案（从常用软件无缝切换）",
            "Keymap Migration Preset",
        ))
        .strong()
        .size(12.5),
    );
    ui.add_space(4.0);
    ui.columns(2, |cols| {
        for (idx, &preset) in KeymapPreset::ALL.iter().enumerate() {
            let ui = &mut cols[idx % 2];
            let active = vm.keymap_preset == preset;
            let frame = Frame::new()
                .fill(if active { p.accent_fill } else { p.control_bg })
                .stroke(Stroke::new(
                    if active { 1.5 } else { 1.0 },
                    if active { p.accent } else { p.border_control },
                ))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(8));
            let resp = frame
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(i18n::keymap_preset_label(loc, preset))
                                .strong()
                                .size(12.0)
                                .color(if active { p.accent } else { p.text_primary }),
                        );
                        if active {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(RichText::new("✓").strong().color(p.accent));
                                },
                            );
                        }
                    });
                    let desc = match preset {
                        KeymapPreset::Sai2 => loc.pick(
                            "画笔 B · 橡皮 E · 吸管 I · 撤销 Ctrl+Z",
                            "Pen B · Eraser E · Eyedropper I · Undo Ctrl+Z",
                        ),
                        KeymapPreset::Csp => loc.pick(
                            "画笔 B · 橡皮 E · 清空 Del · 沉浸 Tab",
                            "Pen B · Eraser E · Clear Del · Tab Hide UI",
                        ),
                        KeymapPreset::Photoshop => loc.pick(
                            "画笔 B · 橡皮 E · 吸管 I · 变换 Ctrl+T",
                            "Pen B · Eraser E · Eyedropper I · Free Transform Ctrl+T",
                        ),
                        KeymapPreset::SaierDefault => loc.pick(
                            "云绘原生双平台统一快捷键（推荐）",
                            "Saier Native Cross-Platform Defaults",
                        ),
                    };
                    ui.label(RichText::new(desc).size(10.5).color(p.text_muted));
                })
                .response
                .interact(Sense::click());
            if resp.clicked() {
                actions.push(StudioAction::SetKeymapPreset(preset));
            }
            ui.add_space(4.0);
        }
    });

    ui.add_space(6.0);

    // Workspace layout presets (live preview behind modal!)
    ui.label(
        RichText::new(loc.pick(
            "工作区布局预设（点击可实时预览背后面板变化）",
            "Workspace Layout Preset (Live Preview)",
        ))
        .strong()
        .size(12.5),
    );
    ui.add_space(4.0);
    ui.columns(2, |cols| {
        for (idx, preset) in [
            WorkspacePreset::Sai2DualLeft,
            WorkspacePreset::Sai2Classic,
            WorkspacePreset::CspDualLeft,
            WorkspacePreset::LeftHanded,
            WorkspacePreset::MinimalFocus,
        ]
        .into_iter()
        .enumerate()
        {
            let ui = &mut cols[idx % 2];
            let active = vm.workspace_layout.preset == preset;
            let (title, sub) = workspace_preset_label(loc, preset);
            let frame = Frame::new()
                .fill(if active { p.accent_fill } else { p.control_bg })
                .stroke(Stroke::new(
                    if active { 1.5 } else { 1.0 },
                    if active { p.accent } else { p.border_control },
                ))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(8));
            let resp = frame
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(RichText::new(title).strong().size(12.0).color(if active {
                        p.accent
                    } else {
                        p.text_primary
                    }));
                    ui.label(RichText::new(sub).size(10.5).color(p.text_muted));
                })
                .response
                .interact(Sense::click());
            if resp.clicked() {
                actions.push(StudioAction::SetWorkspacePreset(preset));
            }
            ui.add_space(4.0);
        }
    });
}

fn render_onboarding_step_tablet(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;

    ui.columns(2, |cols| {
        // Left: Global pressure curve + stylus buttons
        cols[0].group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(loc.pick("全局压感曲线", "Global Pressure Curve"))
                    .strong()
                    .size(12.0),
            );
            ui.add_space(4.0);

            // Compact curve plot
            let plot_size = Vec2::new(ui.available_width().clamp(140.0, 260.0), 108.0);
            let (plot_rect, _) = ui.allocate_exact_size(plot_size, Sense::hover());
            let painter = ui.painter_at(plot_rect);
            painter.rect_filled(plot_rect, CornerRadius::same(6), p.well_bg);
            painter.rect_stroke(
                plot_rect,
                CornerRadius::same(6),
                stroke_subtle(p, ui.ctx().pixels_per_point()),
                egui::StrokeKind::Inside,
            );
            for step in 1..4 {
                let t = step as f32 * 0.25;
                let gx = plot_rect.min.x + t * plot_rect.width();
                let gy = plot_rect.min.y + t * plot_rect.height();
                painter.line_segment(
                    [
                        Pos2::new(gx, plot_rect.min.y),
                        Pos2::new(gx, plot_rect.max.y),
                    ],
                    Stroke::new(0.5, p.border_subtle),
                );
                painter.line_segment(
                    [
                        Pos2::new(plot_rect.min.x, gy),
                        Pos2::new(plot_rect.max.x, gy),
                    ],
                    Stroke::new(0.5, p.border_subtle),
                );
            }
            let lut = vm.global_pressure_curve.build_lut();
            let pts: Vec<Pos2> = lut
                .iter()
                .enumerate()
                .map(|(i, &y)| {
                    let nx = i as f32 / (lut.len().saturating_sub(1).max(1) as f32);
                    Pos2::new(
                        plot_rect.min.x + nx * plot_rect.width(),
                        plot_rect.max.y - y.clamp(0.0, 1.0) * plot_rect.height(),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(pts, Stroke::new(2.0, p.accent)));

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                for (preset, label) in [
                    (PressureCurvePreset::Linear, loc.pick("线性", "Linear")),
                    (PressureCurvePreset::Soft, loc.pick("轻手", "Soft")),
                    (PressureCurvePreset::Firm, loc.pick("重手", "Firm")),
                    (PressureCurvePreset::FineInk, loc.pick("勾线 S", "Fine S")),
                ] {
                    let target = GlobalPressureCurve::from_preset(preset);
                    let active = vm.global_pressure_curve == target;
                    if ui
                        .selectable_label(active, RichText::new(label).size(11.0))
                        .clicked()
                    {
                        actions.push(StudioAction::ApplyPressureCurvePreset(preset));
                    }
                }
            });

            ui.add_space(6.0);
            ui.label(
                RichText::new(loc.pick("数位笔侧键映射", "Stylus Side Buttons"))
                    .strong()
                    .size(11.5),
            );
            for (btn_idx, label, current) in [
                (1u8, loc.pick("笔侧键 1", "Button 1"), vm.pen_button_1),
                (2u8, loc.pick("笔侧键 2", "Button 2"), vm.pen_button_2),
            ] {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).size(11.0).color(p.text_muted));
                    studio_combo(
                        ui,
                        p,
                        egui::ComboBox::from_id_salt(format!("onboard_pen_btn_{btn_idx}"))
                            .width((ui.available_width() - 4.0).max(96.0))
                            .selected_text(
                                RichText::new(pen_button_action_label(loc, current)).size(11.0),
                            ),
                        |ui| {
                            for &opt in &PenButtonAction::ALL {
                                if ui
                                    .selectable_label(
                                        current == opt,
                                        pen_button_action_label(loc, opt),
                                    )
                                    .clicked()
                                {
                                    actions.push(StudioAction::SetPenButtonAction {
                                        button: btn_idx,
                                        action: opt,
                                    });
                                }
                            }
                        },
                    );
                });
            }
        });

        // Right: Essential canvas gestures & active shortcuts
        cols[1].group(|ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(loc.pick("核心画布手势与快捷键", "Essential Gestures & Shortcuts"))
                    .strong()
                    .size(12.0),
            );
            ui.add_space(4.0);
            let rows = [
                (
                    loc.pick("平移画布", "Pan Canvas"),
                    loc.pick("Space + 拖拽 / 中键", "Space + Drag / Middle"),
                ),
                (
                    loc.pick("缩放画布", "Zoom Canvas"),
                    loc.pick("滚轮 / Ctrl+Space 拖拽", "Wheel / Ctrl+Space Drag"),
                ),
                (
                    loc.pick("旋转画布", "Rotate Canvas"),
                    loc.pick("Alt + Space + 拖拽", "Alt + Space + Drag"),
                ),
                (
                    loc.pick("快速吸管取色", "Quick Eyedropper"),
                    loc.pick("Alt + 点击 / 右键", "Alt + Click / Right Click"),
                ),
                (
                    loc.pick("拖拽调节笔径", "Drag Brush Size"),
                    loc.pick("Ctrl + Alt + 左右拖拽", "Ctrl + Alt + Drag"),
                ),
                (
                    loc.pick("绘制直线", "Straight Line"),
                    loc.pick("Shift + 点击", "Shift + Click"),
                ),
            ];
            for (desc, chord) in rows {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(desc).size(11.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(chord).monospace().size(10.5).color(p.accent));
                    });
                });
            }
            ui.separator();
            let shortcut_rows = [
                (
                    loc.pick("画笔 / 橡皮", "Pen / Eraser"),
                    format!(
                        "{} / {}",
                        vm.shortcut_for(KeyCommand::ToolPen),
                        vm.shortcut_for(KeyCommand::ToolEraser)
                    ),
                ),
                (
                    loc.pick("撤销 / 重做", "Undo / Redo"),
                    format!(
                        "{} / {}",
                        vm.shortcut_for(KeyCommand::Undo),
                        vm.shortcut_for(KeyCommand::Redo)
                    ),
                ),
                (
                    loc.pick("纯画布沉浸", "Immersive"),
                    vm.shortcut_for(KeyCommand::ToggleImmersive),
                ),
            ];
            for (desc, chord) in shortcut_rows {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(desc).size(11.0).color(p.text_muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(chord)
                                .monospace()
                                .size(10.5)
                                .color(p.text_primary),
                        );
                    });
                });
            }
        });
    });
}

fn render_onboarding_step_start(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;

    ui.label(
        RichText::new(loc.pick("选择一张预设画布立即开画", "Pick a Canvas Preset to Start"))
            .strong()
            .size(12.5),
    );
    ui.add_space(4.0);
    ui.columns(2, |cols| {
        for (idx, &(w, h, zh, en)) in CANVAS_PRESETS.iter().enumerate() {
            let ui = &mut cols[idx % 2];
            let frame = Frame::new()
                .fill(p.control_bg)
                .stroke(Stroke::new(1.0, p.border_control))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10));
            let resp = frame
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        // Mini aspect-ratio box
                        let box_area = 28.0_f32;
                        let (rw, rh) = if w >= h {
                            (box_area, (box_area * (h as f32) / (w as f32)).max(10.0))
                        } else {
                            ((box_area * (w as f32) / (h as f32)).max(10.0), box_area)
                        };
                        let (slot, _) =
                            ui.allocate_exact_size(Vec2::splat(box_area), Sense::hover());
                        let preview_rect = Rect::from_center_size(slot.center(), Vec2::new(rw, rh));
                        ui.painter().rect_filled(
                            preview_rect,
                            CornerRadius::same(2),
                            Color32::from_rgb(248, 247, 243),
                        );
                        ui.painter().rect_stroke(
                            preview_rect,
                            CornerRadius::same(2),
                            Stroke::new(1.0, p.accent),
                            egui::StrokeKind::Inside,
                        );
                        ui.vertical(|ui| {
                            ui.label(RichText::new(loc.pick(zh, en)).strong().size(12.0));
                            ui.label(
                                RichText::new(format!("{w} × {h} px"))
                                    .monospace()
                                    .size(10.5)
                                    .color(p.text_muted),
                            );
                        });
                    });
                })
                .response
                .interact(Sense::click());
            if resp.clicked() {
                actions.push(StudioAction::StartNewArtworkFromWelcome {
                    width: w,
                    height: h,
                });
            }
            ui.add_space(4.0);
        }
    });

    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(
                RichText::new(loc.pick(
                    "打开已有画稿 (.saier / .psd / .sai2)...",
                    "Open Existing Artwork (.saier / .psd / .sai2)...",
                ))
                .size(12.0),
            )
            .clicked()
        {
            if let Some(path) = pick_open_file(
                loc.pick("打开画稿", "Open Artwork"),
                &["saier", "psd", "sai2"],
            ) {
                actions.push(StudioAction::OpenRecentArtwork(path));
            }
        }
        if !vm.recent_artworks.is_empty()
            && ui
                .button(
                    RichText::new(loc.pick("浏览最近画稿画廊", "Browse Recent Artworks"))
                        .size(12.0),
                )
                .clicked()
        {
            actions.push(StudioAction::CompleteOnboarding);
            actions.push(StudioAction::OpenWelcomeHub);
        }
    });

    ui.add_space(8.0);
    let mut show_welcome = vm.show_welcome_on_startup;
    if toggle_switch(
        ui,
        p,
        &mut show_welcome,
        RichText::new(loc.pick(
            "下次启动时显示「欢迎与最近画稿」窗口",
            "Show Welcome & Recent Artworks on next launch",
        ))
        .size(11.5),
    )
    .changed()
    {
        actions.push(StudioAction::SetShowWelcomeOnStartup(show_welcome));
    }
}

/// Welcome & Recent Artworks Hub (`ActivePopover::Welcome`).
pub(crate) fn render_welcome_modal(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    render_modal_scrim(ctx, p, "saier_welcome_scrim", actions);

    let loc = vm.locale;
    let screen = ctx.content_rect();
    let modal_w = (screen.width() - 48.0).clamp(520.0, 840.0);
    let modal_max_h = clamp_modal_height(screen.height(), 56.0, 360.0, 620.0);

    Area::new(Id::unique("saier_welcome_modal"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            modal_card_frame_padded(p, (18, 14)).show(ui, |ui| {
                ui.set_width(modal_w);
                ui.set_max_height(modal_max_h);

                // Header
                ui.horizontal(|ui| {
                    if let Some(logo) = &state.brand_logo {
                        ui.add(egui::Image::new(logo).fit_to_exact_size(Vec2::splat(34.0)));
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                title_text(
                                    ui.ctx(),
                                    format!("{} · Saier Studio", loc.app_name()),
                                    15.5,
                                )
                                .color(p.text_primary),
                            );
                            ui.label(
                                RichText::new(format!("v{}", saier_studio::app_version()))
                                    .monospace()
                                    .size(10.5)
                                    .color(p.accent),
                            );
                        });
                        render_brand_stripe(ui, 110.0);
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if studio_icon_button(
                            ui,
                            p,
                            ButtonVariant::Ghost,
                            ButtonSize::Standard,
                            GlyphKind::Close,
                            loc.pick("关闭", "Close"),
                        )
                        .clicked()
                        {
                            actions.push(StudioAction::ClosePopovers);
                        }
                        if studio_button(
                            ui,
                            p,
                            ButtonVariant::Secondary,
                            ButtonSize::Standard,
                            loc.pick("快捷键", "Shortcuts"),
                        )
                        .clicked()
                        {
                            actions.push(StudioAction::TogglePopover(ActivePopover::Shortcuts));
                        }
                        if studio_button(
                            ui,
                            p,
                            ButtonVariant::Secondary,
                            ButtonSize::Standard,
                            loc.pick("新手引导", "Onboarding"),
                        )
                        .clicked()
                        {
                            actions.push(StudioAction::ReopenOnboarding);
                        }
                    });
                });

                // Keep the header and footer outside the scrollable content.
                let content_h = (ui.available_height() - (DIALOG_BUTTON_HEIGHT + 20.0)).max(0.0);
                ScrollArea::vertical()
                    .id_salt("welcome_content")
                    .min_scrolled_height(0.0)
                    .max_height(content_h)
                    .show(ui, |ui| {
                        let recovery_top = ui.cursor().top();
                        if vm.autosave_available || !vm.recovery_items.is_empty() {
                            ui.add_space(6.0);
                            Frame::new()
                                .fill(p.accent_fill)
                                .stroke(Stroke::new(1.0, p.accent))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(modal_w - 20.0);
                                    crate::ui_egui::render_recovery_items(ui, p, vm, actions);
                                });
                        }
                        let recovery_height = ui.cursor().top() - recovery_top;
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);

                        // Body (responsive 2-column vs stacked)
                        let body_h = (content_h - recovery_height - 24.0).max(0.0);
                        if modal_w >= 650.0 {
                            let left_w = 216.0_f32;
                            let right_w = (modal_w - left_w - 20.0).max(240.0);
                            ui.horizontal_top(|ui| {
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, body_h),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        render_welcome_quick_start(ui, p, vm, actions, left_w);
                                    },
                                );
                                ui.separator();
                                ui.allocate_ui_with_layout(
                                    Vec2::new(right_w, body_h),
                                    egui::Layout::top_down(egui::Align::LEFT),
                                    |ui| {
                                        render_welcome_recent_gallery(
                                            ui, p, vm, state, actions, right_w, body_h,
                                        );
                                    },
                                );
                            });
                        } else {
                            render_welcome_quick_start(ui, p, vm, actions, modal_w - 16.0);
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);
                            render_welcome_recent_gallery(
                                ui,
                                p,
                                vm,
                                state,
                                actions,
                                modal_w - 16.0,
                                260.0,
                            );
                        }
                    });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);

                // Footer
                ui.horizontal(|ui| {
                    let mut show_on_startup = vm.show_welcome_on_startup;
                    if toggle_switch(
                        ui,
                        p,
                        &mut show_on_startup,
                        RichText::new(loc.pick("启动时显示此窗口", "Show on startup")).size(11.5),
                    )
                    .changed()
                    {
                        actions.push(StudioAction::SetShowWelcomeOnStartup(show_on_startup));
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if dialog_button(
                            ui,
                            p,
                            DialogButtonKind::Secondary,
                            loc.pick("继续当前画布", "Continue Current Canvas"),
                            120.0,
                        )
                        .clicked()
                        {
                            actions.push(StudioAction::ClosePopovers);
                        }
                    });
                });
            });
        });
}

fn render_welcome_quick_start(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
    width: f32,
) {
    let loc = vm.locale;
    ui.allocate_ui_with_layout(
        Vec2::new(width, 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(
                title_text(ui.ctx(), loc.pick("快速开始", "Quick Start"), 13.0)
                    .color(p.text_primary),
            );
        },
    );
    ui.add_space(6.0);

    let new_btn = StudioButton::new(
        p,
        ButtonVariant::Primary,
        ButtonSize::Dialog,
        loc.pick("新建默认画布 (1024×1024)", "New Canvas (1024×1024)"),
    )
    .glyph(GlyphKind::Icon(IconKind::Plus))
    .min_width(width);
    if ui.add(new_btn).clicked() {
        actions.push(StudioAction::StartNewArtworkFromWelcome {
            width: 1024,
            height: 1024,
        });
    }

    ui.add_space(12.0);
    ui.label(
        RichText::new(loc.pick("常用画布尺寸", "Canvas Presets"))
            .size(11.0)
            .color(p.text_muted),
    );
    ui.add_space(6.0);
    let cell_w = ((width - 6.0) * 0.5).max(80.0);
    egui::Grid::new("welcome_canvas_presets_grid")
        .num_columns(2)
        .min_col_width(cell_w)
        .max_col_width(cell_w)
        .spacing(Vec2::new(6.0, 6.0))
        .show(ui, |ui| {
            for (idx, &(w, h, zh, en)) in CANVAS_PRESETS.iter().enumerate() {
                if preset_tile_button(
                    ui,
                    p,
                    loc.pick(zh, en),
                    &format!("{w}×{h}"),
                    (w as f32, h as f32),
                    cell_w,
                )
                .clicked()
                {
                    actions.push(StudioAction::StartNewArtworkFromWelcome {
                        width: w,
                        height: h,
                    });
                }
                if idx % 2 == 1 {
                    ui.end_row();
                }
            }
        });

    ui.add_space(12.0);
    ui.label(
        RichText::new(loc.pick("常用制品模板", "Print & Merch Templates"))
            .size(11.0)
            .color(p.text_muted),
    );
    ui.add_space(6.0);
    let quick_ids = [
        "badge_58_circle",
        "book_b5_color_page",
        "acrylic_standee_15cm",
        "paper_polaroid",
    ];
    egui::Grid::new("welcome_print_presets_grid")
        .num_columns(2)
        .min_col_width(cell_w)
        .max_col_width(cell_w)
        .spacing(Vec2::new(6.0, 6.0))
        .show(ui, |ui| {
            let presets = builtin_print_templates();
            for (idx, target_id) in quick_ids.iter().enumerate() {
                if let Some(preset) = presets.iter().find(|item| item.spec.id == *target_id) {
                    let label = loc.pick(&preset.spec.name_zh, &preset.spec.name_en);
                    if preset_tile_button(
                        ui,
                        p,
                        label,
                        &format!(
                            "{:.0} DPI · {}×{}",
                            preset.spec.dpi,
                            preset.recommended_width_px,
                            preset.recommended_height_px
                        ),
                        (
                            preset.recommended_width_px as f32,
                            preset.recommended_height_px as f32,
                        ),
                        cell_w,
                    )
                    .clicked()
                    {
                        actions.push(StudioAction::NewDocumentTabWithTemplate {
                            width: preset.recommended_width_px,
                            height: preset.recommended_height_px,
                            dpi: Some(preset.spec.dpi),
                            transparent_bg: preset.spec.transparent_background,
                            print_template: Some(preset.spec.clone()),
                            enable_soft_proof: preset.spec.recommended_soft_proof != "off",
                            title: Some(label.to_owned()),
                        });
                        actions.push(StudioAction::ClosePopovers);
                    }
                }
                if idx % 2 == 1 {
                    ui.end_row();
                }
            }
        });

    ui.add_space(12.0);
    ui.label(
        RichText::new(loc.pick("打开与导入", "Open & Import"))
            .size(11.0)
            .color(p.text_muted),
    );
    ui.add_space(6.0);

    for (idx, (label, hint, exts, is_image)) in [
        (
            loc.pick("打开工程…", "Open Project…"),
            ".saier",
            &["saier"][..],
            false,
        ),
        (
            loc.pick("导入 Adobe PSD…", "Import PSD…"),
            ".psd",
            &["psd"][..],
            false,
        ),
        (
            loc.pick("导入图片为图层…", "Import Image as Layer…"),
            "PNG · JPG · WebP",
            &["png", "jpg", "jpeg", "webp", "bmp"][..],
            true,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        if idx > 0 {
            ui.add_space(4.0);
        }
        if action_row_button(ui, p, label, Some(hint), width).clicked() {
            if let Some(path) = pick_open_file(label, exts) {
                if is_image {
                    actions.push(StudioAction::ImportImageAsLayer(path));
                    actions.push(StudioAction::ClosePopovers);
                } else {
                    actions.push(StudioAction::OpenRecentArtwork(path));
                }
            }
        }
    }

    ui.add_space(12.0);
    let (ws_title, _) = workspace_preset_label(loc, vm.workspace_layout.preset);
    Frame::new()
        .fill(p.subtle_bg)
        .stroke(Stroke::new(1.0, p.border_subtle))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_min_width((width - 18.0).max(80.0));
            ui.label(
                RichText::new(format!(
                    "{}: {}",
                    loc.pick("快捷键", "Keymap"),
                    i18n::keymap_preset_label(loc, vm.keymap_preset)
                ))
                .size(10.5)
                .color(p.text_muted),
            );
            ui.label(
                RichText::new(format!("{}: {}", loc.pick("布局", "Layout"), ws_title))
                    .size(10.5)
                    .color(p.text_muted),
            );
        });
}

fn render_welcome_recent_gallery(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
    width: f32,
    height: f32,
) {
    let loc = vm.locale;
    let total = vm.recent_artworks.len();
    let has_missing = vm.recent_artworks.iter().any(|e| !e.exists);
    let has_unpinned = vm.recent_artworks.iter().any(|e| !e.pinned);
    // Reserve the scrollbar width consistently across header, search box, and card grid.
    let content_w = (width - 8.0).max(200.0);

    // Header row (fixed 28px height to align with the left column heading)
    ui.allocate_ui_with_layout(
        Vec2::new(content_w, 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(
                title_text(ui.ctx(), loc.pick("最近画稿", "Recent Artworks"), 13.0)
                    .color(p.text_primary),
            );
            ui.label(
                RichText::new(format!("({total})"))
                    .size(11.0)
                    .color(p.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if has_unpinned
                    && studio_button(
                        ui,
                        p,
                        ButtonVariant::Danger,
                        ButtonSize::Standard,
                        loc.pick("清空未置顶", "Clear Unpinned"),
                    )
                    .clicked()
                {
                    actions.push(StudioAction::ClearRecentArtworks);
                }
                if has_missing
                    && studio_button(
                        ui,
                        p,
                        ButtonVariant::Secondary,
                        ButtonSize::Standard,
                        loc.pick("清理失效", "Prune Missing"),
                    )
                    .clicked()
                {
                    actions.push(StudioAction::PruneMissingRecentArtworks);
                }
            });
        },
    );

    if !vm.recent_artworks.is_empty() {
        ui.add_space(6.0);
        studio_search_field(
            ui,
            p,
            &mut state.welcome_search,
            loc.pick("搜索画稿标题或路径…", "Filter artworks by title or path…"),
            content_w,
            "welcome_search",
        );
    }

    ui.add_space(8.0);

    let q = state.welcome_search.trim().to_ascii_lowercase();
    let filtered: Vec<&RecentArtworkView> = vm
        .recent_artworks
        .iter()
        .filter(|entry| {
            q.is_empty()
                || entry.title.to_ascii_lowercase().contains(&q)
                || entry.path.to_ascii_lowercase().contains(&q)
        })
        .collect();

    if filtered.is_empty() {
        Frame::new()
            .fill(p.subtle_bg)
            .stroke(Stroke::new(1.0, p.border_subtle))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(18))
            .show(ui, |ui| {
                ui.set_min_width((content_w - 38.0).max(120.0));
                ui.vertical_centered(|ui| {
                    ui.add_space(16.0);
                    let empty_title = if total == 0 {
                        loc.pick("暂无最近画稿记录", "No Recent Artworks Yet")
                    } else {
                        loc.pick("没有匹配的画稿", "No Matching Artworks")
                    };
                    let empty_sub = if total == 0 {
                        loc.pick(
                            "保存 .saier 工程或导入 .psd / .sai2 后会自动生成带缩略图的最近画稿卡片。\n你也可以直接把 .saier / .psd / .sai2 / 图片拖放到窗口中打开。",
                            "Saved .saier projects and imported .psd / .sai2 files appear here with preview thumbnails.\nYou can also drag & drop .saier, .psd, .sai2, or image files directly into the window.",
                        )
                    } else {
                        loc.pick(
                            "尝试清空或修改搜索关键词。",
                            "Try clearing or changing your filter query.",
                        )
                    };
                    ui.label(title_text(ui.ctx(), empty_title, 13.0).color(p.text_primary));
                    ui.add_space(4.0);
                    ui.label(RichText::new(empty_sub).size(11.0).color(p.text_muted));
                    ui.add_space(16.0);
                });
            });
        return;
    }

    let now_secs = current_unix_secs();
    let scroll_h = (height - 72.0).max(160.0);
    let cols = if content_w >= 2.0 * 240.0 + 8.0 { 2 } else { 1 };
    let card_w = ((content_w - ((cols - 1) as f32 * 8.0)) / (cols as f32)).max(180.0);

    ScrollArea::vertical()
        .id_salt("welcome_recent_gallery_scroll")
        .max_height(scroll_h)
        .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
        .show(ui, |ui| {
            egui::Grid::new("welcome_recent_grid")
                .num_columns(cols)
                .min_col_width(card_w)
                .max_col_width(card_w)
                .spacing(Vec2::new(8.0, 8.0))
                .show(ui, |ui| {
                    for (idx, entry) in filtered.iter().enumerate() {
                        render_recent_artwork_card(
                            ui,
                            p,
                            loc,
                            entry,
                            state,
                            now_secs,
                            card_w,
                            cols == 1,
                            actions,
                        );
                        if cols == 1 || (idx + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
        });
}

fn pick_relocate_artwork_path(entry: &RecentArtworkView, loc: Locale) -> Option<PathBuf> {
    let ext = std::path::Path::new(&entry.path)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let prompt = loc.pick("重新定位画稿", "Relocate Artwork");
    match ext.as_deref() {
        Some(e) => pick_open_file(prompt, &[e]),
        None => pick_open_file(prompt, &["saier", "psd", "sai2"]),
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_recent_thumbnail(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    loc: Locale,
    entry: &RecentArtworkView,
    state: &UiRuntimeState,
    size: Vec2,
    hover_tip: &str,
    actions: &mut Vec<StudioAction>,
) -> egui::Response {
    let (thumb_rect, thumb_resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter_at(thumb_rect);
    painter.rect_filled(thumb_rect, CornerRadius::same(6), p.well_bg);

    if let Some(tex) = state.recent_artwork_thumbs.get(&entry.thumbnail_key) {
        let tex_size = tex.resolution_vec2();
        let aspect = if tex_size.y > 0.0 {
            tex_size.x / tex_size.y
        } else {
            1.0
        };
        let inner = thumb_rect.shrink(4.0);
        let (dw, dh) = if inner.width() / inner.height().max(1.0) > aspect {
            (inner.height() * aspect, inner.height())
        } else {
            (inner.width(), inner.width() / aspect.max(0.01))
        };
        let draw_rect = Rect::from_center_size(inner.center(), Vec2::new(dw, dh));
        painter.image(
            tex.id(),
            draw_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            if entry.exists {
                Color32::WHITE
            } else {
                Color32::from_white_alpha(115)
            },
        );
    } else if !entry.exists {
        let glyph_rect = Rect::from_center_size(thumb_rect.center(), Vec2::splat(20.0));
        paint_glyph(&painter, glyph_rect, GlyphKind::Warning, p.text_muted);
    } else {
        painter.text(
            thumb_rect.center(),
            Align2::CENTER_CENTER,
            &entry.format_badge,
            egui::FontId::monospace(14.0),
            p.text_muted,
        );
    }

    if thumb_resp.hovered() {
        painter.rect_stroke(
            thumb_rect,
            CornerRadius::same(6),
            Stroke::new(
                snap_stroke_width(1.5, ui.pixels_per_point()),
                if entry.exists { p.accent } else { p.danger },
            ),
            egui::StrokeKind::Inside,
        );
    }
    if !entry.exists {
        let badge_text = loc.pick("文件缺失", "Missing");
        let galley = painter.layout_no_wrap(
            badge_text.to_owned(),
            egui::FontId::proportional(10.5),
            p.on_accent,
        );
        let badge_size = galley.size() + Vec2::new(12.0, 4.0);
        let badge_rect = Rect::from_min_size(
            Pos2::new(thumb_rect.min.x + 6.0, thumb_rect.min.y + 6.0),
            badge_size,
        );
        painter.rect_filled(badge_rect, CornerRadius::same(4), p.danger);
        painter.galley(
            Pos2::new(badge_rect.min.x + 6.0, badge_rect.min.y + 2.0),
            galley,
            p.on_accent,
        );
    }
    if thumb_resp.clicked() {
        if entry.exists {
            actions.push(StudioAction::OpenRecentArtwork(PathBuf::from(&entry.path)));
        } else if let Some(new_path) = pick_relocate_artwork_path(entry, loc) {
            actions.push(StudioAction::RelocateRecentArtwork {
                old_path: entry.path.clone(),
                new_path,
            });
        }
    }
    thumb_resp.on_hover_text(hover_tip)
}

#[allow(clippy::too_many_arguments)]
fn render_recent_card_details(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    loc: Locale,
    entry: &RecentArtworkView,
    now_secs: u64,
    hover_tip: &str,
    actions: &mut Vec<StudioAction>,
) {
    let title_resp = ui.add(
        egui::Label::new(
            title_text(ui.ctx(), &entry.title, 12.0).color(if entry.exists {
                p.text_primary
            } else {
                p.text_muted
            }),
        )
        .truncate(),
    );
    let _ = title_resp.on_hover_text(hover_tip);

    let mut meta_parts = Vec::new();
    if entry.width > 0 && entry.height > 0 {
        meta_parts.push(format!("{}×{}", entry.width, entry.height));
    }
    let rel = format_relative_time(now_secs, entry.last_opened_unix_secs, loc);
    if !rel.is_empty() {
        meta_parts.push(rel);
    }
    meta_parts.push(entry.format_badge.clone());
    ui.add(
        egui::Label::new(
            RichText::new(meta_parts.join(" · "))
                .size(10.5)
                .color(p.text_muted),
        )
        .truncate(),
    );

    if !entry.exists && !entry.parent_dir.is_empty() {
        let dir_resp = ui.add(
            egui::Label::new(
                RichText::new(&entry.parent_dir)
                    .size(10.0)
                    .color(p.text_muted),
            )
            .truncate(),
        );
        let _ = dir_resp.on_hover_text(&entry.path);
    }

    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let pin_tip = if entry.pinned {
            loc.pick("取消置顶", "Unpin artwork")
        } else {
            loc.pick("置顶画稿", "Pin artwork")
        };
        let pin_btn = StudioButton::icon(
            p,
            ButtonVariant::Ghost,
            ButtonSize::Compact,
            GlyphKind::Star {
                filled: entry.pinned,
            },
        )
        .selected(entry.pinned);
        if entry.exists {
            if studio_button(
                ui,
                p,
                ButtonVariant::Secondary,
                ButtonSize::Compact,
                loc.pick("打开", "Open"),
            )
            .clicked()
            {
                actions.push(StudioAction::OpenRecentArtwork(PathBuf::from(&entry.path)));
            }
            if ui.add(pin_btn).on_hover_text(pin_tip).clicked() {
                actions.push(StudioAction::TogglePinRecentArtwork(entry.path.clone()));
            }
            if studio_button(
                ui,
                p,
                ButtonVariant::Ghost,
                ButtonSize::Compact,
                loc.pick("定位", "Reveal"),
            )
            .on_hover_text(loc.pick("在文件夹中显示", "Reveal in File Manager"))
            .clicked()
            {
                actions.push(StudioAction::RevealRecentArtwork(PathBuf::from(
                    &entry.path,
                )));
            }
        } else {
            if studio_button(
                ui,
                p,
                ButtonVariant::Primary,
                ButtonSize::Compact,
                loc.pick("重新定位…", "Relocate…"),
            )
            .on_hover_text(loc.pick(
                "选择已移动的新文件路径以修复此记录",
                "Select the moved file to repair this entry",
            ))
            .clicked()
            {
                if let Some(new_path) = pick_relocate_artwork_path(entry, loc) {
                    actions.push(StudioAction::RelocateRecentArtwork {
                        old_path: entry.path.clone(),
                        new_path,
                    });
                }
            }
            if ui
                .add_enabled(
                    entry.parent_exists,
                    StudioButton::new(
                        p,
                        ButtonVariant::Subtle,
                        ButtonSize::Compact,
                        loc.pick("打开目录", "Open Folder"),
                    ),
                )
                .on_hover_text(&entry.parent_dir)
                .clicked()
            {
                actions.push(StudioAction::RevealRecentArtwork(PathBuf::from(
                    &entry.path,
                )));
            }
            if ui.add(pin_btn).on_hover_text(pin_tip).clicked() {
                actions.push(StudioAction::TogglePinRecentArtwork(entry.path.clone()));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if studio_icon_button(
                ui,
                p,
                ButtonVariant::Ghost,
                ButtonSize::Compact,
                GlyphKind::Close,
                loc.pick("从最近列表移除", "Remove from recent"),
            )
            .clicked()
            {
                actions.push(StudioAction::RemoveRecentArtwork(entry.path.clone()));
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_recent_artwork_card(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    loc: Locale,
    entry: &RecentArtworkView,
    state: &UiRuntimeState,
    now_secs: u64,
    card_w: f32,
    single_column: bool,
    actions: &mut Vec<StudioAction>,
) {
    let hover_tip = if entry.exists {
        entry.path.clone()
    } else {
        format!(
            "{}\n{}",
            loc.pick("文件未找到或已移动", "File not found or moved"),
            entry.path
        )
    };
    let ppp = ui.pixels_per_point();
    let card_id = ui.make_persistent_id(("recent_card", &entry.path));
    let prev_hovered = ui.data(|d| d.get_temp::<bool>(card_id)).unwrap_or(false);
    let border_color = if entry.pinned {
        p.accent
    } else if prev_hovered {
        p.border_control_hover
    } else {
        p.border_subtle
    };

    // Wrap the Frame inside `ui.vertical` because `egui::Grid` cells lay out left-to-right.
    let inner_resp = ui.vertical(|ui| {
        ui.set_width(card_w);
        Frame::new()
            .fill(p.control_bg)
            .stroke(Stroke::new(snap_stroke_width(1.0, ppp), border_color))
            .shadow(p.control_shadow)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                let inner_w = (card_w - 18.0).max(120.0);
                ui.set_width(inner_w);
                if single_column {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let thumb_size = Vec2::new(96.0, 72.0);
                        let _ = paint_recent_thumbnail(
                            ui, p, loc, entry, state, thumb_size, &hover_tip, actions,
                        );
                        let right_w = (inner_w - thumb_size.x - 10.0).max(120.0);
                        ui.vertical(|ui| {
                            ui.set_width(right_w);
                            render_recent_card_details(
                                ui, p, loc, entry, now_secs, &hover_tip, actions,
                            );
                        });
                    });
                } else {
                    ui.vertical(|ui| {
                        ui.set_width(inner_w);
                        let _ = paint_recent_thumbnail(
                            ui,
                            p,
                            loc,
                            entry,
                            state,
                            Vec2::new(inner_w, 112.0),
                            &hover_tip,
                            actions,
                        );
                        ui.add_space(6.0);
                        render_recent_card_details(
                            ui, p, loc, entry, now_secs, &hover_tip, actions,
                        );
                    });
                }
            })
            .response
    });
    let hovered = ui.rect_contains_pointer(inner_resp.response.rect);
    ui.data_mut(|d| d.insert_temp(card_id, hovered));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entry(exists: bool, pinned: bool) -> RecentArtworkView {
        RecentArtworkView {
            path: r"C:\Users\me\Pictures\my_very_long_artwork_filename.saier".to_owned(),
            title: "my_very_long_artwork_filename".to_owned(),
            parent_dir: r"C:\Users\me\Pictures".to_owned(),
            parent_exists: true,
            format_badge: "SAIER".to_owned(),
            width: 1024,
            height: 1024,
            last_opened_unix_secs: current_unix_secs().saturating_sub(3600),
            pinned,
            exists,
            thumbnail_key: "sample_key".to_owned(),
        }
    }

    #[test]
    fn recent_artwork_card_stays_within_grid_column_width() {
        let ctx = egui::Context::default();
        let spec = ThemeSpec::saier_light();
        crate::ui_kit::apply_theme(&ctx, &spec);
        let p = ThemePalette::from_spec(&spec);
        let state = UiRuntimeState::default();

        for (card_w, single_col, exists, pinned) in [
            (280.0, false, true, false),
            (280.0, false, false, true),
            (520.0, true, true, false),
            (520.0, true, false, false),
        ] {
            let entry = sample_entry(exists, pinned);
            let mut actions = Vec::new();
            let mut card_w_measured = 0.0_f32;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        egui::Grid::new(("test_recent_grid", single_col, exists))
                            .num_columns(if single_col { 1 } else { 2 })
                            .min_col_width(card_w)
                            .max_col_width(card_w)
                            .spacing(Vec2::new(8.0, 8.0))
                            .show(ui, |ui| {
                                let inner = ui.scope(|ui| {
                                    render_recent_artwork_card(
                                        ui,
                                        &p,
                                        Locale::ZhCn,
                                        &entry,
                                        &state,
                                        current_unix_secs(),
                                        card_w,
                                        single_col,
                                        &mut actions,
                                    );
                                });
                                card_w_measured = inner.response.rect.width();
                                ui.end_row();
                            });
                    });
                },
            );
            out.textures_delta.clear();
            assert!(
                card_w_measured <= card_w + 1.0,
                "card overflowed column width: got {card_w_measured} > {card_w} (single_col={single_col}, exists={exists})"
            );
        }
    }
}
