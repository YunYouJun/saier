use std::collections::HashSet;
use std::path::PathBuf;

use saier_scene::{AdjustmentSpec, ColorGamut, RenderingIntent, SoftProofConfig, SoftProofProfile};
use saier_studio::controller::{ActivePopover, ActiveTool, StudioAction, StudioViewModel};
use saier_studio::i18n::Locale;
use saier_studio::keymap::{KeyChord, KeyCodeName, KeyCommand};
use saier_studio::native_dialog::{pick_open_file, pick_save_file};
use saier_studio::prefs::{SplitViewMode, WorkspacePreset};
use saier_studio::rulers::{RulerMode, SymmetryMode};

use crate::ui_egui::UiRuntimeState;

/// Commands emitted by the native macOS `NSMenu` bar and resolved in the desktop event loop.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeMenuCommand {
    // App menu
    OpenAbout,
    CheckForUpdates,
    OpenPreferences,
    OpenShortcuts,
    RequestQuit,

    // File
    NewDocumentTab,
    OpenWelcomeHub,
    OpenProjectDialog,
    OpenRecentArtwork(PathBuf),
    PruneMissingRecent,
    ClearRecentArtworks,
    SaveProject,
    SaveProjectAsDialog,
    ImportImageAsLayerDialog,
    ImportPsdDialog,
    ImportSai2Dialog,
    ExportPngDialog,
    ExportJpegDialog,
    ExportPsdDialog,
    ExportTimelapseMp430s,
    ExportTrajectoryMp4,
    ExportTimelapse,
    CloseActiveTab,

    // Edit
    Undo,
    Redo,
    CutSelection,
    CopySelection,
    PasteClipboard,
    ClearActiveLayer,
    ToggleFreeTransform,
    SwapColors,
    ToggleTransparentColor,

    // Image
    OpenCanvasActions,
    CropToSelection,
    RotateCanvas90Cw,
    FlipCanvasHorizontal,
    FlipCanvasVertical,

    // Layer
    AddRasterLayer,
    AddVectorLayer,
    AddGroupLayer,
    AddAdjustmentHueSaturation,
    AddAdjustmentBrightnessContrast,
    AddAdjustmentLevels,
    AddAdjustmentCurves,
    AddAdjustmentColorBalance,
    AddAdjustmentGradientMapCyber,
    AddAdjustmentGradientMapRetro,
    AddAdjustmentGradientMapCyan,
    DuplicateActiveLayer,
    MergeActiveLayerDown,
    RasterizeActiveVectorLayer,
    VectorizeActiveLayer,
    AddActiveLayerMask,
    ToggleActiveLayerMaskEnabled,
    ToggleEditActiveLayerMask,
    DeleteActiveLayerMask,
    ToggleActiveLayerClipping,
    ToggleActiveLayerLockAlpha,
    DryActiveLayer,
    DryAllLayers,
    MoveActiveLayerUp,
    MoveActiveLayerDown,
    ClearActiveLayerDirect,
    DeleteActiveLayer,

    // Select
    SelectAll,
    Deselect,
    InvertSelection,
    ExpandSelection,
    ContractSelection,
    FeatherSelection,
    SelectActiveLayerOpacity,
    SelectLassoFillTool,

    // Filter
    OpenGradientMap,
    ApplyInvertColors,
    ApplyGaussianBlur,
    ApplyOutlineStroke,
    RunPluginAction {
        plugin_id: String,
        action_id: String,
    },

    // View
    ZoomIn,
    ZoomOut,
    ZoomActualPixels,
    ResetView,
    ToggleFlipHorizontal,
    ResetRotation,
    ToggleGrid,
    TogglePerspectiveGuide,
    TogglePrintTemplateGuides,
    TogglePrintTemplateMask,
    ClearPrintTemplate,
    SetRulerMode(RulerMode),
    SetDocumentColorGamut {
        gamut: ColorGamut,
        convert_pixels: bool,
    },
    SetSoftProofProfile(SoftProofProfile),
    ToggleGamutWarning,
    ToggleSimulatePaperWhite,
    SetProofRenderingIntent(RenderingIntent),
    SetSymmetryMode(SymmetryMode),
    ToggleImpastoLighting,
    ToggleImmersive,

    // Window
    ToggleLeftDock,
    ToggleRightDock,
    SetWorkspacePreset(WorkspacePreset),
    SetSplitViewMode(SplitViewMode),
    ToggleSplitGrayscale,
    ToggleReferenceWindow,
    ToggleAnimationTimeline,
    ToggleReplayMode,
    ToggleBlenderBridge,
    ToggleAiCleanup,
    SelectTheme(String),
    ToggleTheme,
    SetLocale(Locale),

    // Help
    ReopenOnboarding,
    ExportDiagnostics,
    OpenGitHubIssue,
    OpenCrashLogsDir,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug)]
pub(crate) struct MenuEntrySpec {
    pub(crate) command: NativeMenuCommand,
    pub(crate) enabled: bool,
}

const NSEVENT_MODIFIER_SHIFT: u64 = 1 << 17;
const NSEVENT_MODIFIER_OPTION: u64 = 1 << 19;
const NSEVENT_MODIFIER_COMMAND: u64 = 1 << 20;

/// Converts a [`KeyChord`] into a macOS `NSMenuItem` `(keyEquivalent, modifierMask)` pair.
///
/// Only shortcuts with `cmd_or_ctrl == true` are attached to native menu items so single-key
/// painting/tool hotkeys (`B`, `E`, `X`, `H`, `Tab`, etc.) remain handled by SDL `KeymapRegistry`.
#[must_use]
pub fn key_chord_to_macos_equiv(chord: KeyChord) -> Option<(&'static str, u64)> {
    if !chord.cmd_or_ctrl {
        return None;
    }
    let key = match chord.code {
        KeyCodeName::A => "a",
        KeyCodeName::B => "b",
        KeyCodeName::C => "c",
        KeyCodeName::D => "d",
        KeyCodeName::E => "e",
        KeyCodeName::F => "f",
        KeyCodeName::G => "g",
        KeyCodeName::H => "h",
        KeyCodeName::I => "i",
        KeyCodeName::J => "j",
        KeyCodeName::K => "k",
        KeyCodeName::L => "l",
        KeyCodeName::M => "m",
        KeyCodeName::N => "n",
        KeyCodeName::O => "o",
        KeyCodeName::P => "p",
        KeyCodeName::Q => "q",
        KeyCodeName::R => "r",
        KeyCodeName::S => "s",
        KeyCodeName::T => "t",
        KeyCodeName::U => "u",
        KeyCodeName::V => "v",
        KeyCodeName::W => "w",
        KeyCodeName::X => "x",
        KeyCodeName::Y => "y",
        KeyCodeName::Z => "z",
        KeyCodeName::Num0 => "0",
        KeyCodeName::Num1 => "1",
        KeyCodeName::Num2 => "2",
        KeyCodeName::Num3 => "3",
        KeyCodeName::Num4 => "4",
        KeyCodeName::Num5 => "5",
        KeyCodeName::Num6 => "6",
        KeyCodeName::Num7 => "7",
        KeyCodeName::Num8 => "8",
        KeyCodeName::Num9 => "9",
        KeyCodeName::LeftBracket => "[",
        KeyCodeName::RightBracket => "]",
        KeyCodeName::Comma => ",",
        KeyCodeName::Equals => "=",
        KeyCodeName::Minus => "-",
        KeyCodeName::Space => " ",
        KeyCodeName::Enter => "\r",
        KeyCodeName::Tab => "\t",
        KeyCodeName::Escape => "\u{001b}",
        KeyCodeName::Backspace => "\u{0008}",
        KeyCodeName::Delete => "\u{007f}",
        KeyCodeName::F1
        | KeyCodeName::F2
        | KeyCodeName::F3
        | KeyCodeName::F4
        | KeyCodeName::F5
        | KeyCodeName::F6
        | KeyCodeName::F7
        | KeyCodeName::F8
        | KeyCodeName::F9
        | KeyCodeName::F10
        | KeyCodeName::F11
        | KeyCodeName::F12 => return None,
    };

    let mut mask = NSEVENT_MODIFIER_COMMAND;
    if chord.shift {
        mask |= NSEVENT_MODIFIER_SHIFT;
    }
    if chord.alt {
        mask |= NSEVENT_MODIFIER_OPTION;
    }
    Some((key, mask))
}

const MENU_KEY_COMMANDS: [KeyCommand; 23] = [
    KeyCommand::NewDocument,
    KeyCommand::LoadProject,
    KeyCommand::SaveProject,
    KeyCommand::ExportPsd,
    KeyCommand::CloseTab,
    KeyCommand::Undo,
    KeyCommand::Redo,
    KeyCommand::Cut,
    KeyCommand::Copy,
    KeyCommand::Paste,
    KeyCommand::ClearActiveLayer,
    KeyCommand::FreeTransform,
    KeyCommand::SwapColors,
    KeyCommand::ToggleTransparentColor,
    KeyCommand::OpenShortcuts,
    KeyCommand::NewRasterLayer,
    KeyCommand::DuplicateLayer,
    KeyCommand::MergeLayerDown,
    KeyCommand::SelectAll,
    KeyCommand::Deselect,
    KeyCommand::InvertSelection,
    KeyCommand::InvertColors,
    KeyCommand::ZoomIn,
];

const MENU_KEY_COMMANDS_EXTRA: [KeyCommand; 11] = [
    KeyCommand::ZoomOut,
    KeyCommand::ZoomActualPixels,
    KeyCommand::ResetView,
    KeyCommand::ToggleFlipHorizontal,
    KeyCommand::ResetRotation,
    KeyCommand::ToggleGrid,
    KeyCommand::ToggleImmersive,
    KeyCommand::ToggleLeftDock,
    KeyCommand::ToggleRightDock,
    KeyCommand::ToggleReferenceWindow,
    KeyCommand::ToggleAnimationTimeline,
];

type PluginMenuSnapshot = (String, bool, Vec<(String, String)>);

/// Snapshot key used to rebuild the native macOS menu bar only when menu-visible state changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeMenuSyncKey {
    locale: Locale,
    active_theme_id: String,
    themes: Vec<(String, String)>,
    tab_count: usize,
    has_clipboard: bool,
    has_active_layer: bool,
    active_layer_has_mask: bool,
    active_layer_mask_enabled: bool,
    active_layer_editing_mask: bool,
    active_layer_clipping: bool,
    active_layer_lock_alpha: bool,
    active_layer_has_wet_media: bool,
    any_layer_has_wet_media: bool,
    active_layer_is_vector: bool,
    layer_count: usize,
    free_transform_active: bool,
    transparent_erase_mode: bool,
    has_selection: bool,
    timelapse_available: bool,
    trajectory_available: bool,
    flip_h: bool,
    rotation_nonzero: bool,
    show_grid: bool,
    perspective_active: bool,
    has_print_template: bool,
    print_guides_visible: bool,
    print_mask_visible: bool,
    ruler_mode: RulerMode,
    document_gamut: ColorGamut,
    soft_proof: SoftProofConfig,
    impasto_lighting_enabled: bool,
    symmetry_mode: SymmetryMode,
    immersive_mode: bool,
    show_left_dock: bool,
    show_right_dock: bool,
    workspace_preset: WorkspacePreset,
    split_view: SplitViewMode,
    split_grayscale: bool,
    ref_image_visible: bool,
    animation_enabled: bool,
    replay_mode: bool,
    blender_open: bool,
    ai_assist_enabled: bool,
    ai_cleanup_open: bool,
    recent_artworks: Vec<(String, String, bool, bool)>,
    plugins: Vec<PluginMenuSnapshot>,
    chords: Vec<Option<KeyChord>>,
}

