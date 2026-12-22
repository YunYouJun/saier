#[cfg(not(target_os = "macos"))]
use egui::Ui;
use egui::{
    Align2, Area, CornerRadius, Frame, Id, Margin, Order, RichText, ScrollArea, Stroke, Vec2,
};

#[cfg(not(target_os = "macos"))]
use saier_scene::{AdjustmentSpec, ColorGamut, RenderingIntent, SoftProofProfile};
#[cfg(not(target_os = "macos"))]
use saier_studio::controller::ActiveTool;
use saier_studio::controller::{ActivePopover, StudioAction, StudioViewModel};
use saier_studio::i18n::{self, Locale};
use saier_studio::keymap::{KeyCommand, KeyCommandCategory, KeymapPreset, CANVAS_GESTURES};
#[cfg(not(target_os = "macos"))]
use saier_studio::native_dialog::{pick_open_file, pick_save_file};
use saier_studio::platform_ux::clamp_modal_height;
#[cfg(not(target_os = "macos"))]
use saier_studio::platform_ux::TopMenuMnemonic;
#[cfg(not(target_os = "macos"))]
use saier_studio::prefs::{SplitViewMode, StudioPanelId, WorkspacePreset};
#[cfg(not(target_os = "macos"))]
use saier_studio::rulers::{RulerMode, SymmetryMode};

use crate::ui_egui::{ThemePalette, UiRuntimeState};
use crate::ui_icons::IconKind;
use crate::ui_kit::{
    ghost_icon_button, modal_card_frame_padded, studio_icon_button, studio_search_field,
    title_text, ButtonSize, ButtonVariant, GlyphKind, StudioUiExt,
};

/// Ctx temp-data key carrying the theme's opaque `text_muted` for menu shortcut text.
#[cfg(not(target_os = "macos"))]
const MENU_MUTED_COLOR_KEY: &str = "saier_menu_text_muted";

#[cfg(not(target_os = "macos"))]
fn menu_cmd_button(ui: &mut Ui, label: &str, shortcut: &str, enabled: bool) -> bool {
    // Every row reserves the 16px leading check column so labels align (Win11 menu rhythm).
    menu_item(ui, false, label, shortcut, enabled)
}

/// Submenu label with the same blank 16px leading column as [`menu_item`] rows.
#[cfg(not(target_os = "macos"))]
fn menu_lead(label: RichText) -> (egui::Atom<'static>, RichText) {
    (egui::Atom::paint(Vec2::splat(16.0), |_, _| {}), label)
}

/// Shared menu row: fixed 16px leading check column, 12px label, and a right-aligned
/// 11.5px proportional muted shortcut.
#[cfg(not(target_os = "macos"))]
fn menu_item(ui: &mut Ui, checked: bool, label: &str, shortcut: &str, enabled: bool) -> bool {
    let muted = ui
        .ctx()
        .data(|d| d.get_temp::<egui::Color32>(Id::unique(MENU_MUTED_COLOR_KEY)))
        .unwrap_or_else(|| ui.visuals().weak_text_color());
    let check_column = egui::Atom::paint(Vec2::splat(16.0), move |ui, args| {
        if checked {
            crate::ui_kit::paint_glyph(
                ui.painter(),
                args.rect,
                crate::ui_kit::GlyphKind::Check,
                args.fallback_text_color,
            );
        }
    });
    let mut btn = egui::Button::new((check_column, RichText::new(label).size(12.0)));
    if !shortcut.is_empty() {
        btn = btn.shortcut_text(RichText::new(shortcut).size(11.5).color(muted));
    }
    let resp = ui.add_enabled(enabled, btn);
    if resp.clicked() {
        ui.close();
        true
    } else {
        false
    }
}

#[cfg(not(target_os = "macos"))]
fn menu_check_button(ui: &mut Ui, label: &str, checked: bool, shortcut: &str) -> bool {
    menu_item(ui, checked, label, shortcut, true)
}

/// Studio menu style: egui's [`egui::containers::menu::menu_style`] (borderless items) with
/// roomier 26px rows, ghost hover fill, and 5px item radius.
#[cfg(not(target_os = "macos"))]
fn studio_menu_style(ghost_hover: egui::Color32) -> impl Fn(&mut egui::Style) + Send + Sync {
    move |style: &mut egui::Style| {
        egui::containers::menu::menu_style(style);
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
        style.spacing.interact_size.y = 26.0;
        let w = &mut style.visuals.widgets;
        w.hovered.weak_bg_fill = ghost_hover;
        w.active.weak_bg_fill = ghost_hover;
        w.open.weak_bg_fill = ghost_hover;
        for state in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
            state.corner_radius = CornerRadius::same(5);
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn top_menu_button(
    ui: &mut Ui,
    label: &str,
    mnemonic: TopMenuMnemonic,
    show_mnemonics: bool,
    open_mnemonic: &mut Option<TopMenuMnemonic>,
    add_contents: impl FnOnce(&mut Ui),
) {
    let text = if show_mnemonics {
        format!("{label} ({})", mnemonic.key_char())
    } else {
        label.to_owned()
    };
    let resp = ui
        .push_id(mnemonic, |ui| {
            ui.menu_button(RichText::new(text).size(12.0), add_contents)
        })
        .inner;
    if *open_mnemonic == Some(mnemonic) {
        *open_mnemonic = None;
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&resp.response));
        ui.ctx().request_repaint();
    }
}