impl NativeMenuSyncKey {
    #[must_use]
    pub fn from_view_model(vm: &StudioViewModel) -> Self {
        let active = vm.active_layer.as_ref();
        let mut chords =
            Vec::with_capacity(MENU_KEY_COMMANDS.len() + MENU_KEY_COMMANDS_EXTRA.len() + 1);
        for cmd in MENU_KEY_COMMANDS {
            chords.push(vm.chord_for(cmd));
        }
        for cmd in MENU_KEY_COMMANDS_EXTRA {
            chords.push(vm.chord_for(cmd));
        }
        chords.push(vm.chord_for(KeyCommand::ToggleTheme));

        Self {
            locale: vm.locale,
            active_theme_id: vm.active_theme.id.clone(),
            themes: vm
                .available_themes
                .iter()
                .map(|(id, name, _)| (id.clone(), name.clone()))
                .collect(),
            tab_count: vm.tabs.len(),
            has_clipboard: vm.has_clipboard,
            has_active_layer: active.is_some(),
            active_layer_has_mask: active.is_some_and(|l| l.has_mask),
            active_layer_mask_enabled: active.is_some_and(|l| l.mask_enabled),
            active_layer_editing_mask: active.is_some_and(|l| l.editing_mask),
            active_layer_clipping: active.is_some_and(|l| l.clipping_mask),
            active_layer_lock_alpha: active.is_some_and(|l| l.lock_alpha),
            active_layer_has_wet_media: active.is_some_and(|l| l.has_wet_media),
            any_layer_has_wet_media: vm.layers.iter().any(|l| l.has_wet_media),
            active_layer_is_vector: vm.active_layer_is_vector,
            layer_count: vm.layers.len(),
            free_transform_active: vm.free_transform_active,
            transparent_erase_mode: vm.transparent_erase_mode,
            has_selection: vm.has_selection,
            timelapse_available: vm.timelapse_frames > 0,
            trajectory_available: vm.trajectory_strokes > 0,
            flip_h: vm.flip_h,
            rotation_nonzero: vm.rotation_rad.abs() > 1e-4,
            show_grid: vm.show_grid,
            perspective_active: vm.perspective_overlay.enabled && vm.perspective_overlay.available,
            has_print_template: vm.print_template.is_some(),
            print_guides_visible: vm.print_template.as_ref().is_some_and(|t| t.visible),
            print_mask_visible: vm.print_template.as_ref().is_some_and(|t| t.show_trim_mask),
            ruler_mode: vm.ruler_mode,
            document_gamut: vm.document_gamut,
            soft_proof: vm.soft_proof,
            impasto_lighting_enabled: vm.impasto_lighting.enabled,
            symmetry_mode: vm.symmetry_mode,
            immersive_mode: vm.immersive_mode,
            show_left_dock: vm.show_left_dock,
            show_right_dock: vm.show_right_dock,
            workspace_preset: vm.workspace_layout.preset,
            split_view: vm.workspace_layout.split_view,
            split_grayscale: vm.workspace_layout.split_grayscale,
            ref_image_visible: vm.ref_image.visible,
            animation_enabled: vm.animation.enabled,
            replay_mode: vm.replay_mode,
            blender_open: vm.active_popover == ActivePopover::BlenderBridge,
            ai_assist_enabled: vm.ai_assist.enabled,
            ai_cleanup_open: vm.active_popover == ActivePopover::AiCleanup,
            recent_artworks: vm
                .recent_artworks
                .iter()
                .take(10)
                .map(|e| (e.path.clone(), e.title.clone(), e.pinned, e.exists))
                .collect(),
            plugins: vm
                .plugins
                .iter()
                .map(|(m, enabled)| {
                    (
                        m.id.clone(),
                        *enabled,
                        m.actions
                            .iter()
                            .map(|a| (a.id.clone(), a.label.clone()))
                            .collect(),
                    )
                })
                .collect(),
            chords,
        }
    }
}

/// Resolves a [`NativeMenuCommand`] (including native open/save file pickers) into a [`StudioAction`].
pub fn resolve_menu_command(
    cmd: NativeMenuCommand,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
) -> Option<StudioAction> {
    let loc = vm.locale;
    let active_layer = vm.active_layer.as_ref();
    match cmd {
        NativeMenuCommand::OpenAbout => Some(StudioAction::TogglePopover(ActivePopover::About)),
        NativeMenuCommand::CheckForUpdates => Some(StudioAction::CheckForUpdates),
        NativeMenuCommand::OpenPreferences => {
            Some(StudioAction::TogglePopover(ActivePopover::PluginsAndKeys))
        }
        NativeMenuCommand::OpenShortcuts => {
            Some(StudioAction::TogglePopover(ActivePopover::Shortcuts))
        }
        NativeMenuCommand::RequestQuit => Some(StudioAction::RequestQuit),

        NativeMenuCommand::NewDocumentTab => Some(StudioAction::NewDocumentTab {
            width: state.doc_edit_w,
            height: state.doc_edit_h,
        }),
        NativeMenuCommand::OpenWelcomeHub => Some(StudioAction::OpenWelcomeHub),
        NativeMenuCommand::OpenProjectDialog => {
            pick_open_file(loc.pick("打开云绘工程", "Open Saier Project"), &["saier"])
                .map(StudioAction::OpenRecentArtwork)
        }
        NativeMenuCommand::OpenRecentArtwork(path) => Some(StudioAction::OpenRecentArtwork(path)),
        NativeMenuCommand::PruneMissingRecent => Some(StudioAction::PruneMissingRecentArtworks),
        NativeMenuCommand::ClearRecentArtworks => Some(StudioAction::ClearRecentArtworks),
        NativeMenuCommand::SaveProject => Some(StudioAction::SaveProject),
        NativeMenuCommand::SaveProjectAsDialog => pick_save_file(
            loc.pick("另存为云绘工程", "Save Saier Project"),
            "artwork.saier",
            &["saier"],
        )
        .map(StudioAction::SaveProjectAs),
        NativeMenuCommand::ImportImageAsLayerDialog => pick_open_file(
            loc.pick("导入图片为新图层", "Import Image as Layer"),
            &["png", "jpg", "jpeg", "webp", "bmp"],
        )
        .map(StudioAction::ImportImageAsLayer),
        NativeMenuCommand::ImportPsdDialog => {
            pick_open_file(loc.pick("导入 Adobe PSD", "Import Adobe PSD"), &["psd"])
                .map(StudioAction::ImportPsdFrom)
        }
        NativeMenuCommand::ImportSai2Dialog => pick_open_file(
            loc.pick("导入 PaintTool SAI 2", "Import PaintTool SAI 2"),
            &["sai2"],
        )
        .map(StudioAction::ImportSai2From),
        NativeMenuCommand::ExportPngDialog => pick_save_file(
            loc.pick("导出 PNG 图像", "Export PNG Image"),
            "artwork.png",
            &["png"],
        )
        .map(StudioAction::ExportPngTo),
        NativeMenuCommand::ExportJpegDialog => pick_save_file(
            loc.pick("导出 JPEG 图像", "Export JPEG Image"),
            "artwork.jpg",
            &["jpg", "jpeg"],
        )
        .map(StudioAction::ExportJpegTo),
        NativeMenuCommand::ExportPsdDialog => {
            if !vm.psd_export_warnings.is_empty() {
                state.pending_psd_export_confirm = true;
                None
            } else {
                pick_save_file(
                    loc.pick("导出 Adobe PSD", "Export Adobe PSD"),
                    "artwork.psd",
                    &["psd"],
                )
                .map(StudioAction::ExportPsdTo)
            }
        }
        NativeMenuCommand::ExportTimelapseMp430s => Some(StudioAction::ExportTimelapseMp430s),
        NativeMenuCommand::ExportTrajectoryMp4 => Some(StudioAction::ExportTrajectoryMp4),
        NativeMenuCommand::ExportTimelapse => Some(StudioAction::ExportTimelapse),
        NativeMenuCommand::CloseActiveTab => {
            Some(StudioAction::RequestCloseDocumentTab(vm.active_tab_index))
        }

        NativeMenuCommand::Undo => Some(StudioAction::Undo),
        NativeMenuCommand::Redo => Some(StudioAction::Redo),
        NativeMenuCommand::CutSelection => Some(StudioAction::CutSelection),
        NativeMenuCommand::CopySelection => Some(StudioAction::CopySelection),
        NativeMenuCommand::PasteClipboard => Some(StudioAction::PasteClipboard),
        NativeMenuCommand::ClearActiveLayer => {
            active_layer.map(|_| StudioAction::ClearActiveLayerOrSelection)
        }
        NativeMenuCommand::ClearActiveLayerDirect => {
            active_layer.map(|l| StudioAction::ClearLayer(l.id))
        }
        NativeMenuCommand::ToggleFreeTransform => {
            if vm.free_transform_active {
                Some(StudioAction::CommitFreeTransform)
            } else {
                Some(StudioAction::BeginFreeTransform)
            }
        }
        NativeMenuCommand::SwapColors => Some(StudioAction::SwapColors),
        NativeMenuCommand::ToggleTransparentColor => Some(StudioAction::ToggleTransparentColor),

        NativeMenuCommand::OpenCanvasActions => {
            state.gradient_map_tab_selected = false;
            (vm.active_popover != ActivePopover::Actions)
                .then_some(StudioAction::TogglePopover(ActivePopover::Actions))
        }
        NativeMenuCommand::CropToSelection => Some(StudioAction::CropToSelection),
        NativeMenuCommand::RotateCanvas90Cw => Some(StudioAction::RotateCanvasDocument90Cw),
        NativeMenuCommand::FlipCanvasHorizontal => Some(StudioAction::FlipCanvasDocumentHorizontal),
        NativeMenuCommand::FlipCanvasVertical => Some(StudioAction::FlipCanvasDocumentVertical),

        NativeMenuCommand::AddRasterLayer => Some(StudioAction::AddRasterLayer),
        NativeMenuCommand::AddVectorLayer => Some(StudioAction::AddVectorLayer),
        NativeMenuCommand::AddGroupLayer => Some(StudioAction::AddGroupLayer),
        NativeMenuCommand::AddAdjustmentHueSaturation => Some(StudioAction::AddAdjustmentLayer(
            AdjustmentSpec::HueSaturation {
                hue: 0.0,
                saturation: 0.0,
                lightness: 0.0,
            },
        )),
        NativeMenuCommand::AddAdjustmentBrightnessContrast => Some(
            StudioAction::AddAdjustmentLayer(AdjustmentSpec::BrightnessContrast {
                brightness: 0.0,
                contrast: 0.0,
            }),
        ),
        NativeMenuCommand::AddAdjustmentLevels => {
            Some(StudioAction::AddAdjustmentLayer(AdjustmentSpec::Levels {
                black: 0.0,
                gamma: 1.0,
                white: 1.0,
            }))
        }
        NativeMenuCommand::AddAdjustmentCurves => {
            Some(StudioAction::AddAdjustmentLayer(AdjustmentSpec::Curves {
                rgb: state.curve_rgb.clone(),
                r: state.curve_r.clone(),
                g: state.curve_g.clone(),
                b: state.curve_b.clone(),
            }))
        }
        NativeMenuCommand::AddAdjustmentColorBalance => Some(StudioAction::AddAdjustmentLayer(
            AdjustmentSpec::ColorBalance {
                shadows: [0.0, 0.0, 0.0],
                midtones: [0.0, 0.0, 0.0],
                highlights: [0.0, 0.0, 0.0],
            },
        )),
        NativeMenuCommand::AddAdjustmentGradientMapCyber => Some(
            StudioAction::ApplyPosterGradientMapPreset("gradient_map_cyber_blue".to_owned()),
        ),
        NativeMenuCommand::AddAdjustmentGradientMapRetro => Some(
            StudioAction::ApplyPosterGradientMapPreset("gradient_map_retro_warm".to_owned()),
        ),
        NativeMenuCommand::AddAdjustmentGradientMapCyan => Some(
            StudioAction::ApplyPosterGradientMapPreset("gradient_map_angel_cyan".to_owned()),
        ),
        NativeMenuCommand::DuplicateActiveLayer => {
            active_layer.map(|l| StudioAction::DuplicateLayer(l.id))
        }
        NativeMenuCommand::MergeActiveLayerDown => {
            active_layer.map(|l| StudioAction::MergeLayerDown(l.id))
        }
        NativeMenuCommand::RasterizeActiveVectorLayer => {
            active_layer.map(|l| StudioAction::RasterizeVectorLayer(l.id))
        }
        NativeMenuCommand::VectorizeActiveLayer => Some(StudioAction::VectorizeActiveLayer),
        NativeMenuCommand::AddActiveLayerMask => {
            active_layer.map(|l| StudioAction::AddLayerMask(l.id))
        }
        NativeMenuCommand::ToggleActiveLayerMaskEnabled => {
            active_layer.map(|l| StudioAction::ToggleLayerMaskEnabled(l.id))
        }
        NativeMenuCommand::ToggleEditActiveLayerMask => {
            active_layer.map(|l| StudioAction::ToggleEditLayerMask(l.id))
        }
        NativeMenuCommand::DeleteActiveLayerMask => {
            active_layer.map(|l| StudioAction::DeleteLayerMask(l.id))
        }
        NativeMenuCommand::ToggleActiveLayerClipping => {
            active_layer.map(|l| StudioAction::SetLayerClipping(l.id, !l.clipping_mask))
        }
        NativeMenuCommand::ToggleActiveLayerLockAlpha => {
            active_layer.map(|l| StudioAction::SetLayerLockAlpha(l.id, !l.lock_alpha))
        }
        NativeMenuCommand::DryActiveLayer => Some(StudioAction::DryActiveLayer),
        NativeMenuCommand::DryAllLayers => Some(StudioAction::DryAllLayers),
        NativeMenuCommand::MoveActiveLayerUp => {
            active_layer.map(|l| StudioAction::MoveLayerUp(l.id))
        }
        NativeMenuCommand::MoveActiveLayerDown => {
            active_layer.map(|l| StudioAction::MoveLayerDown(l.id))
        }
        NativeMenuCommand::DeleteActiveLayer => {
            active_layer.map(|l| StudioAction::DeleteLayer(l.id))
        }

        NativeMenuCommand::SelectAll => Some(StudioAction::SelectAll),
        NativeMenuCommand::Deselect => Some(StudioAction::Deselect),
        NativeMenuCommand::InvertSelection => Some(StudioAction::InvertSelection),
        NativeMenuCommand::ExpandSelection => Some(StudioAction::ExpandSelection(2)),
        NativeMenuCommand::ContractSelection => Some(StudioAction::ContractSelection(2)),
        NativeMenuCommand::FeatherSelection => Some(StudioAction::FeatherSelection(3)),
        NativeMenuCommand::SelectActiveLayerOpacity => {
            active_layer.map(|l| StudioAction::SelectLayerOpacity(l.id))
        }
        NativeMenuCommand::SelectLassoFillTool => {
            Some(StudioAction::SelectTool(ActiveTool::LassoFill))
        }

        NativeMenuCommand::OpenGradientMap => {
            state.gradient_map_tab_selected = true;
            (vm.active_popover != ActivePopover::Actions)
                .then_some(StudioAction::TogglePopover(ActivePopover::Actions))
        }
        NativeMenuCommand::ApplyInvertColors => Some(StudioAction::ApplyInvertColors),
        NativeMenuCommand::ApplyGaussianBlur => Some(StudioAction::ApplyGaussianBlur(3.0)),
        NativeMenuCommand::ApplyOutlineStroke => Some(StudioAction::ApplyOutlineStroke {
            width_px: 2.0,
            color: vm.color,
        }),
        NativeMenuCommand::RunPluginAction {
            plugin_id,
            action_id,
        } => Some(StudioAction::RunPluginAction {
            plugin_id,
            action_id,
            params: serde_json::Value::Object(Default::default()),
        }),

        NativeMenuCommand::ZoomIn => Some(StudioAction::ZoomBy(1.25)),
        NativeMenuCommand::ZoomOut => Some(StudioAction::ZoomBy(0.8)),
        NativeMenuCommand::ZoomActualPixels => Some(StudioAction::ZoomActualPixels),
        NativeMenuCommand::ResetView => Some(StudioAction::ResetView),
        NativeMenuCommand::ToggleFlipHorizontal => Some(StudioAction::ToggleFlipHorizontal),
        NativeMenuCommand::ResetRotation => Some(StudioAction::ResetRotation),
        NativeMenuCommand::ToggleGrid => Some(StudioAction::ToggleGrid),
        NativeMenuCommand::TogglePerspectiveGuide => Some(StudioAction::TogglePerspectiveGuide),
        NativeMenuCommand::TogglePrintTemplateGuides => {
            Some(StudioAction::TogglePrintTemplateGuides)
        }
        NativeMenuCommand::TogglePrintTemplateMask => Some(StudioAction::TogglePrintTemplateMask),
        NativeMenuCommand::ClearPrintTemplate => Some(StudioAction::SetPrintTemplate(None)),
        NativeMenuCommand::SetRulerMode(mode) => Some(StudioAction::SetRulerMode(mode)),
        NativeMenuCommand::SetDocumentColorGamut {
            gamut,
            convert_pixels,
        } => Some(StudioAction::SetDocumentColorGamut {
            gamut,
            convert_pixels,
        }),
        NativeMenuCommand::SetSoftProofProfile(profile) => {
            Some(StudioAction::SetSoftProofProfile(profile))
        }
        NativeMenuCommand::ToggleGamutWarning => Some(StudioAction::ToggleGamutWarning),
        NativeMenuCommand::ToggleSimulatePaperWhite => Some(StudioAction::ToggleSimulatePaperWhite),
        NativeMenuCommand::SetProofRenderingIntent(intent) => {
            Some(StudioAction::SetProofRenderingIntent(intent))
        }
        NativeMenuCommand::SetSymmetryMode(mode) => Some(StudioAction::SetSymmetryMode(mode)),
        NativeMenuCommand::ToggleImpastoLighting => {
            let mut next = vm.impasto_lighting;
            next.enabled = !next.enabled;
            Some(StudioAction::SetImpastoLighting(next))
        }
        NativeMenuCommand::ToggleImmersive => Some(StudioAction::ToggleImmersive),

        NativeMenuCommand::ToggleLeftDock => Some(StudioAction::ToggleLeftDock),
        NativeMenuCommand::ToggleRightDock => Some(StudioAction::ToggleRightDock),
        NativeMenuCommand::SetWorkspacePreset(preset) => {
            Some(StudioAction::SetWorkspacePreset(preset))
        }
        NativeMenuCommand::SetSplitViewMode(mode) => Some(StudioAction::SetSplitViewMode(mode)),
        NativeMenuCommand::ToggleSplitGrayscale => Some(StudioAction::ToggleSplitGrayscale),
        NativeMenuCommand::ToggleReferenceWindow => Some(StudioAction::ToggleReferenceWindow),
        NativeMenuCommand::ToggleAnimationTimeline => Some(StudioAction::ToggleAnimationTimeline),
        NativeMenuCommand::ToggleReplayMode => Some(StudioAction::ToggleReplayMode),
        NativeMenuCommand::ToggleBlenderBridge => {
            Some(StudioAction::TogglePopover(ActivePopover::BlenderBridge))
        }
        NativeMenuCommand::ToggleAiCleanup => {
            Some(StudioAction::TogglePopover(ActivePopover::AiCleanup))
        }
        NativeMenuCommand::SelectTheme(id) => Some(StudioAction::SelectTheme(id)),
        NativeMenuCommand::ToggleTheme => Some(StudioAction::ToggleTheme),
        NativeMenuCommand::SetLocale(locale) => Some(StudioAction::SetLocale(locale)),

        NativeMenuCommand::ReopenOnboarding => Some(StudioAction::ReopenOnboarding),
        NativeMenuCommand::ExportDiagnostics => Some(StudioAction::ExportDiagnostics),
        NativeMenuCommand::OpenGitHubIssue => Some(StudioAction::OpenGitHubIssue),
        NativeMenuCommand::OpenCrashLogsDir => Some(StudioAction::OpenCrashLogsDir),
    }
}

/// Tracks key equivalents already claimed on the menu bar so duplicates are never registered twice.
#[allow(dead_code)]
struct EquivGuard {
    used: HashSet<(&'static str, u64)>,
}

#[allow(dead_code)]
impl EquivGuard {
    fn new() -> Self {
        let mut used = HashSet::new();
        used.insert(("h", NSEVENT_MODIFIER_COMMAND));
        used.insert(("h", NSEVENT_MODIFIER_COMMAND | NSEVENT_MODIFIER_OPTION));
        used.insert(("m", NSEVENT_MODIFIER_COMMAND));
        used.insert(("q", NSEVENT_MODIFIER_COMMAND));
        used.insert((",", NSEVENT_MODIFIER_COMMAND));
        Self { used }
    }

    fn take(&mut self, chord: Option<KeyChord>) -> Option<(&'static str, u64)> {
        let pair = chord.and_then(key_chord_to_macos_equiv)?;
        if self.used.insert(pair) {
            Some(pair)
        } else {
            None
        }
    }
}

#[allow(dead_code)]
fn cmd_equiv(
    vm: &StudioViewModel,
    guard: &mut EquivGuard,
    cmd: KeyCommand,
) -> Option<(&'static str, u64)> {
    guard.take(vm.chord_for(cmd))
}

/// Platform-native application menu bar synchronized with [`StudioViewModel`].
pub struct NativeMenuBar {
    last_sync: Option<NativeMenuSyncKey>,
}

impl Default for NativeMenuBar {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeMenuBar {
    #[must_use]
    pub fn new() -> Self {
        #[cfg(target_os = "macos")]
        macos_impl::init();
        Self { last_sync: None }
    }

    pub fn sync_if_needed(&mut self, vm: &StudioViewModel) {
        let key = NativeMenuSyncKey::from_view_model(vm);
        if self.last_sync.as_ref() == Some(&key) {
            return;
        }
        #[cfg(target_os = "macos")]
        macos_impl::rebuild(vm);
        self.last_sync = Some(key);
    }

    pub fn set_shortcut_suppression(&self, wants_keyboard_input: bool, capturing_shortcut: bool) {
        #[cfg(target_os = "macos")]
        macos_impl::set_shortcut_suppression(wants_keyboard_input, capturing_shortcut);
        #[cfg(not(target_os = "macos"))]
        let _ = (wants_keyboard_input, capturing_shortcut);
    }

    #[must_use]
    pub fn drain_commands(&self) -> Vec<NativeMenuCommand> {
        #[cfg(target_os = "macos")]
        {
            macos_impl::drain_commands()
        }
        #[cfg(not(target_os = "macos"))]
        {
            Vec::new()
        }
    }
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use core::ffi::{c_char, c_void};
    use std::ffi::CString;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::sync::{Mutex, Once};

    use saier_scene::{ColorGamut, RenderingIntent, SoftProofProfile};
    use saier_studio::controller::{ActivePopover, StudioViewModel};
    use saier_studio::i18n::Locale;
    use saier_studio::keymap::KeyCommand;
    use saier_studio::prefs::{SplitViewMode, WorkspacePreset};
    use saier_studio::rulers::{RulerMode, SymmetryMode};

    use super::{
        cmd_equiv, EquivGuard, MenuEntrySpec, NativeMenuCommand, NSEVENT_MODIFIER_COMMAND,
        NSEVENT_MODIFIER_OPTION,
    };

    type ObjcId = *mut c_void;
    type ObjcClass = *mut c_void;
    type ObjcSel = *const c_void;

    const NSEVENT_TYPE_KEY_DOWN: u64 = 10;

    static INIT_ONCE: Once = Once::new();
    static TARGET_PTR: AtomicU64Wrapper = AtomicU64Wrapper::new();
    static WAKEUP_EVENT_TYPE: AtomicU32 = AtomicU32::new(0);
    static WANTS_KEYBOARD_INPUT: AtomicBool = AtomicBool::new(false);
    static CAPTURING_SHORTCUT: AtomicBool = AtomicBool::new(false);
    static COMMAND_TABLE: Mutex<Vec<MenuEntrySpec>> = Mutex::new(Vec::new());
    static PENDING_COMMANDS: Mutex<Vec<NativeMenuCommand>> = Mutex::new(Vec::new());

    struct AtomicU64Wrapper(std::sync::atomic::AtomicUsize);

    impl AtomicU64Wrapper {
        const fn new() -> Self {
            Self(std::sync::atomic::AtomicUsize::new(0))
        }