/// Renders the compact top application Menu Bar (`File / Edit / Image / Layer / Select / Filter / View / Window / Help`).
#[cfg(not(target_os = "macos"))]
pub(crate) fn render_menu_bar(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let sc = |cmd: KeyCommand| vm.shortcut_for(cmd);
    let show_mnemonics = state.show_menu_mnemonics;
    let mut open_mnemonic = state.open_menu_mnemonic;
    ui.ctx()
        .data_mut(|d| d.insert_temp(Id::unique(MENU_MUTED_COLOR_KEY), p.text_muted));

    let menu_config =
        egui::containers::menu::MenuConfig::new().style(studio_menu_style(p.ghost_hover));
    egui::MenuBar::new().config(menu_config).ui(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;

        // 1. File / 文件
        top_menu_button(
            ui,
            loc.pick("文件", "File"),
            TopMenuMnemonic::File,
            show_mnemonics,
            &mut open_mnemonic,
            |ui| {
                ui.set_min_width(240.0);
                if menu_cmd_button(
                    ui,
                    loc.pick("新建画布标签", "New Canvas Tab"),
                    &sc(KeyCommand::NewDocument),
                    true,
                ) {
                    actions.push(StudioAction::NewDocumentTab {
                        width: state.doc_edit_w,
                        height: state.doc_edit_h,
                    });
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("欢迎页与最近画稿...", "Welcome & Recent Artworks..."),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::OpenWelcomeHub);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("打开工程 (.saier)...", "Open Project (.saier)..."),
                    &sc(KeyCommand::LoadProject),
                    true,
                ) {
                    if let Some(path) =
                        pick_open_file(loc.pick("打开云绘工程", "Open Saier Project"), &["saier"])
                    {
                        actions.push(StudioAction::LoadProjectFrom(path));
                    }
                }
                ui.menu_button(
                    menu_lead(RichText::new(loc.pick("最近打开", "Open Recent")).size(12.0)),
                    |ui| {
                        ui.set_min_width(230.0);
                        if vm.recent_artworks.is_empty() {
                            ui.add_enabled(
                                false,
                                egui::Button::new(
                                    RichText::new(loc.pick("暂无最近画稿", "No Recent Artworks"))
                                        .size(11.5),
                                ),
                            );
                        } else {
                            for entry in vm.recent_artworks.iter().take(10) {
                                let prefix = if entry.pinned { "★ " } else { "" };
                                let suffix = if !entry.exists {
                                    loc.pick(" (缺失)", " (Missing)")
                                } else {
                                    ""
                                };
                                let label = format!("{prefix}{}{suffix}", entry.title);
                                let tip = if entry.width > 0 && entry.height > 0 {
                                    format!("{}\n{}×{} px", entry.path, entry.width, entry.height)
                                } else {
                                    entry.path.clone()
                                };
                                if ui
                                    .add_enabled(
                                        entry.exists,
                                        egui::Button::new(RichText::new(label).size(11.5)),
                                    )
                                    .on_hover_text(tip)
                                    .clicked()
                                {
                                    actions.push(StudioAction::OpenRecentArtwork(
                                        std::path::PathBuf::from(&entry.path),
                                    ));
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if menu_cmd_button(
                                ui,
                                loc.pick("打开最近画稿画廊...", "Browse Recent Gallery..."),
                                "",
                                true,
                            ) {
                                actions.push(StudioAction::OpenWelcomeHub);
                            }
                            let has_missing = vm.recent_artworks.iter().any(|e| !e.exists);
                            if menu_cmd_button(
                                ui,
                                loc.pick("清理失效文件", "Prune Missing Entries"),
                                "",
                                has_missing,
                            ) {
                                actions.push(StudioAction::PruneMissingRecentArtworks);
                            }
                            let has_unpinned = vm.recent_artworks.iter().any(|e| !e.pinned);
                            if menu_cmd_button(
                                ui,
                                loc.pick("清空未置顶记录", "Clear Unpinned Recent"),
                                "",
                                has_unpinned,
                            ) {
                                actions.push(StudioAction::ClearRecentArtworks);
                            }
                        }
                    },
                );

                ui.separator();

                if menu_cmd_button(
                    ui,
                    loc.pick("保存工程", "Save Project"),
                    &sc(KeyCommand::SaveProject),
                    true,
                ) {
                    actions.push(StudioAction::SaveProject);
                }
                if menu_cmd_button(ui, loc.pick("另存为...", "Save As..."), "", true) {
                    if let Some(path) = pick_save_file(
                        loc.pick("另存为云绘工程", "Save Saier Project"),
                        "artwork.saier",
                        &["saier"],
                    ) {
                        actions.push(StudioAction::SaveProjectAs(path));
                    }
                }

                ui.separator();

                if menu_cmd_button(
                    ui,
                    loc.pick("导入图片为图层...", "Import Image as Layer..."),
                    "",
                    true,
                ) {
                    if let Some(path) = pick_open_file(
                        loc.pick("导入图片为新图层", "Import Image as Layer"),
                        &["png", "jpg", "jpeg", "webp", "bmp"],
                    ) {
                        actions.push(StudioAction::ImportImageAsLayer(path));
                    }
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("导入 Adobe PSD...", "Import Adobe PSD..."),
                    "",
                    true,
                ) {
                    if let Some(path) =
                        pick_open_file(loc.pick("导入 Adobe PSD", "Import Adobe PSD"), &["psd"])
                    {
                        actions.push(StudioAction::ImportPsdFrom(path));
                    }
                }
                if menu_cmd_button(
                    ui,
                    loc.pick(
                        "导入 PaintTool SAI 2 (.sai2)...",
                        "Import PaintTool SAI 2 (.sai2)...",
                    ),
                    "",
                    true,
                ) {
                    if let Some(path) = pick_open_file(
                        loc.pick("导入 PaintTool SAI 2", "Import PaintTool SAI 2"),
                        &["sai2"],
                    ) {
                        actions.push(StudioAction::ImportSai2From(path));
                    }
                }
                ui.menu_button(
                    menu_lead(RichText::new(loc.pick("导出", "Export")).size(12.0)),
                    |ui| {
                        ui.set_min_width(220.0);
                        if menu_cmd_button(ui, loc.pick("导出 PNG...", "Export PNG..."), "", true)
                        {
                            if let Some(path) = pick_save_file(
                                loc.pick("导出 PNG 图像", "Export PNG Image"),
                                "artwork.png",
                                &["png"],
                            ) {
                                actions.push(StudioAction::ExportPngTo(path));
                            }
                        }
                        if menu_cmd_button(ui, loc.pick("导出 JPEG...", "Export JPEG..."), "", true)
                        {
                            if let Some(path) = pick_save_file(
                                loc.pick("导出 JPEG 图像", "Export JPEG Image"),
                                "artwork.jpg",
                                &["jpg", "jpeg"],
                            ) {
                                actions.push(StudioAction::ExportJpegTo(path));
                            }
                        }
                        if menu_cmd_button(
                            ui,
                            loc.pick("导出 Adobe PSD...", "Export PSD..."),
                            &sc(KeyCommand::ExportPsd),
                            true,
                        ) {
                            if !vm.psd_export_warnings.is_empty() {
                                state.pending_psd_export_confirm = true;
                            } else if let Some(path) = pick_save_file(
                                loc.pick("导出 Adobe PSD", "Export Adobe PSD"),
                                "artwork.psd",
                                &["psd"],
                            ) {
                                actions.push(StudioAction::ExportPsdTo(path));
                            }
                        }
                        ui.separator();
                        if menu_cmd_button(
                            ui,
                            loc.pick(
                                "导出延时摄影视频 (30s)...",
                                "Export Timelapse Video (30s)...",
                            ),
                            "",
                            vm.timelapse_frames > 0,
                        ) {
                            actions.push(StudioAction::ExportTimelapseMp430s);
                        }
                        if menu_cmd_button(
                            ui,
                            loc.pick("导出逐笔轨迹视频...", "Export Stroke Trajectory Video..."),
                            "",
                            vm.trajectory_strokes > 0,
                        ) {
                            actions.push(StudioAction::ExportTrajectoryMp4);
                        }
                        if menu_cmd_button(
                            ui,
                            loc.pick("导出绘制轨迹 JSON...", "Export Trajectory JSON..."),
                            "",
                            vm.trajectory_strokes > 0,
                        ) {
                            if let Some(path) = pick_save_file(
                                loc.pick("导出统一绘制轨迹 JSON", "Export Trajectory JSON"),
                                "artwork.saier.trajectory.json",
                                &["json"],
                            ) {
                                actions.push(StudioAction::ExportTrajectoryJsonTo(path));
                            }
                        }
                        if menu_cmd_button(
                            ui,
                            loc.pick("载入轨迹回放...", "Load Trajectory Replay..."),
                            "",
                            true,
                        ) {
                            if let Some(path) = pick_open_file(
                                loc.pick(
                                    "载入轨迹 JSON 仅用于回放",
                                    "Load Trajectory JSON for Replay",
                                ),
                                &["json"],
                            ) {
                                actions.push(StudioAction::ImportTrajectoryJsonForReplay(path));
                            }
                        }
                        if menu_cmd_button(
                            ui,
                            loc.pick("导入轨迹并重绘到画布...", "Import & Redraw Trajectory..."),
                            "",
                            true,
                        ) {
                            if let Some(path) = pick_open_file(
                                loc.pick(
                                    "导入轨迹 JSON 并重绘到画布",
                                    "Import Trajectory JSON & Redraw to Canvas",
                                ),
                                &["json"],
                            ) {
                                actions
                                    .push(StudioAction::ImportTrajectoryJsonRedrawToCanvas(path));
                            }
                        }
                        if menu_cmd_button(
                            ui,
                            loc.pick(
                                "导出延时帧序列 (PNG)...",
                                "Export Timelapse PNG Sequence...",
                            ),
                            "",
                            vm.timelapse_frames > 0,
                        ) {
                            actions.push(StudioAction::ExportTimelapse);
                        }
                    },
                );

                ui.separator();

                if menu_cmd_button(
                    ui,
                    loc.pick("关闭当前标签", "Close Tab"),
                    &sc(KeyCommand::CloseTab),
                    vm.tabs.len() > 1,
                ) {
                    actions.push(StudioAction::RequestCloseDocumentTab(vm.active_tab_index));
                }
                if menu_cmd_button(ui, loc.pick("退出", "Quit"), "", true) {
                    actions.push(StudioAction::RequestQuit);
                }
            },
        );

        // 2. Edit / 编辑
        top_menu_button(
            ui,
            loc.pick("编辑", "Edit"),
            TopMenuMnemonic::Edit,
            show_mnemonics,
            &mut open_mnemonic,
            |ui| {
                ui.set_min_width(240.0);
                if menu_cmd_button(ui, loc.pick("撤销", "Undo"), &sc(KeyCommand::Undo), true) {
                    actions.push(StudioAction::Undo);
                }
                if menu_cmd_button(ui, loc.pick("重做", "Redo"), &sc(KeyCommand::Redo), true) {
                    actions.push(StudioAction::Redo);
                }
                ui.separator();
                if menu_cmd_button(ui, loc.pick("剪切", "Cut"), &sc(KeyCommand::Cut), true) {
                    actions.push(StudioAction::CutSelection);
                }
                if menu_cmd_button(ui, loc.pick("复制", "Copy"), &sc(KeyCommand::Copy), true) {
                    actions.push(StudioAction::CopySelection);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("粘贴为新图层", "Paste as New Layer"),
                    &sc(KeyCommand::Paste),
                    vm.has_clipboard,
                ) {
                    actions.push(StudioAction::PasteClipboard);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("清除当前图层/选区", "Clear Layer / Selection"),
                    &sc(KeyCommand::ClearActiveLayer),
                    vm.active_layer.is_some(),
                ) {
                    actions.push(StudioAction::ClearActiveLayerOrSelection);
                }
                ui.separator();
                let ft_label = if vm.free_transform_active {
                    loc.pick("确认自由变换", "Commit Free Transform")
                } else {
                    loc.pick("自由变换", "Free Transform")
                };
                if menu_cmd_button(ui, ft_label, &sc(KeyCommand::FreeTransform), true) {
                    if vm.free_transform_active {
                        actions.push(StudioAction::CommitFreeTransform);
                    } else {
                        actions.push(StudioAction::BeginFreeTransform);
                    }
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("交换前/背景色", "Swap FG / BG Colors"),
                    &sc(KeyCommand::SwapColors),
                    true,
                ) {
                    actions.push(StudioAction::SwapColors);
                }
                if menu_check_button(
                    ui,
                    loc.pick("透明色擦除模式", "Transparent Color Erase"),
                    vm.transparent_erase_mode,
                    &sc(KeyCommand::ToggleTransparentColor),
                ) {
                    actions.push(StudioAction::ToggleTransparentColor);
                }
                ui.separator();
                if menu_cmd_button(
                    ui,
                    loc.pick("键盘快捷键...", "Keyboard Shortcuts..."),
                    &sc(KeyCommand::OpenShortcuts),
                    true,
                ) {
                    actions.push(StudioAction::TogglePopover(ActivePopover::Shortcuts));
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("语言、皮肤与插件...", "Preferences, Skins & Plugins..."),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::TogglePopover(ActivePopover::PluginsAndKeys));
                }
            },
        );

        // 3. Image / 图像
        top_menu_button(
            ui,
            loc.pick("图像", "Image"),
            TopMenuMnemonic::Image,
            show_mnemonics,
            &mut open_mnemonic,
            |ui| {
                ui.set_min_width(220.0);
                if menu_cmd_button(
                    ui,
                    loc.pick("画布尺寸与分辨率...", "Canvas Size & Resolution..."),
                    "",
                    true,
                ) {
                    state.gradient_map_tab_selected = false;
                    actions.push(StudioAction::TogglePopover(ActivePopover::Actions));
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("按选区裁剪", "Crop to Selection"),
                    "",
                    vm.has_selection,
                ) {
                    actions.push(StudioAction::CropToSelection);
                }
                ui.separator();
                if menu_cmd_button(
                    ui,
                    loc.pick("画布顺时针旋转 90°", "Rotate Canvas 90° CW"),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::RotateCanvasDocument90Cw);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("画布水平翻转 (图像)", "Flip Canvas Horizontal (Image)"),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::FlipCanvasDocumentHorizontal);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("画布垂直翻转 (图像)", "Flip Canvas Vertical (Image)"),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::FlipCanvasDocumentVertical);
                }
            },
        );

        // 4. Layer / 图层
        top_menu_button(
            ui,
            loc.pick("图层", "Layer"),
            TopMenuMnemonic::Layer,
            show_mnemonics,
            &mut open_mnemonic,
            |ui| {
                ui.set_min_width(240.0);
                if menu_cmd_button(
                    ui,
                    loc.pick("新建栅格图层", "New Raster Layer"),
                    &sc(KeyCommand::NewRasterLayer),
                    true,
                ) {
                    actions.push(StudioAction::AddRasterLayer);
                }
                if menu_cmd_button(ui, loc.pick("新建矢量图层", "New Vector Layer"), "", true)
                {
                    actions.push(StudioAction::AddVectorLayer);
                }
                if menu_cmd_button(ui, loc.pick("新建图层组", "New Layer Group"), "", true) {
                    actions.push(StudioAction::AddGroupLayer);
                }
                ui.menu_button(
                    menu_lead(
                        RichText::new(loc.pick("新建调整图层", "New Adjustment Layer")).size(12.0),
                    ),
                    |ui| {
                        ui.set_min_width(180.0);
                        if menu_cmd_button(
                            ui,
                            loc.pick("色相 / 饱和度", "Hue / Saturation"),
                            "",
                            true,
                        ) {
                            actions.push(StudioAction::AddAdjustmentLayer(
                                AdjustmentSpec::HueSaturation {
                                    hue: 0.0,
                                    saturation: 0.0,
                                    lightness: 0.0,
                                },
                            ));
                        }
                        if menu_cmd_button(
                            ui,
                            loc.pick("亮度 / 对比度", "Brightness / Contrast"),
                            "",
                            true,
                        ) {
                            actions.push(StudioAction::AddAdjustmentLayer(
                                AdjustmentSpec::BrightnessContrast {
                                    brightness: 0.0,
                                    contrast: 0.0,
                                },
                            ));
                        }
                        if menu_cmd_button(ui, loc.pick("色阶", "Levels"), "", true) {
                            actions.push(StudioAction::AddAdjustmentLayer(
                                AdjustmentSpec::Levels {
                                    black: 0.0,
                                    gamma: 1.0,
                                    white: 1.0,
                                },
                            ));
                        }
                        if menu_cmd_button(ui, loc.pick("色调曲线", "Tone Curves"), "", true) {
                            actions.push(StudioAction::AddAdjustmentLayer(
                                AdjustmentSpec::Curves {
                                    rgb: state.curve_rgb.clone(),
                                    r: state.curve_r.clone(),
                                    g: state.curve_g.clone(),
                                    b: state.curve_b.clone(),
                                },
                            ));
                        }
                        if menu_cmd_button(ui, loc.pick("色彩平衡", "Color Balance"), "", true)
                        {
                            actions.push(StudioAction::AddAdjustmentLayer(
                                AdjustmentSpec::ColorBalance {
                                    shadows: [0.0, 0.0, 0.0],
                                    midtones: [0.0, 0.0, 0.0],
                                    highlights: [0.0, 0.0, 0.0],
                                },
                            ));
                        }
                        ui.separator();
                        for (preset, lbl_zh, lbl_en) in [
                            (
                                "gradient_map_cyber_blue",
                                "渐变映射 · 赛博蓝",
                                "Gradient Map · Cyber Blue",
                            ),
                            (
                                "gradient_map_retro_warm",
                                "渐变映射 · 暖红胶片",
                                "Gradient Map · Retro Warm",
                            ),
                            (
                                "gradient_map_angel_cyan",
                                "渐变映射 · 天使青柠",
                                "Gradient Map · Angel Cyan",
                            ),
                            (
                                "gradient_map_mono_print",
                                "渐变映射 · 黑白印刷",
                                "Gradient Map · Mono Print",
                            ),
                            (
                                "gradient_map_acid_pop",
                                "渐变映射 · 酸性波普",
                                "Gradient Map · Acid Pop",
                            ),
                        ] {
                            if menu_cmd_button(ui, loc.pick(lbl_zh, lbl_en), "", true) {
                                actions.push(StudioAction::ApplyPosterGradientMapPreset(
                                    preset.to_owned(),
                                ));
                            }
                        }
                    },
                );

                ui.separator();

                let active = vm.active_layer.as_ref();
                if menu_cmd_button(
                    ui,
                    loc.pick("复制当前图层", "Duplicate Layer"),
                    &sc(KeyCommand::DuplicateLayer),
                    active.is_some(),
                ) {
                    if let Some(l) = active {
                        actions.push(StudioAction::DuplicateLayer(l.id));
                    }
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("向下合并图层", "Merge Layer Down"),
                    &sc(KeyCommand::MergeLayerDown),
                    active.is_some(),
                ) {
                    if let Some(l) = active {
                        actions.push(StudioAction::MergeLayerDown(l.id));
                    }
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("栅格化矢量图层", "Rasterize Vector Layer"),
                    "",
                    vm.active_layer_is_vector && active.is_some(),
                ) {
                    if let Some(l) = active {
                        actions.push(StudioAction::RasterizeVectorLayer(l.id));
                    }
                }
                if menu_cmd_button(
                    ui,
                    loc.pick(
                        "矢量化栅格图层（当前笔刷重绘）",
                        "Vectorize Raster Layer (Re-ink)",
                    ),
                    "",
                    !vm.active_layer_is_vector && active.is_some(),
                ) {
                    actions.push(StudioAction::VectorizeActiveLayer);
                }

                ui.separator();

                if let Some(l) = active {
                    ui.menu_button(
                        menu_lead(RichText::new(loc.pick("图层蒙版", "Layer Mask")).size(12.0)),
                        |ui| {
                            ui.set_min_width(180.0);
                            if !l.has_mask {
                                if menu_cmd_button(
                                    ui,
                                    loc.pick("添加图层蒙版", "Add Layer Mask"),
                                    "",
                                    true,
                                ) {
                                    actions.push(StudioAction::AddLayerMask(l.id));
                                }
                            } else {
                                if menu_check_button(
                                    ui,
                                    loc.pick("启用蒙版", "Enable Mask"),
                                    l.mask_enabled,
                                    "",
                                ) {
                                    actions.push(StudioAction::ToggleLayerMaskEnabled(l.id));
                                }
                                if menu_check_button(
                                    ui,
                                    loc.pick("编辑蒙版", "Edit Mask"),
                                    l.editing_mask,
                                    "",
                                ) {
                                    actions.push(StudioAction::ToggleEditLayerMask(l.id));
                                }
                                if menu_cmd_button(
                                    ui,
                                    loc.pick("删除蒙版", "Delete Mask"),
                                    "",
                                    true,
                                ) {
                                    actions.push(StudioAction::DeleteLayerMask(l.id));
                                }
                            }
                        },
                    );
                    if menu_check_button(
                        ui,
                        loc.pick("剪贴蒙版 (Clip)", "Clipping Mask"),
                        l.clipping_mask,
                        "",
                    ) {
                        actions.push(StudioAction::SetLayerClipping(l.id, !l.clipping_mask));
                    }
                    if menu_check_button(
                        ui,
                        loc.pick("锁定透明像素", "Lock Transparent Pixels"),
                        l.lock_alpha,
                        "",
                    ) {
                        actions.push(StudioAction::SetLayerLockAlpha(l.id, !l.lock_alpha));
                    }
                    if menu_cmd_button(ui, loc.pick("吹干图层", "Dry Layer"), "", l.has_wet_media)
                    {
                        actions.push(StudioAction::DryActiveLayer);
                    }
                    if menu_cmd_button(
                        ui,
                        loc.pick("吹干全部图层", "Dry All Layers"),
                        "",
                        vm.layers.iter().any(|item| item.has_wet_media),
                    ) {
                        actions.push(StudioAction::DryAllLayers);
                    }
                    ui.separator();
                    if menu_cmd_button(ui, loc.pick("上移图层", "Move Layer Up"), "", true) {
                        actions.push(StudioAction::MoveLayerUp(l.id));
                    }
                    if menu_cmd_button(ui, loc.pick("下移图层", "Move Layer Down"), "", true) {
                        actions.push(StudioAction::MoveLayerDown(l.id));
                    }
                    if menu_cmd_button(ui, loc.pick("清空图层", "Clear Layer"), "", true) {
                        actions.push(StudioAction::ClearLayer(l.id));
                    }
                    if menu_cmd_button(
                        ui,
                        loc.pick("删除图层", "Delete Layer"),
                        "",
                        vm.layers.len() > 1,
                    ) {
                        actions.push(StudioAction::DeleteLayer(l.id));
                    }
                }
            },
        );

        // 5. Select / 选择
        top_menu_button(
            ui,
            loc.pick("选择", "Select"),
            TopMenuMnemonic::Select,
            show_mnemonics,
            &mut open_mnemonic,
            |ui| {
                ui.set_min_width(220.0);
                if menu_cmd_button(
                    ui,
                    loc.pick("全选", "Select All"),
                    &sc(KeyCommand::SelectAll),
                    true,
                ) {
                    actions.push(StudioAction::SelectAll);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("取消选区", "Deselect"),
                    &sc(KeyCommand::Deselect),
                    vm.has_selection,
                ) {
                    actions.push(StudioAction::Deselect);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("反选", "Invert Selection"),
                    &sc(KeyCommand::InvertSelection),
                    true,
                ) {
                    actions.push(StudioAction::InvertSelection);
                }
                ui.separator();
                if menu_cmd_button(
                    ui,
                    loc.pick("扩张选区 (+2 px)", "Expand Selection (+2 px)"),
                    "",
                    vm.has_selection,
                ) {
                    actions.push(StudioAction::ExpandSelection(2));
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("收缩选区 (-2 px)", "Contract Selection (-2 px)"),
                    "",
                    vm.has_selection,
                ) {
                    actions.push(StudioAction::ContractSelection(2));
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("羽化选区 (3 px)", "Feather Selection (3 px)"),
                    "",
                    vm.has_selection,
                ) {
                    actions.push(StudioAction::FeatherSelection(3));
                }
                ui.separator();
                if menu_cmd_button(
                    ui,
                    loc.pick("从图层不透明度载入选区", "Select Layer Opacity"),
                    "",
                    vm.active_layer.is_some(),
                ) {
                    if let Some(l) = &vm.active_layer {
                        actions.push(StudioAction::SelectLayerOpacity(l.id));
                    }
                }
                ui.separator();
                if menu_cmd_button(
                    ui,
                    loc.pick("套索填色", "Lasso Fill"),
                    &sc(KeyCommand::ToolLassoFill),
                    true,
                ) {
                    actions.push(StudioAction::SelectTool(ActiveTool::LassoFill));
                }
            },
        );

        // 6. Filter / 滤镜
        top_menu_button(
            ui,
            loc.pick("滤镜", "Filter"),
            TopMenuMnemonic::Filter,
            show_mnemonics,
            &mut open_mnemonic,
            |ui| {
                ui.set_min_width(230.0);
                if menu_cmd_button(
                    ui,
                    loc.pick("图像反相", "Invert Colors"),
                    &sc(KeyCommand::InvertColors),
                    true,
                ) {
                    actions.push(StudioAction::ApplyInvertColors);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("快速高斯模糊 (3 px)", "Quick Gaussian Blur (3 px)"),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::ApplyGaussianBlur(3.0));
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("轮廓描边 (前景色 2 px)", "Outline Stroke (2 px)"),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::ApplyOutlineStroke {
                        width_px: 2.0,
                        color: vm.color,
                    });
                }
                ui.separator();
                if menu_cmd_button(
                    ui,
                    loc.pick(
                        "色相/色阶/曲线高级滤镜面板...",
                        "Adjustments & Filters Panel...",
                    ),
                    "",
                    true,
                ) {
                    state.gradient_map_tab_selected = false;
                    if vm.active_popover != ActivePopover::Actions {
                        actions.push(StudioAction::TogglePopover(ActivePopover::Actions));
                    }
                }
                if menu_cmd_button(ui, loc.pick("渐变映射...", "Gradient Map..."), "", true) {
                    state.gradient_map_tab_selected = true;
                    if vm.active_popover != ActivePopover::Actions {
                        actions.push(StudioAction::TogglePopover(ActivePopover::Actions));
                    }
                }
                if !vm.plugins.is_empty() {
                    ui.separator();
                    ui.menu_button(
                        menu_lead(
                            RichText::new(loc.pick("扩展插件滤镜", "Plugin Actions")).size(12.0),
                        ),
                        |ui| {
                            ui.set_min_width(200.0);
                            for (manifest, enabled) in &vm.plugins {
                                for act in &manifest.actions {
                                    if menu_cmd_button(ui, &act.label, "", *enabled) {
                                        actions.push(StudioAction::RunPluginAction {
                                            plugin_id: manifest.id.clone(),
                                            action_id: act.id.clone(),
                                            params: serde_json::Value::Object(Default::default()),
                                        });
                                    }
                                }
                            }
                        },
                    );
                }
            },
        );

        // 7. View / 视图
        top_menu_button(
            ui,
            loc.pick("视图", "View"),
            TopMenuMnemonic::View,
            show_mnemonics,
            &mut open_mnemonic,
            |ui| {
                ui.set_min_width(230.0);
                if menu_cmd_button(
                    ui,
                    loc.pick("放大", "Zoom In"),
                    &sc(KeyCommand::ZoomIn),
                    true,
                ) {
                    actions.push(StudioAction::ZoomBy(1.25));
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("缩小", "Zoom Out"),
                    &sc(KeyCommand::ZoomOut),
                    true,
                ) {
                    actions.push(StudioAction::ZoomBy(0.8));
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("100% 实际像素", "Actual Pixels (100%)"),
                    &sc(KeyCommand::ZoomActualPixels),
                    true,
                ) {
                    actions.push(StudioAction::ZoomActualPixels);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("适应画布 / 视图复位", "Fit Canvas / Reset View"),
                    &sc(KeyCommand::ResetView),
                    true,
                ) {
                    actions.push(StudioAction::ResetView);
                }
                ui.separator();
                if menu_check_button(
                    ui,
                    loc.pick("水平镜像预览", "Flip View Horizontal"),
                    vm.flip_h,
                    &sc(KeyCommand::ToggleFlipHorizontal),
                ) {
                    actions.push(StudioAction::ToggleFlipHorizontal);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("画布旋转归零", "Reset Canvas Rotation"),
                    &sc(KeyCommand::ResetRotation),
                    vm.rotation_rad.abs() > 1e-4,
                ) {
                    actions.push(StudioAction::ResetRotation);
                }
                ui.separator();
                if menu_check_button(
                    ui,
                    loc.pick("参考网格", "Reference Grid"),
                    vm.show_grid,
                    &sc(KeyCommand::ToggleGrid),
                ) {
                    actions.push(StudioAction::ToggleGrid);
                }
                if menu_check_button(
                    ui,
                    loc.pick("3D 透视辅助线", "3D Perspective Guide"),
                    vm.perspective_overlay.enabled && vm.perspective_overlay.available,
                    "",
                ) {
                    actions.push(StudioAction::TogglePerspectiveGuide);
                }
                if let Some(tpl) = &vm.print_template {
                    ui.menu_button(
                        menu_lead(
                            RichText::new(loc.pick("制品模板参考线", "Print Template Guides"))
                                .size(12.0),
                        ),
                        |ui| {
                            ui.set_min_width(190.0);
                            if menu_check_button(
                                ui,
                                loc.pick("显示参考线", "Show Print Guides"),
                                tpl.visible,
                                "",
                            ) {
                                actions.push(StudioAction::TogglePrintTemplateGuides);
                            }
                            if menu_check_button(
                                ui,
                                loc.pick("成品外围遮罩预览", "Trim Mask Preview"),
                                tpl.show_trim_mask,
                                "",
                            ) {
                                actions.push(StudioAction::TogglePrintTemplateMask);
                            }
                            ui.separator();
                            if menu_button(ui, loc.pick("清除制品模板", "Clear Print Template"), "")
                            {
                                actions.push(StudioAction::SetPrintTemplate(None));
                            }
                        },
                    );
                }
                ui.menu_button(
                    menu_lead(RichText::new(loc.pick("辅助尺规", "Ruler Guide")).size(12.0)),
                    |ui| {
                        ui.set_min_width(160.0);
                        for (mode, label) in [
                            (RulerMode::None, loc.pick("无尺规", "No Ruler")),
                            (RulerMode::Straight, loc.pick("直线尺", "Straight")),
                            (RulerMode::Ellipse, loc.pick("椭圆尺", "Ellipse")),
                            (
                                RulerMode::PerspectiveSnap,
                                loc.pick("透视吸附", "Perspective Snap"),
                            ),
                        ] {
                            if menu_check_button(ui, label, vm.ruler_mode == mode, "") {
                                actions.push(StudioAction::SetRulerMode(mode));
                            }
                        }
                    },
                );
                ui.menu_button(
                    menu_lead(
                        RichText::new(loc.pick("色彩管理与校样", "Color Management")).size(12.0),
                    ),
                    |ui| {
                        ui.set_min_width(210.0);
                        ui.menu_button(
                            menu_lead(
                                RichText::new(
                                    loc.pick("转换工作色域...", "Convert Working Profile"),
                                )
                                .size(12.0),
                            ),
                            |ui| {
                                for (g, lbl) in [
                                    (ColorGamut::Srgb, "sRGB IEC61966-2.1"),
                                    (ColorGamut::DisplayP3, "Display P3"),
                                    (ColorGamut::AdobeRgb, "Adobe RGB (1998)"),
                                    (ColorGamut::Rec2020, "ITU-R BT.2020"),
                                ] {
                                    if menu_check_button(ui, lbl, vm.document_gamut == g, "") {
                                        actions.push(StudioAction::SetDocumentColorGamut {
                                            gamut: g,
                                            convert_pixels: true,
                                        });
                                    }
                                }
                            },
                        );
                        ui.menu_button(
                            menu_lead(
                                RichText::new(loc.pick(
                                    "指定配置文件 (不改像素)",
                                    "Assign Profile (No Convert)",
                                ))
                                .size(12.0),
                            ),
                            |ui| {
                                for (g, lbl) in [
                                    (ColorGamut::Srgb, "sRGB IEC61966-2.1"),
                                    (ColorGamut::DisplayP3, "Display P3"),
                                    (ColorGamut::AdobeRgb, "Adobe RGB (1998)"),
                                    (ColorGamut::Rec2020, "ITU-R BT.2020"),
                                ] {
                                    if menu_check_button(ui, lbl, vm.document_gamut == g, "") {
                                        actions.push(StudioAction::SetDocumentColorGamut {
                                            gamut: g,
                                            convert_pixels: false,
                                        });
                                    }
                                }
                            },
                        );
                        ui.separator();
                        ui.menu_button(
                            menu_lead(
                                RichText::new(loc.pick("CMYK 软打样配置", "CMYK Soft Proofing"))
                                    .size(12.0),
                            ),
                            |ui| {
                                for (prof, lbl) in [
                                    (SoftProofProfile::Off, loc.pick("关闭", "Off")),
                                    (
                                        SoftProofProfile::JapanColor2001Coated,
                                        "Japan Color 2001 Coated",
                                    ),
                                    (SoftProofProfile::Fogra39Coated, "FOGRA39 (ISO Coated v2)"),
                                    (SoftProofProfile::SwopV2Coated, "US Web Coated (SWOP v2)"),
                                    (
                                        SoftProofProfile::UncoatedNewsprint,
                                        loc.pick("未涂布新闻纸", "Uncoated Newsprint"),
                                    ),
                                ] {
                                    if menu_check_button(ui, lbl, vm.soft_proof.profile == prof, "")
                                    {
                                        actions.push(StudioAction::SetSoftProofProfile(prof));
                                    }
                                }
                            },
                        );
                        if menu_check_button(
                            ui,
                            loc.pick("色域溢出警告", "Gamut Warning"),
                            vm.soft_proof.gamut_warning,
                            "",
                        ) {
                            actions.push(StudioAction::ToggleGamutWarning);
                        }
                        if menu_check_button(
                            ui,
                            loc.pick("模拟纸白", "Simulate Paper White"),
                            vm.soft_proof.simulate_paper_white,
                            "",
                        ) {
                            actions.push(StudioAction::ToggleSimulatePaperWhite);
                        }
                        ui.menu_button(
                            menu_lead(
                                RichText::new(loc.pick("渲染意图", "Rendering Intent")).size(12.0),
                            ),
                            |ui| {
                                if menu_check_button(
                                    ui,
                                    loc.pick("相对比色", "Relative Colorimetric"),
                                    vm.soft_proof.rendering_intent
                                        == RenderingIntent::RelativeColorimetric,
                                    "",
                                ) {
                                    actions.push(StudioAction::SetProofRenderingIntent(
                                        RenderingIntent::RelativeColorimetric,
                                    ));
                                }
                                if menu_check_button(
                                    ui,
                                    loc.pick("感知 (Perceptual)", "Perceptual"),
                                    vm.soft_proof.rendering_intent == RenderingIntent::Perceptual,
                                    "",
                                ) {
                                    actions.push(StudioAction::SetProofRenderingIntent(
                                        RenderingIntent::Perceptual,
                                    ));
                                }
                            },
                        );
                    },
                );
                ui.menu_button(
                    menu_lead(RichText::new(loc.pick("对称绘画", "Symmetry Guide")).size(12.0)),
                    |ui| {
                        ui.set_min_width(160.0);
                        for (mode, label) in [
                            (SymmetryMode::None, loc.pick("无对称", "No Symmetry")),
                            (SymmetryMode::Vertical, loc.pick("垂直镜像", "Vertical")),
                            (SymmetryMode::Horizontal, loc.pick("水平镜像", "Horizontal")),
                            (SymmetryMode::Quad, loc.pick("四象限", "Quad")),
                            (SymmetryMode::Radial, loc.pick("万花筒", "Radial")),
                        ] {
                            if menu_check_button(ui, label, vm.symmetry_mode == mode, "") {
                                actions.push(StudioAction::SetSymmetryMode(mode));
                            }
                        }
                    },
                );
                ui.separator();
                if menu_check_button(
                    ui,
                    loc.pick("厚涂浮雕光照", "Impasto Relief Shading"),
                    vm.impasto_lighting.enabled,
                    "",
                ) {
                    let mut next = vm.impasto_lighting;
                    next.enabled = !next.enabled;
                    actions.push(StudioAction::SetImpastoLighting(next));
                }
                if menu_check_button(
                    ui,
                    loc.pick("纯画布沉浸模式", "Immersive Canvas Mode"),
                    vm.immersive_mode,
                    &sc(KeyCommand::ToggleImmersive),
                ) {
                    actions.push(StudioAction::ToggleImmersive);
                }
            },
        );

        // 8. Window / 窗口
        top_menu_button(
            ui,
            loc.pick("窗口", "Window"),
            TopMenuMnemonic::Window,
            show_mnemonics,
            &mut open_mnemonic,
            |ui| {
                ui.set_min_width(230.0);
                if menu_check_button(
                    ui,
                    loc.pick("左侧色彩与笔刷面板", "Left Color & Brush Dock"),
                    vm.show_left_dock,
                    &sc(KeyCommand::ToggleLeftDock),
                ) {
                    actions.push(StudioAction::ToggleLeftDock);
                }
                if menu_check_button(
                    ui,
                    loc.pick("右侧导航与图层面板", "Right Navigator & Layers Dock"),
                    vm.show_right_dock,
                    &sc(KeyCommand::ToggleRightDock),
                ) {
                    actions.push(StudioAction::ToggleRightDock);
                }
                ui.menu_button(
                    menu_lead(RichText::new(loc.pick("面板显示与浮动", "Panels")).size(12.0)),
                    |ui| {
                        ui.set_min_width(210.0);
                        for panel in StudioPanelId::ALL {
                            let label = match panel {
                                StudioPanelId::ColorWheel => loc.pick("色彩轮", "Color Wheel"),
                                StudioPanelId::BrushProps => loc.pick("笔刷与工具", "Brush & Tool"),
                                StudioPanelId::Navigator => loc.pick("导航视图", "Navigator"),
                                StudioPanelId::Layers => loc.pick("图层管理", "Layers"),
                            };
                            let visible = !vm.workspace_layout.is_hidden(panel);
                            let floating = vm.workspace_layout.is_floating(panel);
                            ui.menu_button(menu_lead(RichText::new(label).size(12.0)), |ui| {
                                ui.set_min_width(170.0);
                                if menu_check_button(
                                    ui,
                                    loc.pick("显示面板", "Show Panel"),
                                    visible,
                                    "",
                                ) {
                                    actions.push(StudioAction::SetPanelHidden {
                                        panel,
                                        hidden: visible,
                                    });
                                }
                                if menu_check_button(
                                    ui,
                                    loc.pick("浮动窗口", "Floating Window"),
                                    floating,
                                    "",
                                ) {
                                    actions.push(StudioAction::TogglePanelFloating(panel));
                                }
                            });
                        }
                    },
                );
                ui.menu_button(
                    menu_lead(
                        RichText::new(loc.pick("工作区布局预设", "Workspace Layout")).size(12.0),
                    ),
                    |ui| {
                        ui.set_min_width(195.0);
                        for (preset, label) in [
                            (
                                WorkspacePreset::Sai2DualLeft,
                                loc.pick("SAI2 现代双左列", "SAI2 Dual Left"),
                            ),
                            (
                                WorkspacePreset::Sai2Classic,
                                loc.pick("SAI2 经典双侧", "SAI2 Classic"),
                            ),
                            (
                                WorkspacePreset::CspDualLeft,
                                loc.pick("CSP 左双栏", "CSP Dual Left"),
                            ),
                            (
                                WorkspacePreset::LeftHanded,
                                loc.pick("左手模式 (工具右置)", "Left-Handed"),
                            ),
                            (
                                WorkspacePreset::MinimalFocus,
                                loc.pick("极简专注", "Minimal Focus"),
                            ),
                        ] {
                            if menu_check_button(
                                ui,
                                label,
                                vm.active_custom_workspace.is_none()
                                    && vm.workspace_layout.preset == preset,
                                "",
                            ) {
                                actions.push(StudioAction::SetWorkspacePreset(preset));
                            }
                        }
                        if !vm.custom_workspaces.is_empty() {
                            ui.separator();
                            for name in &vm.custom_workspaces {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    if menu_check_button(
                                        ui,
                                        name,
                                        vm.active_custom_workspace.as_deref()
                                            == Some(name.as_str()),
                                        "",
                                    ) {
                                        actions
                                            .push(StudioAction::ApplyCustomWorkspace(name.clone()));
                                    }
                                    if studio_icon_button(
                                        ui,
                                        p,
                                        ButtonVariant::Ghost,
                                        ButtonSize::Compact,
                                        GlyphKind::Close,
                                        loc.pick("删除自定义工作区", "Delete Workspace"),
                                    )
                                    .clicked()
                                    {
                                        actions.push(StudioAction::DeleteCustomWorkspace(
                                            name.clone(),
                                        ));
                                    }
                                });
                            }
                        }
                        ui.separator();
                        let draft_id = egui::Id::unique("saier_custom_workspace_name_draft");
                        let mut draft_name = ui
                            .ctx()
                            .data_mut(|d| d.get_temp::<String>(draft_id).unwrap_or_default());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut draft_name)
                                    .desired_width(132.0)
                                    .hint_text(loc.pick("工作区名称…", "Workspace name…")),
                            );
                            let can_save = !draft_name.trim().is_empty();
                            let submit_enter =
                                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if (ui
                                .add_enabled(
                                    can_save,
                                    egui::Button::new(
                                        RichText::new(loc.pick("保存", "Save")).size(11.0),
                                    ),
                                )
                                .clicked()
                                || (submit_enter && can_save))
                                && can_save
                            {
                                actions.push(StudioAction::SaveCustomWorkspace(
                                    draft_name.trim().to_owned(),
                                ));
                                draft_name.clear();
                                ui.close();
                            }
                        });
                        ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft_name));
                        ui.separator();
                        if menu_cmd_button(
                            ui,
                            loc.pick("重置工作区布局", "Reset Workspace Layout"),
                            "",
                            true,
                        ) {
                            actions.push(StudioAction::ResetWorkspaceLayout);
                        }
                    },
                );
                ui.menu_button(
                    menu_lead(
                        RichText::new(loc.pick("分屏预览与参考", "Split Preview / Ref")).size(12.0),
                    ),
                    |ui| {
                        ui.set_min_width(185.0);
                        for (mode, label) in [
                            (SplitViewMode::Off, loc.pick("关闭分屏", "Off")),
                            (
                                SplitViewMode::CanvasPreview,
                                loc.pick("全图实时预览", "Full Canvas Preview"),
                            ),
                            (
                                SplitViewMode::CanvasMirror,
                                loc.pick("水平镜像对比", "Mirrored Canvas"),
                            ),
                            (
                                SplitViewMode::ReferencePane,
                                loc.pick("停靠参考图窗格", "Docked Reference"),
                            ),
                        ] {
                            if menu_check_button(
                                ui,
                                label,
                                vm.workspace_layout.split_view == mode,
                                "",
                            ) {
                                actions.push(StudioAction::SetSplitViewMode(mode));
                            }
                        }
                        if matches!(
                            vm.workspace_layout.split_view,
                            SplitViewMode::CanvasPreview | SplitViewMode::CanvasMirror
                        ) {
                            ui.separator();
                            if menu_check_button(
                                ui,
                                loc.pick("明暗灰度检查", "Grayscale Value Check"),
                                vm.workspace_layout.split_grayscale,
                                "",
                            ) {
                                actions.push(StudioAction::ToggleSplitGrayscale);
                            }
                        }
                    },
                );
                ui.separator();
                if menu_check_button(
                    ui,
                    loc.pick("参考图浮窗", "Reference Image Window"),
                    vm.ref_image.visible,
                    &sc(KeyCommand::ToggleReferenceWindow),
                ) {
                    actions.push(StudioAction::ToggleReferenceWindow);
                }
                if menu_check_button(
                    ui,
                    loc.pick("逐帧动画时间轴", "Animation Timeline"),
                    vm.animation.enabled,
                    &sc(KeyCommand::ToggleAnimationTimeline),
                ) {
                    actions.push(StudioAction::ToggleAnimationTimeline);
                }
                if menu_check_button(
                    ui,
                    loc.pick("延时回放预览", "Timelapse Replay Bar"),
                    vm.replay_mode,
                    "",
                ) {
                    actions.push(StudioAction::ToggleReplayMode);
                }
                if menu_check_button(
                    ui,
                    loc.pick("Blender 3D 联动", "Blender 3D Bridge"),
                    vm.active_popover == ActivePopover::BlenderBridge,
                    "",
                ) {
                    actions.push(StudioAction::TogglePopover(ActivePopover::BlenderBridge));
                }
                if vm.ai_assist.enabled
                    && menu_check_button(
                        ui,
                        loc.pick("AI 线稿清稿...", "AI Lineart Cleanup..."),
                        vm.active_popover == ActivePopover::AiCleanup,
                        "",
                    )
                {
                    actions.push(StudioAction::TogglePopover(ActivePopover::AiCleanup));
                }
                ui.separator();
                ui.menu_button(
                    menu_lead(RichText::new(loc.pick("界面皮肤", "Theme / Skin")).size(12.0)),
                    |ui| {
                        ui.set_min_width(180.0);
                        for (id, name, _dark) in &vm.available_themes {
                            if menu_check_button(ui, name, vm.active_theme.id == *id, "") {
                                actions.push(StudioAction::SelectTheme(id.clone()));
                            }
                        }
                        ui.separator();
                        if menu_cmd_button(
                            ui,
                            loc.pick("切换亮/暗主题", "Toggle Light / Dark"),
                            &sc(KeyCommand::ToggleTheme),
                            true,
                        ) {
                            actions.push(StudioAction::ToggleTheme);
                        }
                    },
                );
                ui.menu_button(
                    menu_lead(
                        RichText::new(loc.pick("语言 / Language", "Language / 语言")).size(12.0),
                    ),
                    |ui| {
                        ui.set_min_width(150.0);
                        for candidate in [Locale::ZhCn, Locale::En] {
                            if menu_check_button(ui, candidate.label(), vm.locale == candidate, "")
                            {
                                actions.push(StudioAction::SetLocale(candidate));
                            }
                        }
                    },
                );
            },
        );

        // 9. Help / 帮助
        top_menu_button(
            ui,
            loc.pick("帮助", "Help"),
            TopMenuMnemonic::Help,
            show_mnemonics,
            &mut open_mnemonic,
            |ui| {
                ui.set_min_width(230.0);
                if menu_cmd_button(
                    ui,
                    loc.pick("新手引导向导...", "Getting Started Wizard..."),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::ReopenOnboarding);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick(
                        "快捷键设置与画布手势速查...",
                        "Shortcuts & Canvas Gestures...",
                    ),
                    &sc(KeyCommand::OpenShortcuts),
                    true,
                ) {
                    actions.push(StudioAction::TogglePopover(ActivePopover::Shortcuts));
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("检查版本更新...", "Check for Updates..."),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::CheckForUpdates);
                }
                ui.separator();
                if menu_cmd_button(
                    ui,
                    loc.pick("导出调试诊断信息...", "Export Diagnostics..."),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::ExportDiagnostics);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("反馈问题 / 联系支持中心...", "Report Issue / Support..."),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::OpenGitHubIssue);
                }
                if menu_cmd_button(
                    ui,
                    loc.pick("打开崩溃日志目录", "Open Crash Logs Folder"),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::OpenCrashLogsDir);
                }
                ui.separator();
                if menu_cmd_button(
                    ui,
                    loc.pick("关于云绘 (Saier Studio)...", "About Saier Studio..."),
                    "",
                    true,
                ) {
                    actions.push(StudioAction::TogglePopover(ActivePopover::About));
                }
            },
        );

        // Right-aligned compact status badge in menu bar
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui.available_width() >= 140.0 {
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
            if vm.has_unsaved_changes {
                ui.label(
                    RichText::new(loc.pick("● 未保存", "● Unsaved"))
                        .size(10.5)
                        .color(p.accent),
                );
            }
        });
    });
    state.open_menu_mnemonic = open_mnemonic;
}