        fn load(&self) -> ObjcId {
            self.0.load(Ordering::Acquire) as ObjcId
        }

        fn store(&self, ptr: ObjcId) {
            self.0.store(ptr as usize, Ordering::Release);
        }
    }

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> ObjcClass;
        fn objc_allocateClassPair(
            superclass: ObjcClass,
            name: *const c_char,
            extra_bytes: usize,
        ) -> ObjcClass;
        fn objc_registerClassPair(cls: ObjcClass);
        fn class_addMethod(
            cls: ObjcClass,
            name: ObjcSel,
            imp: *const c_void,
            types: *const c_char,
        ) -> i8;
        fn sel_registerName(name: *const c_char) -> ObjcSel;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

    #[link(name = "AppKit", kind = "framework")]
    extern "C" {}

    extern "C" fn on_saier_menu_item(_self: ObjcId, _cmd: ObjcSel, sender: ObjcId) {
        if sender.is_null() {
            return;
        }
        let tag = unsafe {
            let send_tag: unsafe extern "C" fn(ObjcId, ObjcSel) -> isize =
                core::mem::transmute(objc_msgSend as *const c_void);
            send_tag(sender, sel_registerName(c"tag".as_ptr()))
        };
        if tag < 0 {
            return;
        }
        let Ok(idx) = usize::try_from(tag) else {
            return;
        };
        let cmd_opt = COMMAND_TABLE
            .lock()
            .ok()
            .and_then(|table| table.get(idx).cloned());
        if let Some(entry) = cmd_opt {
            if !entry.enabled {
                return;
            }
            if let Ok(mut queue) = PENDING_COMMANDS.lock() {
                queue.push(entry.command);
            }
            push_sdl_wakeup_event();
        }
    }

    extern "C" fn validate_menu_item(_self: ObjcId, _cmd: ObjcSel, item: ObjcId) -> i8 {
        if item.is_null() {
            return 0;
        }
        let tag = unsafe {
            let send_tag: unsafe extern "C" fn(ObjcId, ObjcSel) -> isize =
                core::mem::transmute(objc_msgSend as *const c_void);
            send_tag(item, sel_registerName(c"tag".as_ptr()))
        };
        if tag < 0 {
            return 1;
        }
        let Ok(idx) = usize::try_from(tag) else {
            return 0;
        };
        let entry_opt = COMMAND_TABLE
            .lock()
            .ok()
            .and_then(|table| table.get(idx).cloned());
        let Some(entry) = entry_opt else {
            return 0;
        };
        if !entry.enabled {
            return 0;
        }

        // Only suppress menu key equivalents when a key-down is being processed while egui
        // TextEdit has keyboard focus or while capturing a custom shortcut binding.
        if CAPTURING_SHORTCUT.load(Ordering::Relaxed)
            || WANTS_KEYBOARD_INPUT.load(Ordering::Relaxed)
        {
            let is_key_down = unsafe { current_ns_event_type() == NSEVENT_TYPE_KEY_DOWN };
            if is_key_down {
                if CAPTURING_SHORTCUT.load(Ordering::Relaxed) {
                    return 0;
                }
                if !matches!(entry.command, NativeMenuCommand::RequestQuit) {
                    return 0;
                }
            }
        }
        1
    }

    unsafe fn current_ns_event_type() -> u64 {
        let msg_send_ptr = objc_msgSend as *const c_void;
        let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
            core::mem::transmute(msg_send_ptr);
        let send_u64: unsafe extern "C" fn(ObjcId, ObjcSel) -> u64 =
            core::mem::transmute(msg_send_ptr);
        let ns_app_cls = objc_getClass(c"NSApplication".as_ptr());
        if ns_app_cls.is_null() {
            return 0;
        }
        let ns_app = send_obj(ns_app_cls, sel_registerName(c"sharedApplication".as_ptr()));
        if ns_app.is_null() {
            return 0;
        }
        let ev = send_obj(ns_app, sel_registerName(c"currentEvent".as_ptr()));
        if ev.is_null() {
            return 0;
        }
        send_u64(ev, sel_registerName(c"type".as_ptr()))
    }

    fn push_sdl_wakeup_event() {
        let event_type = WAKEUP_EVENT_TYPE.load(Ordering::Relaxed);
        if event_type == 0 {
            return;
        }
        unsafe {
            let mut raw: sdl3::sys::events::SDL_Event = core::mem::zeroed();
            raw.user = sdl3::sys::events::SDL_UserEvent {
                r#type: event_type,
                ..Default::default()
            };
            let _ = sdl3::sys::events::SDL_PushEvent(&raw mut raw);
        }
    }

    pub fn init() {
        INIT_ONCE.call_once(|| {
            let ev_id = unsafe { sdl3::sys::events::SDL_RegisterEvents(1) };
            if ev_id != 0 {
                WAKEUP_EVENT_TYPE.store(ev_id, Ordering::Relaxed);
            }
            unsafe {
                let pool = objc_autoreleasePoolPush();
                ensure_target_instance();
                objc_autoreleasePoolPop(pool);
            }
        });
    }

    unsafe fn ensure_target_instance() -> ObjcId {
        let existing = TARGET_PTR.load();
        if !existing.is_null() {
            return existing;
        }
        let msg_send_ptr = objc_msgSend as *const c_void;
        let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
            core::mem::transmute(msg_send_ptr);

        let cls_name = c"SaierStudioMenuTarget";
        let mut cls = objc_getClass(cls_name.as_ptr());
        if cls.is_null() {
            let ns_object = objc_getClass(c"NSObject".as_ptr());
            if ns_object.is_null() {
                return core::ptr::null_mut();
            }
            cls = objc_allocateClassPair(ns_object, cls_name.as_ptr(), 0);
            if cls.is_null() {
                return core::ptr::null_mut();
            }
            class_addMethod(
                cls,
                sel_registerName(c"onSaierMenuItem:".as_ptr()),
                on_saier_menu_item as *const c_void,
                c"v@:@".as_ptr(),
            );
            class_addMethod(
                cls,
                sel_registerName(c"validateMenuItem:".as_ptr()),
                validate_menu_item as *const c_void,
                c"c@:@".as_ptr(),
            );
            objc_registerClassPair(cls);
        }
        let alloc = send_obj(cls, sel_registerName(c"alloc".as_ptr()));
        let inst = send_obj(alloc, sel_registerName(c"init".as_ptr()));
        if !inst.is_null() {
            TARGET_PTR.store(inst);
        }
        inst
    }

    pub fn set_shortcut_suppression(wants_keyboard_input: bool, capturing_shortcut: bool) {
        WANTS_KEYBOARD_INPUT.store(wants_keyboard_input, Ordering::Relaxed);
        CAPTURING_SHORTCUT.store(capturing_shortcut, Ordering::Relaxed);
    }

    pub fn drain_commands() -> Vec<NativeMenuCommand> {
        if let Ok(mut queue) = PENDING_COMMANDS.lock() {
            std::mem::take(&mut *queue)
        } else {
            Vec::new()
        }
    }

    pub fn rebuild(vm: &StudioViewModel) {
        init();
        unsafe {
            let pool = objc_autoreleasePoolPush();
            rebuild_in_pool(vm);
            objc_autoreleasePoolPop(pool);
        }
    }

    struct MenuBuilder {
        target: ObjcId,
        ns_app: ObjcId,
        entries: Vec<MenuEntrySpec>,
        equivs: EquivGuard,
    }

    impl MenuBuilder {
        unsafe fn new_menu(&self, title: &str) -> ObjcId {
            let msg_send_ptr = objc_msgSend as *const c_void;
            let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
                core::mem::transmute(msg_send_ptr);
            let send_id: unsafe extern "C" fn(ObjcId, ObjcSel, ObjcId) -> ObjcId =
                core::mem::transmute(msg_send_ptr);

            let cls = objc_getClass(c"NSMenu".as_ptr());
            let alloc = send_obj(cls, sel_registerName(c"alloc".as_ptr()));
            let ns_title = ns_string(title);
            let menu = send_id(
                alloc,
                sel_registerName(c"initWithTitle:".as_ptr()),
                ns_title,
            );
            send_obj(menu, sel_registerName(c"autorelease".as_ptr()))
        }

        unsafe fn add_submenu_to_parent(&self, parent: ObjcId, title: &str) -> ObjcId {
            let msg_send_ptr = objc_msgSend as *const c_void;
            let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
                core::mem::transmute(msg_send_ptr);
            let send_void_id: unsafe extern "C" fn(ObjcId, ObjcSel, ObjcId) =
                core::mem::transmute(msg_send_ptr);
            let send_init_item: unsafe extern "C" fn(
                ObjcId,
                ObjcSel,
                ObjcId,
                ObjcSel,
                ObjcId,
            ) -> ObjcId = core::mem::transmute(msg_send_ptr);

            let sub = self.new_menu(title);
            let item_cls = objc_getClass(c"NSMenuItem".as_ptr());
            let alloc = send_obj(item_cls, sel_registerName(c"alloc".as_ptr()));
            let item = send_init_item(
                alloc,
                sel_registerName(c"initWithTitle:action:keyEquivalent:".as_ptr()),
                ns_string(title),
                core::ptr::null(),
                ns_string(""),
            );
            let item = send_obj(item, sel_registerName(c"autorelease".as_ptr()));
            send_void_id(item, sel_registerName(c"setSubmenu:".as_ptr()), sub);
            send_void_id(parent, sel_registerName(c"addItem:".as_ptr()), item);
            sub
        }

        unsafe fn add_separator(&self, menu: ObjcId) {
            let msg_send_ptr = objc_msgSend as *const c_void;
            let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
                core::mem::transmute(msg_send_ptr);
            let send_void_id: unsafe extern "C" fn(ObjcId, ObjcSel, ObjcId) =
                core::mem::transmute(msg_send_ptr);
            let item_cls = objc_getClass(c"NSMenuItem".as_ptr());
            let sep = send_obj(item_cls, sel_registerName(c"separatorItem".as_ptr()));
            send_void_id(menu, sel_registerName(c"addItem:".as_ptr()), sep);
        }

        unsafe fn add_action_item(
            &mut self,
            menu: ObjcId,
            title: &str,
            command: NativeMenuCommand,
            equiv: Option<(&'static str, u64)>,
            enabled: bool,
            checked: bool,
        ) {
            let tag = self.entries.len() as isize;
            self.entries.push(MenuEntrySpec { command, enabled });
            let (key_str, mask) = equiv.unwrap_or(("", NSEVENT_MODIFIER_COMMAND));

            let msg_send_ptr = objc_msgSend as *const c_void;
            let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
                core::mem::transmute(msg_send_ptr);
            let send_void_id: unsafe extern "C" fn(ObjcId, ObjcSel, ObjcId) =
                core::mem::transmute(msg_send_ptr);
            let send_void_isize: unsafe extern "C" fn(ObjcId, ObjcSel, isize) =
                core::mem::transmute(msg_send_ptr);
            let send_void_u64: unsafe extern "C" fn(ObjcId, ObjcSel, u64) =
                core::mem::transmute(msg_send_ptr);
            let send_void_bool: unsafe extern "C" fn(ObjcId, ObjcSel, i8) =
                core::mem::transmute(msg_send_ptr);
            let send_init_item: unsafe extern "C" fn(
                ObjcId,
                ObjcSel,
                ObjcId,
                ObjcSel,
                ObjcId,
            ) -> ObjcId = core::mem::transmute(msg_send_ptr);

            let item_cls = objc_getClass(c"NSMenuItem".as_ptr());
            let alloc = send_obj(item_cls, sel_registerName(c"alloc".as_ptr()));
            let item = send_init_item(
                alloc,
                sel_registerName(c"initWithTitle:action:keyEquivalent:".as_ptr()),
                ns_string(title),
                sel_registerName(c"onSaierMenuItem:".as_ptr()),
                ns_string(key_str),
            );
            let item = send_obj(item, sel_registerName(c"autorelease".as_ptr()));
            if equiv.is_some() {
                send_void_u64(
                    item,
                    sel_registerName(c"setKeyEquivalentModifierMask:".as_ptr()),
                    mask,
                );
            }
            send_void_id(item, sel_registerName(c"setTarget:".as_ptr()), self.target);
            send_void_isize(item, sel_registerName(c"setTag:".as_ptr()), tag);
            send_void_bool(
                item,
                sel_registerName(c"setEnabled:".as_ptr()),
                i8::from(enabled),
            );
            if checked {
                send_void_isize(item, sel_registerName(c"setState:".as_ptr()), 1);
            }
            send_void_id(menu, sel_registerName(c"addItem:".as_ptr()), item);
        }

        unsafe fn add_selector_item(
            &self,
            menu: ObjcId,
            title: &str,
            selector: ObjcSel,
            target: ObjcId,
            key: &str,
            mask: u64,
        ) {
            let msg_send_ptr = objc_msgSend as *const c_void;
            let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
                core::mem::transmute(msg_send_ptr);
            let send_void_id: unsafe extern "C" fn(ObjcId, ObjcSel, ObjcId) =
                core::mem::transmute(msg_send_ptr);
            let send_void_u64: unsafe extern "C" fn(ObjcId, ObjcSel, u64) =
                core::mem::transmute(msg_send_ptr);
            let send_init_item: unsafe extern "C" fn(
                ObjcId,
                ObjcSel,
                ObjcId,
                ObjcSel,
                ObjcId,
            ) -> ObjcId = core::mem::transmute(msg_send_ptr);

            let item_cls = objc_getClass(c"NSMenuItem".as_ptr());
            let alloc = send_obj(item_cls, sel_registerName(c"alloc".as_ptr()));
            let item = send_init_item(
                alloc,
                sel_registerName(c"initWithTitle:action:keyEquivalent:".as_ptr()),
                ns_string(title),
                selector,
                ns_string(key),
            );
            let item = send_obj(item, sel_registerName(c"autorelease".as_ptr()));
            if !key.is_empty() {
                send_void_u64(
                    item,
                    sel_registerName(c"setKeyEquivalentModifierMask:".as_ptr()),
                    mask,
                );
            }
            if !target.is_null() {
                send_void_id(item, sel_registerName(c"setTarget:".as_ptr()), target);
            }
            send_void_id(menu, sel_registerName(c"addItem:".as_ptr()), item);
        }

        unsafe fn add_disabled_label(&self, menu: ObjcId, title: &str) {
            let msg_send_ptr = objc_msgSend as *const c_void;
            let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
                core::mem::transmute(msg_send_ptr);
            let send_void_id: unsafe extern "C" fn(ObjcId, ObjcSel, ObjcId) =
                core::mem::transmute(msg_send_ptr);
            let send_void_bool: unsafe extern "C" fn(ObjcId, ObjcSel, i8) =
                core::mem::transmute(msg_send_ptr);
            let send_init_item: unsafe extern "C" fn(
                ObjcId,
                ObjcSel,
                ObjcId,
                ObjcSel,
                ObjcId,
            ) -> ObjcId = core::mem::transmute(msg_send_ptr);

            let item_cls = objc_getClass(c"NSMenuItem".as_ptr());
            let alloc = send_obj(item_cls, sel_registerName(c"alloc".as_ptr()));
            let item = send_init_item(
                alloc,
                sel_registerName(c"initWithTitle:action:keyEquivalent:".as_ptr()),
                ns_string(title),
                core::ptr::null(),
                ns_string(""),
            );
            let item = send_obj(item, sel_registerName(c"autorelease".as_ptr()));
            send_void_bool(item, sel_registerName(c"setEnabled:".as_ptr()), 0);
            send_void_id(menu, sel_registerName(c"addItem:".as_ptr()), item);
        }
    }

    unsafe fn ns_string(s: &str) -> ObjcId {
        let msg_send_ptr = objc_msgSend as *const c_void;
        let send_cstr: unsafe extern "C" fn(ObjcId, ObjcSel, *const c_char) -> ObjcId =
            core::mem::transmute(msg_send_ptr);
        let cls = objc_getClass(c"NSString".as_ptr());
        let cstring = CString::new(s.replace('\0', "")).unwrap_or_default();
        send_cstr(
            cls,
            sel_registerName(c"stringWithUTF8String:".as_ptr()),
            cstring.as_ptr(),
        )
    }

    unsafe fn rebuild_in_pool(vm: &StudioViewModel) {
        let msg_send_ptr = objc_msgSend as *const c_void;
        let send_obj: unsafe extern "C" fn(ObjcId, ObjcSel) -> ObjcId =
            core::mem::transmute(msg_send_ptr);
        let send_void_id: unsafe extern "C" fn(ObjcId, ObjcSel, ObjcId) =
            core::mem::transmute(msg_send_ptr);

        let ns_app_cls = objc_getClass(c"NSApplication".as_ptr());
        if ns_app_cls.is_null() {
            return;
        }
        let ns_app = send_obj(ns_app_cls, sel_registerName(c"sharedApplication".as_ptr()));
        let target = ensure_target_instance();
        if ns_app.is_null() || target.is_null() {
            return;
        }

        let mut b = MenuBuilder {
            target,
            ns_app,
            entries: Vec::with_capacity(128),
            equivs: EquivGuard::new(),
        };
        let loc = vm.locale;
        let main_menu = b.new_menu("MainMenu");

        // 0. Application menu (云绘 / Saier)
        let app_menu = b.add_submenu_to_parent(main_menu, loc.app_name());
        b.add_action_item(
            app_menu,
            loc.pick("关于云绘 (Saier Studio)...", "About Saier Studio..."),
            NativeMenuCommand::OpenAbout,
            None,
            true,
            false,
        );
        b.add_action_item(
            app_menu,
            loc.pick("检查版本更新...", "Check for Updates..."),
            NativeMenuCommand::CheckForUpdates,
            None,
            true,
            false,
        );
        b.add_separator(app_menu);
        b.add_action_item(
            app_menu,
            loc.pick("偏好设置、皮肤与插件...", "Settings, Skins & Plugins..."),
            NativeMenuCommand::OpenPreferences,
            Some((",", NSEVENT_MODIFIER_COMMAND)),
            true,
            false,
        );
        let shortcuts_equiv = cmd_equiv(vm, &mut b.equivs, KeyCommand::OpenShortcuts);
        b.add_action_item(
            app_menu,
            loc.pick("键盘快捷键...", "Keyboard Shortcuts..."),
            NativeMenuCommand::OpenShortcuts,
            shortcuts_equiv,
            true,
            false,
        );
        b.add_separator(app_menu);
        b.add_selector_item(
            app_menu,
            loc.pick("隐藏 云绘", "Hide Saier"),
            sel_registerName(c"hide:".as_ptr()),
            b.ns_app,
            "h",
            NSEVENT_MODIFIER_COMMAND,
        );
        b.add_selector_item(
            app_menu,
            loc.pick("隐藏其他", "Hide Others"),
            sel_registerName(c"hideOtherApplications:".as_ptr()),
            b.ns_app,
            "h",
            NSEVENT_MODIFIER_COMMAND | NSEVENT_MODIFIER_OPTION,
        );
        b.add_selector_item(
            app_menu,
            loc.pick("全部显示", "Show All"),
            sel_registerName(c"unhideAllApplications:".as_ptr()),
            b.ns_app,
            "",
            0,
        );
        b.add_separator(app_menu);
        b.add_action_item(
            app_menu,
            loc.pick("退出 云绘", "Quit Saier"),
            NativeMenuCommand::RequestQuit,
            Some(("q", NSEVENT_MODIFIER_COMMAND)),
            true,
            false,
        );

        // 1. File / 文件
        let file_menu = b.add_submenu_to_parent(main_menu, loc.pick("文件", "File"));
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::NewDocument);
        b.add_action_item(
            file_menu,
            loc.pick("新建画布标签", "New Canvas Tab"),
            NativeMenuCommand::NewDocumentTab,
            eq,
            true,
            false,
        );
        b.add_action_item(
            file_menu,
            loc.pick("欢迎页与最近画稿...", "Welcome & Recent Artworks..."),
            NativeMenuCommand::OpenWelcomeHub,
            None,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::LoadProject);
        b.add_action_item(
            file_menu,
            loc.pick("打开工程 (.saier)...", "Open Project (.saier)..."),
            NativeMenuCommand::OpenProjectDialog,
            eq,
            true,
            false,
        );
        let recent_menu = b.add_submenu_to_parent(file_menu, loc.pick("最近打开", "Open Recent"));
        if vm.recent_artworks.is_empty() {
            b.add_disabled_label(recent_menu, loc.pick("暂无最近画稿", "No Recent Artworks"));
        } else {
            for entry in vm.recent_artworks.iter().take(10) {
                let prefix = if entry.pinned { "★ " } else { "" };
                let suffix = if !entry.exists {
                    loc.pick(" (缺失)", " (Missing)")
                } else {
                    ""
                };
                let label = format!("{prefix}{}{suffix}", entry.title);
                b.add_action_item(
                    recent_menu,
                    &label,
                    NativeMenuCommand::OpenRecentArtwork(PathBuf::from(&entry.path)),
                    None,
                    entry.exists,
                    false,
                );
            }
            b.add_separator(recent_menu);
            b.add_action_item(
                recent_menu,
                loc.pick("打开最近画稿画廊...", "Browse Recent Gallery..."),
                NativeMenuCommand::OpenWelcomeHub,
                None,
                true,
                false,
            );
            let has_missing = vm.recent_artworks.iter().any(|e| !e.exists);
            b.add_action_item(
                recent_menu,
                loc.pick("清理失效文件", "Prune Missing Entries"),
                NativeMenuCommand::PruneMissingRecent,
                None,
                has_missing,
                false,
            );
            let has_unpinned = vm.recent_artworks.iter().any(|e| !e.pinned);
            b.add_action_item(
                recent_menu,
                loc.pick("清空未置顶记录", "Clear Unpinned Recent"),
                NativeMenuCommand::ClearRecentArtworks,
                None,
                has_unpinned,
                false,
            );
        }
        b.add_separator(file_menu);
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::SaveProject);
        b.add_action_item(
            file_menu,
            loc.pick("保存工程", "Save Project"),
            NativeMenuCommand::SaveProject,
            eq,
            true,
            false,
        );
        b.add_action_item(
            file_menu,
            loc.pick("另存为...", "Save As..."),
            NativeMenuCommand::SaveProjectAsDialog,
            None,
            true,
            false,
        );
        b.add_separator(file_menu);
        b.add_action_item(
            file_menu,
            loc.pick("导入图片为图层...", "Import Image as Layer..."),
            NativeMenuCommand::ImportImageAsLayerDialog,
            None,
            true,
            false,
        );
        b.add_action_item(
            file_menu,
            loc.pick("导入 Adobe PSD...", "Import Adobe PSD..."),
            NativeMenuCommand::ImportPsdDialog,
            None,
            true,
            false,
        );
        b.add_action_item(
            file_menu,
            loc.pick(
                "导入 PaintTool SAI 2 (.sai2)...",
                "Import PaintTool SAI 2 (.sai2)...",
            ),
            NativeMenuCommand::ImportSai2Dialog,
            None,
            true,
            false,
        );
        let export_menu = b.add_submenu_to_parent(file_menu, loc.pick("导出", "Export"));
        b.add_action_item(
            export_menu,
            loc.pick("导出 PNG...", "Export PNG..."),
            NativeMenuCommand::ExportPngDialog,
            None,
            true,
            false,
        );
        b.add_action_item(
            export_menu,
            loc.pick("导出 JPEG...", "Export JPEG..."),
            NativeMenuCommand::ExportJpegDialog,
            None,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ExportPsd);
        b.add_action_item(
            export_menu,
            loc.pick("导出 Adobe PSD...", "Export PSD..."),
            NativeMenuCommand::ExportPsdDialog,
            eq,
            true,
            false,
        );
        b.add_separator(export_menu);
        b.add_action_item(
            export_menu,
            loc.pick(
                "导出延时摄影视频 (30s)...",
                "Export Timelapse Video (30s)...",
            ),
            NativeMenuCommand::ExportTimelapseMp430s,
            None,
            vm.timelapse_frames > 0,
            false,
        );
        b.add_action_item(
            export_menu,
            loc.pick("导出逐笔轨迹视频...", "Export Stroke Trajectory Video..."),
            NativeMenuCommand::ExportTrajectoryMp4,
            None,
            vm.trajectory_strokes > 0,
            false,
        );
        b.add_action_item(
            export_menu,
            loc.pick(
                "导出延时帧序列 (PNG)...",
                "Export Timelapse PNG Sequence...",
            ),
            NativeMenuCommand::ExportTimelapse,
            None,
            vm.timelapse_frames > 0,
            false,
        );
        b.add_separator(file_menu);
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::CloseTab);
        b.add_action_item(
            file_menu,
            loc.pick("关闭当前标签", "Close Tab"),
            NativeMenuCommand::CloseActiveTab,
            eq,
            vm.tabs.len() > 1,
            false,
        );