/// Interactive Keyboard Shortcuts Manager & Canvas Gestures Cheat Sheet modal.
pub(crate) fn render_shortcuts_modal(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    let modal_w = (screen.width() - 48.0).clamp(360.0, 620.0);
    let list_h = clamp_modal_height(screen.height(), 250.0, 180.0, 420.0);

    Area::new(Id::unique("saier_shortcuts_modal"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            modal_card_frame_padded(p, (16, 14)).show(ui, |ui| {
                ui.set_width(modal_w);

                // Header
                ui.horizontal(|ui| {
                    ui.label(title_text(
                        ui.ctx(),
                        loc.pick(
                            "键盘快捷键与画布手势",
                            "Keyboard Shortcuts & Canvas Gestures",
                        ),
                        14.0,
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ghost_icon_button(
                            ui,
                            p,
                            GlyphKind::Close,
                            22.0,
                            loc.pick("关闭", "Close"),
                        )
                        .clicked()
                        {
                            state.capturing_shortcut = None;
                            actions.push(StudioAction::ClosePopovers);
                        }
                    });
                });
                ui.separator();

                // Preset migration bar + Reset All
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                    ui.label(
                        RichText::new(loc.pick("迁移方案:", "Preset:"))
                            .size(11.5)
                            .color(p.text_muted),
                    );
                    for &preset in &KeymapPreset::ALL {
                        if ui
                            .selectable_label(
                                vm.keymap_preset == preset,
                                RichText::new(i18n::keymap_preset_label(loc, preset)).size(11.0),
                            )
                            .clicked()
                        {
                            state.capturing_shortcut = None;
                            actions.push(StudioAction::SetKeymapPreset(preset));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .compact_button(p, loc.pick("恢复默认", "Reset All"))
                            .on_hover_text(loc.pick(
                                "将当前方案恢复为默认快捷键",
                                "Restore all default bindings for this preset",
                            ))
                            .clicked()
                        {
                            state.capturing_shortcut = None;
                            actions.push(StudioAction::ResetKeymapToPreset);
                        }
                    });
                });

                ui.add_space(4.0);

                // Search filter
                studio_search_field(
                    ui,
                    p,
                    &mut state.shortcut_search,
                    loc.pick(
                        "搜索命令名称或按键（如 合并 / Ctrl+Z）",
                        "Filter by command or key (e.g. Merge / Ctrl+Z)",
                    ),
                    ui.available_width(),
                    "shortcut_search",
                );

                ui.add_space(4.0);

                // Category tabs
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    let all_active =
                        state.shortcut_category.is_none() && !state.shortcut_show_gestures_only;
                    if ui
                        .selectable_label(
                            all_active,
                            RichText::new(loc.pick("全部", "All")).size(11.0),
                        )
                        .clicked()
                    {
                        state.shortcut_category = None;
                        state.shortcut_show_gestures_only = false;
                    }
                    for &cat in &KeyCommandCategory::ALL {
                        let cat_lbl = match loc {
                            Locale::ZhCn => cat.label_zh(),
                            Locale::En => cat.label_en(),
                        };
                        let active = state.shortcut_category == Some(cat)
                            && !state.shortcut_show_gestures_only;
                        if ui
                            .selectable_label(active, RichText::new(cat_lbl).size(11.0))
                            .clicked()
                        {
                            state.shortcut_category = Some(cat);
                            state.shortcut_show_gestures_only = false;
                        }
                    }
                    if ui
                        .selectable_label(
                            state.shortcut_show_gestures_only,
                            RichText::new(loc.pick("画布手势", "Gestures")).size(11.0),
                        )
                        .clicked()
                    {
                        state.shortcut_show_gestures_only = true;
                        state.shortcut_category = None;
                    }
                });

                if let Some(target_cmd) = state.capturing_shortcut {
                    ui.add_space(4.0);
                    Frame::new()
                        .fill(p.accent_fill)
                        .stroke(Stroke::new(1.0, p.accent))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} 「{}」 · {}",
                                    loc.pick("正在录制快捷键:", "Recording shortcut for"),
                                    i18n::key_command_label(loc, target_cmd),
                                    loc.pick(
                                        "请直接按下组合键（Esc 取消 · Backspace/Del 解绑）",
                                        "Press key combo (Esc cancel · Backspace/Del unbind)"
                                    ),
                                ))
                                .size(11.0)
                                .color(p.text_primary),
                            );
                        });
                }

                ui.add_space(4.0);
                ui.separator();

                let q = state.shortcut_search.trim().to_ascii_lowercase();
                ScrollArea::vertical()
                    .id_salt("shortcuts_modal_scroll")
                    .max_height(list_h)
                    .show(ui, |ui| {
                        if !state.shortcut_show_gestures_only {
                            for &cmd in KeyCommand::ALL {
                                if let Some(cat) = state.shortcut_category {
                                    if cmd.category() != cat {
                                        continue;
                                    }
                                }
                                let label = i18n::key_command_label(loc, cmd);
                                let chord_str = vm.shortcut_for(cmd);
                                if !q.is_empty()
                                    && !label.to_ascii_lowercase().contains(&q)
                                    && !chord_str.to_ascii_lowercase().contains(&q)
                                {
                                    continue;
                                }

                                let is_capturing = state.capturing_shortcut == Some(cmd);
                                let is_custom = vm.is_command_customized(cmd);
                                let cat_lbl = match loc {
                                    Locale::ZhCn => cmd.category().label_zh(),
                                    Locale::En => cmd.category().label_en(),
                                };

                                ui.horizontal(|ui| {
                                    ui.set_min_width(modal_w - 24.0);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(72.0, 22.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(cat_lbl)
                                                    .size(10.0)
                                                    .color(p.text_muted),
                                            );
                                        },
                                    );

                                    ui.label(RichText::new(label).size(11.5).color(if is_custom {
                                        p.accent
                                    } else {
                                        p.text_primary
                                    }));

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if is_custom
                                                && studio_icon_button(
                                                    ui,
                                                    p,
                                                    ButtonVariant::Ghost,
                                                    ButtonSize::Compact,
                                                    GlyphKind::Icon(IconKind::RotateReset),
                                                    loc.pick(
                                                        "恢复此命令默认快捷键",
                                                        "Reset this shortcut to default",
                                                    ),
                                                )
                                                .clicked()
                                            {
                                                if is_capturing {
                                                    state.capturing_shortcut = None;
                                                }
                                                actions.push(StudioAction::ResetKeyCommand(cmd));
                                            }

                                            let keycap_text = if is_capturing {
                                                loc.pick("请按键...", "Press key...").to_owned()
                                            } else if chord_str.is_empty() {
                                                loc.pick("未绑定", "Unbound").to_owned()
                                            } else {
                                                chord_str
                                            };
                                            let mut btn = egui::Button::new(
                                                RichText::new(keycap_text)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(if is_capturing || is_custom {
                                                        p.accent
                                                    } else {
                                                        p.text_primary
                                                    }),
                                            )
                                            .min_size(Vec2::new(92.0, 22.0));
                                            if is_capturing {
                                                btn = btn.stroke(Stroke::new(1.5, p.accent));
                                            }
                                            if ui
                                                .add(btn)
                                                .on_hover_text(loc.pick(
                                                    "点击后按下新快捷键",
                                                    "Click then press a key combo to rebind",
                                                ))
                                                .clicked()
                                            {
                                                state.capturing_shortcut =
                                                    if is_capturing { None } else { Some(cmd) };
                                            }
                                        },
                                    );
                                });
                            }
                        }

                        if state.shortcut_show_gestures_only || state.shortcut_category.is_none() {
                            if !state.shortcut_show_gestures_only {
                                ui.add_space(8.0);
                                ui.separator();
                            }
                            ui.label(
                                RichText::new(loc.pick(
                                    "画布交互手势速查 (鼠标 / 数位笔)",
                                    "Canvas Navigation & Brush Gestures",
                                ))
                                .strong()
                                .size(11.5)
                                .color(p.accent),
                            );
                            ui.add_space(4.0);
                            for g in CANVAS_GESTURES {
                                let g_chord = match loc {
                                    Locale::ZhCn => g.chord_zh,
                                    Locale::En => g.chord_en,
                                };
                                let g_desc = match loc {
                                    Locale::ZhCn => g.desc_zh,
                                    Locale::En => g.desc_en,
                                };
                                if !q.is_empty()
                                    && !g_chord.to_ascii_lowercase().contains(&q)
                                    && !g_desc.to_ascii_lowercase().contains(&q)
                                {
                                    continue;
                                }
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(g_desc).size(11.5));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(g_chord)
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(p.text_muted),
                                            );
                                        },
                                    );
                                });
                            }
                        }
                    });
            });
        });
}