        // 2. Edit / 编辑
        let edit_menu = b.add_submenu_to_parent(main_menu, loc.pick("编辑", "Edit"));
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::Undo);
        b.add_action_item(
            edit_menu,
            loc.pick("撤销", "Undo"),
            NativeMenuCommand::Undo,
            eq,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::Redo);
        b.add_action_item(
            edit_menu,
            loc.pick("重做", "Redo"),
            NativeMenuCommand::Redo,
            eq,
            true,
            false,
        );
        b.add_separator(edit_menu);
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::Cut);
        b.add_action_item(
            edit_menu,
            loc.pick("剪切", "Cut"),
            NativeMenuCommand::CutSelection,
            eq,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::Copy);
        b.add_action_item(
            edit_menu,
            loc.pick("复制", "Copy"),
            NativeMenuCommand::CopySelection,
            eq,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::Paste);
        b.add_action_item(
            edit_menu,
            loc.pick("粘贴为新图层", "Paste as New Layer"),
            NativeMenuCommand::PasteClipboard,
            eq,
            vm.has_clipboard,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ClearActiveLayer);
        b.add_action_item(
            edit_menu,
            loc.pick("清除当前图层/选区", "Clear Layer / Selection"),
            NativeMenuCommand::ClearActiveLayer,
            eq,
            vm.active_layer.is_some(),
            false,
        );
        b.add_separator(edit_menu);
        let ft_label = if vm.free_transform_active {
            loc.pick("确认自由变换", "Commit Free Transform")
        } else {
            loc.pick("自由变换", "Free Transform")
        };
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::FreeTransform);
        b.add_action_item(
            edit_menu,
            ft_label,
            NativeMenuCommand::ToggleFreeTransform,
            eq,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::SwapColors);
        b.add_action_item(
            edit_menu,
            loc.pick("交换前/背景色", "Swap FG / BG Colors"),
            NativeMenuCommand::SwapColors,
            eq,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ToggleTransparentColor);
        b.add_action_item(
            edit_menu,
            loc.pick("透明色擦除模式", "Transparent Color Erase"),
            NativeMenuCommand::ToggleTransparentColor,
            eq,
            true,
            vm.transparent_erase_mode,
        );

        // 3. Image / 图像
        let image_menu = b.add_submenu_to_parent(main_menu, loc.pick("图像", "Image"));
        b.add_action_item(
            image_menu,
            loc.pick("画布尺寸与分辨率...", "Canvas Size & Resolution..."),
            NativeMenuCommand::OpenCanvasActions,
            None,
            true,
            false,
        );
        b.add_action_item(
            image_menu,
            loc.pick("按选区裁剪", "Crop to Selection"),
            NativeMenuCommand::CropToSelection,
            None,
            vm.has_selection,
            false,
        );
        b.add_separator(image_menu);
        b.add_action_item(
            image_menu,
            loc.pick("画布顺时针旋转 90°", "Rotate Canvas 90° CW"),
            NativeMenuCommand::RotateCanvas90Cw,
            None,
            true,
            false,
        );
        b.add_action_item(
            image_menu,
            loc.pick("画布水平翻转 (图像)", "Flip Canvas Horizontal (Image)"),
            NativeMenuCommand::FlipCanvasHorizontal,
            None,
            true,
            false,
        );
        b.add_action_item(
            image_menu,
            loc.pick("画布垂直翻转 (图像)", "Flip Canvas Vertical (Image)"),
            NativeMenuCommand::FlipCanvasVertical,
            None,
            true,
            false,
        );

        // 4. Layer / 图层
        let layer_menu = b.add_submenu_to_parent(main_menu, loc.pick("图层", "Layer"));
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::NewRasterLayer);
        b.add_action_item(
            layer_menu,
            loc.pick("新建栅格图层", "New Raster Layer"),
            NativeMenuCommand::AddRasterLayer,
            eq,
            true,
            false,
        );
        b.add_action_item(
            layer_menu,
            loc.pick("新建矢量图层", "New Vector Layer"),
            NativeMenuCommand::AddVectorLayer,
            None,
            true,
            false,
        );
        b.add_action_item(
            layer_menu,
            loc.pick("新建图层组", "New Layer Group"),
            NativeMenuCommand::AddGroupLayer,
            None,
            true,
            false,
        );
        let adj_menu =
            b.add_submenu_to_parent(layer_menu, loc.pick("新建调整图层", "New Adjustment Layer"));
        b.add_action_item(
            adj_menu,
            loc.pick("色相 / 饱和度", "Hue / Saturation"),
            NativeMenuCommand::AddAdjustmentHueSaturation,
            None,
            true,
            false,
        );
        b.add_action_item(
            adj_menu,
            loc.pick("亮度 / 对比度", "Brightness / Contrast"),
            NativeMenuCommand::AddAdjustmentBrightnessContrast,
            None,
            true,
            false,
        );
        b.add_action_item(
            adj_menu,
            loc.pick("色阶", "Levels"),
            NativeMenuCommand::AddAdjustmentLevels,
            None,
            true,
            false,
        );
        b.add_action_item(
            adj_menu,
            loc.pick("色调曲线", "Tone Curves"),
            NativeMenuCommand::AddAdjustmentCurves,
            None,
            true,
            false,
        );
        b.add_action_item(
            adj_menu,
            loc.pick("色彩平衡", "Color Balance"),
            NativeMenuCommand::AddAdjustmentColorBalance,
            None,
            true,
            false,
        );
        b.add_separator(adj_menu);
        b.add_action_item(
            adj_menu,
            loc.pick("渐变映射 · 赛博蓝", "Gradient Map · Cyber Blue"),
            NativeMenuCommand::AddAdjustmentGradientMapCyber,
            None,
            true,
            false,
        );
        b.add_action_item(
            adj_menu,
            loc.pick("渐变映射 · 暖红胶片", "Gradient Map · Retro Warm"),
            NativeMenuCommand::AddAdjustmentGradientMapRetro,
            None,
            true,
            false,
        );
        b.add_action_item(
            adj_menu,
            loc.pick("渐变映射 · 天使青柠", "Gradient Map · Angel Cyan"),
            NativeMenuCommand::AddAdjustmentGradientMapCyan,
            None,
            true,
            false,
        );
        b.add_separator(layer_menu);
        let active = vm.active_layer.as_ref();
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::DuplicateLayer);
        b.add_action_item(
            layer_menu,
            loc.pick("复制当前图层", "Duplicate Layer"),
            NativeMenuCommand::DuplicateActiveLayer,
            eq,
            active.is_some(),
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::MergeLayerDown);
        b.add_action_item(
            layer_menu,
            loc.pick("向下合并图层", "Merge Layer Down"),
            NativeMenuCommand::MergeActiveLayerDown,
            eq,
            active.is_some(),
            false,
        );
        b.add_action_item(
            layer_menu,
            loc.pick("栅格化矢量图层", "Rasterize Vector Layer"),
            NativeMenuCommand::RasterizeActiveVectorLayer,
            None,
            vm.active_layer_is_vector && active.is_some(),
            false,
        );
        b.add_action_item(
            layer_menu,
            loc.pick(
                "矢量化栅格图层（当前笔刷重绘）",
                "Vectorize Raster Layer (Re-ink)",
            ),
            NativeMenuCommand::VectorizeActiveLayer,
            None,
            !vm.active_layer_is_vector && active.is_some(),
            false,
        );
        if let Some(l) = active {
            b.add_separator(layer_menu);
            let mask_menu = b.add_submenu_to_parent(layer_menu, loc.pick("图层蒙版", "Layer Mask"));
            if !l.has_mask {
                b.add_action_item(
                    mask_menu,
                    loc.pick("添加图层蒙版", "Add Layer Mask"),
                    NativeMenuCommand::AddActiveLayerMask,
                    None,
                    true,
                    false,
                );
            } else {
                b.add_action_item(
                    mask_menu,
                    loc.pick("启用蒙版", "Enable Mask"),
                    NativeMenuCommand::ToggleActiveLayerMaskEnabled,
                    None,
                    true,
                    l.mask_enabled,
                );
                b.add_action_item(
                    mask_menu,
                    loc.pick("编辑蒙版", "Edit Mask"),
                    NativeMenuCommand::ToggleEditActiveLayerMask,
                    None,
                    true,
                    l.editing_mask,
                );
                b.add_action_item(
                    mask_menu,
                    loc.pick("删除蒙版", "Delete Mask"),
                    NativeMenuCommand::DeleteActiveLayerMask,
                    None,
                    true,
                    false,
                );
            }
            b.add_action_item(
                layer_menu,
                loc.pick("剪贴蒙版 (Clip)", "Clipping Mask"),
                NativeMenuCommand::ToggleActiveLayerClipping,
                None,
                true,
                l.clipping_mask,
            );
            b.add_action_item(
                layer_menu,
                loc.pick("锁定透明像素", "Lock Transparent Pixels"),
                NativeMenuCommand::ToggleActiveLayerLockAlpha,
                None,
                true,
                l.lock_alpha,
            );
            b.add_action_item(
                layer_menu,
                loc.pick("吹干图层", "Dry Layer"),
                NativeMenuCommand::DryActiveLayer,
                None,
                l.has_wet_media,
                false,
            );
            b.add_action_item(
                layer_menu,
                loc.pick("吹干全部图层", "Dry All Layers"),
                NativeMenuCommand::DryAllLayers,
                None,
                vm.layers.iter().any(|item| item.has_wet_media),
                false,
            );
            b.add_separator(layer_menu);
            b.add_action_item(
                layer_menu,
                loc.pick("上移图层", "Move Layer Up"),
                NativeMenuCommand::MoveActiveLayerUp,
                None,
                true,
                false,
            );
            b.add_action_item(
                layer_menu,
                loc.pick("下移图层", "Move Layer Down"),
                NativeMenuCommand::MoveActiveLayerDown,
                None,
                true,
                false,
            );
            b.add_action_item(
                layer_menu,
                loc.pick("清空图层", "Clear Layer"),
                NativeMenuCommand::ClearActiveLayerDirect,
                None,
                true,
                false,
            );
            b.add_action_item(
                layer_menu,
                loc.pick("删除图层", "Delete Layer"),
                NativeMenuCommand::DeleteActiveLayer,
                None,
                vm.layers.len() > 1,
                false,
            );
        }

        // 5. Select / 选择
        let select_menu = b.add_submenu_to_parent(main_menu, loc.pick("选择", "Select"));
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::SelectAll);
        b.add_action_item(
            select_menu,
            loc.pick("全选", "Select All"),
            NativeMenuCommand::SelectAll,
            eq,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::Deselect);
        b.add_action_item(
            select_menu,
            loc.pick("取消选区", "Deselect"),
            NativeMenuCommand::Deselect,
            eq,
            vm.has_selection,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::InvertSelection);
        b.add_action_item(
            select_menu,
            loc.pick("反选", "Invert Selection"),
            NativeMenuCommand::InvertSelection,
            eq,
            true,
            false,
        );
        b.add_separator(select_menu);
        b.add_action_item(
            select_menu,
            loc.pick("扩张选区 (+2 px)", "Expand Selection (+2 px)"),
            NativeMenuCommand::ExpandSelection,
            None,
            vm.has_selection,
            false,
        );
        b.add_action_item(
            select_menu,
            loc.pick("收缩选区 (-2 px)", "Contract Selection (-2 px)"),
            NativeMenuCommand::ContractSelection,
            None,
            vm.has_selection,
            false,
        );
        b.add_action_item(
            select_menu,
            loc.pick("羽化选区 (3 px)", "Feather Selection (3 px)"),
            NativeMenuCommand::FeatherSelection,
            None,
            vm.has_selection,
            false,
        );
        b.add_separator(select_menu);
        b.add_action_item(
            select_menu,
            loc.pick("从图层不透明度载入选区", "Select Layer Opacity"),
            NativeMenuCommand::SelectActiveLayerOpacity,
            None,
            vm.active_layer.is_some(),
            false,
        );

        // 6. Filter / 滤镜
        b.add_separator(select_menu);
        b.add_action_item(
            select_menu,
            loc.pick("套索填色", "Lasso Fill"),
            NativeMenuCommand::SelectLassoFillTool,
            None,
            true,
            false,
        );
        let filter_menu = b.add_submenu_to_parent(main_menu, loc.pick("滤镜", "Filter"));
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::InvertColors);
        b.add_action_item(
            filter_menu,
            loc.pick("图像反相", "Invert Colors"),
            NativeMenuCommand::ApplyInvertColors,
            eq,
            true,
            false,
        );
        b.add_action_item(
            filter_menu,
            loc.pick("快速高斯模糊 (3 px)", "Quick Gaussian Blur (3 px)"),
            NativeMenuCommand::ApplyGaussianBlur,
            None,
            true,
            false,
        );
        b.add_action_item(
            filter_menu,
            loc.pick("轮廓描边 (前景色 2 px)", "Outline Stroke (2 px)"),
            NativeMenuCommand::ApplyOutlineStroke,
            None,
            true,
            false,
        );
        b.add_separator(filter_menu);
        b.add_action_item(
            filter_menu,
            loc.pick(
                "色相/色阶/曲线高级滤镜面板...",
                "Adjustments & Filters Panel...",
            ),
            NativeMenuCommand::OpenCanvasActions,
            None,
            true,
            false,
        );
        b.add_action_item(
            filter_menu,
            loc.pick("渐变映射...", "Gradient Map..."),
            NativeMenuCommand::OpenGradientMap,
            None,
            true,
            false,
        );
        if !vm.plugins.is_empty() {
            b.add_separator(filter_menu);
            let plugin_menu =
                b.add_submenu_to_parent(filter_menu, loc.pick("扩展插件滤镜", "Plugin Actions"));
            for (manifest, enabled) in &vm.plugins {
                for act in &manifest.actions {
                    b.add_action_item(
                        plugin_menu,
                        &act.label,
                        NativeMenuCommand::RunPluginAction {
                            plugin_id: manifest.id.clone(),
                            action_id: act.id.clone(),
                        },
                        None,
                        *enabled,
                        false,
                    );
                }
            }
        }

        // 7. View / 视图
        let view_menu = b.add_submenu_to_parent(main_menu, loc.pick("视图", "View"));
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ZoomIn);
        b.add_action_item(
            view_menu,
            loc.pick("放大", "Zoom In"),
            NativeMenuCommand::ZoomIn,
            eq,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ZoomOut);
        b.add_action_item(
            view_menu,
            loc.pick("缩小", "Zoom Out"),
            NativeMenuCommand::ZoomOut,
            eq,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ZoomActualPixels);
        b.add_action_item(
            view_menu,
            loc.pick("100% 实际像素", "Actual Pixels (100%)"),
            NativeMenuCommand::ZoomActualPixels,
            eq,
            true,
            false,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ResetView);
        b.add_action_item(
            view_menu,
            loc.pick("适应画布 / 视图复位", "Fit Canvas / Reset View"),
            NativeMenuCommand::ResetView,
            eq,
            true,
            false,
        );
        b.add_separator(view_menu);
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ToggleFlipHorizontal);
        b.add_action_item(
            view_menu,
            loc.pick("水平镜像预览", "Flip View Horizontal"),
            NativeMenuCommand::ToggleFlipHorizontal,
            eq,
            true,
            vm.flip_h,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ResetRotation);
        b.add_action_item(
            view_menu,
            loc.pick("画布旋转归零", "Reset Canvas Rotation"),
            NativeMenuCommand::ResetRotation,
            eq,
            vm.rotation_rad.abs() > 1e-4,
            false,
        );
        b.add_separator(view_menu);
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ToggleGrid);
        b.add_action_item(
            view_menu,
            loc.pick("参考网格", "Reference Grid"),
            NativeMenuCommand::ToggleGrid,
            eq,
            true,
            vm.show_grid,
        );
        b.add_action_item(
            view_menu,
            loc.pick("3D 透视辅助线", "3D Perspective Guide"),
            NativeMenuCommand::TogglePerspectiveGuide,
            None,
            true,
            vm.perspective_overlay.enabled && vm.perspective_overlay.available,
        );
        if let Some(tpl) = &vm.print_template {
            let print_menu = b.add_submenu_to_parent(
                view_menu,
                loc.pick("制品模板参考线", "Print Template Guides"),
            );
            b.add_action_item(
                print_menu,
                loc.pick("显示参考线", "Show Print Guides"),
                NativeMenuCommand::TogglePrintTemplateGuides,
                None,
                true,
                tpl.visible,
            );
            b.add_action_item(
                print_menu,
                loc.pick("成品外围遮罩预览", "Trim Mask Preview"),
                NativeMenuCommand::TogglePrintTemplateMask,
                None,
                true,
                tpl.show_trim_mask,
            );
            b.add_separator(print_menu);
            b.add_action_item(
                print_menu,
                loc.pick("清除制品模板", "Clear Print Template"),
                NativeMenuCommand::ClearPrintTemplate,
                None,
                true,
                false,
            );
        }
        let ruler_menu = b.add_submenu_to_parent(view_menu, loc.pick("辅助尺规", "Ruler Guide"));
        for (mode, label) in [
            (RulerMode::None, loc.pick("无尺规", "No Ruler")),
            (RulerMode::Straight, loc.pick("直线尺", "Straight")),
            (RulerMode::Ellipse, loc.pick("椭圆尺", "Ellipse")),
            (
                RulerMode::PerspectiveSnap,
                loc.pick("透视吸附", "Perspective Snap"),
            ),
        ] {
            b.add_action_item(
                ruler_menu,
                label,
                NativeMenuCommand::SetRulerMode(mode),
                None,
                true,
                vm.ruler_mode == mode,
            );
        }
        let color_menu =
            b.add_submenu_to_parent(view_menu, loc.pick("色彩管理与校样", "Color Management"));
        let convert_profile_menu = b.add_submenu_to_parent(
            color_menu,
            loc.pick("转换工作色域...", "Convert Working Profile"),
        );
        for (g, lbl) in [
            (ColorGamut::Srgb, "sRGB IEC61966-2.1"),
            (ColorGamut::DisplayP3, "Display P3"),
            (ColorGamut::AdobeRgb, "Adobe RGB (1998)"),
            (ColorGamut::Rec2020, "ITU-R BT.2020"),
        ] {
            b.add_action_item(
                convert_profile_menu,
                lbl,
                NativeMenuCommand::SetDocumentColorGamut {
                    gamut: g,
                    convert_pixels: true,
                },
                None,
                true,
                vm.document_gamut == g,
            );
        }
        let assign_profile_menu = b.add_submenu_to_parent(
            color_menu,
            loc.pick("指定配置文件 (不改像素)", "Assign Profile (No Convert)"),
        );
        for (g, lbl) in [
            (ColorGamut::Srgb, "sRGB IEC61966-2.1"),
            (ColorGamut::DisplayP3, "Display P3"),
            (ColorGamut::AdobeRgb, "Adobe RGB (1998)"),
            (ColorGamut::Rec2020, "ITU-R BT.2020"),
        ] {
            b.add_action_item(
                assign_profile_menu,
                lbl,
                NativeMenuCommand::SetDocumentColorGamut {
                    gamut: g,
                    convert_pixels: false,
                },
                None,
                true,
                vm.document_gamut == g,
            );
        }
        b.add_separator(color_menu);
        let proof_menu = b.add_submenu_to_parent(
            color_menu,
            loc.pick("CMYK 软打样配置", "CMYK Soft Proofing"),
        );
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
            b.add_action_item(
                proof_menu,
                lbl,
                NativeMenuCommand::SetSoftProofProfile(prof),
                None,
                true,
                vm.soft_proof.profile == prof,
            );
        }
        b.add_action_item(
            color_menu,
            loc.pick("色域溢出警告", "Gamut Warning"),
            NativeMenuCommand::ToggleGamutWarning,
            None,
            true,
            vm.soft_proof.gamut_warning,
        );
        b.add_action_item(
            color_menu,
            loc.pick("模拟纸白", "Simulate Paper White"),
            NativeMenuCommand::ToggleSimulatePaperWhite,
            None,
            true,
            vm.soft_proof.simulate_paper_white,
        );
        let intent_menu =
            b.add_submenu_to_parent(color_menu, loc.pick("渲染意图", "Rendering Intent"));
        b.add_action_item(
            intent_menu,
            loc.pick("相对比色", "Relative Colorimetric"),
            NativeMenuCommand::SetProofRenderingIntent(RenderingIntent::RelativeColorimetric),
            None,
            true,
            vm.soft_proof.rendering_intent == RenderingIntent::RelativeColorimetric,
        );
        b.add_action_item(
            intent_menu,
            loc.pick("感知 (Perceptual)", "Perceptual"),
            NativeMenuCommand::SetProofRenderingIntent(RenderingIntent::Perceptual),
            None,
            true,
            vm.soft_proof.rendering_intent == RenderingIntent::Perceptual,
        );
        let sym_menu = b.add_submenu_to_parent(view_menu, loc.pick("对称绘画", "Symmetry Guide"));
        for (mode, label) in [
            (SymmetryMode::None, loc.pick("无对称", "No Symmetry")),
            (SymmetryMode::Vertical, loc.pick("垂直镜像", "Vertical")),
            (SymmetryMode::Horizontal, loc.pick("水平镜像", "Horizontal")),
            (SymmetryMode::Quad, loc.pick("四象限", "Quad")),
            (SymmetryMode::Radial, loc.pick("万花筒", "Radial")),
        ] {
            b.add_action_item(
                sym_menu,
                label,
                NativeMenuCommand::SetSymmetryMode(mode),
                None,
                true,
                vm.symmetry_mode == mode,
            );
        }
        b.add_separator(view_menu);
        b.add_action_item(
            view_menu,
            loc.pick("厚涂浮雕光照", "Impasto Relief Shading"),
            NativeMenuCommand::ToggleImpastoLighting,
            None,
            true,
            vm.impasto_lighting.enabled,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ToggleImmersive);
        b.add_action_item(
            view_menu,
            loc.pick("纯画布沉浸模式", "Immersive Canvas Mode"),
            NativeMenuCommand::ToggleImmersive,
            eq,
            true,
            vm.immersive_mode,
        );

        // 8. Window / 窗口
        let window_menu = b.add_submenu_to_parent(main_menu, loc.pick("窗口", "Window"));
        b.add_selector_item(
            window_menu,
            loc.pick("最小化", "Minimize"),
            sel_registerName(c"performMiniaturize:".as_ptr()),
            core::ptr::null_mut(),
            "m",
            NSEVENT_MODIFIER_COMMAND,
        );
        b.add_selector_item(
            window_menu,
            loc.pick("缩放", "Zoom"),
            sel_registerName(c"performZoom:".as_ptr()),
            core::ptr::null_mut(),
            "",
            0,
        );
        b.add_separator(window_menu);
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ToggleLeftDock);
        b.add_action_item(
            window_menu,
            loc.pick("左侧色彩与笔刷面板", "Left Color & Brush Dock"),
            NativeMenuCommand::ToggleLeftDock,
            eq,
            true,
            vm.show_left_dock,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ToggleRightDock);
        b.add_action_item(
            window_menu,
            loc.pick("右侧导航与图层面板", "Right Navigator & Layers Dock"),
            NativeMenuCommand::ToggleRightDock,
            eq,
            true,
            vm.show_right_dock,
        );
        let ws_menu =
            b.add_submenu_to_parent(window_menu, loc.pick("工作区布局预设", "Workspace Layout"));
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
            b.add_action_item(
                ws_menu,
                label,
                NativeMenuCommand::SetWorkspacePreset(preset),
                None,
                true,
                vm.workspace_layout.preset == preset,
            );
        }
        let split_menu = b.add_submenu_to_parent(
            window_menu,
            loc.pick("分屏预览与参考", "Split Preview / Ref"),
        );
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
            b.add_action_item(
                split_menu,
                label,
                NativeMenuCommand::SetSplitViewMode(mode),
                None,
                true,
                vm.workspace_layout.split_view == mode,
            );
        }
        if matches!(
            vm.workspace_layout.split_view,
            SplitViewMode::CanvasPreview | SplitViewMode::CanvasMirror
        ) {
            b.add_separator(split_menu);
            b.add_action_item(
                split_menu,
                loc.pick("明暗灰度检查", "Grayscale Value Check"),
                NativeMenuCommand::ToggleSplitGrayscale,
                None,
                true,
                vm.workspace_layout.split_grayscale,
            );
        }
        b.add_separator(window_menu);
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ToggleReferenceWindow);
        b.add_action_item(
            window_menu,
            loc.pick("参考图浮窗", "Reference Image Window"),
            NativeMenuCommand::ToggleReferenceWindow,
            eq,
            true,
            vm.ref_image.visible,
        );
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ToggleAnimationTimeline);
        b.add_action_item(
            window_menu,
            loc.pick("逐帧动画时间轴", "Animation Timeline"),
            NativeMenuCommand::ToggleAnimationTimeline,
            eq,
            true,
            vm.animation.enabled,
        );
        b.add_action_item(
            window_menu,
            loc.pick("延时回放预览", "Timelapse Replay Bar"),
            NativeMenuCommand::ToggleReplayMode,
            None,
            true,
            vm.replay_mode,
        );
        b.add_action_item(
            window_menu,
            loc.pick("Blender 3D 联动", "Blender 3D Bridge"),
            NativeMenuCommand::ToggleBlenderBridge,
            None,
            true,
            vm.active_popover == ActivePopover::BlenderBridge,
        );
        if vm.ai_assist.enabled {
            b.add_action_item(
                window_menu,
                loc.pick("AI 线稿清稿...", "AI Lineart Cleanup..."),
                NativeMenuCommand::ToggleAiCleanup,
                None,
                true,
                vm.active_popover == ActivePopover::AiCleanup,
            );
        }
        b.add_separator(window_menu);
        let theme_menu = b.add_submenu_to_parent(window_menu, loc.pick("界面皮肤", "Theme / Skin"));
        for (id, name, _dark) in &vm.available_themes {
            b.add_action_item(
                theme_menu,
                name,
                NativeMenuCommand::SelectTheme(id.clone()),
                None,
                true,
                vm.active_theme.id == *id,
            );
        }
        b.add_separator(theme_menu);
        let eq = cmd_equiv(vm, &mut b.equivs, KeyCommand::ToggleTheme);
        b.add_action_item(
            theme_menu,
            loc.pick("切换亮/暗主题", "Toggle Light / Dark"),
            NativeMenuCommand::ToggleTheme,
            eq,
            true,
            false,
        );
        let lang_menu =
            b.add_submenu_to_parent(window_menu, loc.pick("语言 / Language", "Language / 语言"));
        for candidate in [Locale::ZhCn, Locale::En] {
            b.add_action_item(
                lang_menu,
                candidate.label(),
                NativeMenuCommand::SetLocale(candidate),
                None,
                true,
                vm.locale == candidate,
            );
        }

        // 9. Help / 帮助
        let help_menu = b.add_submenu_to_parent(main_menu, loc.pick("帮助", "Help"));
        b.add_action_item(
            help_menu,
            loc.pick("新手引导向导...", "Getting Started Wizard..."),
            NativeMenuCommand::ReopenOnboarding,
            None,
            true,
            false,
        );
        b.add_action_item(
            help_menu,
            loc.pick(
                "快捷键设置与画布手势速查...",
                "Shortcuts & Canvas Gestures...",
            ),
            NativeMenuCommand::OpenShortcuts,
            None,
            true,
            false,
        );
        b.add_action_item(
            help_menu,
            loc.pick("检查版本更新...", "Check for Updates..."),
            NativeMenuCommand::CheckForUpdates,
            None,
            true,
            false,
        );
        b.add_separator(help_menu);
        b.add_action_item(
            help_menu,
            loc.pick("导出调试诊断信息...", "Export Diagnostics..."),
            NativeMenuCommand::ExportDiagnostics,
            None,
            true,
            false,
        );
        b.add_action_item(
            help_menu,
            loc.pick("反馈问题 / 联系支持中心...", "Report Issue / Support..."),
            NativeMenuCommand::OpenGitHubIssue,
            None,
            true,
            false,
        );
        b.add_action_item(
            help_menu,
            loc.pick("打开崩溃日志目录", "Open Crash Logs Folder"),
            NativeMenuCommand::OpenCrashLogsDir,
            None,
            true,
            false,
        );

        if let Ok(mut table) = COMMAND_TABLE.lock() {
            *table = b.entries;
        }
        send_void_id(
            ns_app,
            sel_registerName(c"setMainMenu:".as_ptr()),
            main_menu,
        );
        send_void_id(
            ns_app,
            sel_registerName(c"setWindowsMenu:".as_ptr()),
            window_menu,
        );
        send_void_id(
            ns_app,
            sel_registerName(c"setHelpMenu:".as_ptr()),
            help_menu,
        );
    }
}

#[cfg(test)]
mod tests {
    use saier_scene::{ColorGamut, RenderingIntent, SoftProofProfile};
    use saier_studio::controller::{StudioAction, StudioController};
    use saier_studio::keymap::{KeyChord, KeyCodeName};

    use crate::ui_egui::UiRuntimeState;

    use super::{
        key_chord_to_macos_equiv, resolve_menu_command, NativeMenuCommand, NativeMenuSyncKey,
        NSEVENT_MODIFIER_COMMAND, NSEVENT_MODIFIER_OPTION, NSEVENT_MODIFIER_SHIFT,
    };

    #[test]
    fn key_chord_to_macos_equiv_maps_cmd_and_ignores_plain_keys() {
        assert_eq!(
            key_chord_to_macos_equiv(KeyChord::plain(KeyCodeName::B)),
            None
        );
        assert_eq!(
            key_chord_to_macos_equiv(KeyChord::shift(KeyCodeName::Z)),
            None
        );
        assert_eq!(
            key_chord_to_macos_equiv(KeyChord::alt(KeyCodeName::C)),
            None
        );
        assert_eq!(
            key_chord_to_macos_equiv(KeyChord::cmd(KeyCodeName::F1)),
            None
        );

        assert_eq!(
            key_chord_to_macos_equiv(KeyChord::cmd(KeyCodeName::Z)),
            Some(("z", NSEVENT_MODIFIER_COMMAND))
        );
        assert_eq!(
            key_chord_to_macos_equiv(KeyChord::cmd_shift(KeyCodeName::Z)),
            Some(("z", NSEVENT_MODIFIER_COMMAND | NSEVENT_MODIFIER_SHIFT))
        );
        assert_eq!(
            key_chord_to_macos_equiv(KeyChord::cmd_alt(KeyCodeName::K)),
            Some(("k", NSEVENT_MODIFIER_COMMAND | NSEVENT_MODIFIER_OPTION))
        );
        assert_eq!(
            key_chord_to_macos_equiv(KeyChord::cmd(KeyCodeName::Comma)),
            Some((",", NSEVENT_MODIFIER_COMMAND))
        );
    }