/// Compact About dialog accessible from `Help -> About Saier Studio`.
pub(crate) fn render_about_modal(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    Area::new(Id::unique("saier_about_modal"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            modal_card_frame_padded(p, (20, 16)).show(ui, |ui| {
                ui.set_width(360.0);
                ui.horizontal(|ui| {
                    if let Some(logo) = &state.brand_logo {
                        ui.add(egui::Image::new(logo).fit_to_exact_size(Vec2::splat(36.0)));
                    }
                    ui.vertical(|ui| {
                        ui.label(title_text(
                            ui.ctx(),
                            format!("{} (Saier Studio)", loc.app_name()),
                            14.5,
                        ));
                        ui.label(
                            RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .monospace()
                                .size(11.0)
                                .color(p.accent),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ghost_icon_button(
                            ui,
                            p,
                            GlyphKind::Close,
                            22.0,
                            loc.pick("关闭", "Close"),
                        )
                        .clicked()
                        {
                            actions.push(StudioAction::ClosePopovers);
                        }
                    });
                });
                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new(loc.pick(
                        "高性能原生数字绘画工作台 · Rust + wgpu + SDL3 + egui + MCP",
                        "Native Digital Painting Studio · Rust + wgpu + SDL3 + egui + MCP",
                    ))
                    .size(11.5)
                    .color(p.text_muted),
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(loc.pick("快捷键设置...", "Shortcuts..."))
                        .clicked()
                    {
                        actions.push(StudioAction::TogglePopover(ActivePopover::Shortcuts));
                    }
                    if ui.button(loc.pick("检查更新", "Check Updates")).clicked() {
                        actions.push(StudioAction::CheckForUpdates);
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui.button(loc.pick("导出调试信息", "Diagnostics")).clicked() {
                        actions.push(StudioAction::ExportDiagnostics);
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui.button(loc.pick("反馈问题", "Support")).clicked() {
                        actions.push(StudioAction::OpenGitHubIssue);
                        actions.push(StudioAction::ClosePopovers);
                    }
                });
            });
        });
}