    #[test]
    fn native_menu_sync_key_tracks_locale_and_view_changes() {
        let mut ctrl = StudioController::new();
        let vm1 = ctrl.view_model_for_frame(false);
        let key1 = NativeMenuSyncKey::from_view_model(&vm1);
        let key1_again = NativeMenuSyncKey::from_view_model(&ctrl.view_model_for_frame(false));
        assert_eq!(key1, key1_again);

        ctrl.apply_action(
            saier_studio::controller::StudioAction::ToggleGrid,
            1280.0,
            800.0,
        );
        let key2 = NativeMenuSyncKey::from_view_model(&ctrl.view_model_for_frame(false));
        assert_ne!(key1, key2);
    }

    #[test]
    fn native_menu_sync_key_tracks_color_management_and_soft_proof() {
        let mut ctrl = StudioController::new();
        let key0 = NativeMenuSyncKey::from_view_model(&ctrl.view_model_for_frame(false));

        ctrl.apply_action(
            StudioAction::SetDocumentColorGamut {
                gamut: ColorGamut::DisplayP3,
                convert_pixels: false,
            },
            1280.0,
            800.0,
        );
        let key_gamut = NativeMenuSyncKey::from_view_model(&ctrl.view_model_for_frame(false));
        assert_ne!(key0, key_gamut);

        ctrl.apply_action(
            StudioAction::SetSoftProofProfile(SoftProofProfile::Fogra39Coated),
            1280.0,
            800.0,
        );
        let key_profile = NativeMenuSyncKey::from_view_model(&ctrl.view_model_for_frame(false));
        assert_ne!(key_gamut, key_profile);

        ctrl.apply_action(StudioAction::ToggleGamutWarning, 1280.0, 800.0);
        let key_warning = NativeMenuSyncKey::from_view_model(&ctrl.view_model_for_frame(false));
        assert_ne!(key_profile, key_warning);

        ctrl.apply_action(StudioAction::ToggleSimulatePaperWhite, 1280.0, 800.0);
        let key_paper = NativeMenuSyncKey::from_view_model(&ctrl.view_model_for_frame(false));
        assert_ne!(key_warning, key_paper);

        ctrl.apply_action(
            StudioAction::SetProofRenderingIntent(RenderingIntent::Perceptual),
            1280.0,
            800.0,
        );
        let key_intent = NativeMenuSyncKey::from_view_model(&ctrl.view_model_for_frame(false));
        assert_ne!(key_paper, key_intent);
    }

    #[test]
    fn resolve_menu_command_maps_color_management_variants() {
        let ctrl = StudioController::new();
        let vm = ctrl.view_model_for_frame(false);
        let mut state = UiRuntimeState::default();

        assert!(matches!(
            resolve_menu_command(
                NativeMenuCommand::SetDocumentColorGamut {
                    gamut: ColorGamut::DisplayP3,
                    convert_pixels: true,
                },
                &vm,
                &mut state,
            ),
            Some(StudioAction::SetDocumentColorGamut {
                gamut: ColorGamut::DisplayP3,
                convert_pixels: true,
            })
        ));
        assert!(matches!(
            resolve_menu_command(
                NativeMenuCommand::SetDocumentColorGamut {
                    gamut: ColorGamut::Rec2020,
                    convert_pixels: false,
                },
                &vm,
                &mut state,
            ),
            Some(StudioAction::SetDocumentColorGamut {
                gamut: ColorGamut::Rec2020,
                convert_pixels: false,
            })
        ));
        assert!(matches!(
            resolve_menu_command(
                NativeMenuCommand::SetSoftProofProfile(SoftProofProfile::JapanColor2001Coated),
                &vm,
                &mut state,
            ),
            Some(StudioAction::SetSoftProofProfile(
                SoftProofProfile::JapanColor2001Coated
            ))
        ));
        assert!(matches!(
            resolve_menu_command(NativeMenuCommand::ToggleGamutWarning, &vm, &mut state),
            Some(StudioAction::ToggleGamutWarning)
        ));
        assert!(matches!(
            resolve_menu_command(NativeMenuCommand::ToggleSimulatePaperWhite, &vm, &mut state),
            Some(StudioAction::ToggleSimulatePaperWhite)
        ));
        assert!(matches!(
            resolve_menu_command(
                NativeMenuCommand::SetProofRenderingIntent(RenderingIntent::Perceptual),
                &vm,
                &mut state,
            ),
            Some(StudioAction::SetProofRenderingIntent(
                RenderingIntent::Perceptual
            ))
        ));
    }
}
