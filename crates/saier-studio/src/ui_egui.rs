use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use egui::scroll_area::ScrollBarVisibility;
use egui::{
    Align2, Area, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, Frame,
    Id, LayerId, Margin, Order, Pos2, Rect, RichText, ScrollArea, Shape, Stroke, TextureHandle,
    TextureOptions, Ui, Vec2,
};

use saier_brush::{
    render_brush_package_preview_rgba, sanitize_https_url, BrushDistributionMode, BrushTextureKind,
    ColorMixSpace, DualBrushBlendMode, GlobalPressureCurve, LiquifyMode, PressureCurvePreset,
    VectorEraseMode,
};
use saier_scene::{
    build_curve_lut, builtin_print_templates, linear_to_srgb_u8, resolve_canvas_size,
    AdjustmentSpec, BlendMode, ColorGamut, NodeId, PrintGuideRole, PrintTemplateCategory,
    RulerLayerKind, SelectionOp, SemanticRole, SoftProofProfile, TextAlign, TextLayerSpec,
    TextOrientation,
};
use saier_studio::ai_cleanup::{
    AiCleanupProviderKind, CleanupLineStyle, CredentialSource, GeminiImageSize, ProposalCompareMode,
};
use saier_studio::brush_marketplace::{
    curated_marketplace_catalog, fetch_marketplace_catalog, MarketplaceCatalogItem,
    MarketplaceCatalogResponse,
};
use saier_studio::controller::{
    ActivePopover, ActiveTool, BrushPressureMix, CustomBrushPresetView, LiveStrokeOverlayData,
    ReplaySource, SampleSourceMode, StudioAction, StudioController, StudioViewModel, TransformMode,
    VideoEncoderBackend, NAV_SIZE, THUMB_SIZE,
};
use saier_studio::filters::{poster_gradient_map_spec, GRADIENT_MAP_PRESETS};
use saier_studio::i18n::{self, Locale};
use saier_studio::keymap::{KeyCommand, KeyCommandCategory, KeymapPreset};
use saier_studio::native_dialog::{open_external_url, pick_folder, pick_open_file, pick_save_file};
use saier_studio::platform_ux::{clamp_modal_height, DialogButtonOrder, TopMenuMnemonic};
use saier_studio::prefs::{
    compute_brush_display_slot_count, compute_brush_grid_columns, parse_brush_slot_ref,
    BrushSlotRef, DockSide, PenButtonAction, SplitViewMode, StudioPanelId, StylusBackendPref,
    BRUSH_SHELF_HEIGHT_DEFAULT, BRUSH_SHELF_HEIGHT_MAX, BRUSH_SHELF_HEIGHT_MIN,
    BRUSH_SHELF_TAB_CUSTOM,
};
use saier_studio::rulers::{level_ruler_horizon, RulerHandleKind, RulerMode, SymmetryMode};
use saier_studio::theme::ThemeSpec;

use crate::ui_color_wheel::{render_color_popover, ColorWheelCache};
use crate::ui_icons::{
    decode_yunhui_icon_rgba, icon_pill_button, paint_brush_icon, paint_icon, IconKind,
    BRUSH_ICON_PRESETS,
};
use crate::ui_kit::{
    apply_ghost_style, bar_frame, card_frame, chevron_collapsing_icon, confirm_modal, dock_frame,
    elevated_scope, floating_card_frame, ghost_icon_button, ghost_scope, modal_card_frame_padded,
    paint_glyph, pill_button, stroke_control, stroke_subtle, studio_button, studio_checkbox,
    studio_combo, studio_icon_button, tab_frame, title_text, toggle_switch, well_frame, ButtonSize,
    ButtonVariant, ConfirmModal, DialogButtonKind, GlyphKind, ModalChoice, ModalIcon, StudioButton,
    StudioSlider, StudioUiExt,
};
pub use crate::ui_kit::{apply_theme, theme_accent_color};
pub(crate) use crate::ui_kit::{floating_pill_frame, ThemePalette};

pub(crate) const BRAND_SIX_COLORS: [Color32; 6] = [
    Color32::from_rgb(0x25, 0x63, 0xeb),
    Color32::from_rgb(0x06, 0xb6, 0xd4),
    Color32::from_rgb(0x22, 0xc5, 0x5e),
    Color32::from_rgb(0xfa, 0xcc, 0x15),
    Color32::from_rgb(0xff, 0x6b, 0x4a),
    Color32::from_rgb(0xec, 0x48, 0x99),
];

const USER_BLEND_MODES: [BlendMode; 21] = [
    BlendMode::Normal,
    BlendMode::PassThrough,
    BlendMode::Multiply,
    BlendMode::Screen,
    BlendMode::Overlay,
    BlendMode::AddGlow,
    BlendMode::ShadeShine,
    BlendMode::Shade,
    BlendMode::Shine,
    BlendMode::BinaryColor,
    BlendMode::Darken,
    BlendMode::Lighten,
    BlendMode::LinearBurn,
    BlendMode::ColorBurn,
    BlendMode::ColorDodge,
    BlendMode::SoftLight,
    BlendMode::HardLight,
    BlendMode::Hue,
    BlendMode::Saturation,
    BlendMode::Color,
    BlendMode::Luminosity,
];

const QUICK_STABILIZER_LEVELS: [u8; 9] = [0, 3, 5, 8, 12, 15, 17, 20, 22];
const MAX_GRADIENT_MAP_STOPS: usize = 64;

type GradientStop = (f32, [f32; 4]);

struct GradientMapEditor {
    stops: Vec<GradientStop>,
    selected: usize,
    dragging: bool,
    editing_color: bool,
}

impl GradientMapEditor {
    fn new(mut stops: Vec<GradientStop>) -> Self {
        stops.retain(|(pos, color)| pos.is_finite() && color.iter().all(|v| v.is_finite()));
        for (pos, color) in &mut stops {
            *pos = pos.clamp(0.0, 1.0);
            *color = color.map(|v| v.clamp(0.0, 1.0));
        }
        if stops.len() < 2 {
            let black = [0.0, 0.0, 0.0, 1.0];
            let white = [1.0; 4];
            stops = stops.first().map_or_else(
                || vec![(0.0, black), (1.0, white)],
                |&(_, color)| vec![(0.0, color), (1.0, color)],
            );
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self {
            stops,
            selected: 0,
            dragging: false,
            editing_color: false,
        }
    }

    fn move_selected(&mut self, position: f32) {
        let (_, color) = self.stops.remove(self.selected);
        self.selected = self.stops.partition_point(|stop| stop.0 <= position);
        self.stops.insert(self.selected, (position, color));
    }
}

struct LayerGradientMapEditor {
    layer_id: NodeId,
    document_generation: u64,
    applied: Vec<GradientStop>,
    editor: GradientMapEditor,
    pending: bool,
    previewing: bool,
    visible: bool,
}

fn active_document_generation(vm: &StudioViewModel) -> u64 {
    vm.tabs
        .get(vm.active_tab_index)
        .map_or(0, |tab| tab.document_generation)
}

/// Persistent desktop UI state across frames (cached textures & brand icon).
pub struct UiRuntimeState {
    pub color_wheel: ColorWheelCache,
    pub brand_logo: Option<TextureHandle>,
    pub layer_thumbs: HashMap<NodeId, TextureHandle>,
    pub thumbs_rev: u64,
    pub navigator_tex: Option<TextureHandle>,
    pub navigator_rev: u64,
    pub custom_brush_icon_textures: HashMap<String, TextureHandle>,
    pub brush_icons_rev: u64,
    pub brush_icon_picker_open: bool,
    pub brush_marketplace_open: bool,
    pub brush_marketplace_query: String,
    pub brush_marketplace_category: String,
    pub brush_marketplace_edition: String,
    pub brush_marketplace_entries: Vec<MarketplaceCatalogItem>,
    pub brush_marketplace_offline: bool,
    pub brush_marketplace_loading: bool,
    pub brush_marketplace_rx: Option<Receiver<MarketplaceCatalogResponse>>,
    pub brush_marketplace_previews: HashMap<String, TextureHandle>,
    pub brush_marketplace_installed: HashSet<String>,
    pub active_brush_shelf_tab: String,
    pub brush_shelf_tab_editor: Option<(Option<String>, String)>,
    pub brush_shelf_drag: Option<(String, usize)>,
    pub brush_shelf_drag_height: Option<f32>,
    pub brush_shelf_drag_ref: Option<String>,
    pub brush_shelf_pending_select_newest_tab: bool,
    pub last_synced_builtin_preset: Option<String>,
    pub last_synced_custom_preset: Option<String>,
    pub wet_mix_pro: bool,
    pub last_optical_pigment_mix: f32,
    pub custom_icon_glyph_input: String,
    pub custom_icon_path_input: String,
    pub rename_preset_buf: String,
    pub rename_preset_target: Option<String>,
    pub brush_group_edit_id: Option<String>,
    pub brush_group_edit_buf: String,
    pub renaming_layer: Option<(NodeId, String)>,
    pub applied_theme: Option<ThemeSpec>,
    pub doc_edit_w: u32,
    pub doc_edit_h: u32,
    pub print_template_category: PrintTemplateCategory,
    pub print_template_soft_proof: bool,
    pub resize_anchor_center: bool,
    pub filter_hue_deg: f32,
    pub filter_sat_delta: f32,
    pub filter_light_delta: f32,
    pub filter_brightness: f32,
    pub filter_contrast: f32,
    pub filter_blur_radius: f32,
    pub filter_outline_width: f32,
    pub filter_shadow_offset: f32,
    pub filter_shadow_blur: f32,
    pub filter_grain_amount: f32,
    pub filter_aberration_shift: f32,
    pub filter_halftone_cell: f32,
    pub(crate) gradient_map_tab_selected: bool,
    gradient_map_preview_layer: Option<(u64, NodeId)>,
    filter_gradient_map: GradientMapEditor,
    layer_gradient_map: Option<LayerGradientMapEditor>,
    pub ref_img_tex: Option<TextureHandle>,
    pub ref_img_rev: u64,
    pub split_preview_tex: Option<TextureHandle>,
    pub split_preview_rev: u64,
    pub pressure_curve_drag_idx: Option<usize>,
    pub curve_channel: usize,
    pub curve_rgb: Vec<[f32; 2]>,
    pub curve_r: Vec<[f32; 2]>,
    pub curve_g: Vec<[f32; 2]>,
    pub curve_b: Vec<[f32; 2]>,
    pub curve_drag_idx: Option<usize>,
    pub last_canvas_rect: Rect,
    pub hw_brush_ring_active: bool,
    pub capturing_shortcut: Option<KeyCommand>,
    pub shortcut_search: String,
    pub shortcut_category: Option<KeyCommandCategory>,
    pub shortcut_show_gestures_only: bool,
    pub recent_artwork_thumbs: HashMap<String, TextureHandle>,
    pub recent_thumbs_rev: u64,
    pub welcome_search: String,
    pub left_dock_width: Option<f32>,
    pub right_dock_width: Option<f32>,
    pub left_dock_split_ratio: f32,
    pub right_dock_split_ratio: f32,
    pub last_synced_layout_metrics: Option<(f32, f32, f32, f32)>,
    pub dock_layout_epoch: u64,
    pub(crate) observed_floating_rects:
        HashMap<StudioPanelId, Option<saier_studio::prefs::FloatingPanelRect>>,
    pub(crate) submitted_floating_rects:
        HashMap<StudioPanelId, saier_studio::prefs::FloatingPanelRect>,
    pub(crate) floating_panel_epochs: HashMap<StudioPanelId, u64>,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub open_menu_mnemonic: Option<TopMenuMnemonic>,
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub show_menu_mnemonics: bool,
    pub pending_psd_export_confirm: bool,
    pub pending_plugin_action: Option<(String, String, serde_json::Map<String, serde_json::Value>)>,
    pub component_install_version_input: String,
    pub immersive_entered_at: Option<std::time::Instant>,
    pub immersive_pill_hovered: bool,
}

impl Default for UiRuntimeState {
    fn default() -> Self {
        Self {
            color_wheel: ColorWheelCache::default(),
            brand_logo: None,
            layer_thumbs: HashMap::new(),
            thumbs_rev: 0,
            navigator_tex: None,
            navigator_rev: 0,
            custom_brush_icon_textures: HashMap::new(),
            brush_icons_rev: 0,
            brush_icon_picker_open: false,
            brush_marketplace_open: false,
            brush_marketplace_query: String::new(),
            brush_marketplace_category: "all".to_owned(),
            brush_marketplace_edition: "all".to_owned(),
            brush_marketplace_entries: Vec::new(),
            brush_marketplace_offline: false,
            brush_marketplace_loading: false,
            brush_marketplace_rx: None,
            brush_marketplace_previews: HashMap::new(),
            brush_marketplace_installed: HashSet::new(),
            active_brush_shelf_tab: "classic".to_owned(),
            brush_shelf_tab_editor: None,
            brush_shelf_drag: None,
            brush_shelf_drag_height: None,
            brush_shelf_drag_ref: None,
            brush_shelf_pending_select_newest_tab: false,
            last_synced_builtin_preset: None,
            last_synced_custom_preset: None,
            wet_mix_pro: false,
            last_optical_pigment_mix: 1.0,
            custom_icon_glyph_input: String::new(),
            custom_icon_path_input: String::new(),
            rename_preset_buf: String::new(),
            rename_preset_target: None,
            brush_group_edit_id: None,
            brush_group_edit_buf: String::new(),
            renaming_layer: None,
            applied_theme: None,
            doc_edit_w: 1024,
            doc_edit_h: 1024,
            print_template_category: PrintTemplateCategory::Badge,
            print_template_soft_proof: true,
            resize_anchor_center: true,
            filter_hue_deg: 0.0,
            filter_sat_delta: 0.0,
            filter_light_delta: 0.0,
            filter_brightness: 0.0,
            filter_contrast: 0.0,
            filter_blur_radius: 3.0,
            filter_outline_width: 2.0,
            filter_shadow_offset: 8.0,
            filter_shadow_blur: 4.0,
            filter_grain_amount: 0.10,
            filter_aberration_shift: 3.0,
            filter_halftone_cell: 6.0,
            gradient_map_tab_selected: false,
            gradient_map_preview_layer: None,
            filter_gradient_map: GradientMapEditor::new(Vec::new()),
            layer_gradient_map: None,
            ref_img_tex: None,
            ref_img_rev: 0,
            split_preview_tex: None,
            split_preview_rev: 0,
            pressure_curve_drag_idx: None,
            curve_channel: 0,
            curve_rgb: vec![[0.0, 0.0], [1.0, 1.0]],
            curve_r: vec![[0.0, 0.0], [1.0, 1.0]],
            curve_g: vec![[0.0, 0.0], [1.0, 1.0]],
            curve_b: vec![[0.0, 0.0], [1.0, 1.0]],
            curve_drag_idx: None,
            last_canvas_rect: Rect::NOTHING,
            hw_brush_ring_active: false,
            capturing_shortcut: None,
            shortcut_search: String::new(),
            shortcut_category: None,
            shortcut_show_gestures_only: false,
            recent_artwork_thumbs: HashMap::new(),
            recent_thumbs_rev: 0,
            welcome_search: String::new(),
            left_dock_width: None,
            right_dock_width: None,
            left_dock_split_ratio: 0.42,
            right_dock_split_ratio: 0.28,
            last_synced_layout_metrics: None,
            dock_layout_epoch: 0,
            observed_floating_rects: HashMap::new(),
            submitted_floating_rects: HashMap::new(),
            floating_panel_epochs: HashMap::new(),
            open_menu_mnemonic: None,
            show_menu_mnemonics: false,
            pending_psd_export_confirm: false,
            pending_plugin_action: None,
            component_install_version_input: "7.1.0".to_owned(),
            immersive_entered_at: None,
            immersive_pill_hovered: false,
        }
    }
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
        let active_ids = ctrl.layer_ids();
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

    let icons_rev = ctrl.brush_icons_revision();
    if icons_rev != state.brush_icons_rev {
        state.brush_icons_rev = icons_rev;
        let icons = ctrl.custom_brush_icons();
        state
            .custom_brush_icon_textures
            .retain(|id, _| icons.contains_key(id));
        for (id, asset) in icons {
            let expected = (asset.width as usize) * (asset.height as usize) * 4;
            if asset.rgba.len() != expected || asset.width == 0 || asset.height == 0 {
                continue;
            }
            let img = ColorImage::from_rgba_unmultiplied(
                [asset.width as usize, asset.height as usize],
                &asset.rgba,
            );
            match state.custom_brush_icon_textures.get_mut(id) {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    let tex = ctx.load_texture(
                        format!("saier_brush_icon_{id}"),
                        img,
                        TextureOptions::LINEAR,
                    );
                    state.custom_brush_icon_textures.insert(id.clone(), tex);
                }
            }
        }
    }

    let (rw, rh, r_rgba, r_rev) = ctrl.reference_image_pixels();
    if r_rev != state.ref_img_rev {
        state.ref_img_rev = r_rev;
        let expected = (rw as usize) * (rh as usize) * 4;
        if rw > 0 && rh > 0 && r_rgba.len() == expected {
            let vm_ref = ctrl.view_model_for_frame(false).ref_image;
            let mut disp = r_rgba.to_vec();
            if vm_ref.flip_h {
                for y in 0..rh as usize {
                    let row = &mut disp[y * rw as usize * 4..(y + 1) * rw as usize * 4];
                    for x in 0..(rw as usize / 2) {
                        let opp = rw as usize - 1 - x;
                        for c in 0..4 {
                            row.swap(x * 4 + c, opp * 4 + c);
                        }
                    }
                }
            }
            if vm_ref.grayscale {
                for px in disp.as_chunks_mut::<4>().0 {
                    let luma = (0.299 * f32::from(px[0])
                        + 0.587 * f32::from(px[1])
                        + 0.114 * f32::from(px[2]))
                    .round()
                    .clamp(0.0, 255.0) as u8;
                    px[0] = luma;
                    px[1] = luma;
                    px[2] = luma;
                }
            }
            let img = ColorImage::from_rgba_unmultiplied([rw as usize, rh as usize], &disp);
            match &mut state.ref_img_tex {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    state.ref_img_tex =
                        Some(ctx.load_texture("saier_ref_image", img, TextureOptions::LINEAR));
                }
            }
        } else {
            state.ref_img_tex = None;
        }
    }

    let (sp_w, sp_h, sp_rgba, sp_rev) = ctrl.split_preview_pixels();
    if sp_rev != state.split_preview_rev {
        state.split_preview_rev = sp_rev;
        let expected = (sp_w as usize) * (sp_h as usize) * 4;
        if sp_w > 0 && sp_h > 0 && sp_rgba.len() == expected {
            let img = ColorImage::from_rgba_unmultiplied([sp_w as usize, sp_h as usize], sp_rgba);
            match &mut state.split_preview_tex {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    state.split_preview_tex =
                        Some(ctx.load_texture("saier_split_preview", img, TextureOptions::LINEAR));
                }
            }
        }
    }

    let recent_rev = ctrl.recent_thumbnails_revision();
    if recent_rev != state.recent_thumbs_rev {
        state.recent_thumbs_rev = recent_rev;
        let thumbs = ctrl.recent_thumbnails();
        state
            .recent_artwork_thumbs
            .retain(|key, _| thumbs.contains_key(key));
        for (key, (tw, th, rgba)) in thumbs {
            let expected = (*tw as usize) * (*th as usize) * 4;
            if *tw == 0 || *th == 0 || rgba.len() != expected {
                continue;
            }
            let img = ColorImage::from_rgba_unmultiplied([*tw as usize, *th as usize], rgba);
            match state.recent_artwork_thumbs.get_mut(key) {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    let tex = ctx.load_texture(
                        format!("saier_recent_thumb_{key}"),
                        img,
                        TextureOptions::LINEAR,
                    );
                    state.recent_artwork_thumbs.insert(key.clone(), tex);
                }
            }
        }
    }
}

/// Loads OS system Latin + CJK + monospace fonts so Chinese & English UI and tabular numbers render cleanly on macOS, Windows, and Linux.
pub fn install_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let sans_candidates: &[&str] = &[
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/SFNS.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\SegUIVar.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\segoeui.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\msyh.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ];
    for path in sans_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "system_sans".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "system_sans".to_owned());
            break;
        }
    }

    let mono_candidates: &[&str] = &[
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/SFNSMono.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\consola.ttf",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    ];
    for path in mono_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "system_mono".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "system_mono".to_owned());
            break;
        }
    }

    let cjk_candidates: &[&str] = &[
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/PingFang.ttc",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Hiragino Sans GB.ttc",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/STHeiti Light.ttc",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\msyh.ttc",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\msyhbd.ttc",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\simsun.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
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

    let symbol_candidates: &[&str] = &[
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\seguisym.ttf",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Apple Symbols.ttf",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    for path in symbol_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                "system_symbols".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("system_symbols".to_owned());
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .push("system_symbols".to_owned());
            break;
        }
    }

    install_semibold_family(&mut fonts);
    ctx.set_fonts(fonts);
}

/// Registers `FontFamily::Name("semibold")`: a semibold Latin face, a bold CJK face, then the
/// full proportional chain as glyph fallback. The family is always bound (even when no semibold
/// file is found) so [`crate::ui_kit::title_text`] never references an unbound family.
fn install_semibold_family(fonts: &mut FontDefinitions) {
    let latin_candidates: &[&str] = &[
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\seguisb.ttf",
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\segoeuib.ttf",
        #[cfg(target_os = "macos")]
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    ];
    let cjk_candidates: &[&str] = &[
        #[cfg(target_os = "windows")]
        r"C:\Windows\Fonts\msyhbd.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
        #[cfg(all(unix, not(target_os = "macos")))]
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Bold.ttc",
    ];
    let mut chain = Vec::new();
    for (key, candidates) in [
        ("system_sans_semibold", latin_candidates),
        ("system_cjk_bold", cjk_candidates),
    ] {
        if let Some(bytes) = candidates.iter().find_map(|path| std::fs::read(path).ok()) {
            fonts
                .font_data
                .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            chain.push(key.to_owned());
        }
    }
    if let Some(proportional) = fonts.families.get(&FontFamily::Proportional) {
        chain.extend(proportional.iter().cloned());
    }
    fonts.families.insert(
        FontFamily::Name(crate::ui_kit::SEMIBOLD_FAMILY.into()),
        chain,
    );
}

fn chevron_toggle_button(
    ui: &mut Ui,
    collapsed: bool,
    color: Color32,
    hover_bg: Color32,
    hover_text: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(18.0, 18.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), hover_bg);
        }
        let c = rect.center();
        let pts = if collapsed {
            vec![
                Pos2::new(c.x - 2.0, c.y - 4.0),
                Pos2::new(c.x + 3.0, c.y),
                Pos2::new(c.x - 2.0, c.y + 4.0),
            ]
        } else {
            vec![
                Pos2::new(c.x - 4.0, c.y - 2.0),
                Pos2::new(c.x + 4.0, c.y - 2.0),
                Pos2::new(c.x, c.y + 3.0),
            ]
        };
        ui.painter()
            .add(Shape::convex_polygon(pts, color, Stroke::NONE));
    }
    resp.on_hover_text(hover_text)
}

fn dock_swap_button(
    ui: &mut Ui,
    color: Color32,
    hover_bg: Color32,
    hover_text: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(20.0, 18.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), hover_bg);
        }
        let c = rect.center();
        let stroke = Stroke::new(1.25, color);
        let y_top = c.y - 2.5;
        ui.painter().line_segment(
            [Pos2::new(c.x - 4.5, y_top), Pos2::new(c.x + 4.5, y_top)],
            stroke,
        );
        ui.painter().line_segment(
            [
                Pos2::new(c.x + 2.0, y_top - 2.2),
                Pos2::new(c.x + 4.5, y_top),
            ],
            stroke,
        );
        ui.painter().line_segment(
            [
                Pos2::new(c.x + 2.0, y_top + 2.2),
                Pos2::new(c.x + 4.5, y_top),
            ],
            stroke,
        );
        let y_bot = c.y + 2.5;
        ui.painter().line_segment(
            [Pos2::new(c.x - 4.5, y_bot), Pos2::new(c.x + 4.5, y_bot)],
            stroke,
        );
        ui.painter().line_segment(
            [
                Pos2::new(c.x - 2.0, y_bot - 2.2),
                Pos2::new(c.x - 4.5, y_bot),
            ],
            stroke,
        );
        ui.painter().line_segment(
            [
                Pos2::new(c.x - 2.0, y_bot + 2.2),
                Pos2::new(c.x - 4.5, y_bot),
            ],
            stroke,
        );
    }
    resp.on_hover_text(hover_text)
}

fn dock_float_button(
    ui: &mut Ui,
    color: Color32,
    hover_bg: Color32,
    hover_text: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(20.0, 18.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), hover_bg);
        }
        let c = rect.center();
        let stroke = Stroke::new(1.2, color);
        let box_rect = Rect::from_center_size(c + Vec2::new(-1.0, 1.0), Vec2::new(8.0, 7.0));
        ui.painter().rect_stroke(
            box_rect,
            CornerRadius::same(1),
            stroke,
            egui::StrokeKind::Inside,
        );
        let top_right = Pos2::new(c.x + 4.5, c.y - 4.0);
        ui.painter()
            .line_segment([c + Vec2::new(-0.5, 0.5), top_right], stroke);
        ui.painter().line_segment(
            [Pos2::new(top_right.x - 3.0, top_right.y), top_right],
            stroke,
        );
        ui.painter().line_segment(
            [Pos2::new(top_right.x, top_right.y + 3.0), top_right],
            stroke,
        );
    }
    resp.on_hover_text(hover_text)
}

fn paint_horizontal_scroll_right_fade(
    ui: &Ui,
    inner_rect: Rect,
    content_w: f32,
    offset_x: f32,
    bg: Color32,
) {
    if content_w - inner_rect.width() - offset_x <= 1.0 || inner_rect.width() <= 4.0 {
        return;
    }
    let fade_w = 32.0_f32.min(inner_rect.width() * 0.45);
    let x0 = (inner_rect.right() - fade_w).max(inner_rect.left());
    let x1 = inner_rect.right();
    let y0 = inner_rect.top();
    let y1 = inner_rect.bottom();
    let clear = Color32::from_rgba_unmultiplied(bg.r(), bg.g(), bg.b(), 0);
    let solid = Color32::from_rgb(bg.r(), bg.g(), bg.b());
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(Pos2::new(x0, y0), clear);
    mesh.colored_vertex(Pos2::new(x1, y0), solid);
    mesh.colored_vertex(Pos2::new(x1, y1), solid);
    mesh.colored_vertex(Pos2::new(x0, y1), clear);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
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

    if (vm.immersive_mode || vm.active_popover != ActivePopover::Actions)
        && state.gradient_map_preview_layer.take().is_some()
    {
        actions.push(StudioAction::ClearFilterPreview);
    }
    let discard_gradient_draft = state.layer_gradient_map.as_ref().is_some_and(|draft| {
        vm.immersive_mode
            || draft.document_generation != active_document_generation(vm)
            || vm.active_layer.as_ref().is_none_or(|active| {
                active.id != draft.layer_id
                    || active.locked
                    || !matches!(
                        active.adjustment_spec,
                        Some(AdjustmentSpec::GradientMap { .. })
                    )
            })
    });
    if discard_gradient_draft
        && state
            .layer_gradient_map
            .take()
            .is_some_and(|draft| draft.previewing)
    {
        actions.push(StudioAction::ClearFilterPreview);
    }
    if let Some(draft) = &mut state.layer_gradient_map {
        draft.visible = false;
    }

    if vm.active_popover != ActivePopover::Shortcuts {
        state.capturing_shortcut = None;
    }

    if vm.immersive_mode {
        let canvas_rect = ui.available_rect_before_wrap();
        state.last_canvas_rect = canvas_rect;
        draw_selection_overlay(&ctx, &p, vm, canvas_rect);
        draw_transform_overlay(&ctx, &p, vm, canvas_rect, &mut actions);
        draw_predicted_stroke_overlay(&ctx, vm, canvas_rect);
        draw_brush_cursor(&ctx, vm, canvas_rect, state.hw_brush_ring_active);
        draw_stabilizer_guide(&ctx, &p, vm, canvas_rect);
        draw_eyedropper_loupe(&ctx, &p, vm);
        draw_canvas_hud_badge(&ctx, &p, vm, canvas_rect);

        let entered_at = *state
            .immersive_entered_at
            .get_or_insert_with(std::time::Instant::now);
        let elapsed = entered_at.elapsed().as_secs_f32();
        let intro_active = elapsed < 2.5;
        if intro_active {
            ctx.request_repaint_after(std::time::Duration::from_secs_f32(
                (2.5 - elapsed).max(0.05),
            ));
        }
        let pointer_down = ctx.input(|i| i.pointer.any_down());
        let peek_rect = Rect::from_min_max(
            Pos2::new(canvas_rect.center().x - 110.0, canvas_rect.top()),
            Pos2::new(canvas_rect.center().x + 110.0, canvas_rect.top() + 52.0),
        );
        let pointer_in_zone = !pointer_down
            && ctx.input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|pos| peek_rect.contains(pos))
            });
        let expanded =
            !pointer_down && (intro_active || state.immersive_pill_hovered || pointer_in_zone);

        Area::new(Id::unique("immersive_exit_pill"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 12.0))
            .interactable(!pointer_down)
            .show(&ctx, |ui| {
                ui.multiply_opacity(if pointer_down {
                    0.18
                } else if expanded {
                    1.0
                } else {
                    0.32
                });
                if expanded {
                    floating_pill_frame(&p, (10, 5), 14).show(ui, |ui| {
                        let resp = ui.button(
                            RichText::new(
                                loc.pick("退出专注模式 (Tab / Esc)", "Exit Focus Mode (Tab / Esc)"),
                            )
                            .size(12.0),
                        );
                        state.immersive_pill_hovered = resp.hovered();
                        if resp.clicked() {
                            actions.push(StudioAction::ToggleImmersive);
                        }
                    });
                } else {
                    floating_pill_frame(&p, (5, 4), 14).show(ui, |ui| {
                        let resp = icon_pill_button(
                            ui,
                            Vec2::splat(22.0),
                            IconKind::Immersive,
                            false,
                            p.text_primary,
                            p.control_hover,
                            p.accent_fill,
                            p.accent,
                            loc.pick("退出专注模式 (Tab / Esc)", "Exit Focus Mode (Tab / Esc)"),
                        );
                        state.immersive_pill_hovered = resp.hovered();
                        if resp.clicked() {
                            actions.push(StudioAction::ToggleImmersive);
                        }
                    });
                }
            });
        if vm.psd_export_warnings.is_empty() {
            state.pending_psd_export_confirm = false;
        }
        if vm.quit_confirm_open {
            render_quit_confirm_modal(&ctx, &p, vm, &mut actions);
        }
        if let Some(ref title) = vm.pending_close_tab_title {
            render_close_tab_confirm_modal(&ctx, &p, vm, title, &mut actions);
        }
        if state.pending_psd_export_confirm {
            render_psd_export_confirm_modal(&ctx, &p, vm, state, &mut actions);
        }
        return actions;
    } else {
        state.immersive_entered_at = None;
        state.immersive_pill_hovered = false;
    }

    let ppp = ctx.pixels_per_point();

    // 0. Top Application Menu Bar (in-window on Windows/Linux; macOS uses native NSApp.mainMenu)
    #[cfg(not(target_os = "macos"))]
    egui::Panel::top("saier_menu_bar")
        .exact_size(28.0)
        .frame(bar_frame(&p, false, ppp))
        .show(ui, |ui| {
            crate::ui_menu::render_menu_bar(ui, &p, vm, state, &mut actions);
        });

    // 1. Top Quick Painting Toolbar
    egui::Panel::top("saier_top_bar")
        .exact_size(34.0)
        .frame(bar_frame(&p, true, ppp))
        .show(ui, |ui| {
            render_top_toolbar(ui, &p, vm, state, &mut actions);
        });

    // 1b. Document Tabs Strip
    egui::Panel::top("saier_doc_tabs")
        .exact_size(28.0)
        .frame(bar_frame(&p, false, ppp))
        .show(ui, |ui| {
            render_document_tabs_bar(ui, &p, vm, &mut actions);
        });

    // 2. Bottom Compact Status Bar
    egui::Panel::bottom("saier_status_bar")
        .exact_size(24.0)
        .frame(bar_frame(&p, false, ppp))
        .show(ui, |ui| {
            render_bottom_status_bar(ui, &p, vm, &mut actions);
        });

    // 3. Far-Side Vertical Tool Strip (Left or Right depending on WorkspaceLayout)
    let strip_panel = if vm.workspace_layout.tool_strip_side == DockSide::Left {
        egui::Panel::left("saier_tool_strip")
    } else {
        egui::Panel::right("saier_tool_strip")
    };
    strip_panel
        .exact_size(44.0)
        .resizable(false)
        .frame(dock_frame(&p, 6, ppp))
        .show(ui, |ui| {
            render_left_tool_strip(ui, &p, vm, state, &mut actions);
        });

    let layout_metrics = (
        vm.workspace_layout.left_dock_width,
        vm.workspace_layout.right_dock_width,
        vm.workspace_layout.left_split_ratio,
        vm.workspace_layout.right_split_ratio,
    );
    let mut dock_geometry_restored = false;
    if state.last_synced_layout_metrics != Some(layout_metrics) {
        let external_left_change = state
            .left_dock_width
            .is_some_and(|w| (w - layout_metrics.0).abs() >= 1.0);
        let external_right_change = state
            .right_dock_width
            .is_some_and(|w| (w - layout_metrics.1).abs() >= 1.0);
        if external_left_change || external_right_change {
            state.dock_layout_epoch = state.dock_layout_epoch.wrapping_add(1);
            dock_geometry_restored = true;
        }
        state.left_dock_width = Some(layout_metrics.0);
        state.right_dock_width = Some(layout_metrics.1);
        state.left_dock_split_ratio = layout_metrics.2;
        state.right_dock_split_ratio = layout_metrics.3;
        state.last_synced_layout_metrics = Some(layout_metrics);
    }

    let pointer_any_down = ctx.input(|i| i.pointer.any_down());

    // 4. Left Dock
    if vm.show_left_dock {
        let left_resp = egui::Panel::left(("saier_left_studio", state.dock_layout_epoch))
            .default_size(
                state
                    .left_dock_width
                    .unwrap_or(vm.workspace_layout.left_dock_width)
                    .clamp(220.0, 360.0),
            )
            .min_size(220.0)
            .max_size(360.0)
            .resizable(true)
            .frame(dock_frame(&p, 8, ppp))
            .show(ui, |ui| {
                render_dock_column(ui, &p, vm, state, DockSide::Left, &mut actions);
            });
        let left_w = left_resp.response.rect.width().clamp(220.0, 360.0);
        state.left_dock_width = Some(left_w);
        if !dock_geometry_restored
            && !pointer_any_down
            && (left_w - vm.workspace_layout.left_dock_width).abs() >= 1.0
        {
            actions.push(StudioAction::SetDockMetrics {
                left_width: Some(left_w),
                right_width: None,
                left_split_ratio: None,
                right_split_ratio: None,
            });
        }
    }

    // 5. Right Dock
    if vm.show_right_dock {
        let right_resp = egui::Panel::right(("saier_right_studio", state.dock_layout_epoch))
            .default_size(
                state
                    .right_dock_width
                    .unwrap_or(vm.workspace_layout.right_dock_width)
                    .clamp(240.0, 380.0),
            )
            .min_size(240.0)
            .max_size(380.0)
            .resizable(true)
            .frame(dock_frame(&p, 8, ppp))
            .show(ui, |ui| {
                render_dock_column(ui, &p, vm, state, DockSide::Right, &mut actions);
            });
        let right_w = right_resp.response.rect.width().clamp(240.0, 380.0);
        state.right_dock_width = Some(right_w);
        if !dock_geometry_restored
            && !pointer_any_down
            && (right_w - vm.workspace_layout.right_dock_width).abs() >= 1.0
        {
            actions.push(StudioAction::SetDockMetrics {
                left_width: None,
                right_width: Some(right_w),
                left_split_ratio: None,
                right_split_ratio: None,
            });
        }
    }

    // 5b. Side-by-Side Split Preview / Mirror / Reference Pane
    if vm.workspace_layout.split_view != SplitViewMode::Off {
        let split_panel = if vm.workspace_layout.tool_strip_side == DockSide::Right {
            egui::Panel::left("saier_split_pane")
        } else {
            egui::Panel::right("saier_split_pane")
        };
        split_panel
            .default_size(280.0)
            .min_size(200.0)
            .max_size(520.0)
            .resizable(true)
            .frame(dock_frame(&p, 8, ppp))
            .show(ui, |ui| {
                render_split_preview_pane(ui, &p, vm, state, &mut actions);
            });
    }

    // Exact central canvas rect after all docked panels reserve their bounds.
    let canvas_rect = ui.available_rect_before_wrap();
    state.last_canvas_rect = canvas_rect;

    // 6. Clipped Live Canvas Overlays
    draw_perspective_overlay(&ctx, &p, vm, canvas_rect);
    draw_ruler_and_symmetry_overlay(&ctx, &p, vm, canvas_rect);
    draw_print_template_overlay(&ctx, vm, canvas_rect);
    draw_selection_overlay(&ctx, &p, vm, canvas_rect);
    if vm.ai_cleanup_running {
        draw_ai_cleanup_roi_overlay(&ctx, vm, canvas_rect);
        ctx.request_repaint();
    }
    if vm.proposal_inking_anim_progress.is_some() {
        ctx.request_repaint();
    }
    draw_vector_overlay(&ctx, &p, vm, canvas_rect);
    draw_gradient_preview_overlay(&ctx, &p, vm, canvas_rect);
    draw_transform_overlay(&ctx, &p, vm, canvas_rect, &mut actions);
    draw_text_edit_overlay(&ctx, &p, vm, canvas_rect, &mut actions);
    draw_predicted_stroke_overlay(&ctx, vm, canvas_rect);
    draw_brush_cursor(&ctx, vm, canvas_rect, state.hw_brush_ring_active);
    draw_stabilizer_guide(&ctx, &p, vm, canvas_rect);
    draw_eyedropper_loupe(&ctx, &p, vm);
    draw_canvas_hud_badge(&ctx, &p, vm, canvas_rect);

    // 6b. Floating Panels (skipped in immersive/zen mode)
    render_floating_panels(&ctx, &p, vm, state, canvas_rect, &mut actions);

    // 7. Stacked Bottom Contextual Bars & Popover Menus
    let mut bottom_offset = -34.0_f32;
    if vm.free_transform_active || vm.text_edit_overlay.is_some() {
        bottom_offset -= 44.0;
    }
    if vm.active_proposal_id.is_some() {
        render_ai_proposal_bar(&ctx, &p, vm, bottom_offset, &mut actions);
        bottom_offset -= 44.0;
    }
    if vm.replay_mode {
        render_replay_bar(&ctx, &p, vm, bottom_offset, &mut actions);
    }
    if vm.ai_cleanup_running {
        render_ai_cleanup_progress_capsule(&ctx, &p, vm, &mut actions);
    }

    match vm.active_popover {
        ActivePopover::Actions => {
            render_actions_popover(&ctx, &p, vm, state, &mut actions);
        }
        ActivePopover::PluginsAndKeys => {
            render_plugins_keys_popover(&ctx, &p, vm, state, &mut actions);
        }
        ActivePopover::BlenderBridge => {
            render_blender_bridge_popover(&ctx, &p, vm, &mut actions);
        }
        ActivePopover::AiCleanup => {
            render_ai_cleanup_popover(&ctx, &p, vm, &mut actions);
        }
        ActivePopover::Shortcuts => {
            crate::ui_menu::render_shortcuts_modal(&ctx, &p, vm, state, &mut actions);
        }
        ActivePopover::About => {
            crate::ui_menu::render_about_modal(&ctx, &p, vm, state, &mut actions);
        }
        ActivePopover::Welcome => {
            crate::ui_welcome::render_welcome_modal(&ctx, &p, vm, state, &mut actions);
        }
        ActivePopover::Onboarding => {
            crate::ui_welcome::render_onboarding_modal(&ctx, &p, vm, state, &mut actions);
        }
        ActivePopover::None
        | ActivePopover::Brush
        | ActivePopover::Color
        | ActivePopover::Layers => {}
    }
    if state
        .layer_gradient_map
        .as_ref()
        .is_some_and(|draft| !draft.visible && draft.previewing)
    {
        state.layer_gradient_map = None;
        actions.push(StudioAction::ClearFilterPreview);
    }
    let mut banner_y = 68.0;
    if (vm.autosave_available || !vm.recovery_items.is_empty())
        && !matches!(
            vm.active_popover,
            ActivePopover::Welcome | ActivePopover::Onboarding
        )
    {
        banner_y = render_autosave_banner(&ctx, &p, vm, &mut actions, banner_y);
    }
    if vm.pending_crash_summary.is_some() {
        banner_y = render_crash_recovery_banner(&ctx, &p, vm, &mut actions, banner_y);
    }
    if vm.external_conflict_path.is_some()
        && !matches!(
            vm.active_popover,
            ActivePopover::Welcome | ActivePopover::Onboarding
        )
    {
        render_external_conflict_banner(&ctx, &p, vm, &mut actions, banner_y);
    }
    if vm.ref_image.visible && vm.workspace_layout.split_view != SplitViewMode::ReferencePane {
        render_reference_image_window(&ctx, &p, vm, state, &mut actions);
    }
    if state.brush_marketplace_open {
        render_brush_marketplace_window(&ctx, &p, vm, state, &mut actions);
    }
    if vm.animation.enabled {
        render_animation_timeline_bar(&ctx, &p, vm, bottom_offset, &mut actions);
    }
    if vm.psd_export_warnings.is_empty() {
        state.pending_psd_export_confirm = false;
    }
    if vm.quit_confirm_open {
        render_quit_confirm_modal(&ctx, &p, vm, &mut actions);
    }
    if let Some(ref title) = vm.pending_close_tab_title {
        render_close_tab_confirm_modal(&ctx, &p, vm, title, &mut actions);
    }
    if state.pending_psd_export_confirm {
        render_psd_export_confirm_modal(&ctx, &p, vm, state, &mut actions);
    }

    actions
}

fn render_top_toolbar(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let total_w = ui.available_width();
    let show_fps = total_w >= 620.0;
    let right_reserved = if show_fps { 276.0 } else { 226.0 };
    let left_w = (total_w - right_reserved - 8.0).max(80.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;

        // Bounded scrollable left tools & view group so it never collides with right controls.
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, 28.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let scroll_out = ScrollArea::horizontal()
                    .id_salt("top_bar_scroll")
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            // Borderless ghost text buttons / toggles; icon pills are custom-painted.
                            apply_ghost_style(ui.style_mut(), p);

                            // Official YunHui Liquid Glass Brand Mark
                            if let Some(logo) = &state.brand_logo {
                                ui.add(egui::Image::new(logo).fit_to_exact_size(Vec2::splat(24.0)));
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.5;
                                let title = if vm.has_unsaved_changes {
                                    format!("{} ●", loc.app_name())
                                } else {
                                    loc.app_name().to_owned()
                                };
                                let label_resp = ui.label(
                                    title_text(ui.ctx(), title, 13.0).color(
                                        if vm.has_unsaved_changes {
                                            p.accent
                                        } else {
                                            p.text_primary
                                        },
                                    ),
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
                                Vec2::splat(28.0),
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
                                let switch_tab = state.gradient_map_tab_selected
                                    && vm.active_popover == ActivePopover::Actions;
                                state.gradient_map_tab_selected = false;
                                if !switch_tab {
                                    actions.push(StudioAction::TogglePopover(ActivePopover::Actions));
                                }
                            }

                            if vm.tool == ActiveTool::LassoFill {
                                let mut feather = vm.lasso_fill_feather_px;
                                ui.label(loc.pick("羽化", "Feather"));
                                if elevated_scope(ui, |ui| {
                                    ui.add(egui::DragValue::new(&mut feather).range(0.0..=32.0).fixed_decimals(0).suffix(" px"))
                                })
                                .inner
                                .changed()
                                {
                                    actions.push(StudioAction::SetLassoFillFeather(feather.round()));
                                }
                            }

                            if icon_pill_button(
                                ui,
                                Vec2::splat(28.0),
                                IconKind::Transform,
                                vm.free_transform_active,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick(
                                    &format!(
                                        "自由变换选区/当前图层 ({})",
                                        vm.shortcut_for(KeyCommand::FreeTransform)
                                    ),
                                    &format!(
                                        "Free Transform ({})",
                                        vm.shortcut_for(KeyCommand::FreeTransform)
                                    ),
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

                            if ui
                                .selectable_label(
                                    vm.ref_image.visible,
                                    RichText::new(loc.pick("参考图", "Ref")).size(11.0),
                                )
                                .on_hover_text(
                                    loc.pick("浮窗参考图与取色", "Floating Reference Window"),
                                )
                                .clicked()
                            {
                                actions.push(StudioAction::ToggleReferenceWindow);
                            }

                            let split_on = vm.workspace_layout.split_view != SplitViewMode::Off;
                            if ui
                                .selectable_label(
                                    split_on,
                                    RichText::new(loc.pick("分屏", "Split")).size(11.0),
                                )
                                .on_hover_text(loc.pick(
                                    "并排分屏对比 / 全图镜像实时预览（可在「窗口」菜单切换模式）",
                                    "Side-by-Side Split Preview / Mirror View (modes in Window menu)",
                                ))
                                .clicked()
                            {
                                let next = if split_on {
                                    SplitViewMode::Off
                                } else {
                                    SplitViewMode::CanvasMirror
                                };
                                actions.push(StudioAction::SetSplitViewMode(next));
                            }

                            if ui
                                .selectable_label(
                                    vm.animation.enabled,
                                    RichText::new(loc.pick("动画", "Anim")).size(11.0),
                                )
                                .on_hover_text(
                                    loc.pick("逐帧动画时间轴与洋葱皮", "Frame Animation Timeline"),
                                )
                                .clicked()
                            {
                                actions.push(StudioAction::ToggleAnimationTimeline);
                            }

                            if icon_pill_button(
                                ui,
                                Vec2::splat(28.0),
                                IconKind::Undo,
                                false,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick(
                                    &format!("撤销 ({})", vm.shortcut_for(KeyCommand::Undo)),
                                    &format!("Undo ({})", vm.shortcut_for(KeyCommand::Undo)),
                                ),
                            )
                            .clicked()
                            {
                                actions.push(StudioAction::Undo);
                            }
                            if icon_pill_button(
                                ui,
                                Vec2::splat(28.0),
                                IconKind::Redo,
                                false,
                                p.text_primary,
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick(
                                    &format!("重做 ({})", vm.shortcut_for(KeyCommand::Redo)),
                                    &format!("Redo ({})", vm.shortcut_for(KeyCommand::Redo)),
                                ),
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
                            let stab_combo = egui::ComboBox::from_id_salt("top_stab_combo")
                                .width(64.0)
                                .selected_text(
                                    RichText::new(&vm.stabilizer_label)
                                        .size(11.5)
                                        .color(p.text_primary),
                                );
                            studio_combo(ui, p, stab_combo, |ui| {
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
                                    &format!(
                                        "重置视图居中与角度 ({})",
                                        vm.shortcut_for(KeyCommand::ResetView)
                                    ),
                                    &format!(
                                        "Reset View & Center ({})",
                                        vm.shortcut_for(KeyCommand::ResetView)
                                    ),
                                ))
                                .clicked()
                            {
                                actions.push(StudioAction::ResetView);
                            }
                            if icon_pill_button(
                                ui,
                                Vec2::splat(28.0),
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
                                Vec2::splat(28.0),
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
                                Vec2::splat(28.0),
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
                                Vec2::splat(28.0),
                                IconKind::Cube3D,
                                vm.active_popover == ActivePopover::BlenderBridge,
                                if vm.blender_bridge.running {
                                    p.success
                                } else {
                                    p.text_primary
                                },
                                p.control_hover,
                                p.accent_fill,
                                p.accent,
                                loc.pick(
                                    "Blender 3D 联动与白模/层级融合",
                                    "Blender 3D Bridge & 2D/3D Interleaving",
                                ),
                            )
                            .clicked()
                            {
                                actions
                                    .push(StudioAction::TogglePopover(ActivePopover::BlenderBridge));
                            }
                            if vm.ai_assist.enabled
                                && icon_pill_button(
                                    ui,
                                    Vec2::splat(28.0),
                                    IconKind::Sparkles,
                                    vm.active_popover == ActivePopover::AiCleanup,
                                    if vm.ai_cleanup_running {
                                        p.accent
                                    } else {
                                        p.text_primary
                                    },
                                    p.control_hover,
                                    p.accent_fill,
                                    p.accent,
                                    loc.pick(
                                        "AI 线稿清稿与矢量重绘",
                                        "AI Lineart Cleanup & Vector Re-ink",
                                    ),
                                )
                                .clicked()
                            {
                                actions.push(StudioAction::TogglePopover(ActivePopover::AiCleanup));
                            }

                            ui.separator();

                            // Recording & Replay pill (click count to pause/resume timelapse capture)
                            let rec_dot = if vm.timelapse_recording {
                                RichText::new(format!("● {}", vm.timelapse_frames))
                                    .monospace()
                                    .size(11.0)
                                    .color(p.recording)
                            } else {
                                RichText::new(format!("⏸ {}", vm.timelapse_frames))
                                    .monospace()
                                    .size(11.0)
                                    .color(p.text_muted)
                            };
                            if ui
                                .selectable_label(false, rec_dot)
                                .on_hover_text(format!(
                                    "{} · {} {:.1} KB · {} {} ({:.2} KB zstd)\n{}",
                                    if vm.timelapse_recording {
                                        loc.pick("录制中", "Recording")
                                    } else {
                                        loc.pick("已暂停录制", "Paused")
                                    },
                                    loc.pick("延时", "Timelapse"),
                                    (vm.timelapse_bytes as f64) / 1024.0,
                                    loc.pick("轨迹", "Trajectory"),
                                    vm.trajectory_strokes,
                                    (vm.trajectory_compressed_bytes as f64) / 1024.0,
                                    loc.pick(
                                        "点击切换暂停/继续录制",
                                        "Click to pause/resume timelapse recording"
                                    ),
                                ))
                                .clicked()
                            {
                                actions.push(StudioAction::ToggleTimelapseRecording);
                            }
                            if ui
                                .selectable_label(
                                    vm.replay_mode,
                                    RichText::new(loc.pick("回放", "Replay")).size(11.0),
                                )
                                .on_hover_text(loc.pick(
                                    "在画布上预览完整延时摄影 / 逐笔轨迹回放",
                                    "Preview full timelapse or stroke-by-stroke replay on canvas",
                                ))
                                .clicked()
                            {
                                actions.push(StudioAction::ToggleReplayMode);
                            }
                        });
                    });
                paint_horizontal_scroll_right_fade(
                    ui,
                    scroll_out.inner_rect,
                    scroll_out.content_size.x,
                    scroll_out.state.clamped_offset().x,
                    p.toolbar_bg,
                );
            },
        );

        // Right-aligned Workspace, Locale, Theme & Settings cluster
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            apply_ghost_style(ui.style_mut(), p);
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
                Vec2::splat(28.0),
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
                Vec2::splat(28.0),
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
                Vec2::splat(28.0),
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
                    Vec2::splat(28.0),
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
                Vec2::splat(28.0),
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
                Vec2::splat(28.0),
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

fn render_bottom_status_bar(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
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

                if !vm.last_sai2_import_diagnostics.is_empty() {
                    apply_ghost_style(ui.style_mut(), p);
                    let diag_btn_label = format!(
                        "{} ({})",
                        loc.pick("⚠ 兼容报告", "⚠ Report"),
                        vm.last_sai2_import_diagnostics.len()
                    );
                    ui.menu_button(
                        RichText::new(diag_btn_label).size(11.0).color(p.accent),
                        |ui| {
                            ui.label(
                                RichText::new(loc.pick(
                                    "SAI2 导入兼容性明细",
                                    "SAI2 Import Compatibility Report",
                                ))
                                .strong()
                                .size(12.0),
                            );
                            ui.separator();
                            egui::ScrollArea::vertical()
                                .id_salt("sai2_import_diag_scroll")
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    ui.set_max_width(420.0);
                                    for line in &vm.last_sai2_import_diagnostics {
                                        ui.label(RichText::new(line).size(11.0));
                                    }
                                });
                        },
                    )
                    .response
                    .on_hover_text(vm.last_sai2_import_diagnostics.join("\n"));
                }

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
            apply_ghost_style(ui.style_mut(), p);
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
                let gamut_badge = match vm.document_gamut {
                    ColorGamut::Srgb => "sRGB",
                    ColorGamut::DisplayP3 => "P3",
                    ColorGamut::AdobeRgb => "AdobeRGB",
                    ColorGamut::Rec2020 => "Rec.2020",
                };
                let proof_txt = if vm.soft_proof.profile != SoftProofProfile::Off {
                    if vm.soft_proof.gamut_warning {
                        format!("{gamut_badge} · CMYK⚠")
                    } else {
                        format!("{gamut_badge} · CMYK")
                    }
                } else if vm.soft_proof.gamut_warning {
                    format!("{gamut_badge} · ⚠")
                } else {
                    gamut_badge.to_owned()
                };
                let proof_col = if vm.soft_proof.profile != SoftProofProfile::Off
                    || vm.soft_proof.gamut_warning
                {
                    p.accent
                } else {
                    p.text_muted
                };
                if ui
                    .add(
                        StudioButton::new(
                            p,
                            ButtonVariant::Ghost,
                            ButtonSize::Compact,
                            RichText::new(proof_txt)
                                .monospace()
                                .size(10.5)
                                .color(proof_col),
                        )
                        .selected(vm.soft_proof.profile != SoftProofProfile::Off),
                    )
                    .on_hover_text(loc.pick(
                        "点击开关 CMYK 软打样（完整配置请见 视图 → 色彩管理与校样）",
                        "Click to toggle CMYK Soft Proofing (View -> Color Management)",
                    ))
                    .clicked()
                {
                    actions.push(StudioAction::ToggleSoftProof);
                }
                let coord_txt = match vm.cursor_doc_pos {
                    Some([dx, dy]) => format!("({dx:.0}, {dy:.0})"),
                    None => "(--, --)".to_owned(),
                };
                ui.label(
                    RichText::new(format!(
                        "{}×{} ({:.0} DPI) · {coord_txt} · {} ({}) · {} {}",
                        vm.canvas_width,
                        vm.canvas_height,
                        vm.canvas_dpi,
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
    state: &UiRuntimeState,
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
                        let indicator = Rect::from_min_size(
                            Pos2::new(rect.min.x + 1.0, rect.center().y - 8.0),
                            Vec2::new(3.0, 16.0),
                        );
                        ui.painter()
                            .rect_filled(indicator, CornerRadius::same(2), p.accent);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(7), p.control_hover);
                    }
                    paint_brush_icon(
                        ui.painter(),
                        rect,
                        vm.tool_icon_id(tool),
                        &state.custom_brush_icon_textures,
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
            .circle_stroke(bg_c, 7.0, Stroke::new(1.0, p.border_subtle));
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

fn render_brush_package_actions(
    ui: &mut Ui,
    loc: Locale,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if ui
            .button(RichText::new(loc.pick("存为预设", "Save Preset")).size(10.0))
            .clicked()
        {
            actions.push(StudioAction::SaveCustomBrushPreset);
        }
        if ui
            .button(RichText::new(loc.pick("笔刷市场…", "Marketplace…")).size(10.0))
            .on_hover_text(loc.pick(
                "浏览开源笔刷市场，原生预览、画布试画并一键安装",
                "Browse the open-source brush marketplace with native previews",
            ))
            .clicked()
        {
            state.brush_marketplace_open = true;
            if state.brush_marketplace_entries.is_empty() {
                state.brush_marketplace_entries = curated_marketplace_catalog().entries;
            }
            if !state.brush_marketplace_loading && state.brush_marketplace_rx.is_none() {
                let (tx, rx) = std::sync::mpsc::channel();
                state.brush_marketplace_loading = true;
                state.brush_marketplace_rx = Some(rx);
                std::thread::spawn(move || {
                    let _ = tx.send(fetch_marketplace_catalog(None, None));
                });
            }
        }
        if ui
            .button(RichText::new(loc.pick("导入笔刷…", "Import Brush…")).size(10.0))
            .on_hover_text(loc.pick(
                "支持 .saierbrush / .saierbrushes / Photoshop .abr / SAI2 .ini / 位图笔尖",
                "Supports .saierbrush / .saierbrushes / Photoshop .abr / SAI2 .ini / bitmap tips",
            ))
            .clicked()
        {
            if let Some(path) = pick_open_file(
                loc.pick(
                    "导入笔刷 (.saierbrush / .saierbrushes / .abr / .ini)",
                    "Import Brush (.saierbrush / .saierbrushes / .abr / .ini)",
                ),
                &["saierbrush", "saierbrushes", "abr", "ini", "bmp", "png"],
            ) {
                actions.push(StudioAction::ImportBrushPackageFromPath(
                    path.to_string_lossy().into_owned(),
                ));
            }
        }
        if ui
            .button(RichText::new(loc.pick("SAI2 目录…", "SAI2 Folder…")).size(10.0))
            .on_hover_text(loc.pick(
                "导入 SAI2 blotmap / elemap / papertex / brushf 资源文件夹",
                "Import SAI2 blotmap / elemap / papertex / brushf folder",
            ))
            .clicked()
        {
            if let Some(dir) = pick_folder(loc.pick(
                "选择 SAI2 或笔刷资产目录",
                "Select SAI2 or Brush Asset Folder",
            )) {
                actions.push(StudioAction::ImportBrushPackageFromPath(
                    dir.to_string_lossy().into_owned(),
                ));
            }
        }
        if ui
            .button(RichText::new(loc.pick("导出…", "Export…")).size(10.0))
            .clicked()
        {
            if let Some(path) = pick_save_file(
                loc.pick("导出笔刷包", "Export Brush Package"),
                "brush.saierbrush",
                &["saierbrush"],
            ) {
                actions.push(StudioAction::ExportBrushPackageToPath(
                    path.to_string_lossy().into_owned(),
                ));
            }
        }
    });
}

fn render_paper_texture_controls(
    ui: &mut Ui,
    p: &ThemePalette,
    loc: Locale,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let tex_cell_w = ((ui.available_width() - 6.0) * 0.5).max(84.0);
    egui::Grid::new(ui.scope_id().with("brush_texture_grid"))
        .num_columns(2)
        .spacing(Vec2::new(6.0, 5.0))
        .show(ui, |ui| {
            for (idx, &tex) in BrushTextureKind::ALL.iter().enumerate() {
                let active = vm.active_custom_texture_id.is_none() && vm.brush_texture == tex;
                let btn = pill_button(
                    RichText::new(i18n::texture_label(loc, tex))
                        .size(10.5)
                        .color(if active { p.accent } else { p.text_primary }),
                    p,
                    active,
                )
                .min_size(Vec2::new(tex_cell_w, 22.0));
                if ui.add(btn).clicked() {
                    actions.push(StudioAction::SetBrushTexture(tex));
                }
                if idx % 2 == 1 {
                    ui.end_row();
                }
            }
            if BrushTextureKind::ALL.len() % 2 == 1 {
                ui.end_row();
            }
        });

    if !vm.custom_textures.is_empty() {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(loc.pick("已导入纸纹 (SAI2)", "Imported Textures"))
                    .size(10.0)
                    .color(p.text_muted),
            );
            if vm.active_custom_texture_id.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(RichText::new(loc.pick("清除", "Clear")).size(9.5))
                        .clicked()
                    {
                        actions.push(StudioAction::SelectCustomBrushTexture(None));
                    }
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            for tex in &vm.custom_textures {
                let active = vm.active_custom_texture_id.as_deref() == Some(tex.id.as_str());
                let btn = pill_button(
                    RichText::new(&tex.name).size(10.0).color(if active {
                        p.accent
                    } else {
                        p.text_primary
                    }),
                    p,
                    active,
                );
                if ui.add(btn).clicked() {
                    actions.push(StudioAction::SelectCustomBrushTexture(Some(tex.id.clone())));
                }
            }
        });
    }

    if vm.brush_texture != BrushTextureKind::None || vm.active_custom_texture_id.is_some() {
        ui.add_space(4.0);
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
}

fn render_custom_preset_editors(
    ui: &mut Ui,
    loc: Locale,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
    inner_w: f32,
) {
    if let Some(active_id) = &vm.active_custom_preset_id {
        if state.rename_preset_target.as_deref() != Some(active_id.as_str()) {
            if let Some(found) = vm.custom_presets.iter().find(|p| p.id == *active_id) {
                state.rename_preset_buf = found.name.clone();
                state.rename_preset_target = Some(active_id.clone());
            }
        }
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.rename_preset_buf)
                    .desired_width((inner_w - 64.0).max(80.0))
                    .hint_text(loc.pick("重命名预设", "Rename preset")),
            );
            if ui
                .button(RichText::new(loc.pick("改名", "Rename")).size(10.0))
                .clicked()
            {
                actions.push(StudioAction::RenameCustomBrushPreset {
                    id: active_id.clone(),
                    name: state.rename_preset_buf.clone(),
                });
            }
        });
    }

    if let Some(group_edit_id) = state.brush_group_edit_id.clone() {
        if vm.custom_presets.iter().any(|p| p.id == group_edit_id) {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.brush_group_edit_buf)
                        .desired_width((inner_w - 96.0).max(68.0))
                        .hint_text(loc.pick("分组名 (留空取消分组)", "Group name")),
                );
                if ui
                    .button(RichText::new(loc.pick("设分组", "Group")).size(10.0))
                    .clicked()
                {
                    let val = state.brush_group_edit_buf.trim().to_owned();
                    actions.push(StudioAction::SetCustomBrushPresetGroup {
                        id: group_edit_id,
                        group: (!val.is_empty()).then_some(val),
                    });
                    state.brush_group_edit_id = None;
                }
                if ui.button(RichText::new("×").size(10.0)).clicked() {
                    state.brush_group_edit_id = None;
                }
            });
        } else {
            state.brush_group_edit_id = None;
        }
    }
}

fn paint_brush_more_dots(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let dx = 4.0;
    for off in [-dx, 0.0, dx] {
        painter.circle_filled(Pos2::new(c.x + off, c.y), 1.35, color);
    }
}

fn render_brush_properties_section(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let inner_w = ui.available_width();
    let ppp = ui.ctx().pixels_per_point();
    sync_brush_shelf_tab(vm, state);

    // Zone A: Compact active brush header (icon + active preset/tool title + quick actions + overflow menu)
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
        let (icon_rect, icon_resp) =
            ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
        ui.painter().rect_filled(
            icon_rect,
            CornerRadius::same(6),
            if state.brush_icon_picker_open {
                p.accent_fill
            } else {
                p.control_bg
            },
        );
        ui.painter().rect_stroke(
            icon_rect,
            CornerRadius::same(6),
            stroke_control(p, state.brush_icon_picker_open, icon_resp.hovered(), ppp),
            egui::StrokeKind::Inside,
        );
        paint_brush_icon(
            ui.painter(),
            icon_rect,
            &vm.active_brush_icon,
            &state.custom_brush_icon_textures,
            if state.brush_icon_picker_open {
                p.accent
            } else {
                p.text_primary
            },
            1.45,
        );
        if icon_resp
            .on_hover_text(loc.pick("自定义 / 切换笔刷图标", "Customize / Switch Brush Icon"))
            .clicked()
        {
            state.brush_icon_picker_open = !state.brush_icon_picker_open;
        }

        let tool_name = i18n::tool_label(loc, vm.tool);
        let (active_title, active_tooltip) = if let Some(cid) = vm.active_custom_preset_id.as_deref()
        {
            if let Some(custom) = vm.custom_presets.iter().find(|item| item.id == cid) {
                (
                    custom.name.clone(),
                    format!("{tool_name} · {}", custom.name),
                )
            } else {
                (tool_name.to_owned(), tool_name.to_owned())
            }
        } else if let Some(entry) = vm
            .active_builtin_preset_id
            .as_deref()
            .and_then(find_builtin_brush_entry)
        {
            let name = loc.pick(entry.zh, entry.en);
            (
                name.to_owned(),
                format!("{tool_name} · {name} · {}", loc.pick(entry.trait_zh, entry.trait_en)),
            )
        } else {
            (tool_name.to_owned(), tool_name.to_owned())
        };

        let shortcut = vm.tool_shortcut(vm.tool);
        let reserved_right = if shortcut.is_empty() { 118.0 } else { 134.0 };
        let title_max_w = (inner_w - 28.0 - reserved_right).max(40.0);
        let mut title_job = egui::text::LayoutJob::simple_singleline(
            active_title,
            egui::FontId::proportional(11.5),
            p.text_primary,
        );
        title_job.wrap = egui::text::TextWrapping::truncate_at_width(title_max_w);
        let title_galley = ui.painter().layout_job(title_job);
        let (title_rect, title_resp) =
            ui.allocate_exact_size(Vec2::new(title_galley.size().x, 22.0), egui::Sense::hover());
        ui.painter().galley(
            Pos2::new(
                title_rect.min.x,
                title_rect.center().y - title_galley.size().y * 0.5,
            ),
            title_galley,
            p.text_primary,
        );
        title_resp.on_hover_text(active_tooltip);

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(3.0, 2.0);
            if !shortcut.is_empty() {
                ui.label(RichText::new(shortcut).size(10.0).color(p.accent));
            }

            let more_popup_id = ui.scope_id().with("brush_panel_more_menu");
            let more_open = egui::Popup::is_id_open(ui.ctx(), more_popup_id);
            let (more_rect, more_resp) =
                ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::click());
            ui.painter().rect_filled(
                more_rect,
                CornerRadius::same(5),
                if more_open {
                    p.accent_fill
                } else if more_resp.hovered() {
                    p.control_hover
                } else {
                    p.control_bg
                },
            );
            ui.painter().rect_stroke(
                more_rect,
                CornerRadius::same(5),
                stroke_control(p, more_open, more_resp.hovered(), ppp),
                egui::StrokeKind::Inside,
            );
            paint_brush_more_dots(
                ui.painter(),
                more_rect,
                if more_open { p.accent } else { p.text_primary },
            );
            let more_resp = more_resp.on_hover_text(loc.pick(
                "预设导入 / 导出与更多操作",
                "Import / Export presets & more actions",
            ));
            egui::Popup::menu(&more_resp)
                .id(more_popup_id)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_min_width(156.0);
                    if ui
                        .button(RichText::new(loc.pick("存为自定义预设", "Save as Preset")).size(11.0))
                        .clicked()
                    {
                        actions.push(StudioAction::SaveCustomBrushPreset);
                        if vm.brush_shelf_tabs.iter().any(|t| t.id == BRUSH_SHELF_TAB_CUSTOM) {
                            state.active_brush_shelf_tab = BRUSH_SHELF_TAB_CUSTOM.to_owned();
                        }
                        ui.close();
                    }
                    if ui
                        .button(
                            RichText::new(loc.pick("恢复默认笔刷标签页", "Reset Default Tabs"))
                                .size(11.0),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::ResetAllBrushShelfTabs);
                        ui.close();
                    }
                    if ui
                        .button(RichText::new(loc.pick("导入笔刷…", "Import Brush…")).size(11.0))
                        .on_hover_text(loc.pick(
                            "支持 .saierbrush / .saierbrushes / Photoshop .abr / SAI2 .ini / 位图笔尖",
                            "Supports .saierbrush / .saierbrushes / Photoshop .abr / SAI2 .ini / bitmap tips",
                        ))
                        .clicked()
                    {
                        if let Some(path) = pick_open_file(
                            loc.pick(
                                "导入笔刷 (.saierbrush / .saierbrushes / .abr / .ini)",
                                "Import Brush (.saierbrush / .saierbrushes / .abr / .ini)",
                            ),
                            &["saierbrush", "saierbrushes", "abr", "ini", "bmp", "png"],
                        ) {
                            actions.push(StudioAction::ImportBrushPackageFromPath(
                                path.to_string_lossy().into_owned(),
                            ));
                            if vm.brush_shelf_tabs.iter().any(|t| t.id == BRUSH_SHELF_TAB_CUSTOM) {
                                state.active_brush_shelf_tab = BRUSH_SHELF_TAB_CUSTOM.to_owned();
                            }
                        }
                        ui.close();
                    }
                    if ui
                        .button(RichText::new(loc.pick("导入 SAI2 目录…", "Import SAI2 Folder…")).size(11.0))
                        .on_hover_text(loc.pick(
                            "导入 SAI2 blotmap / elemap / papertex / brushf 资源文件夹",
                            "Import SAI2 blotmap / elemap / papertex / brushf folder",
                        ))
                        .clicked()
                    {
                        if let Some(dir) = pick_folder(loc.pick(
                            "选择 SAI2 或笔刷资产目录",
                            "Select SAI2 or Brush Asset Folder",
                        )) {
                            actions.push(StudioAction::ImportBrushPackageFromPath(
                                dir.to_string_lossy().into_owned(),
                            ));
                            if vm.brush_shelf_tabs.iter().any(|t| t.id == BRUSH_SHELF_TAB_CUSTOM) {
                                state.active_brush_shelf_tab = BRUSH_SHELF_TAB_CUSTOM.to_owned();
                            }
                        }
                        ui.close();
                    }
                    if ui
                        .button(RichText::new(loc.pick("导出笔刷包…", "Export Brush…")).size(11.0))
                        .clicked()
                    {
                        if let Some(path) = pick_save_file(
                            loc.pick("导出笔刷包", "Export Brush Package"),
                            "brush.saierbrush",
                            &["saierbrush"],
                        ) {
                            actions.push(StudioAction::ExportBrushPackageToPath(
                                path.to_string_lossy().into_owned(),
                            ));
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .button(
                            RichText::new(loc.pick("重置笔刷默认参数", "Reset Brush Defaults"))
                                .size(11.0),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::ResetActiveBrushToDefault);
                        ui.close();
                    }
                });

            if icon_pill_button(
                ui,
                Vec2::splat(22.0),
                IconKind::Plus,
                false,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("存为自定义预设", "Save as custom preset"),
            )
            .clicked()
            {
                actions.push(StudioAction::SaveCustomBrushPreset);
                if vm.brush_shelf_tabs.iter().any(|t| t.id == BRUSH_SHELF_TAB_CUSTOM) {
                    state.active_brush_shelf_tab = BRUSH_SHELF_TAB_CUSTOM.to_owned();
                }
            }

            if icon_pill_button(
                ui,
                Vec2::splat(22.0),
                IconKind::RotateReset,
                false,
                p.text_primary,
                p.control_hover,
                p.accent_fill,
                p.accent,
                loc.pick("重置笔刷默认参数", "Reset brush to defaults"),
            )
            .clicked()
            {
                actions.push(StudioAction::ResetActiveBrushToDefault);
            }

            let compact_label = if vm.sai2_compact_brush_panel {
                loc.pick("精简", "Compact")
            } else {
                loc.pick("完整", "Full")
            };
            if ui
                .add(pill_button(
                    RichText::new(compact_label)
                        .size(9.5)
                        .color(if vm.sai2_compact_brush_panel {
                            p.accent
                        } else {
                            p.text_muted
                        }),
                    p,
                    vm.sai2_compact_brush_panel,
                ))
                .on_hover_text(loc.pick(
                    "切换 SAI2 精简参数面板与完整参数面板",
                    "Toggle between SAI2 compact panel and full brush panel",
                ))
                .clicked()
            {
                actions.push(StudioAction::SetSai2CompactBrushPanel(
                    !vm.sai2_compact_brush_panel,
                ));
            }
        });
    });

    if state.brush_icon_picker_open {
        ui.add_space(4.0);
        well_frame(p, 6).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(loc.pick("笔刷图标库", "Brush Icon Picker"))
                        .strong()
                        .size(10.5)
                        .color(p.accent),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(RichText::new(loc.pick("还原", "Reset")).size(10.0))
                        .clicked()
                    {
                        actions.push(StudioAction::ResetActiveBrushIcon);
                    }
                });
            });
            ui.add_space(3.0);
            egui::Grid::new("brush_icon_grid")
                .num_columns(8)
                .spacing([3.0, 3.0])
                .show(ui, |ui| {
                    for (idx, preset) in BRUSH_ICON_PRESETS.iter().enumerate() {
                        let selected = vm.active_brush_icon == preset.id;
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::click());
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(5),
                            if selected {
                                p.accent_fill
                            } else if resp.hovered() {
                                p.control_hover
                            } else {
                                p.control_bg
                            },
                        );
                        if selected {
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(5),
                                Stroke::new(1.0, p.accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                        paint_icon(
                            ui.painter(),
                            r,
                            preset.kind,
                            if selected { p.accent } else { p.text_primary },
                            1.35,
                        );
                        let tip = loc.pick(preset.label_zh, preset.label_en);
                        if resp.on_hover_text(tip).clicked() {
                            actions.push(StudioAction::SetActiveBrushIcon(preset.id.to_owned()));
                        }
                        if idx % 8 == 7 {
                            ui.end_row();
                        }
                    }
                });

            if !vm.custom_icon_ids.is_empty() {
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(3.0);
                    for cid in &vm.custom_icon_ids {
                        let selected = vm.active_brush_icon == *cid;
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(5),
                            if selected {
                                p.accent_fill
                            } else {
                                p.control_bg
                            },
                        );
                        if selected {
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(5),
                                Stroke::new(1.0, p.accent),
                                egui::StrokeKind::Inside,
                            );
                        }
                        paint_brush_icon(
                            ui.painter(),
                            r,
                            cid,
                            &state.custom_brush_icon_textures,
                            p.text_primary,
                            1.4,
                        );
                        if resp.on_hover_text(cid).clicked() {
                            actions.push(StudioAction::SetActiveBrushIcon(cid.clone()));
                        }
                    }
                });
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(loc.pick("字标", "Glyph")).size(10.0));
                ui.add(
                    egui::TextEdit::singleline(&mut state.custom_icon_glyph_input)
                        .desired_width(48.0)
                        .hint_text("G / 笔"),
                );
                if ui
                    .button(RichText::new(loc.pick("应用", "Apply")).size(10.0))
                    .clicked()
                {
                    let g = state.custom_icon_glyph_input.trim();
                    if !g.is_empty() {
                        actions.push(StudioAction::SetActiveBrushIcon(format!("glyph:{g}")));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("PNG").size(10.0));
                ui.add(
                    egui::TextEdit::singleline(&mut state.custom_icon_path_input)
                        .desired_width((inner_w - 92.0).max(68.0))
                        .hint_text("/path/icon.png"),
                );
                if ui
                    .button(RichText::new(loc.pick("载入", "Load")).size(10.0))
                    .clicked()
                {
                    actions.push(StudioAction::LoadCustomBrushIconFromPath(
                        state.custom_icon_path_input.clone(),
                    ));
                }
            });
        });
    }
    ui.add_space(4.0);

    if vm.tool == ActiveTool::LassoFill {
        let mut feather = vm.lasso_fill_feather_px;
        slider_row(
            ui,
            p,
            loc.pick("羽化", "Feather"),
            &format!("{feather:.0} px"),
            &mut feather,
            0.0..=32.0,
            |value| actions.push(StudioAction::SetLassoFillFeather(value.round())),
        );
    }

    // Zone B1: Single-row 8-icon core engine quick strip (zero orphan cells, no text duplication)
    render_core_engine_icon_strip(ui, p, loc, vm, state, actions, inner_w);

    ui.add_space(4.0);

    // Zone B2: Tabbed brush shelf (Classic / Sketch / Water / Paint / FX / Custom)
    render_brush_shelf(ui, p, loc, vm, state, actions, inner_w);

    ui.add_space(6.0);

    // Zone C: Refined single-row 8-preset progressive brush size strip
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(loc.pick("笔刷尺寸预设", "Quick Sizes"))
                .size(10.5)
                .color(p.text_muted),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{:.0} px", vm.brush_radius * 2.0))
                    .monospace()
                    .size(10.0)
                    .color(p.text_muted),
            );
        });
    });
    const QUICK_BRUSH_SIZES: &[(f32, f32)] = &[
        (2.0, 1.6),
        (4.0, 2.3),
        (8.0, 3.1),
        (14.0, 4.0),
        (24.0, 5.0),
        (40.0, 6.2),
        (72.0, 7.5),
        (128.0, 8.8),
    ];
    let size_gap = 3.0;
    let cell_w = ((inner_w - size_gap * 7.0) / 8.0).floor().clamp(20.0, 34.0);
    let cell_h = 24.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(size_gap);
        for &(px_diam, dot_r) in QUICK_BRUSH_SIZES {
            let tol = (px_diam * 0.12).max(0.75);
            let active = (vm.brush_radius * 2.0 - px_diam).abs() <= tol;
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(cell_w, cell_h), egui::Sense::click());
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(5),
                if active {
                    p.accent_fill
                } else if resp.hovered() {
                    p.control_hover
                } else {
                    p.control_bg
                },
            );
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(5),
                stroke_control(p, active, resp.hovered(), ppp),
                egui::StrokeKind::Inside,
            );
            ui.painter().circle_filled(
                rect.center(),
                dot_r.min(cell_h * 0.38),
                if active { p.accent } else { p.text_primary },
            );
            if resp.on_hover_text(format!("{px_diam:.0} px")).clicked() {
                actions.push(StudioAction::SetRadius(px_diam * 0.5));
            }
        }
    });

    ui.add_space(4.0);

    ui.spacing_mut().slider_width = (inner_w - 6.0).max(120.0);

    let mut diameter = vm.brush_radius * 2.0;
    slider_row(
        ui,
        p,
        loc.pick("直径", "Size"),
        &format!("{diameter:.0} px"),
        &mut diameter,
        1.0..=512.0,
        |v| actions.push(StudioAction::SetRadius(v * 0.5)),
    );

    let mut opacity = vm.brush_opacity;
    slider_row(
        ui,
        p,
        loc.pick("不透明度", "Opacity"),
        &format!("{:.0}%", opacity * 100.0),
        &mut opacity,
        0.01..=1.0,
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
    if modern_slider(ui, p, &mut lvl, 0.0..=22.0, Some(1.0)) {
        actions.push(StudioAction::SetStabilizerLevel(lvl.round() as u8));
    }

    ui.add_space(4.0);
    if vm.sai2_compact_brush_panel {
        let mut min_sz = vm.brush_min_size;
        slider_row(
            ui,
            p,
            loc.pick("最小直径", "Min Size"),
            &format!("{:.0}%", min_sz * 100.0),
            &mut min_sz,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetBrushMinSize(v)),
        );
        let mut min_den = vm.brush_min_density;
        slider_row(
            ui,
            p,
            loc.pick("最小浓度", "Min Density"),
            &format!("{:.0}%", min_den * 100.0),
            &mut min_den,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetBrushMinDensity(v)),
        );
        egui::CollapsingHeader::new(
            RichText::new(loc.pick("笔尖形状", "Brush Tip"))
                .size(10.5)
                .color(p.text_muted),
        )
        .icon(chevron_collapsing_icon)
        .id_salt("brush_compact_tip_section")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (id, zh, en) in [
                    ("round-hard", "圆头", "Round"),
                    ("bristle", "鬃毛", "Bristle"),
                    ("flat_bristle", "扁平鬃毛", "Flat Bristle"),
                    ("speckle", "星散斑点", "Speckle"),
                    ("charcoal_rough", "粗糙炭笔", "Charcoal Rough"),
                ] {
                    let active = vm.active_tip_id == id;
                    if ui
                        .selectable_label(active, RichText::new(loc.pick(zh, en)).size(10.0))
                        .clicked()
                    {
                        actions.push(StudioAction::SelectBuiltinBrushTip(id.to_owned()));
                    }
                }
            });
        });
    } else {
        egui::CollapsingHeader::new(
            RichText::new(loc.pick("压感与笔尖", "Pressure & Tip"))
                .size(11.0)
                .color(p.text_muted),
        )
        .icon(chevron_collapsing_icon)
        .id_salt("brush_pressure_tip_section")
        .default_open(false)
        .show(ui, |ui| {
            let mut min_sz = vm.brush_min_size;
            slider_row(
                ui,
                p,
                loc.pick("最小直径", "Min Size"),
                &format!("{:.0}%", min_sz * 100.0),
                &mut min_sz,
                0.0..=1.0,
                |v| actions.push(StudioAction::SetBrushMinSize(v)),
            );

            let mut min_den = vm.brush_min_density;
            slider_row(
                ui,
                p,
                loc.pick("最小浓度", "Min Density"),
                &format!("{:.0}%", min_den * 100.0),
                &mut min_den,
                0.0..=1.0,
                |v| actions.push(StudioAction::SetBrushMinDensity(v)),
            );

            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(loc.pick("笔尖形状", "Tip"))
                        .size(10.5)
                        .color(p.text_muted),
                );
                for (id, zh, en) in [
                    ("round-hard", "圆头", "Round"),
                    ("bristle", "鬃毛", "Bristle"),
                    ("flat_bristle", "扁平鬃毛", "Flat Bristle"),
                    ("speckle", "星散斑点", "Speckle"),
                    ("charcoal_rough", "粗糙炭笔", "Charcoal Rough"),
                ] {
                    let active = vm.active_tip_id == id;
                    if ui
                        .selectable_label(active, RichText::new(loc.pick(zh, en)).size(10.0))
                        .clicked()
                    {
                        actions.push(StudioAction::SelectBuiltinBrushTip(id.to_owned()));
                    }
                }
            });
        });
    }

    if vm.tool == ActiveTool::Liquify {
        ui.add_space(4.0);
        ui.separator();
        ui.label(
            RichText::new(loc.pick("液化变形模式", "Liquify Mode"))
                .size(11.0)
                .color(p.accent),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for (mode, zh, en) in [
                (LiquifyMode::Push, "推涂", "Push"),
                (LiquifyMode::Bloat, "膨胀", "Bloat"),
                (LiquifyMode::Pinch, "捏缩", "Pinch"),
                (LiquifyMode::TwirlCw, "顺旋", "Twirl CW"),
                (LiquifyMode::TwirlCcw, "逆旋", "Twirl CCW"),
            ] {
                if ui
                    .selectable_label(vm.liquify_mode == mode, loc.pick(zh, en))
                    .clicked()
                {
                    actions.push(StudioAction::SetLiquifyMode(mode));
                }
            }
        });
        let mut strength = vm.liquify_strength;
        slider_row(
            ui,
            p,
            loc.pick("液化力度", "Strength"),
            &format!("{:.0}%", strength * 100.0),
            &mut strength,
            0.05..=1.0,
            |v| actions.push(StudioAction::SetLiquifyStrength(v)),
        );
    }

    if matches!(
        vm.tool,
        ActiveTool::Pen
            | ActiveTool::Pencil
            | ActiveTool::Marker
            | ActiveTool::Watercolor
            | ActiveTool::Airbrush
            | ActiveTool::Smudge
    ) {
        ui.add_space(4.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(loc.pick("水彩混色", "Wet Mixing"))
                    .size(11.0)
                    .color(p.accent),
            );
            if !vm.sai2_compact_brush_panel {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.selectable_value(&mut state.wet_mix_pro, true, loc.pick("专业", "Pro"));
                    ui.selectable_value(&mut state.wet_mix_pro, false, loc.pick("极简", "Simple"));
                });
            }
        });
        if vm.tool != ActiveTool::Smudge {
            let mut blending = vm.brush_blending;
            slider_row(
                ui,
                p,
                loc.pick("混色", "Blending"),
                &format!("{:.0}%", blending * 100.0),
                &mut blending,
                0.0..=1.0,
                |v| actions.push(StudioAction::SetBrushBlending(v)),
            );
            let mut dilution = vm.watercolor_dilution;
            slider_row(
                ui,
                p,
                loc.pick("水分", "Dilution"),
                &format!("{:.0}%", dilution * 100.0),
                &mut dilution,
                0.0..=1.0,
                |v| actions.push(StudioAction::SetWatercolorDilution(v)),
            );
        }
        let mut persist = vm.watercolor_persistence;
        slider_row(
            ui,
            p,
            loc.pick("色延伸", "Persistence"),
            &format!("{:.0}%", persist * 100.0),
            &mut persist,
            0.0..=0.98,
            |v| actions.push(StudioAction::SetWatercolorPersistence(v)),
        );

        if vm.brush_pigment_mix > 1e-4 {
            state.last_optical_pigment_mix = vm.brush_pigment_mix.clamp(0.15, 1.0);
        }
        let is_optical = vm.brush_pigment_mix > 1e-4;
        let is_srgb = !is_optical && vm.brush_color_mix_space == ColorMixSpace::Srgb;
        let is_linear = !is_optical && vm.brush_color_mix_space == ColorMixSpace::Linear;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(loc.pick("混色模式", "Mix Mode"))
                    .size(10.5)
                    .color(p.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .selectable_label(is_optical, loc.pick("光学 KM", "Optical"))
                    .on_hover_text(loc.pick(
                        "6 波段光谱减色混色（蓝+黄 → 绿）",
                        "6-band Kubelka-Munk optical pigment mix (blue + yellow -> green)",
                    ))
                    .clicked()
                    && !is_optical
                {
                    actions.push(StudioAction::SetBrushPigmentMix(
                        state.last_optical_pigment_mix.clamp(0.15, 1.0),
                    ));
                }
                if ui
                    .selectable_label(is_linear, loc.pick("线性 RGB", "Linear"))
                    .on_hover_text(loc.pick(
                        "物理线性光 RGB 插值（不偏绿、过渡通透）",
                        "Physically linear-light RGB mixing (neutral, clean gradients)",
                    ))
                    .clicked()
                    && !is_linear
                {
                    actions.push(StudioAction::SetBrushPigmentMix(0.0));
                    actions.push(StudioAction::SetBrushColorMixSpace(ColorMixSpace::Linear));
                }
                if ui
                    .selectable_label(is_srgb, loc.pick("SAI2 经典", "SAI2 sRGB"))
                    .on_hover_text(loc.pick(
                        "sRGB gamma 空间混色，匹配 PaintTool SAI2（蓝+黄 → 柔和灰）",
                        "Gamma-encoded sRGB mixing matching PaintTool SAI2 (blue + yellow -> soft neutral)",
                    ))
                    .clicked()
                    && !is_srgb
                {
                    actions.push(StudioAction::SetBrushPigmentMix(0.0));
                    actions.push(StudioAction::SetBrushColorMixSpace(ColorMixSpace::Srgb));
                }
            });
        });
        if is_optical {
            let mut pigment_mix = vm.brush_pigment_mix;
            slider_row(
                ui,
                p,
                loc.pick("光学强度", "Optical Mix"),
                &format!("{:.0}%", pigment_mix * 100.0),
                &mut pigment_mix,
                0.0..=1.0,
                |v| {
                    if v > 1e-4 {
                        state.last_optical_pigment_mix = v.clamp(0.15, 1.0);
                    }
                    actions.push(StudioAction::SetBrushPigmentMix(v));
                },
            );
        }

        if vm.sai2_compact_brush_panel {
            let mut keep_op = vm.brush_keep_opacity;
            if toggle_switch(
                ui,
                p,
                &mut keep_op,
                RichText::new(loc.pick("保持不透明度 (Keep Opacity)", "Keep Opacity")).size(10.5),
            )
            .changed()
            {
                actions.push(StudioAction::SetBrushKeepOpacity(keep_op));
            }
        }

        let mut render_advanced_media = |ui: &mut Ui| {
            if vm.can_adjust_pressure_mix {
                let mut mix = vm.brush_pressure_mix;
                if state.wet_mix_pro {
                    for (label, value) in [
                        (
                            loc.pick("压感 → 上色量", "Pressure → Paint"),
                            &mut mix.color_load,
                        ),
                        (
                            loc.pick("压感 → 混色", "Pressure → Blending"),
                            &mut mix.blending,
                        ),
                        (
                            loc.pick("压感 → 水分", "Pressure → Dilution"),
                            &mut mix.dilution,
                        ),
                    ] {
                        slider_row(
                            ui,
                            p,
                            label,
                            &format!("{:.0}%", *value * 100.0),
                            value,
                            0.0..=1.0,
                            |_| {},
                        );
                    }
                    if mix != vm.brush_pressure_mix {
                        actions.push(StudioAction::SetBrushPressureMix(mix));
                    }
                } else {
                    let (mut strength, custom) = mix.summary();
                    let label = if custom {
                        loc.pick("轻压混色 · 自定义", "Pressure Mix · Custom")
                    } else {
                        loc.pick("轻压混色", "Pressure Mix")
                    };
                    slider_row(
                        ui,
                        p,
                        label,
                        &format!("{:.0}%", strength * 100.0),
                        &mut strength,
                        0.0..=1.0,
                        |v| {
                            actions.push(StudioAction::SetBrushPressureMix(
                                BrushPressureMix::simple(v),
                            ))
                        },
                    );
                }
            }
            if state.wet_mix_pro {
                let mut keep_op = vm.brush_keep_opacity;
                if toggle_switch(
                    ui,
                    p,
                    &mut keep_op,
                    RichText::new(loc.pick("保持不透明度 (Keep Opacity)", "Keep Opacity"))
                        .size(10.5),
                )
                .changed()
                {
                    actions.push(StudioAction::SetBrushKeepOpacity(keep_op));
                }
                let mut sample_all = vm.smudge_sample_all_layers;
                if toggle_switch(
                    ui,
                    p,
                    &mut sample_all,
                    RichText::new(loc.pick("混合下层颜色", "Sample All Visible Layers")).size(10.5),
                )
                .changed()
                {
                    actions.push(StudioAction::SetSmudgeSampleAllLayers(sample_all));
                }
                if vm.tool == ActiveTool::Watercolor {
                    let mut wet = vm.watercolor_wet_edge;
                    slider_row(
                        ui,
                        p,
                        loc.pick("水彩湿边", "Wet Edge"),
                        &format!("{:.0}%", wet * 100.0),
                        &mut wet,
                        0.0..=1.0,
                        |v| actions.push(StudioAction::SetWatercolorWetEdge(v)),
                    );
                }
                if vm.brush_pigment_mix > 1e-4 {
                    let mut lum_preserve = vm.brush_pigment_luminance_preserve;
                    slider_row(
                        ui,
                        p,
                        loc.pick("光学亮度保持", "Pigment Luminance"),
                        &format!("{:.0}%", lum_preserve * 100.0),
                        &mut lum_preserve,
                        0.0..=1.0,
                        |v| actions.push(StudioAction::SetBrushPigmentLuminancePreserve(v)),
                    );
                }
                egui::CollapsingHeader::new(
                    RichText::new(loc.pick("水彩物理 (纸面扩散)", "Watercolor Physics"))
                        .size(10.5)
                        .color(p.accent),
                )
                .icon(chevron_collapsing_icon)
                .default_open(
                    vm.tool == ActiveTool::Watercolor
                        || vm.brush_water_amount > 1e-4
                        || vm.brush_water_diffusion > 1e-4
                        || vm.brush_granulation > 1e-4
                        || vm.brush_backrun_strength > 1e-4,
                )
                .show(ui, |ui| {
                    let mut water_amount = vm.brush_water_amount;
                    slider_row(
                        ui,
                        p,
                        loc.pick("含水量", "Water Amount"),
                        &format!("{:.0}%", water_amount * 100.0),
                        &mut water_amount,
                        0.0..=1.0,
                        |v| actions.push(StudioAction::SetBrushWaterAmount(v)),
                    );
                    let mut water_diffusion = vm.brush_water_diffusion;
                    slider_row(
                        ui,
                        p,
                        loc.pick("纸面扩散", "Water Diffusion"),
                        &format!("{:.0}%", water_diffusion * 100.0),
                        &mut water_diffusion,
                        0.0..=1.0,
                        |v| actions.push(StudioAction::SetBrushWaterDiffusion(v)),
                    );
                    let mut granulation = vm.brush_granulation;
                    slider_row(
                        ui,
                        p,
                        loc.pick("纸纹沉淀", "Paper Granulation"),
                        &format!("{:.0}%", granulation * 100.0),
                        &mut granulation,
                        0.0..=1.0,
                        |v| actions.push(StudioAction::SetBrushGranulation(v)),
                    );
                    let mut backrun = vm.brush_backrun_strength;
                    slider_row(
                        ui,
                        p,
                        loc.pick("水痕回流", "Backrun / Water Ring"),
                        &format!("{:.0}%", backrun * 100.0),
                        &mut backrun,
                        0.0..=1.0,
                        |v| actions.push(StudioAction::SetBrushBackrunStrength(v)),
                    );
                });
            }

            egui::CollapsingHeader::new(
                RichText::new(loc.pick("厚涂浮雕 (油画/刮刀)", "Impasto Relief"))
                    .size(10.5)
                    .color(p.accent),
            )
            .icon(chevron_collapsing_icon)
            .default_open(vm.brush_impasto_depth > 1e-4 || vm.brush_impasto_gloss > 1e-4)
            .show(ui, |ui| {
                let mut depth = vm.brush_impasto_depth;
                slider_row(
                    ui,
                    p,
                    loc.pick("厚涂堆积", "Impasto Depth"),
                    &format!("{:.0}%", depth * 100.0),
                    &mut depth,
                    0.0..=1.0,
                    |v| actions.push(StudioAction::SetBrushImpastoDepth(v)),
                );
                let mut gloss = vm.brush_impasto_gloss;
                slider_row(
                    ui,
                    p,
                    loc.pick("颜料光泽", "Paint Gloss"),
                    &format!("{:.0}%", gloss * 100.0),
                    &mut gloss,
                    0.0..=1.0,
                    |v| actions.push(StudioAction::SetBrushImpastoGloss(v)),
                );
            });

            let color_dyn_open = vm.brush_hue_jitter > 1e-4
                || vm.brush_saturation_jitter > 1e-4
                || vm.brush_lightness_jitter > 1e-4
                || vm.brush_fg_bg_jitter > 1e-4
                || vm.brush_color_pressure_shift.abs() > 1e-4
                || vm.brush_color_velocity_shift.abs() > 1e-4;
            egui::CollapsingHeader::new(
                RichText::new(loc.pick("色彩动力学", "Color Dynamics"))
                    .size(10.5)
                    .color(p.accent),
            )
            .icon(chevron_collapsing_icon)
            .default_open(color_dyn_open)
            .show(ui, |ui| {
                let mut hue_jitter = vm.brush_hue_jitter;
                slider_row(
                    ui,
                    p,
                    loc.pick("色相抖动", "Hue Jitter"),
                    &format!("{:.0}%", hue_jitter * 100.0),
                    &mut hue_jitter,
                    0.0..=1.0,
                    |v| actions.push(StudioAction::SetBrushHueJitter(v)),
                );
                let mut sat_jitter = vm.brush_saturation_jitter;
                slider_row(
                    ui,
                    p,
                    loc.pick("饱和度抖动", "Saturation Jitter"),
                    &format!("{:.0}%", sat_jitter * 100.0),
                    &mut sat_jitter,
                    0.0..=1.0,
                    |v| actions.push(StudioAction::SetBrushSaturationJitter(v)),
                );
                let mut lit_jitter = vm.brush_lightness_jitter;
                slider_row(
                    ui,
                    p,
                    loc.pick("明度抖动", "Lightness Jitter"),
                    &format!("{:.0}%", lit_jitter * 100.0),
                    &mut lit_jitter,
                    0.0..=1.0,
                    |v| actions.push(StudioAction::SetBrushLightnessJitter(v)),
                );
                let mut fg_bg = vm.brush_fg_bg_jitter;
                slider_row(
                    ui,
                    p,
                    loc.pick("前背景色抖动", "FG/BG Mix Jitter"),
                    &format!("{:.0}%", fg_bg * 100.0),
                    &mut fg_bg,
                    0.0..=1.0,
                    |v| actions.push(StudioAction::SetBrushFgBgJitter(v)),
                );
                let mut p_shift = vm.brush_color_pressure_shift;
                slider_row(
                    ui,
                    p,
                    loc.pick("压感色彩偏移", "Pressure Color Shift"),
                    &format!("{:+.0}%", p_shift * 100.0),
                    &mut p_shift,
                    -1.0..=1.0,
                    |v| actions.push(StudioAction::SetBrushColorPressureShift(v)),
                );
                let mut v_shift = vm.brush_color_velocity_shift;
                slider_row(
                    ui,
                    p,
                    loc.pick("速度色彩偏移", "Velocity Color Shift"),
                    &format!("{:+.0}%", v_shift * 100.0),
                    &mut v_shift,
                    -1.0..=1.0,
                    |v| actions.push(StudioAction::SetBrushColorVelocityShift(v)),
                );
            });

            let dual_brush_open =
                vm.brush_dual_tip_id.is_some() && vm.brush_dual_tip_strength > 1e-4;
            egui::CollapsingHeader::new(
                RichText::new(loc.pick("双笔刷", "Dual Brush"))
                    .size(10.5)
                    .color(p.accent),
            )
            .icon(chevron_collapsing_icon)
            .default_open(dual_brush_open)
            .show(ui, |ui| {
                ui.label(
                    RichText::new(loc.pick("副笔尖", "Secondary Tip"))
                        .size(10.0)
                        .color(p.text_muted),
                );
                let builtin_dual_tips: [(Option<&str>, &str, &str); 5] = [
                    (None, "无", "None"),
                    (Some("bristle"), "刚毛", "Bristle"),
                    (Some("flat_bristle"), "平头刚毛", "Flat Bristle"),
                    (Some("speckle"), "星散斑点", "Speckle"),
                    (Some("charcoal_rough"), "粗糙炭笔", "Charcoal Rough"),
                ];
                let selected_dual_label = match vm.brush_dual_tip_id.as_deref() {
                    None => loc.pick("无", "None").to_owned(),
                    Some(id) => {
                        if let Some((_, zh, en)) = builtin_dual_tips
                            .iter()
                            .find(|(opt, _, _)| *opt == Some(id))
                        {
                            loc.pick(zh, en).to_owned()
                        } else if let Some(custom) = vm.custom_tips.iter().find(|t| t.id == id) {
                            custom.name.clone()
                        } else {
                            id.to_owned()
                        }
                    }
                };
                studio_combo(
                    ui,
                    p,
                    egui::ComboBox::from_id_salt("dual_brush_tip_combo")
                        .width((ui.available_width() - 4.0).max(110.0))
                        .selected_text(RichText::new(selected_dual_label).size(10.0)),
                    |ui| {
                        for (id_opt, zh, en) in builtin_dual_tips {
                            let active = vm.brush_dual_tip_id.as_deref() == id_opt;
                            if ui
                                .selectable_label(
                                    active,
                                    RichText::new(loc.pick(zh, en)).size(10.0),
                                )
                                .clicked()
                            {
                                actions.push(StudioAction::SetBrushDualTipId(
                                    id_opt.map(str::to_owned),
                                ));
                            }
                        }
                        for tip in &vm.custom_tips {
                            if builtin_dual_tips
                                .iter()
                                .any(|(opt, _, _)| *opt == Some(tip.id.as_str()))
                            {
                                continue;
                            }
                            let active = vm.brush_dual_tip_id.as_deref() == Some(tip.id.as_str());
                            if ui
                                .selectable_label(active, RichText::new(&tip.name).size(10.0))
                                .clicked()
                            {
                                actions.push(StudioAction::SetBrushDualTipId(Some(tip.id.clone())));
                            }
                        }
                        if let Some(active_id) = vm.brush_dual_tip_id.as_deref() {
                            let known_builtin = builtin_dual_tips
                                .iter()
                                .any(|(opt, _, _)| *opt == Some(active_id));
                            let known_custom = vm.custom_tips.iter().any(|t| t.id == active_id);
                            if !known_builtin && !known_custom {
                                let _ =
                                    ui.selectable_label(true, RichText::new(active_id).size(10.0));
                            }
                        }
                    },
                );
                ui.label(
                    RichText::new(loc.pick("混合模式", "Blend Mode"))
                        .size(10.0)
                        .color(p.text_muted),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
                    for (mode, zh, en) in [
                        (DualBrushBlendMode::Multiply, "正片叠底", "Multiply"),
                        (DualBrushBlendMode::Subtract, "减去", "Subtract"),
                        (DualBrushBlendMode::Min, "取暗", "Min"),
                        (DualBrushBlendMode::Overlay, "叠加", "Overlay"),
                    ] {
                        let active = vm.brush_dual_tip_blend == mode;
                        if ui
                            .selectable_label(active, RichText::new(loc.pick(zh, en)).size(10.0))
                            .clicked()
                        {
                            actions.push(StudioAction::SetBrushDualTipBlend(mode));
                        }
                    }
                });
                let mut strength = vm.brush_dual_tip_strength;
                slider_row(
                    ui,
                    p,
                    loc.pick("双笔刷强度", "Dual Strength"),
                    &format!("{:.0}%", strength * 100.0),
                    &mut strength,
                    0.0..=1.0,
                    |v| actions.push(StudioAction::SetBrushDualTipStrength(v)),
                );
                let mut scale = vm.brush_dual_tip_scale;
                slider_row(
                    ui,
                    p,
                    loc.pick("副笔尖缩放", "Dual Scale"),
                    &format!("{scale:.2}x"),
                    &mut scale,
                    0.1..=4.0,
                    |v| actions.push(StudioAction::SetBrushDualTipScale(v)),
                );
                let mut scatter = vm.brush_dual_tip_scatter;
                slider_row(
                    ui,
                    p,
                    loc.pick("副笔尖散射", "Dual Scatter"),
                    &format!("{:.0}%", scatter * 100.0),
                    &mut scatter,
                    0.0..=2.0,
                    |v| actions.push(StudioAction::SetBrushDualTipScatter(v)),
                );
                let mut rot_deg = vm.brush_dual_tip_rotation.to_degrees().clamp(-180.0, 180.0);
                slider_row(
                    ui,
                    p,
                    loc.pick("副笔尖旋转", "Dual Rotation"),
                    &format!("{rot_deg:.0}°"),
                    &mut rot_deg,
                    -180.0..=180.0,
                    |deg| actions.push(StudioAction::SetBrushDualTipRotation(deg.to_radians())),
                );
            });
        };
        if vm.sai2_compact_brush_panel {
            egui::CollapsingHeader::new(
                RichText::new(loc.pick(
                    "高级物理 / 色彩 / 双笔刷",
                    "Advanced Physics, Color & Dual Brush",
                ))
                .size(10.5)
                .color(p.text_muted),
            )
            .icon(chevron_collapsing_icon)
            .id_salt("brush_compact_advanced_physics")
            .default_open(false)
            .show(ui, render_advanced_media);
        } else {
            render_advanced_media(ui);
        }
    }

    if vm.tool == ActiveTool::FloodFill {
        ui.add_space(4.0);
        ui.separator();
        ui.label(
            RichText::new(loc.pick("油漆桶参数", "Bucket Fill"))
                .size(11.0)
                .color(p.accent),
        );
        let mut tol = vm.fill_tolerance;
        slider_row(
            ui,
            p,
            loc.pick("色差容差", "Tolerance"),
            &format!("{:.0}%", tol * 100.0),
            &mut tol,
            0.02..=0.80,
            |v| actions.push(StudioAction::SetFillTolerance(v)),
        );
        let mut gap = vm.fill_close_gap_px as f32;
        slider_row(
            ui,
            p,
            loc.pick("缺口封闭", "Close Gap"),
            &format!("{gap:.0} px"),
            &mut gap,
            0.0..=12.0,
            |v| actions.push(StudioAction::SetFillCloseGap(v.round() as u32)),
        );
        let mut exp = vm.fill_expand_px as f32;
        slider_row(
            ui,
            p,
            loc.pick("区域扩张", "Expand"),
            &format!("{exp:+.0} px"),
            &mut exp,
            -16.0..=16.0,
            |v| actions.push(StudioAction::SetFillExpand(v.round() as i32)),
        );
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (SampleSourceMode::LineArt, loc.pick("线稿层", "LineArt")),
                (
                    SampleSourceMode::AllVisible,
                    loc.pick("全可见层", "Visible"),
                ),
                (SampleSourceMode::ActiveLayer, loc.pick("当前层", "Active")),
            ] {
                if ui
                    .selectable_label(vm.fill_sample_mode == mode, RichText::new(label).size(10.0))
                    .clicked()
                {
                    actions.push(StudioAction::SetFillSampleMode(mode));
                }
            }
        });
    } else if vm.tool == ActiveTool::MagicWand {
        ui.add_space(4.0);
        ui.separator();
        ui.label(
            RichText::new(loc.pick("魔棒参数", "Magic Wand"))
                .size(11.0)
                .color(p.accent),
        );
        let mut tol = vm.wand_tolerance;
        slider_row(
            ui,
            p,
            loc.pick("色差容差", "Tolerance"),
            &format!("{:.0}%", tol * 100.0),
            &mut tol,
            0.02..=0.80,
            |v| actions.push(StudioAction::SetWandTolerance(v)),
        );
        let mut gap = vm.wand_close_gap_px as f32;
        slider_row(
            ui,
            p,
            loc.pick("闭合缺口", "Close Gap"),
            &format!("{} px", vm.wand_close_gap_px),
            &mut gap,
            0.0..=16.0,
            |v| actions.push(StudioAction::SetWandCloseGap(v.round() as u32)),
        );
        let mut contiguous = vm.wand_contiguous;
        if studio_checkbox(
            ui,
            p,
            &mut contiguous,
            RichText::new(loc.pick("仅连续区域", "Contiguous")).size(10.5),
        )
        .changed()
        {
            actions.push(StudioAction::SetWandContiguous(contiguous));
        }
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (SampleSourceMode::LineArt, loc.pick("线稿层", "LineArt")),
                (
                    SampleSourceMode::AllVisible,
                    loc.pick("全可见层", "Visible"),
                ),
                (SampleSourceMode::ActiveLayer, loc.pick("当前层", "Active")),
            ] {
                if ui
                    .selectable_label(vm.wand_sample_mode == mode, RichText::new(label).size(10.0))
                    .clicked()
                {
                    actions.push(StudioAction::SetWandSampleMode(mode));
                }
            }
        });
    } else if vm.tool == ActiveTool::Gradient {
        ui.add_space(4.0);
        ui.separator();
        ui.label(
            RichText::new(loc.pick("渐变参数", "Gradient Options"))
                .size(11.0)
                .color(p.accent),
        );
        let mut radial = vm.gradient_radial;
        if studio_checkbox(
            ui,
            p,
            &mut radial,
            RichText::new(loc.pick("径向渐变", "Radial")).size(10.5),
        )
        .changed()
        {
            actions.push(StudioAction::SetGradientRadial(radial));
        }
        let mut to_trans = vm.gradient_to_transparent;
        if studio_checkbox(
            ui,
            p,
            &mut to_trans,
            RichText::new(loc.pick("前景到透明", "FG to Transparent")).size(10.5),
        )
        .changed()
        {
            actions.push(StudioAction::SetGradientToTransparent(to_trans));
        }
    } else if vm.tool == ActiveTool::Text {
        ui.add_space(4.0);
        ui.separator();
        ui.label(
            RichText::new(loc.pick("文字工具 (点击画布放置)", "Text Tool (Click Canvas)"))
                .size(11.0)
                .color(p.accent),
        );
        let mut txt = vm.text_tool_content.clone();
        if ui
            .add(egui::TextEdit::singleline(&mut txt).desired_width((inner_w - 8.0).max(80.0)))
            .changed()
        {
            actions.push(StudioAction::SetTextToolContent(txt));
        }
        let mut sz = vm.text_tool_size;
        slider_row(
            ui,
            p,
            loc.pick("字号", "Font Size"),
            &format!("{sz:.0} px"),
            &mut sz,
            12.0..=160.0,
            |v| actions.push(StudioAction::SetTextToolSize(v)),
        );
    } else if vm.tool == ActiveTool::VectorIntersectionEraser {
        ui.separator();
        ui.label(loc.pick("矢量擦除", "Vector Erase"));
        for (mode, zh, en) in [
            (VectorEraseMode::UpToIntersection, "交点", "Intersection"),
            (VectorEraseMode::Segment, "单段", "Segment"),
            (VectorEraseMode::WholeStroke, "整条", "Whole Stroke"),
        ] {
            if ui
                .selectable_label(vm.vector_erase_mode == mode, loc.pick(zh, en))
                .clicked()
            {
                actions.push(StudioAction::SetVectorEraseMode(mode));
            }
        }
    }

    if vm.sai2_compact_brush_panel
        && matches!(
            vm.tool,
            ActiveTool::Pen
                | ActiveTool::Pencil
                | ActiveTool::Marker
                | ActiveTool::Watercolor
                | ActiveTool::Airbrush
        )
    {
        ui.add_space(4.0);
        ui.label(
            RichText::new(loc.pick("笔刷纸纹", "Paper Texture"))
                .size(10.5)
                .color(p.accent),
        );
        render_paper_texture_controls(ui, p, loc, vm, actions);
    }

    ui.add_space(4.0);
    let tex_header = if vm.active_custom_texture_id.is_some() {
        let tex_name = vm
            .active_custom_texture_id
            .as_deref()
            .and_then(|id| vm.custom_textures.iter().find(|t| t.id == id))
            .map_or("", |t| t.name.as_str());
        format!("{} · {}", loc.pick("笔刷纸纹", "Paper Texture"), tex_name)
    } else if vm.brush_texture == BrushTextureKind::None {
        loc.pick("笔刷纸纹 / 材质", "Paper & Brush Texture")
            .to_owned()
    } else {
        format!(
            "{} · {}",
            loc.pick("笔刷纸纹", "Paper Texture"),
            i18n::texture_label(loc, vm.brush_texture)
        )
    };
    if !vm.sai2_compact_brush_panel {
        egui::CollapsingHeader::new(RichText::new(tex_header).size(11.0).color(p.text_muted))
            .icon(chevron_collapsing_icon)
            .id_salt("brush_paper_texture_section")
            .default_open(false)
            .show(ui, |ui| {
                render_paper_texture_controls(ui, p, loc, vm, actions);
            });
    }

    ui.add_space(8.0);
    render_global_pressure_section(ui, p, vm, state, actions);

    ui.add_space(4.0);
    egui::CollapsingHeader::new(
        RichText::new(loc.pick("笔刷高级动态 & 分享包", "Brush Dynamics & Packages"))
            .size(11.0)
            .color(p.text_muted),
    )
    .icon(chevron_collapsing_icon)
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
        if toggle_switch(
            ui,
            p,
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

        let mut tilt_sz = vm.brush_tilt_size;
        slider_row(
            ui,
            p,
            loc.pick("倾斜铺宽", "Tilt Size"),
            &format!("{:.0}%", tilt_sz * 100.0),
            &mut tilt_sz,
            0.0..=2.0,
            |v| actions.push(StudioAction::SetBrushTiltSize(v)),
        );

        let mut tilt_rnd = vm.brush_tilt_roundness;
        slider_row(
            ui,
            p,
            loc.pick("侧锋扁率", "Tilt Flatten"),
            &format!("{:.0}%", tilt_rnd * 100.0),
            &mut tilt_rnd,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetBrushTiltRoundness(v)),
        );

        let mut tilt_az = vm.brush_tilt_angle_follow;
        slider_row(
            ui,
            p,
            loc.pick("方位角跟随", "Tilt Azimuth"),
            &format!("{:.0}%", tilt_az * 100.0),
            &mut tilt_az,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetBrushTiltAngleFollow(v)),
        );

        let mut tilt_sc = vm.brush_tilt_scatter;
        slider_row(
            ui,
            p,
            loc.pick("倾斜散布", "Tilt Scatter"),
            &format!("{:.0}%", tilt_sc * 100.0),
            &mut tilt_sc,
            0.0..=2.0,
            |v| actions.push(StudioAction::SetBrushTiltScatter(v)),
        );

        let mut tilt_tex = vm.brush_tilt_texture_density;
        slider_row(
            ui,
            p,
            loc.pick("倾斜纸纹浓度", "Tilt Texture"),
            &format!("{:.0}%", tilt_tex * 100.0),
            &mut tilt_tex,
            0.0..=1.0,
            |v| actions.push(StudioAction::SetBrushTiltTextureDensity(v)),
        );

        let mut p_gamma = vm.pressure_gamma;
        slider_row(
            ui,
            p,
            loc.pick("压感曲线 Gamma", "Pressure Gamma"),
            &format!("{p_gamma:.2}"),
            &mut p_gamma,
            0.3..=2.5,
            |v| actions.push(StudioAction::SetPressureGamma(v)),
        );
        ui.horizontal(|ui| {
            let mut ps = vm.pressure_affects_size;
            if studio_checkbox(
                ui,
                p,
                &mut ps,
                RichText::new(loc.pick("压感笔径", "P->Size")).size(10.0),
            )
            .changed()
            {
                actions.push(StudioAction::SetPressureAffectsSize(ps));
            }
            let mut po = vm.pressure_affects_opacity;
            if studio_checkbox(
                ui,
                p,
                &mut po,
                RichText::new(loc.pick("压感浓度", "P->Alpha")).size(10.0),
            )
            .changed()
            {
                actions.push(StudioAction::SetPressureAffectsOpacity(po));
            }
        });

        ui.add_space(4.0);
        render_brush_package_actions(ui, loc, state, actions);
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
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            if ui.compact_button(p, loc.pick("扩边 2px", "+2px")).clicked() {
                actions.push(StudioAction::ExpandSelection(2));
            }
            if ui.compact_button(p, loc.pick("收缩 2px", "-2px")).clicked() {
                actions.push(StudioAction::ContractSelection(2));
            }
            if ui
                .compact_button(p, loc.pick("羽化 3px", "Feather"))
                .clicked()
            {
                actions.push(StudioAction::FeatherSelection(3));
            }
            if ui.compact_button(p, loc.pick("填充", "Fill")).clicked() {
                actions.push(StudioAction::FillSelection);
            }
            if ui.compact_button(p, loc.pick("描边", "Stroke")).clicked() {
                actions.push(StudioAction::StrokeSelection { width_px: 2.0 });
            }
            if let Some(active) = &vm.active_layer {
                if ui
                    .compact_button(p, loc.pick("提取图层选区", "From Layer α"))
                    .clicked()
                {
                    actions.push(StudioAction::SelectLayerOpacity(active.id));
                }
            }
        });
    }
}

struct BuiltinBrushEntry {
    id: &'static str,
    zh: &'static str,
    en: &'static str,
    icon_id: &'static str,
    trait_zh: &'static str,
    trait_en: &'static str,
}

struct BuiltinBrushGroup {
    short_zh: &'static str,
    short_en: &'static str,
    presets: &'static [BuiltinBrushEntry],
}

const BUILTIN_BRUSH_GROUPS: &[BuiltinBrushGroup] = &[
    BuiltinBrushGroup {
        short_zh: "经典",
        short_en: "Classic",
        presets: &[
            BuiltinBrushEntry {
                id: "sai_gpen",
                zh: "赛璐璐 G 笔",
                en: "Cel G-Pen",
                icon_id: "pen",
                trait_zh: "锐利线稿",
                trait_en: "Crisp line art",
            },
            BuiltinBrushEntry {
                id: "sai2_pencil",
                zh: "SAI2 铅笔",
                en: "SAI2 Pencil",
                icon_id: "pencil",
                trait_zh: "颗粒素描",
                trait_en: "Textured graphite",
            },
            BuiltinBrushEntry {
                id: "sai2_watercolor",
                zh: "压感水彩",
                en: "Pressure Watercolor",
                icon_id: "watercolor",
                trait_zh: "湿混过渡",
                trait_en: "Wet blend",
            },
            BuiltinBrushEntry {
                id: "sai_watercolor_blend",
                zh: "柔边水彩混色",
                en: "Soft Blend",
                icon_id: "smudge",
                trait_zh: "柔边混色",
                trait_en: "Soft blending",
            },
            BuiltinBrushEntry {
                id: "sai2_marker",
                zh: "SAI2 马克笔",
                en: "SAI2 Marker",
                icon_id: "marker",
                trait_zh: "平滑叠色",
                trait_en: "Smooth marker",
            },
            BuiltinBrushEntry {
                id: "sai2_airbrush",
                zh: "SAI2 喷枪",
                en: "SAI2 Airbrush",
                icon_id: "airbrush",
                trait_zh: "柔雾渐变",
                trait_en: "Soft spray",
            },
            BuiltinBrushEntry {
                id: "sai2_blur",
                zh: "SAI2 模糊笔",
                en: "SAI2 Blur",
                icon_id: "blur",
                trait_zh: "边缘柔化",
                trait_en: "Edge soften",
            },
            BuiltinBrushEntry {
                id: "binary_pen",
                zh: "二值笔",
                en: "Binary Pen",
                icon_id: "binary-pen",
                trait_zh: "无抗锯齿像素",
                trait_en: "Aliased 1px",
            },
        ],
    },
    BuiltinBrushGroup {
        short_zh: "线稿",
        short_en: "Sketch",
        presets: &[
            BuiltinBrushEntry {
                id: "sketch_pencil",
                zh: "软铅起稿笔",
                en: "Soft Sketch Pencil",
                icon_id: "pencil",
                trait_zh: "轻盈起稿",
                trait_en: "Soft sketch",
            },
            BuiltinBrushEntry {
                id: "sai_gpen",
                zh: "赛璐璐 G 笔",
                en: "Cel G-Pen",
                icon_id: "pen",
                trait_zh: "锐利线稿",
                trait_en: "Crisp line art",
            },
            BuiltinBrushEntry {
                id: "charcoal",
                zh: "炭笔",
                en: "Charcoal",
                icon_id: "charcoal",
                trait_zh: "粗颗粒炭条",
                trait_en: "Coarse grain",
            },
            BuiltinBrushEntry {
                id: "crayon",
                zh: "蜡笔",
                en: "Crayon",
                icon_id: "crayon",
                trait_zh: "蜡质干擦",
                trait_en: "Dry wax grain",
            },
        ],
    },
    BuiltinBrushGroup {
        short_zh: "水彩",
        short_en: "Water",
        presets: &[
            BuiltinBrushEntry {
                id: "sai2_watercolor",
                zh: "压感水彩",
                en: "Pressure Watercolor",
                icon_id: "watercolor",
                trait_zh: "压感混色",
                trait_en: "Pressure wet",
            },
            BuiltinBrushEntry {
                id: "sai_watercolor_blend",
                zh: "柔边水彩混色",
                en: "Soft Blend",
                icon_id: "smudge",
                trait_zh: "柔边混色",
                trait_en: "Soft blending",
            },
            BuiltinBrushEntry {
                id: "watercolor",
                zh: "纸纹水彩",
                en: "Cold Press",
                icon_id: "watercolor",
                trait_zh: "冷压纸纹",
                trait_en: "Cold press paper",
            },
            BuiltinBrushEntry {
                id: "pigment_watercolor",
                zh: "光学水彩",
                en: "Pigment Water",
                icon_id: "watercolor",
                trait_zh: "颜料光学混色",
                trait_en: "Optical pigment",
            },
            BuiltinBrushEntry {
                id: "wet_watercolor",
                zh: "湿水彩晕染",
                en: "Wet Wash",
                icon_id: "watercolor",
                trait_zh: "水痕晕染",
                trait_en: "Wet fringe wash",
            },
        ],
    },
    BuiltinBrushGroup {
        short_zh: "厚涂",
        short_en: "Paint",
        presets: &[
            BuiltinBrushEntry {
                id: "square_gouache",
                zh: "方头水粉",
                en: "Square Gouache",
                icon_id: "flat-brush",
                trait_zh: "方头遮盖",
                trait_en: "Opaque chisel",
            },
            BuiltinBrushEntry {
                id: "pigment_oil",
                zh: "光学油画",
                en: "Pigment Oil",
                icon_id: "round-brush",
                trait_zh: "颜料油画",
                trait_en: "Optical oil",
            },
            BuiltinBrushEntry {
                id: "impasto_oil",
                zh: "厚涂油画",
                en: "Impasto Oil",
                icon_id: "flat-brush",
                trait_zh: "堆叠肌理",
                trait_en: "Impasto relief",
            },
            BuiltinBrushEntry {
                id: "palette_knife",
                zh: "油画刮刀",
                en: "Palette Knife",
                icon_id: "palette-knife",
                trait_zh: "刀锋刮涂",
                trait_en: "Knife smear",
            },
            BuiltinBrushEntry {
                id: "bristle",
                zh: "鬃毛刷",
                en: "Bristle",
                icon_id: "round-brush",
                trait_zh: "多毛束刷痕",
                trait_en: "Bristle texture",
            },
            BuiltinBrushEntry {
                id: "flat_bristle",
                zh: "扁头鬃毛刷",
                en: "Flat Bristle",
                icon_id: "flat-brush",
                trait_zh: "宽扁排刷",
                trait_en: "Wide flat brush",
            },
        ],
    },
    BuiltinBrushGroup {
        short_zh: "特效",
        short_en: "FX",
        presets: &[
            BuiltinBrushEntry {
                id: "dry_ink_brush",
                zh: "枯笔飞白",
                en: "Dry Ink Brush",
                icon_id: "calligraphy",
                trait_zh: "飞白枯锋",
                trait_en: "Dry sumi bristle",
            },
            BuiltinBrushEntry {
                id: "dual_chalk",
                zh: "双笔刷粉笔",
                en: "Dual Chalk",
                icon_id: "charcoal",
                trait_zh: "双笔尖粉笔",
                trait_en: "Dual tip chalk",
            },
            BuiltinBrushEntry {
                id: "foliage_dynamics",
                zh: "彩叶动力学",
                en: "Foliage",
                icon_id: "leaf",
                trait_zh: "散射叶脉",
                trait_en: "Scatter foliage",
            },
        ],
    },
];

fn find_builtin_brush_entry(id: &str) -> Option<&'static BuiltinBrushEntry> {
    BUILTIN_BRUSH_GROUPS
        .iter()
        .flat_map(|g| g.presets.iter())
        .find(|entry| entry.id == id)
}

fn sync_brush_shelf_tab(vm: &StudioViewModel, state: &mut UiRuntimeState) {
    if state.brush_shelf_pending_select_newest_tab {
        if let Some(last) = vm.brush_shelf_tabs.last() {
            state.active_brush_shelf_tab = last.id.clone();
            state.brush_shelf_pending_select_newest_tab = false;
        }
    }
    if !vm
        .brush_shelf_tabs
        .iter()
        .any(|t| t.id == state.active_brush_shelf_tab)
    {
        state.active_brush_shelf_tab = vm
            .brush_shelf_tabs
            .first()
            .map(|t| t.id.clone())
            .unwrap_or_else(|| "classic".to_owned());
    }
    if vm.active_custom_preset_id != state.last_synced_custom_preset {
        state.last_synced_custom_preset = vm.active_custom_preset_id.clone();
        if let Some(ref cid) = vm.active_custom_preset_id {
            let cur_has = vm
                .brush_shelf_slots
                .get(&state.active_brush_shelf_tab)
                .is_some_and(|slots| {
                    slots.iter().flatten().any(|raw| {
                        matches!(
                            parse_brush_slot_ref(&state.active_brush_shelf_tab, raw),
                            BrushSlotRef::Custom(id) if id == cid.as_str()
                        )
                    })
                });
            if !cur_has
                && vm
                    .brush_shelf_tabs
                    .iter()
                    .any(|t| t.id == BRUSH_SHELF_TAB_CUSTOM)
            {
                state.active_brush_shelf_tab = BRUSH_SHELF_TAB_CUSTOM.to_owned();
            }
        }
    }
    if vm.active_builtin_preset_id != state.last_synced_builtin_preset {
        state.last_synced_builtin_preset = vm.active_builtin_preset_id.clone();
        if let Some(ref id) = vm.active_builtin_preset_id {
            let cur_contains = vm
                .brush_shelf_slots
                .get(&state.active_brush_shelf_tab)
                .is_some_and(|slots| {
                    slots.iter().flatten().any(|raw| {
                        matches!(
                            parse_brush_slot_ref(&state.active_brush_shelf_tab, raw),
                            BrushSlotRef::Builtin(bid) if bid == id.as_str()
                        )
                    })
                });
            if !cur_contains {
                if let Some(tab) = vm.brush_shelf_tabs.iter().find(|t| {
                    vm.brush_shelf_slots.get(&t.id).is_some_and(|slots| {
                        slots.iter().flatten().any(|raw| {
                            matches!(
                                parse_brush_slot_ref(&t.id, raw),
                                BrushSlotRef::Builtin(bid) if bid == id.as_str()
                            )
                        })
                    })
                }) {
                    state.active_brush_shelf_tab = tab.id.clone();
                }
            }
        }
    }
}

fn render_core_engine_icon_strip(
    ui: &mut Ui,
    p: &ThemePalette,
    loc: Locale,
    vm: &StudioViewModel,
    state: &UiRuntimeState,
    actions: &mut Vec<StudioAction>,
    inner_w: f32,
) {
    const CORE_TOOLS: &[ActiveTool] = &[
        ActiveTool::Pen,
        ActiveTool::Pencil,
        ActiveTool::Marker,
        ActiveTool::Watercolor,
        ActiveTool::Airbrush,
        ActiveTool::Smudge,
        ActiveTool::Blur,
        ActiveTool::BinaryPen,
    ];
    let ppp = ui.ctx().pixels_per_point();
    let gap = 3.0;
    let btn_w = ((inner_w - gap * 7.0) / 8.0).floor().max(22.0);
    let btn_h = 24.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        for &tool in CORE_TOOLS {
            let active = vm.tool == tool && vm.active_custom_preset_id.is_none();
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(btn_w, btn_h), egui::Sense::click());
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(5),
                if active {
                    p.accent_fill
                } else if resp.hovered() {
                    p.control_hover
                } else {
                    p.control_bg
                },
            );
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(5),
                stroke_control(p, active, resp.hovered(), ppp),
                egui::StrokeKind::Inside,
            );
            let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
            let fg = if active { p.accent } else { p.text_primary };
            paint_brush_icon(
                ui.painter(),
                icon_rect,
                vm.tool_icon_id(tool),
                &state.custom_brush_icon_textures,
                fg,
                1.35,
            );
            let label = i18n::tool_label(loc, tool);
            let shortcut = vm.tool_shortcut(tool);
            let tip = if shortcut.is_empty() {
                label.to_owned()
            } else {
                format!("{label} ({shortcut})")
            };
            if resp.on_hover_text(tip).clicked() {
                actions.push(StudioAction::SelectTool(tool));
            }
        }
    });
}

fn render_brush_shelf(
    ui: &mut Ui,
    p: &ThemePalette,
    loc: Locale,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
    inner_w: f32,
) {
    let ppp = ui.ctx().pixels_per_point();
    if !vm
        .brush_shelf_tabs
        .iter()
        .any(|t| t.id == state.active_brush_shelf_tab)
    {
        state.active_brush_shelf_tab = vm
            .brush_shelf_tabs
            .first()
            .map(|t| t.id.clone())
            .unwrap_or_else(|| "classic".to_owned());
    }
    let can_delete_tab = vm.brush_shelf_tabs.len() > 1;
    let dragging_other_ref: Option<(String, String)> = state
        .brush_shelf_drag
        .as_ref()
        .zip(state.brush_shelf_drag_ref.as_ref())
        .map(|((drag_tab, _), r)| (drag_tab.clone(), r.clone()));
    let mut dropped_on_tab: Option<(String, String)> = None;
    let pointer_pos_top = ui.input(|i| i.pointer.hover_pos());

    // Compact single-line scrollable dynamic tab bar + pinned '+' button (21px tall)
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
        let tabs_scroll_w = (inner_w - 23.0).max(40.0);
        ScrollArea::horizontal()
            .id_salt("brush_shelf_tabs_scroll")
            .max_width(tabs_scroll_w)
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                    for (tab_idx, tab) in vm.brush_shelf_tabs.iter().enumerate() {
                        let active = state.active_brush_shelf_tab == tab.id;
                        let drop_candidate = dragging_other_ref
                            .as_ref()
                            .filter(|(src_tab, _)| src_tab != &tab.id);
                        let fg = if active { p.accent } else { p.text_muted };
                        let job = egui::text::LayoutJob::simple_singleline(
                            tab.name.clone(),
                            egui::FontId::proportional(10.0),
                            fg,
                        );
                        let galley = ui.painter().layout_job(job);
                        let pill_w = (galley.size().x + 11.0).max(30.0);
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(pill_w, 21.0), egui::Sense::click());
                        let is_drop_hover = drop_candidate.is_some()
                            && pointer_pos_top.is_some_and(|pos| rect.contains(pos));
                        if is_drop_hover {
                            if let Some((_, ref bref)) = drop_candidate {
                                dropped_on_tab = Some((tab.id.clone(), bref.clone()));
                            }
                        }
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(5),
                            if active || is_drop_hover {
                                p.accent_fill
                            } else if resp.hovered() {
                                p.control_hover
                            } else {
                                p.control_bg
                            },
                        );
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(5),
                            if is_drop_hover {
                                Stroke::new(1.5, p.accent)
                            } else {
                                stroke_control(p, active, resp.hovered(), ppp)
                            },
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().galley(
                            Pos2::new(
                                rect.center().x - galley.size().x * 0.5,
                                rect.center().y - galley.size().y * 0.5,
                            ),
                            galley,
                            fg,
                        );
                        let resp = resp.on_hover_text(format!(
                            "{} · {}",
                            tab.name,
                            loc.pick(
                                "右键管理，可拖入笔刷",
                                "Right-click to manage, drop brush here"
                            )
                        ));
                        if resp.clicked() {
                            state.active_brush_shelf_tab = tab.id.clone();
                        }
                        let tab_count = vm.brush_shelf_tabs.len();
                        resp.context_menu(|ui| {
                            if ui.button(loc.pick("重命名…", "Rename…")).clicked() {
                                state.brush_shelf_tab_editor =
                                    Some((Some(tab.id.clone()), tab.name.clone()));
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    tab_idx > 0,
                                    egui::Button::new(loc.pick("左移", "Move Left")),
                                )
                                .clicked()
                            {
                                actions.push(StudioAction::ReorderBrushShelfTab {
                                    tab: tab.id.clone(),
                                    delta: -1,
                                });
                                ui.close();
                            }
                            if ui
                                .add_enabled(
                                    tab_idx + 1 < tab_count,
                                    egui::Button::new(loc.pick("右移", "Move Right")),
                                )
                                .clicked()
                            {
                                actions.push(StudioAction::ReorderBrushShelfTab {
                                    tab: tab.id.clone(),
                                    delta: 1,
                                });
                                ui.close();
                            }
                            ui.separator();
                            if ui.button(loc.pick("紧缩空位", "Compact Gaps")).clicked() {
                                actions.push(StudioAction::CompactBrushShelfTab(tab.id.clone()));
                                ui.close();
                            }
                            if ui
                                .button(loc.pick("重置/清空此页", "Reset / Clear Tab"))
                                .clicked()
                            {
                                actions.push(StudioAction::ResetBrushShelfTab(tab.id.clone()));
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(
                                    can_delete_tab,
                                    egui::Button::new(loc.pick("删除此标签页", "Delete Tab")),
                                )
                                .clicked()
                            {
                                actions.push(StudioAction::DeleteBrushShelfTab {
                                    tab: tab.id.clone(),
                                });
                                ui.close();
                            }
                            if ui
                                .button(loc.pick("恢复默认全部标签页", "Reset All Default Tabs"))
                                .clicked()
                            {
                                actions.push(StudioAction::ResetAllBrushShelfTabs);
                                ui.close();
                            }
                        });
                    }
                });
            });

        let (add_rect, add_resp) =
            ui.allocate_exact_size(Vec2::new(20.0, 21.0), egui::Sense::click());
        ui.painter().rect_filled(
            add_rect,
            CornerRadius::same(5),
            if add_resp.hovered() {
                p.control_hover
            } else {
                p.control_bg
            },
        );
        ui.painter().rect_stroke(
            add_rect,
            CornerRadius::same(5),
            stroke_control(p, false, add_resp.hovered(), ppp),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            add_rect.center(),
            Align2::CENTER_CENTER,
            "+",
            egui::FontId::proportional(12.5),
            p.text_primary,
        );
        if add_resp
            .on_hover_text(loc.pick("新建自定义笔刷标签页", "New custom brush tab"))
            .clicked()
        {
            state.brush_shelf_tab_editor = Some((None, String::new()));
        }
    });

    if let Some((target_opt, mut buf)) = state.brush_shelf_tab_editor.take() {
        let mut keep_open = true;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            let hint = if target_opt.is_some() {
                loc.pick("重命名标签页", "Rename tab")
            } else {
                loc.pick("新标签页名称", "New tab name")
            };
            let te_resp = ui.add(
                egui::TextEdit::singleline(&mut buf)
                    .desired_width((inner_w - 64.0).max(60.0))
                    .hint_text(hint),
            );
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            let confirm = ui.button(RichText::new("✓").size(10.5)).clicked() || enter;
            let cancel = ui.button(RichText::new("×").size(10.5)).clicked() || esc;
            if cancel {
                keep_open = false;
            } else if confirm {
                let trimmed = buf.trim().to_owned();
                match target_opt.clone() {
                    Some(tab_id) => {
                        if !trimmed.is_empty() {
                            actions.push(StudioAction::RenameBrushShelfTab {
                                tab: tab_id,
                                name: trimmed,
                            });
                        }
                    }
                    None => {
                        actions.push(StudioAction::CreateBrushShelfTab { name: trimmed });
                        state.brush_shelf_pending_select_newest_tab = true;
                    }
                }
                keep_open = false;
            } else {
                te_resp.request_focus();
            }
        });
        if keep_open {
            state.brush_shelf_tab_editor = Some((target_opt, buf));
        }
    }

    ui.add_space(1.0);

    let tab_key = state.active_brush_shelf_tab.clone();
    let is_custom = tab_key == BRUSH_SHELF_TAB_CUSTOM;
    let shelf_h = state
        .brush_shelf_drag_height
        .unwrap_or(vm.workspace_layout.brush_shelf_height)
        .clamp(BRUSH_SHELF_HEIGHT_MIN, BRUSH_SHELF_HEIGHT_MAX);
    let cell_h = 44.0_f32;
    let gap = 3.0_f32;
    let slots: &[Option<String>] = vm
        .brush_shelf_slots
        .get(tab_key.as_str())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let active_drag_from: Option<usize> = state
        .brush_shelf_drag
        .as_ref()
        .and_then(|(drag_tab, from)| (drag_tab == &tab_key).then_some(*from));
    let mut hovered_drop_slot: Option<usize> = None;
    let mut dragged_ghost_label: Option<String> = None;

    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        Frame::new()
            .fill(p.panel_bg.gamma_multiply(0.55))
            .stroke(stroke_subtle(p, ppp))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(2))
            .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt(("brush_shelf_scroll", tab_key.as_str()))
                .max_height(shelf_h)
                .min_scrolled_height(shelf_h)
                .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let grid_w = ui.available_width().max(120.0);
                    let cols = compute_brush_grid_columns(grid_w);
                    let cell_w = ((grid_w - gap * (cols.saturating_sub(1)) as f32) / cols as f32)
                        .floor()
                        .max(48.0);
                    let display_slots =
                        compute_brush_display_slot_count(slots.len(), cols, shelf_h, cell_h, gap);
                    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
                    let clip = ui.clip_rect();

                    egui::Grid::new(ui.scope_id().with(("brush_shelf_grid", tab_key.as_str())))
                        .num_columns(cols)
                        .spacing([gap, gap])
                        .show(ui, |ui| {
                            for slot_idx in 0..display_slots {
                                let slot_raw = slots.get(slot_idx).and_then(Option::as_deref);
                                let parsed_ref = slot_raw
                                    .map(|raw| parse_brush_slot_ref(&tab_key, raw));
                                let builtin_entry = match parsed_ref {
                                    Some(BrushSlotRef::Builtin(id)) => find_builtin_brush_entry(id),
                                    _ => None,
                                };
                                let custom_entry: Option<&CustomBrushPresetView> =
                                    match parsed_ref {
                                        Some(BrushSlotRef::Custom(id)) => {
                                            vm.custom_presets.iter().find(|c| c.id == id)
                                        }
                                        _ => None,
                                    };
                                let occupied = builtin_entry.is_some() || custom_entry.is_some();
                                let sense = if occupied {
                                    egui::Sense::click_and_drag()
                                } else {
                                    egui::Sense::click()
                                };
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::new(cell_w, cell_h), sense);
                                let is_drag_source = active_drag_from == Some(slot_idx);
                                let pointer_over = active_drag_from.is_some()
                                    && pointer_pos.is_some_and(|pos| {
                                        rect.contains(pos) && clip.contains(pos)
                                    });
                                if pointer_over && active_drag_from != Some(slot_idx) {
                                    hovered_drop_slot = Some(slot_idx);
                                }

                                if let Some(entry) = builtin_entry {
                                    let active = vm.active_custom_preset_id.is_none()
                                        && vm.active_builtin_preset_id.as_deref() == Some(entry.id);
                                    let label = loc.pick(entry.zh, entry.en);
                                    if is_drag_source {
                                        dragged_ghost_label = Some(label.to_owned());
                                    }
                                    let fill = if active {
                                        p.accent_fill
                                    } else if resp.hovered() {
                                        p.control_hover
                                    } else {
                                        p.control_bg
                                    };
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(5),
                                        if is_drag_source {
                                            fill.gamma_multiply(0.5)
                                        } else {
                                            fill
                                        },
                                    );
                                    let border = if pointer_over && !is_drag_source {
                                        Stroke::new(1.5, p.accent)
                                    } else {
                                        stroke_control(p, active, resp.hovered(), ppp)
                                    };
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(5),
                                        border,
                                        egui::StrokeKind::Inside,
                                    );
                                    let fg = if active { p.accent } else { p.text_primary };
                                    let mut job = egui::text::LayoutJob::simple_singleline(
                                        label.to_owned(),
                                        egui::FontId::proportional(10.0),
                                        fg,
                                    );
                                    job.wrap = egui::text::TextWrapping::truncate_at_width(
                                        (cell_w - 8.0).max(20.0),
                                    );
                                    let galley = ui.painter().layout_job(job);
                                    ui.painter().galley(
                                        Pos2::new(rect.min.x + 4.0, rect.min.y + 4.0),
                                        galley,
                                        fg,
                                    );
                                    let icon_rect = Rect::from_min_size(
                                        Pos2::new(rect.max.x - 19.0, rect.max.y - 19.0),
                                        Vec2::splat(15.0),
                                    );
                                    paint_brush_icon(
                                        ui.painter(),
                                        icon_rect,
                                        entry.icon_id,
                                        &state.custom_brush_icon_textures,
                                        fg,
                                        1.2,
                                    );
                                    let tooltip = format!(
                                        "{label} · {}",
                                        loc.pick(entry.trait_zh, entry.trait_en)
                                    );
                                    if resp.drag_started() {
                                        state.brush_shelf_drag =
                                            Some((tab_key.clone(), slot_idx));
                                        state.brush_shelf_drag_ref =
                                            Some(format!("builtin:{}", entry.id));
                                    }
                                    let resp = resp.on_hover_text(tooltip);
                                    if resp.clicked() {
                                        actions.push(StudioAction::SelectBuiltinBrushPreset(
                                            entry.id.to_owned(),
                                        ));
                                    }
                                    resp.context_menu(|ui| {
                                        if ui.button(loc.pick("启用此笔刷", "Select")).clicked() {
                                            actions.push(StudioAction::SelectBuiltinBrushPreset(
                                                entry.id.to_owned(),
                                            ));
                                            ui.close();
                                        }
                                        if ui
                                            .button(loc.pick(
                                                "存为自定义预设",
                                                "Save as Custom Preset",
                                            ))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::SaveCustomBrushPreset);
                                            ui.close();
                                        }
                                        if ui
                                            .button(loc.pick("重置默认参数", "Reset Defaults"))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::ResetActiveBrushToDefault);
                                            ui.close();
                                        }
                                        ui.separator();
                                        ui.menu_button(
                                            loc.pick("添加到标签页", "Add to Tab"),
                                            |ui| {
                                                let bref = format!("builtin:{}", entry.id);
                                                for target in &vm.brush_shelf_tabs {
                                                    if target.id == tab_key {
                                                        continue;
                                                    }
                                                    if ui.button(&target.name).clicked() {
                                                        actions.push(
                                                            StudioAction::AddBrushToShelfTab {
                                                                tab: target.id.clone(),
                                                                brush_ref: bref.clone(),
                                                                slot: None,
                                                            },
                                                        );
                                                        ui.close();
                                                    }
                                                }
                                            },
                                        );
                                        if ui
                                            .button(loc.pick("从此标签页移出", "Remove from Tab"))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::RemoveBrushFromShelfTab {
                                                tab: tab_key.clone(),
                                                slot: slot_idx,
                                            });
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui
                                            .button(loc.pick(
                                                "在此前插入空位",
                                                "Insert Blank Before",
                                            ))
                                            .clicked()
                                        {
                                            actions.push(
                                                StudioAction::InsertBrushShelfBlankSlot {
                                                    tab: tab_key.clone(),
                                                    slot: slot_idx,
                                                },
                                            );
                                            ui.close();
                                        }
                                        if ui
                                            .button(loc.pick("紧缩空位", "Compact Gaps"))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::CompactBrushShelfTab(
                                                tab_key.clone(),
                                            ));
                                            ui.close();
                                        }
                                        if ui
                                            .button(loc.pick("重置/清空此页", "Reset / Clear Tab"))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::ResetBrushShelfTab(
                                                tab_key.clone(),
                                            ));
                                            ui.close();
                                        }
                                    });
                                } else if let Some(preset) = custom_entry {
                                    let active = vm.active_custom_preset_id.as_deref()
                                        == Some(preset.id.as_str());
                                    if is_drag_source {
                                        dragged_ghost_label = Some(preset.name.clone());
                                    }
                                    let fill = if active {
                                        p.accent_fill
                                    } else if resp.hovered() {
                                        p.control_hover
                                    } else {
                                        p.control_bg
                                    };
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(5),
                                        if is_drag_source {
                                            fill.gamma_multiply(0.5)
                                        } else {
                                            fill
                                        },
                                    );
                                    let border = if pointer_over && !is_drag_source {
                                        Stroke::new(1.5, p.accent)
                                    } else {
                                        stroke_control(p, active, resp.hovered(), ppp)
                                    };
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(5),
                                        border,
                                        egui::StrokeKind::Inside,
                                    );
                                    let fg = if active { p.accent } else { p.text_primary };
                                    let mut job = egui::text::LayoutJob::simple_singleline(
                                        preset.name.clone(),
                                        egui::FontId::proportional(10.0),
                                        fg,
                                    );
                                    job.wrap = egui::text::TextWrapping::truncate_at_width(
                                        (cell_w - 8.0).max(20.0),
                                    );
                                    let galley = ui.painter().layout_job(job);
                                    ui.painter().galley(
                                        Pos2::new(rect.min.x + 4.0, rect.min.y + 4.0),
                                        galley,
                                        fg,
                                    );
                                    let icon_rect = Rect::from_min_size(
                                        Pos2::new(rect.max.x - 19.0, rect.max.y - 19.0),
                                        Vec2::splat(15.0),
                                    );
                                    paint_brush_icon(
                                        ui.painter(),
                                        icon_rect,
                                        &preset.icon,
                                        &state.custom_brush_icon_textures,
                                        fg,
                                        1.2,
                                    );
                                    let mode_tag = if preset.binary_mode {
                                        loc.pick(" · 二值", " · 1px")
                                    } else {
                                        ""
                                    };
                                    let tooltip = format!(
                                        "{} · {:.0}px{mode_tag}",
                                        preset.name,
                                        preset.radius * 2.0
                                    );
                                    if resp.drag_started() {
                                        state.brush_shelf_drag =
                                            Some((tab_key.clone(), slot_idx));
                                        state.brush_shelf_drag_ref =
                                            Some(format!("custom:{}", preset.id));
                                    }
                                    let resp = resp.on_hover_text(tooltip);
                                    if resp.clicked() {
                                        actions.push(StudioAction::SelectCustomBrushPreset(
                                            preset.id.clone(),
                                        ));
                                        state.rename_preset_buf = preset.name.clone();
                                        state.rename_preset_target = Some(preset.id.clone());
                                    }
                                    resp.context_menu(|ui| {
                                        if ui.button(loc.pick("启用此笔刷", "Select")).clicked() {
                                            actions.push(StudioAction::SelectCustomBrushPreset(
                                                preset.id.clone(),
                                            ));
                                            ui.close();
                                        }
                                        if ui.button(loc.pick("复制预设", "Duplicate")).clicked() {
                                            actions.push(StudioAction::DuplicateCustomBrushPreset(
                                                preset.id.clone(),
                                            ));
                                            ui.close();
                                        }
                                        if ui.button(loc.pick("上移", "Move Up")).clicked() {
                                            actions.push(StudioAction::ReorderCustomBrushPreset {
                                                id: preset.id.clone(),
                                                delta: -1,
                                            });
                                            ui.close();
                                        }
                                        if ui.button(loc.pick("下移", "Move Down")).clicked() {
                                            actions.push(StudioAction::ReorderCustomBrushPreset {
                                                id: preset.id.clone(),
                                                delta: 1,
                                            });
                                            ui.close();
                                        }
                                        if ui
                                            .button(loc.pick("设置分组…", "Set Group…"))
                                            .clicked()
                                        {
                                            state.brush_group_edit_id = Some(preset.id.clone());
                                            state.brush_group_edit_buf =
                                                preset.group.clone().unwrap_or_default();
                                            ui.close();
                                        }
                                        ui.separator();
                                        ui.menu_button(
                                            loc.pick("添加到标签页", "Add to Tab"),
                                            |ui| {
                                                let bref = format!("custom:{}", preset.id);
                                                for target in &vm.brush_shelf_tabs {
                                                    if target.id == tab_key {
                                                        continue;
                                                    }
                                                    if ui.button(&target.name).clicked() {
                                                        actions.push(
                                                            StudioAction::AddBrushToShelfTab {
                                                                tab: target.id.clone(),
                                                                brush_ref: bref.clone(),
                                                                slot: None,
                                                            },
                                                        );
                                                        ui.close();
                                                    }
                                                }
                                            },
                                        );
                                        if !is_custom
                                            && ui
                                                .button(loc.pick(
                                                    "从此标签页移出",
                                                    "Remove from Tab",
                                                ))
                                                .clicked()
                                        {
                                            actions.push(StudioAction::RemoveBrushFromShelfTab {
                                                tab: tab_key.clone(),
                                                slot: slot_idx,
                                            });
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui
                                            .button(loc.pick(
                                                "在此前插入空位",
                                                "Insert Blank Before",
                                            ))
                                            .clicked()
                                        {
                                            actions.push(
                                                StudioAction::InsertBrushShelfBlankSlot {
                                                    tab: tab_key.clone(),
                                                    slot: slot_idx,
                                                },
                                            );
                                            ui.close();
                                        }
                                        if ui
                                            .button(loc.pick("紧缩空位", "Compact Gaps"))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::CompactBrushShelfTab(
                                                tab_key.clone(),
                                            ));
                                            ui.close();
                                        }
                                        if ui
                                            .button(loc.pick("重置/清空此页", "Reset / Clear Tab"))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::ResetBrushShelfTab(
                                                tab_key.clone(),
                                            ));
                                            ui.close();
                                        }
                                        ui.separator();
                                        if ui.button(loc.pick("删除", "Delete")).clicked() {
                                            actions.push(StudioAction::DeleteCustomBrushPreset(
                                                preset.id.clone(),
                                            ));
                                            ui.close();
                                        }
                                    });
                                } else {
                                    // Empty slot: recessed target for dragging or right-click creation
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(5),
                                        if pointer_over {
                                            p.accent_fill.gamma_multiply(0.45)
                                        } else {
                                            p.control_bg.gamma_multiply(0.28)
                                        },
                                    );
                                    let border = if pointer_over {
                                        Stroke::new(1.5, p.accent)
                                    } else {
                                        Stroke::new(
                                            1.0 / ppp.max(1.0),
                                            p.text_muted.gamma_multiply(0.18),
                                        )
                                    };
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(5),
                                        border,
                                        egui::StrokeKind::Inside,
                                    );
                                    let empty_tip = if is_custom {
                                        loc.pick(
                                            "空白格位：可拖入笔刷，或右键保存当前笔刷至此",
                                            "Empty slot: drop a brush here or right-click to save current brush",
                                        )
                                    } else {
                                        loc.pick(
                                            "空白格位：可拖入笔刷调整排列",
                                            "Empty slot: drop a brush here to arrange",
                                        )
                                    };
                                    let resp = resp.on_hover_text(empty_tip);
                                    resp.context_menu(|ui| {
                                        ui.menu_button(
                                            loc.pick("放入现有笔刷", "Place Existing Brush"),
                                            |ui| {
                                                for grp in BUILTIN_BRUSH_GROUPS {
                                                    ui.menu_button(
                                                        loc.pick(grp.short_zh, grp.short_en),
                                                        |ui| {
                                                            for entry in grp.presets {
                                                                if ui
                                                                    .button(loc.pick(
                                                                        entry.zh, entry.en,
                                                                    ))
                                                                    .clicked()
                                                                {
                                                                    actions.push(
                                                                        StudioAction::AddBrushToShelfTab {
                                                                            tab: tab_key.clone(),
                                                                            brush_ref: format!(
                                                                                "builtin:{}",
                                                                                entry.id
                                                                            ),
                                                                            slot: Some(slot_idx),
                                                                        },
                                                                    );
                                                                    ui.close();
                                                                }
                                                            }
                                                        },
                                                    );
                                                }
                                                if !vm.custom_presets.is_empty() {
                                                    ui.separator();
                                                    ui.menu_button(
                                                        loc.pick("自定义预设", "Custom Presets"),
                                                        |ui| {
                                                            for preset in &vm.custom_presets {
                                                                if ui.button(&preset.name).clicked()
                                                                {
                                                                    actions.push(
                                                                        StudioAction::AddBrushToShelfTab {
                                                                            tab: tab_key.clone(),
                                                                            brush_ref: format!(
                                                                                "custom:{}",
                                                                                preset.id
                                                                            ),
                                                                            slot: Some(slot_idx),
                                                                        },
                                                                    );
                                                                    ui.close();
                                                                }
                                                            }
                                                        },
                                                    );
                                                }
                                            },
                                        );
                                        if ui
                                            .button(loc.pick(
                                                "保存当前笔刷至此格",
                                                "Save Current Brush Here",
                                            ))
                                            .clicked()
                                        {
                                            actions.push(
                                                StudioAction::SaveCustomBrushPresetAtSlot {
                                                    slot: slot_idx,
                                                    tab: Some(tab_key.clone()),
                                                },
                                            );
                                            ui.close();
                                        }
                                        if slot_idx < slots.len()
                                            && ui
                                                .button(loc.pick(
                                                    "移除此空位",
                                                    "Remove Blank Slot",
                                                ))
                                                .clicked()
                                        {
                                            actions.push(
                                                StudioAction::RemoveBrushShelfBlankSlot {
                                                    tab: tab_key.clone(),
                                                    slot: slot_idx,
                                                },
                                            );
                                            ui.close();
                                        }
                                        if ui
                                            .button(loc.pick("紧缩空位", "Compact Gaps"))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::CompactBrushShelfTab(
                                                tab_key.clone(),
                                            ));
                                            ui.close();
                                        }
                                        if ui
                                            .button(loc.pick("重置/清空此页", "Reset / Clear Tab"))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::ResetBrushShelfTab(
                                                tab_key.clone(),
                                            ));
                                            ui.close();
                                        }
                                    });
                                }

                                if (slot_idx + 1) % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                });
        });

    // Draw floating drag ghost & commit drop on pointer release
    if let Some(from_slot) = active_drag_from {
        let primary_down = ui.input(|i| i.pointer.primary_down());
        if primary_down {
            if let (Some(pos), Some(label)) =
                (ui.input(|i| i.pointer.hover_pos()), dragged_ghost_label)
            {
                let painter = ui.ctx().layer_painter(LayerId::new(
                    Order::Tooltip,
                    Id::unique("brush_shelf_drag_ghost"),
                ));
                let ghost = Rect::from_min_size(pos + Vec2::new(8.0, 6.0), Vec2::new(66.0, 22.0));
                painter.rect_filled(ghost, CornerRadius::same(4), p.accent_fill);
                painter.rect_stroke(
                    ghost,
                    CornerRadius::same(4),
                    Stroke::new(1.0, p.accent),
                    egui::StrokeKind::Inside,
                );
                let mut job = egui::text::LayoutJob::simple_singleline(
                    label,
                    egui::FontId::proportional(10.0),
                    p.text_primary,
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(58.0);
                let galley = painter.layout_job(job);
                painter.galley(
                    Pos2::new(ghost.min.x + 4.0, ghost.center().y - galley.size().y * 0.5),
                    galley,
                    p.text_primary,
                );
            }
        } else {
            if let Some((target_tab, bref)) = dropped_on_tab {
                actions.push(StudioAction::AddBrushToShelfTab {
                    tab: target_tab,
                    brush_ref: bref,
                    slot: None,
                });
            } else if let Some(to_slot) = hovered_drop_slot {
                if to_slot != from_slot {
                    actions.push(StudioAction::MoveBrushShelfSlot {
                        tab: tab_key.clone(),
                        from_slot,
                        to_slot,
                    });
                }
            }
            state.brush_shelf_drag = None;
            state.brush_shelf_drag_ref = None;
        }
    }

    // SAI2-style bottom horizontal resize handle for brush shelf scroll area
    let (handle_rect, handle_resp) =
        ui.allocate_exact_size(Vec2::new(inner_w, 8.0), egui::Sense::click_and_drag());
    let handle_active = handle_resp.hovered() || handle_resp.dragged();
    if handle_active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    let pill_rect = Rect::from_center_size(handle_rect.center(), Vec2::new(28.0, 3.0));
    ui.painter().rect_filled(
        pill_rect,
        CornerRadius::same(2),
        if handle_active {
            p.accent
        } else {
            p.text_muted.gamma_multiply(0.45)
        },
    );
    let handle_resp = handle_resp.on_hover_text(loc.pick(
        "拖拽调整笔刷区高度（双击重置）",
        "Drag to resize brush shelf height (double-click to reset)",
    ));
    if handle_resp.double_clicked() {
        state.brush_shelf_drag_height = None;
        actions.push(StudioAction::SetBrushShelfHeight(
            BRUSH_SHELF_HEIGHT_DEFAULT,
        ));
    } else if handle_resp.dragged() {
        let base = state
            .brush_shelf_drag_height
            .unwrap_or(vm.workspace_layout.brush_shelf_height);
        let next = (base + handle_resp.drag_delta().y)
            .clamp(BRUSH_SHELF_HEIGHT_MIN, BRUSH_SHELF_HEIGHT_MAX);
        state.brush_shelf_drag_height = Some(next);
    } else if handle_resp.drag_stopped() {
        if let Some(final_h) = state.brush_shelf_drag_height.take() {
            actions.push(StudioAction::SetBrushShelfHeight(final_h));
        }
    }
    }); // end ui.scope(item_spacing.y = 0.0)

    if is_custom {
        if vm.custom_presets.is_empty() {
            ui.label(
                RichText::new(loc.pick(
                    "暂无自定义预设。点击上方 + 或右键空格保存，或用 ⋯ 导入笔刷包。",
                    "No custom presets yet. Click +, right-click an empty slot, or use ⋯ to import.",
                ))
                .size(10.0)
                .color(p.text_muted),
            );
        }
        render_custom_preset_editors(ui, loc, vm, state, actions, inner_w);
    }
}

pub(crate) fn pen_button_action_label(loc: Locale, action: PenButtonAction) -> &'static str {
    match action {
        PenButtonAction::Eyedropper => loc.pick("吸管取色", "Eyedropper"),
        PenButtonAction::PanCanvas => loc.pick("平移画布", "Pan Canvas"),
        PenButtonAction::ToggleEraser => loc.pick("临时橡皮", "Temp Eraser"),
        PenButtonAction::BrushResize => loc.pick("调节笔径", "Brush Size"),
        PenButtonAction::Undo => loc.pick("撤销", "Undo"),
        PenButtonAction::None => loc.pick("禁用", "Disabled"),
    }
}

fn render_global_pressure_section(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    egui::CollapsingHeader::new(
        RichText::new(loc.pick("数位板压感曲线与笔键", "Stylus Pressure & Buttons"))
            .size(11.0)
            .color(p.text_muted),
    )
    .icon(chevron_collapsing_icon)
    .default_open(false)
    .show(ui, |ui| {
        let curve = &vm.global_pressure_curve;
        let inner_w = ui.available_width().max(120.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(loc.pick("全局压感曲线", "Global Curve"))
                    .size(10.5)
                    .color(p.text_muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{:.0}% → {:.0}%",
                        vm.live_raw_pressure * 100.0,
                        vm.live_mapped_pressure * 100.0
                    ))
                    .monospace()
                    .size(10.0)
                    .color(p.accent),
                );
            });
        });

        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(inner_w, 112.0), egui::Sense::click_and_drag());
        let bg = if vm.dark_theme {
            Color32::from_rgb(0x16, 0x18, 0x1d)
        } else {
            Color32::from_rgb(0xf4, 0xf5, 0xf8)
        };
        ui.painter().rect_filled(rect, CornerRadius::same(7), bg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(7),
            stroke_subtle(p, ui.ctx().pixels_per_point()),
            egui::StrokeKind::Inside,
        );

        let plot = rect.shrink(8.0);
        let to_screen = |pt: [f32; 2]| -> Pos2 {
            Pos2::new(
                plot.min.x + pt[0].clamp(0.0, 1.0) * plot.width(),
                plot.max.y - pt[1].clamp(0.0, 1.0) * plot.height(),
            )
        };
        let grid_col = p.border_subtle.linear_multiply(0.55);
        for i in 1..4 {
            let frac = i as f32 / 4.0;
            let gx = plot.min.x + frac * plot.width();
            let gy = plot.min.y + frac * plot.height();
            ui.painter().line_segment(
                [Pos2::new(gx, plot.min.y), Pos2::new(gx, plot.max.y)],
                Stroke::new(0.75, grid_col),
            );
            ui.painter().line_segment(
                [Pos2::new(plot.min.x, gy), Pos2::new(plot.max.x, gy)],
                Stroke::new(0.75, grid_col),
            );
        }
        ui.painter().line_segment(
            [to_screen([0.0, 0.0]), to_screen([1.0, 1.0])],
            Stroke::new(1.0, p.text_muted.linear_multiply(0.45)),
        );

        let lut = curve.build_lut();
        let mut polyline = Vec::with_capacity(49);
        for step in 0..=48 {
            let x = step as f32 / 48.0;
            let y = GlobalPressureCurve::evaluate_lut(&lut, x);
            polyline.push(to_screen([x, y]));
        }
        ui.painter()
            .add(egui::Shape::line(polyline, Stroke::new(2.0, p.accent)));

        let live_pos = to_screen([vm.live_raw_pressure, vm.live_mapped_pressure]);
        ui.painter()
            .circle_filled(live_pos, 4.0, p.accent.linear_multiply(0.85));

        for (idx, pt) in curve.points.iter().enumerate() {
            let sp = to_screen(*pt);
            let active = state.pressure_curve_drag_idx == Some(idx);
            ui.painter().circle_filled(
                sp,
                if active { 5.5 } else { 4.2 },
                if active { p.accent } else { Color32::WHITE },
            );
            ui.painter().circle_stroke(
                sp,
                if active { 5.5 } else { 4.2 },
                Stroke::new(1.5, p.accent),
            );
        }

        if resp.drag_started() || resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                state.pressure_curve_drag_idx = curve
                    .points
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        to_screen(**a)
                            .distance_sq(pos)
                            .total_cmp(&to_screen(**b).distance_sq(pos))
                    })
                    .map(|(i, _)| i);
            }
        }
        if resp.dragged() {
            if let (Some(idx), Some(pos)) =
                (state.pressure_curve_drag_idx, resp.interact_pointer_pos())
            {
                let nx = ((pos.x - plot.min.x) / plot.width().max(1.0)).clamp(0.0, 1.0);
                let ny = ((plot.max.y - pos.y) / plot.height().max(1.0)).clamp(0.0, 1.0);
                let mut next = curve.clone();
                if idx == 0 {
                    next.points[0][1] = ny.clamp(0.0, 0.5);
                } else if idx == 3 {
                    next.points[3][1] = ny.clamp(0.5, 1.0);
                } else if idx == 1 || idx == 2 {
                    next.points[idx][0] = nx;
                    next.points[idx][1] = ny;
                }
                actions.push(StudioAction::SetGlobalPressureCurve(next.sanitized()));
            }
        }
        if resp.drag_stopped() {
            state.pressure_curve_drag_idx = None;
        }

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
                let is_cur = vm.global_pressure_curve == target;
                if ui
                    .selectable_label(is_cur, RichText::new(label).size(10.0))
                    .clicked()
                {
                    actions.push(StudioAction::ApplyPressureCurvePreset(preset));
                }
            }
        });

        ui.add_space(4.0);
        for (btn_idx, label, current) in [
            (1u8, loc.pick("笔侧键 1", "Pen Btn 1"), vm.pen_button_1),
            (2u8, loc.pick("笔侧键 2", "Pen Btn 2"), vm.pen_button_2),
        ] {
            ui.horizontal(|ui| {
                ui.label(RichText::new(label).size(10.5).color(p.text_muted));
                let combo_w = (ui.available_width() - 4.0).max(88.0);
                studio_combo(
                    ui,
                    p,
                    egui::ComboBox::from_id_salt(format!("pen_btn_combo_{btn_idx}"))
                        .width(combo_w)
                        .selected_text(
                            RichText::new(pen_button_action_label(loc, current)).size(10.5),
                        ),
                    |ui| {
                        for &opt in &PenButtonAction::ALL {
                            if ui
                                .selectable_label(current == opt, pen_button_action_label(loc, opt))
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
        let supported = saier_studio::stylus_backend::supported_backends();
        if supported.len() > 1 {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let label = loc.pick("数位笔驱动", "Stylus API");
                ui.label(RichText::new(label).size(10.5).color(p.text_muted));
                let combo_w = (ui.available_width() - 4.0).max(88.0);
                let backend_label = |b: StylusBackendPref| match b {
                    StylusBackendPref::Auto => loc.pick("自动 (Auto)", "Auto"),
                    StylusBackendPref::WindowsInk => "Windows Ink",
                    StylusBackendPref::Wintab => "Wintab",
                };
                let displayed =
                    saier_studio::stylus_backend::resolve_effective_backend(vm.stylus_backend);
                studio_combo(
                    ui,
                    p,
                    egui::ComboBox::from_id_salt("stylus_backend_combo")
                        .width(combo_w)
                        .selected_text(RichText::new(backend_label(displayed)).size(10.5)),
                    |ui| {
                        for &opt in supported {
                            if ui
                                .selectable_label(displayed == opt, backend_label(opt))
                                .clicked()
                            {
                                actions.push(StudioAction::SetStylusBackend(opt));
                            }
                        }
                    },
                );
            });
            let runtime_summary = vm.stylus_runtime.summary_label(matches!(loc, Locale::ZhCn));
            let runtime_color = if vm.stylus_runtime.fallback_reason.is_some() {
                p.warning
            } else {
                p.text_muted
            };
            ui.label(
                RichText::new(runtime_summary)
                    .size(9.5)
                    .color(runtime_color),
            );
        }
    });
}

fn panel_title(loc: Locale, panel: StudioPanelId) -> &'static str {
    match panel {
        StudioPanelId::ColorWheel => loc.pick("色彩轮", "Color Wheel"),
        StudioPanelId::BrushProps => loc.pick("笔刷与工具", "Brush & Tool"),
        StudioPanelId::Navigator => loc.pick("导航器", "Navigator"),
        StudioPanelId::Layers => loc.pick("图层管理", "Layers"),
    }
}

fn compute_dock_slot_heights(
    total_h: f32,
    ratio: f32,
    splitter_h: f32,
    min_top_h: f32,
    min_bottom_h: f32,
) -> (f32, f32) {
    let usable = (total_h - splitter_h).max(0.0);
    if usable <= min_top_h + min_bottom_h {
        let r = ratio.clamp(0.2, 0.8);
        let top_h = (usable * r).max(0.0);
        let bottom_h = (usable - top_h).max(0.0);
        return (top_h, bottom_h);
    }
    let top_h = (usable * ratio).clamp(min_top_h, usable - min_bottom_h);
    let bottom_h = (usable - top_h).max(0.0);
    (top_h, bottom_h)
}

fn render_dock_section_header(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    panel: StudioPanelId,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let collapsed = vm.workspace_layout.is_collapsed(panel);
    let current_side = vm.workspace_layout.panel_side(panel);
    let row_w = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(row_w, 28.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_height(28.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            if chevron_toggle_button(
                ui,
                collapsed,
                p.text_muted,
                p.ghost_hover,
                loc.pick("折叠 / 展开面板", "Collapse / Expand"),
            )
            .clicked()
            {
                actions.push(StudioAction::TogglePanelCollapsed(panel));
            }
            ui.label(title_text(ui.ctx(), panel_title(loc, panel), 12.0).color(p.text_primary));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let swap_tip = match current_side {
                    DockSide::Left => loc.pick("移至右侧停靠栏", "Move to Right Dock"),
                    DockSide::Right => loc.pick("移至左侧停靠栏", "Move to Left Dock"),
                };
                if dock_swap_button(ui, p.text_muted, p.ghost_hover, swap_tip).clicked() {
                    actions.push(StudioAction::TogglePanelSide(panel));
                }
                if dock_float_button(
                    ui,
                    p.text_muted,
                    p.ghost_hover,
                    loc.pick("弹出浮动窗口", "Float Panel"),
                )
                .clicked()
                {
                    actions.push(StudioAction::TogglePanelFloating(panel));
                }
            });
        },
    );
}

fn render_dock_panel_body(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    panel: StudioPanelId,
    actions: &mut Vec<StudioAction>,
) {
    match panel {
        StudioPanelId::ColorWheel => {
            let inner_w = ui.available_width();
            render_color_popover(
                ui,
                &mut state.color_wheel,
                vm,
                (inner_w - 16.0).clamp(136.0, 212.0),
                p,
                actions,
            );
        }
        StudioPanelId::BrushProps => {
            render_brush_properties_section(ui, p, vm, state, actions);
        }
        StudioPanelId::Navigator => {
            render_navigator_section(ui, p, vm, state, actions);
        }
        StudioPanelId::Layers => {
            render_layers_section(ui, p, vm, state, actions);
        }
    }
}

fn render_dock_splitter(
    ui: &mut Ui,
    p: &ThemePalette,
    id_salt: &str,
    ratio: &mut f32,
    default_ratio: f32,
    usable_h: f32,
    top_h: f32,
) -> bool {
    let w = ui.available_width().max(1.0);
    let (_, rect) = ui.allocate_space(Vec2::new(w, 8.0));
    let resp = ui
        .interact(
            rect,
            ui.make_persistent_id(id_salt),
            egui::Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
    if resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        *ratio = ((top_h + resp.drag_delta().y) / usable_h.max(1.0)).clamp(0.16, 0.82);
    }
    if resp.double_clicked() {
        *ratio = default_ratio;
    }
    if ui.is_rect_visible(rect) {
        let cy = rect.center().y;
        ui.painter().line_segment(
            [Pos2::new(rect.min.x, cy), Pos2::new(rect.max.x, cy)],
            Stroke::new(1.0, p.divider),
        );
        let grip_col = if resp.dragged() {
            p.accent
        } else if resp.hovered() {
            p.border_control_hover
        } else {
            p.border_subtle
        };
        let grip_rect = Rect::from_center_size(rect.center(), Vec2::new(28.0, 2.5));
        ui.painter()
            .rect_filled(grip_rect, CornerRadius::same(2), grip_col);
    }
    resp.drag_stopped() || resp.double_clicked()
}

#[allow(clippy::too_many_arguments)]
fn render_dock_slot(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    side: DockSide,
    panel: StudioPanelId,
    slot_h: f32,
    item_spacing_y: f32,
    actions: &mut Vec<StudioAction>,
) {
    let avail_w = ui.available_width().max(1.0);
    let slot_h = slot_h.max(0.0);
    ui.allocate_ui_with_layout(
        Vec2::new(avail_w, slot_h),
        egui::Layout::top_down(egui::Align::LEFT),
        |ui| {
            ui.spacing_mut().item_spacing.y = item_spacing_y;
            let clip = ui.max_rect().intersect(ui.clip_rect());
            ui.set_clip_rect(clip);
            render_dock_section_header(ui, p, vm, panel, actions);
            if !vm.workspace_layout.is_collapsed(panel) {
                ui.add_space(2.0);
                let scroll_h = ui.available_height().max(32.0);
                ScrollArea::vertical()
                    .id_salt((side, panel, "slot_scroll"))
                    .auto_shrink([false, false])
                    .max_height(scroll_h)
                    .show(ui, |ui| {
                        render_dock_panel_body(ui, p, vm, state, panel, actions);
                    });
            }
        },
    );
}

fn render_dock_column(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    side: DockSide,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let panels = vm.workspace_layout.panels_for_side(side);
    if panels.is_empty() {
        ui.add_space(12.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(
                    loc.pick("所有面板已移至另一侧", "All panels moved to opposite dock"),
                )
                .size(11.0)
                .color(p.text_muted),
            );
            ui.add_space(6.0);
            if ui
                .compact_button(p, loc.pick("恢复 SAI2 经典布局", "Reset to SAI2 Classic"))
                .clicked()
            {
                actions.push(StudioAction::SetWorkspacePreset(
                    saier_studio::prefs::WorkspacePreset::Sai2Classic,
                ));
            }
        });
        return;
    }

    const COLLAPSED_HEIGHT: f32 = 28.0;
    const SPLITTER_HEIGHT: f32 = 8.0;

    let item_spacing_y = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    let total_h = ui.available_height().max(0.0);
    let top = panels[0];
    let rest = &panels[1..];
    let top_collapsed = vm.workspace_layout.is_collapsed(top);
    let lower_collapsed = rest
        .iter()
        .filter(|&&panel| vm.workspace_layout.is_collapsed(panel))
        .count();
    let lower_expanded = rest.len() - lower_collapsed;
    let lower_headers_h = lower_collapsed as f32 * COLLAPSED_HEIGHT;

    let (default_ratio, ratio_state, splitter_id) = match side {
        DockSide::Left => (0.42, state.left_dock_split_ratio, "left_dock_splitter"),
        DockSide::Right => (0.28, state.right_dock_split_ratio, "right_dock_splitter"),
    };
    let mut ratio = ratio_state;
    let show_splitter = !top_collapsed && lower_expanded > 0;
    let (top_h, lower_expanded_h) = if top_collapsed {
        (
            COLLAPSED_HEIGHT,
            (total_h - COLLAPSED_HEIGHT - lower_headers_h).max(0.0),
        )
    } else if lower_expanded == 0 {
        ((total_h - lower_headers_h).max(0.0), 0.0)
    } else {
        compute_dock_slot_heights(
            (total_h - lower_headers_h).max(0.0),
            ratio,
            SPLITTER_HEIGHT,
            148.0,
            160.0,
        )
    };

    render_dock_slot(ui, p, vm, state, side, top, top_h, item_spacing_y, actions);
    if show_splitter {
        let splitter_committed = render_dock_splitter(
            ui,
            p,
            splitter_id,
            &mut ratio,
            default_ratio,
            top_h + lower_expanded_h,
            top_h,
        );
        match side {
            DockSide::Left => state.left_dock_split_ratio = ratio,
            DockSide::Right => state.right_dock_split_ratio = ratio,
        }
        if splitter_committed {
            actions.push(StudioAction::SetDockMetrics {
                left_width: None,
                right_width: None,
                left_split_ratio: (side == DockSide::Left).then_some(ratio),
                right_split_ratio: (side == DockSide::Right).then_some(ratio),
            });
        }
    }

    for &panel in rest {
        let height = if vm.workspace_layout.is_collapsed(panel) {
            COLLAPSED_HEIGHT
        } else {
            lower_expanded_h / lower_expanded as f32
        };
        render_dock_slot(
            ui,
            p,
            vm,
            state,
            side,
            panel,
            height,
            item_spacing_y,
            actions,
        );
    }
}

fn render_floating_panels(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    canvas_rect: Rect,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let floating = vm.workspace_layout.floating_panels();
    if floating.is_empty() {
        return;
    }
    let pointer_any_down = ctx.input(|i| i.pointer.any_down());

    for (idx, panel) in floating.into_iter().enumerate() {
        let saved = vm.workspace_layout.floating_rect(panel);
        let previous = state.observed_floating_rects.insert(panel, saved);
        let rect_restored = previous.is_some_and(|prev| prev != saved)
            && match state.submitted_floating_rects.remove(&panel) {
                Some(submitted) => saved != Some(submitted),
                None => true,
            };
        let epoch = state.floating_panel_epochs.entry(panel).or_default();
        if rect_restored {
            *epoch = epoch.wrapping_add(1);
        }
        let epoch = *epoch;
        let default_w = match panel {
            StudioPanelId::ColorWheel => 248.0,
            StudioPanelId::BrushProps => 268.0,
            StudioPanelId::Navigator => 256.0,
            StudioPanelId::Layers => 280.0,
        };
        let default_h = match panel {
            StudioPanelId::ColorWheel => 280.0,
            StudioPanelId::BrushProps => 380.0,
            StudioPanelId::Navigator => 220.0,
            StudioPanelId::Layers => 340.0,
        };
        let offset = (idx as f32) * 26.0;
        let default_pos = saved.map_or_else(
            || {
                Pos2::new(
                    (canvas_rect.min.x + 24.0 + offset)
                        .min((canvas_rect.max.x - default_w).max(16.0)),
                    (canvas_rect.min.y + 24.0 + offset)
                        .min((canvas_rect.max.y - default_h).max(48.0)),
                )
            },
            |r| Pos2::new(r.x, r.y),
        );
        let default_size = saved.map_or_else(
            || Vec2::new(default_w, default_h),
            |r| Vec2::new(r.width, r.height),
        );

        let win_resp = egui::Window::new(panel_title(loc, panel))
            .id(egui::Id::unique((
                "saier_floating_panel",
                panel.as_str(),
                epoch,
            )))
            .title_bar(false)
            .default_pos(default_pos)
            .default_size(default_size)
            .min_width(200.0)
            .min_height(140.0)
            .resizable(true)
            .frame(floating_card_frame(p))
            .show(ctx, |ui| {
                // Unified 28px header: semibold title + dock-left / dock-right / hide ghost icons.
                let row_w = ui.available_width();
                ui.allocate_ui_with_layout(
                    Vec2::new(row_w, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_height(28.0);
                        ui.spacing_mut().item_spacing.x = 2.0;
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(
                                title_text(ui.ctx(), panel_title(loc, panel), 12.0)
                                    .color(p.text_primary),
                            )
                            .selectable(false),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ghost_icon_button(
                                ui,
                                p,
                                GlyphKind::Close,
                                22.0,
                                loc.pick("隐藏面板", "Hide Panel"),
                            )
                            .clicked()
                            {
                                actions.push(StudioAction::SetPanelHidden {
                                    panel,
                                    hidden: true,
                                });
                            }
                            for (side, glyph, tip) in [
                                (
                                    DockSide::Right,
                                    GlyphKind::DockRight,
                                    loc.pick("停靠到右侧", "Dock Right"),
                                ),
                                (
                                    DockSide::Left,
                                    GlyphKind::DockLeft,
                                    loc.pick("停靠到左侧", "Dock Left"),
                                ),
                            ] {
                                if ghost_icon_button(ui, p, glyph, 22.0, tip).clicked() {
                                    actions.push(StudioAction::DockPanelToSide { panel, side });
                                }
                            }
                        });
                    },
                );
                ui.add_space(2.0);
                egui::ScrollArea::vertical()
                    .id_salt(("floating_scroll", panel.as_str()))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        render_dock_panel_body(ui, p, vm, state, panel, actions);
                    });
            });

        if let Some(inner) = win_resp {
            let rect = inner.response.rect;
            let current = saier_studio::prefs::FloatingPanelRect {
                x: rect.min.x,
                y: rect.min.y,
                width: rect.width(),
                height: rect.height(),
            };
            let changed = saved.is_none_or(|prev| {
                (prev.x - current.x).abs() >= 1.0
                    || (prev.y - current.y).abs() >= 1.0
                    || (prev.width - current.width).abs() >= 1.0
                    || (prev.height - current.height).abs() >= 1.0
            });
            if !rect_restored && changed && !pointer_any_down {
                state.submitted_floating_rects.insert(panel, current);
                actions.push(StudioAction::SetFloatingPanelRect {
                    panel,
                    rect: current,
                });
            }
        }
    }
}

fn render_split_preview_pane(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let mode = vm.workspace_layout.split_view;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (m, label) in [
            (SplitViewMode::CanvasPreview, loc.pick("全图", "Full")),
            (SplitViewMode::CanvasMirror, loc.pick("镜像", "Mirror")),
            (SplitViewMode::ReferencePane, loc.pick("参考图", "Ref")),
        ] {
            if ui
                .selectable_label(mode == m, RichText::new(label).size(10.5))
                .clicked()
            {
                actions.push(StudioAction::SetSplitViewMode(m));
            }
        }
        if matches!(
            mode,
            SplitViewMode::CanvasPreview | SplitViewMode::CanvasMirror
        ) && ui
            .selectable_label(
                vm.workspace_layout.split_grayscale,
                RichText::new(loc.pick("灰度", "Gray")).size(10.5),
            )
            .on_hover_text(loc.pick("检查素描关系与明暗对比", "Check grayscale values"))
            .clicked()
        {
            actions.push(StudioAction::ToggleSplitGrayscale);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ghost_icon_button(
                ui,
                p,
                GlyphKind::Close,
                20.0,
                loc.pick("关闭分屏视图", "Close Split View"),
            )
            .clicked()
            {
                actions.push(StudioAction::SetSplitViewMode(SplitViewMode::Off));
            }
        });
    });
    ui.separator();

    match mode {
        SplitViewMode::Off => {}
        SplitViewMode::ReferencePane => {
            ScrollArea::vertical()
                .id_salt("split_ref_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    render_reference_image_contents(ui, p, vm, state, actions, true);
                });
        }
        SplitViewMode::CanvasPreview | SplitViewMode::CanvasMirror => {
            let mirror = mode == SplitViewMode::CanvasMirror;
            let tex = state
                .split_preview_tex
                .as_ref()
                .or(state.navigator_tex.as_ref());
            let cw = (vm.canvas_width.max(1)) as f32;
            let ch = (vm.canvas_height.max(1)) as f32;
            let avail = ui.available_size();
            let scale = (avail.x / cw).min((avail.y - 24.0).max(80.0) / ch);
            let draw_w = (cw * scale).max(60.0);
            let draw_h = (ch * scale).max(60.0);
            ui.vertical_centered(|ui| {
                let (rect, resp) = ui
                    .allocate_exact_size(Vec2::new(draw_w, draw_h), egui::Sense::click_and_drag());
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(6),
                    Color32::from_rgb(0x16, 0x18, 0x1c),
                );
                if let Some(t) = tex {
                    let uv = if mirror {
                        Rect::from_min_max(Pos2::new(1.0, 0.0), Pos2::new(0.0, 1.0))
                    } else {
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
                    };
                    ui.painter().image(t.id(), rect, uv, Color32::WHITE);
                }
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(6),
                    stroke_subtle(p, ui.ctx().pixels_per_point()),
                    egui::StrokeKind::Inside,
                );
                // Show subtle active viewport framing box relative to the document.
                let cr = state.last_canvas_rect;
                if cr.is_positive() && vm.zoom > 0.01 {
                    let u0 =
                        ((cr.min.x - vm.canvas_bounds_screen[0]) / (cw * vm.zoom)).clamp(0.0, 1.0);
                    let v0 =
                        ((cr.min.y - vm.canvas_bounds_screen[1]) / (ch * vm.zoom)).clamp(0.0, 1.0);
                    let u1 =
                        ((cr.max.x - vm.canvas_bounds_screen[0]) / (cw * vm.zoom)).clamp(0.0, 1.0);
                    let v1 =
                        ((cr.max.y - vm.canvas_bounds_screen[1]) / (ch * vm.zoom)).clamp(0.0, 1.0);
                    let (ru0, ru1) = if mirror {
                        (1.0 - u1, 1.0 - u0)
                    } else {
                        (u0, u1)
                    };
                    let view_box = Rect::from_min_max(
                        Pos2::new(
                            rect.min.x + ru0 * rect.width(),
                            rect.min.y + v0 * rect.height(),
                        ),
                        Pos2::new(
                            rect.min.x + ru1 * rect.width(),
                            rect.min.y + v1 * rect.height(),
                        ),
                    );
                    if view_box.width() > 2.0 && view_box.height() > 2.0 {
                        ui.painter().rect_stroke(
                            view_box,
                            CornerRadius::same(2),
                            Stroke::new(1.2, p.accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                if (resp.clicked() || resp.dragged()) && rect.width() > 1.0 && rect.height() > 1.0 {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let mut u = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                        if mirror {
                            u = 1.0 - u;
                        }
                        let v = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                        actions.push(StudioAction::PanToDocPoint(u * cw, v * ch));
                    }
                }
            });
            ui.add_space(4.0);
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(if mirror {
                        loc.pick(
                            "镜像总览 · 点击或拖拽定位画布",
                            "Mirrored Overview · Click/Drag to Pan",
                        )
                    } else {
                        loc.pick(
                            "全图总览 · 点击或拖拽定位画布",
                            "Full Overview · Click/Drag to Pan",
                        )
                    })
                    .size(10.0)
                    .color(p.text_muted),
                );
            });
        }
    }
}

fn render_navigator_section(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let inner_w = ui.available_width();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(loc.pick("视图预览", "Preview"))
                .size(11.0)
                .color(p.text_muted),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let deg = vm.rotation_rad.to_degrees().round();
            let flag = match (vm.flip_h, deg.abs() > 0.5) {
                (true, true) => format!("{} · {deg:+.0}°", loc.pick("镜像", "Flip")),
                (true, false) => loc.pick("已水平镜像", "Flipped H").to_owned(),
                (false, true) => format!("{} {deg:+.0}°", loc.pick("旋转", "Rot")),
                (false, false) => format!("{}×{}", vm.canvas_width, vm.canvas_height),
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
            .stroke(Stroke::new(1.0, p.border_subtle))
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
                    stroke_subtle(p, ui.ctx().pixels_per_point()),
                    egui::StrokeKind::Inside,
                );
                if (resp.clicked() || resp.dragged()) && rect.width() > 1.0 && rect.height() > 1.0 {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let u = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
                        let v = ((pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
                        actions.push(StudioAction::PanToDocPoint(
                            u * (vm.canvas_width as f32),
                            v * (vm.canvas_height as f32),
                        ));
                    }
                }
                resp.on_hover_text(
                    loc.pick("点击或拖拽画布缩略图快速定位", "Click or drag to pan"),
                );
            });
    });

    ui.add_space(4.0);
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
            if ui
                .add(StudioButton::new(
                    p,
                    ButtonVariant::Ghost,
                    ButtonSize::Compact,
                    format!("{:.0} DPI", vm.canvas_dpi),
                ))
                .on_hover_text(loc.pick(
                    "切换画布分辨率 (72/150/300/600 DPI)",
                    "Cycle DPI (72/150/300/600)",
                ))
                .clicked()
            {
                let next_dpi = if vm.canvas_dpi < 140.0 {
                    150.0
                } else if vm.canvas_dpi < 290.0 {
                    300.0
                } else if vm.canvas_dpi < 590.0 {
                    600.0
                } else {
                    72.0
                };
                actions.push(StudioAction::SetCanvasDpi(next_dpi));
            }
        });
    });
}

fn render_layers_section(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let inner_w = ui.available_width();

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
        if ui
            .button(RichText::new(loc.pick("+ 栅格", "+ Raster")).size(10.5))
            .on_hover_text(loc.pick("新建栅格图层", "New Raster Layer"))
            .clicked()
        {
            actions.push(StudioAction::AddRasterLayer);
        }
        if ui
            .button(RichText::new(loc.pick("+ 矢量", "+ Vec")).size(10.5))
            .on_hover_text(loc.pick("新建矢量图层", "New Vector Layer"))
            .clicked()
        {
            actions.push(StudioAction::AddVectorLayer);
        }
        if ui
            .button(RichText::new(loc.pick("+ 文字", "+ Text")).size(10.5))
            .on_hover_text(loc.pick("新建可编辑文字图层", "New Editable Text Layer"))
            .clicked()
        {
            let font_family = vm
                .system_fonts
                .first()
                .cloned()
                .unwrap_or_else(|| "Default".to_owned());
            actions.push(StudioAction::AddTextLayer(TextLayerSpec {
                text: vm.text_tool_content.clone(),
                font_family,
                font_size: vm.text_tool_size,
                color: vm.color,
                x: (vm.canvas_width as f32 * 0.25).max(32.0),
                y: (vm.canvas_height as f32 * 0.25).max(32.0),
                ..TextLayerSpec::default()
            }));
        }
        if ui
            .button(RichText::new(loc.pick("+ 尺规", "+ Ruler")).size(10.5))
            .on_hover_text(loc.pick("新建独立透视尺规图层", "New Independent Ruler Layer"))
            .clicked()
        {
            actions.push(StudioAction::AddRulerLayer(RulerLayerKind::Perspective2P));
        }
        if ui
            .button(RichText::new(loc.pick("+ 调色", "+ Adj")).size(10.5))
            .on_hover_text(loc.pick("新建色相/饱和度调整图层", "New Adjustment Layer"))
            .clicked()
        {
            actions.push(StudioAction::AddAdjustmentLayer(
                AdjustmentSpec::HueSaturation {
                    hue: 0.0,
                    saturation: 0.0,
                    lightness: 0.0,
                },
            ));
        }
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
            studio_combo(
                ui,
                p,
                egui::ComboBox::from_id_salt("layer_blend_combo")
                    .width(combo_w)
                    .selected_text(
                        RichText::new(i18n::blend_label(loc, active.blend_mode)).size(11.0),
                    ),
                |ui| {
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
                },
            );
        });

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
            let mut clip = active.clipping_mask;
            if studio_checkbox(
                ui,
                p,
                &mut clip,
                RichText::new(loc.pick("剪贴蒙版", "Clip")).size(10.5),
            )
            .on_hover_text(loc.pick("剪贴至下方图层轮廓", "Clip to layer below"))
            .changed()
            {
                actions.push(StudioAction::SetLayerClipping(active.id, clip));
            }
            let mut lock_a = active.lock_alpha;
            if studio_checkbox(
                ui,
                p,
                &mut lock_a,
                RichText::new(loc.pick("保护透明", "Lock α")).size(10.5),
            )
            .on_hover_text(loc.pick("保护不透明区域不被涂出", "Lock transparent pixels"))
            .changed()
            {
                actions.push(StudioAction::SetLayerLockAlpha(active.id, lock_a));
            }
            let mut locked = active.locked;
            if studio_checkbox(
                ui,
                p,
                &mut locked,
                RichText::new(loc.pick("锁定", "Lock")).size(10.5),
            )
            .on_hover_text(loc.pick("防止误修改此图层", "Prevent edits on this layer"))
            .changed()
            {
                actions.push(StudioAction::SetLayerLocked(active.id, locked));
            }
            let mut sel_src = active.selection_source;
            if studio_checkbox(
                ui,
                p,
                &mut sel_src,
                RichText::new(loc.pick("选区源", "Sel Src")).size(10.5),
            )
            .on_hover_text(loc.pick(
                "设为魔棒/填充参考选区源图层",
                "Mark as reference layer for Magic Wand / Fill",
            ))
            .changed()
            {
                actions.push(StudioAction::SetLayerSelectionSource(active.id, sel_src));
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
        // SAI2 Watercolor Edge + Paper Texture + Layer Mask + Folder Nesting Controls
        if !active.is_adjustment {
            let doc = vm
                .tabs
                .get(vm.active_tab_index)
                .map(|t| (t.id, t.document_generation));
            if active.ruler_spec.is_none() {
                // Commit once on release: a layer property change rebuilds the composite.
                let key = ui.make_persistent_id(("fringe", doc, active.id));
                let mut fringe = ui
                    .data(|d| d.get_temp::<f32>(key))
                    .unwrap_or(active.watercolor_fringe);
                let (changed, response) = slider_row_response(
                    ui,
                    p,
                    loc.pick("水彩边缘", "Watercolor Edge"),
                    &format!("{:.0}%", fringe * 100.0),
                    &mut fringe,
                    0.0..=1.0,
                );
                if response.dragged() {
                    ui.data_mut(|d| d.insert_temp(key, fringe));
                } else {
                    ui.data_mut(|d| d.remove::<f32>(key));
                    if (changed || response.drag_stopped()) && fringe != active.watercolor_fringe {
                        actions.push(StudioAction::SetLayerWatercolorFringe {
                            id: active.id,
                            fringe,
                        });
                    }
                }
                if fringe > 0.001 || active.watercolor_fringe > 0.001 {
                    let radius_key = ui.make_persistent_id(("fringe_radius", doc, active.id));
                    let mut radius = ui
                        .data(|d| d.get_temp::<f32>(radius_key))
                        .unwrap_or(active.watercolor_fringe_radius);
                    let (r_changed, r_response) = slider_row_response(
                        ui,
                        p,
                        loc.pick("边缘宽度", "Edge Width"),
                        &format!("{radius:.1} px"),
                        &mut radius,
                        1.0..=15.0,
                    );
                    if r_response.dragged() {
                        ui.data_mut(|d| d.insert_temp(radius_key, radius));
                    } else {
                        ui.data_mut(|d| d.remove::<f32>(radius_key));
                        if (r_changed || r_response.drag_stopped())
                            && (radius - active.watercolor_fringe_radius).abs() > 1e-3
                        {
                            actions.push(StudioAction::SetLayerWatercolorFringeRadius {
                                id: active.id,
                                radius,
                            });
                        }
                    }
                }
            }
            let cur_paper_kind = active
                .paper_texture
                .as_ref()
                .map_or("none", |t| t.kind.as_str());
            let saved_paper_strength = active.paper_texture.as_ref().map_or(0.35, |t| t.strength);
            let saved_paper_scale = active.paper_texture.as_ref().map_or(1.0, |t| t.scale);
            let str_key = ui.make_persistent_id(("paper_str", doc, active.id));
            let scale_key = ui.make_persistent_id(("paper_scale", doc, active.id));
            let mut cur_paper_strength = ui
                .data(|d| d.get_temp::<f32>(str_key))
                .unwrap_or(saved_paper_strength);
            let mut cur_paper_scale = ui
                .data(|d| d.get_temp::<f32>(scale_key))
                .unwrap_or(saved_paper_scale);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(loc.pick("画纸质感", "Paper")).size(10.5));
                for (kind_id, zh, en) in [
                    ("none", "无", "None"),
                    ("canvas", "画布", "Canvas"),
                    ("watercolor", "水彩纸", "Watercolor"),
                    ("paper", "和纸", "Paper"),
                    ("noise", "细砂", "Grain"),
                ] {
                    if ui
                        .selectable_label(cur_paper_kind == kind_id, loc.pick(zh, en))
                        .clicked()
                    {
                        let tex = if kind_id == "none" {
                            None
                        } else {
                            Some(saier_scene::LayerPaperTexture {
                                kind: kind_id.to_owned(),
                                scale: cur_paper_scale,
                                strength: cur_paper_strength.max(0.25),
                            })
                        };
                        actions.push(StudioAction::SetLayerPaperTexture {
                            id: active.id,
                            texture: tex,
                        });
                    }
                }
            });
            if cur_paper_kind != "none" && !cur_paper_kind.is_empty() {
                let (s_changed, s_response) = slider_row_response(
                    ui,
                    p,
                    loc.pick("纸纹强度", "Paper Str"),
                    &format!("{:.0}%", cur_paper_strength * 100.0),
                    &mut cur_paper_strength,
                    0.0..=1.0,
                );
                if s_response.dragged() {
                    ui.data_mut(|d| d.insert_temp(str_key, cur_paper_strength));
                } else {
                    ui.data_mut(|d| d.remove::<f32>(str_key));
                    if (s_changed || s_response.drag_stopped())
                        && (cur_paper_strength - saved_paper_strength).abs() > 1e-3
                    {
                        actions.push(StudioAction::SetLayerPaperTexture {
                            id: active.id,
                            texture: Some(saier_scene::LayerPaperTexture {
                                kind: cur_paper_kind.to_owned(),
                                scale: cur_paper_scale,
                                strength: cur_paper_strength,
                            }),
                        });
                    }
                }
                let (sc_changed, sc_response) = slider_row_response(
                    ui,
                    p,
                    loc.pick("纸纹缩放", "Paper Scale"),
                    &format!("{:.0}%", cur_paper_scale * 100.0),
                    &mut cur_paper_scale,
                    saier_scene::MIN_LAYER_PAPER_SCALE..=saier_scene::MAX_LAYER_PAPER_SCALE,
                );
                if sc_response.dragged() {
                    ui.data_mut(|d| d.insert_temp(scale_key, cur_paper_scale));
                } else {
                    ui.data_mut(|d| d.remove::<f32>(scale_key));
                    if (sc_changed || sc_response.drag_stopped())
                        && (cur_paper_scale - saved_paper_scale).abs() > 1e-3
                    {
                        actions.push(StudioAction::SetLayerPaperTexture {
                            id: active.id,
                            texture: Some(saier_scene::LayerPaperTexture {
                                kind: cur_paper_kind.to_owned(),
                                scale: cur_paper_scale,
                                strength: cur_paper_strength,
                            }),
                        });
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 3.0);
                if ui
                    .add_enabled(
                        active.has_wet_media,
                        egui::Button::new(
                            RichText::new(loc.pick("吹干图层", "Dry Layer")).size(10.5),
                        ),
                    )
                    .on_hover_text(loc.pick(
                        "吹干当前图层的水彩湿度（保留厚涂凹凸）",
                        "Dry wet watercolor on the active layer (preserves impasto height)",
                    ))
                    .clicked()
                {
                    actions.push(StudioAction::DryActiveLayer);
                }
                if active.has_wet_media {
                    ui.label(
                        RichText::new(loc.pick("未干水彩", "Wet"))
                            .size(10.0)
                            .color(p.accent),
                    );
                }
                if active.has_impasto_media {
                    ui.label(
                        RichText::new(loc.pick("含厚涂浮雕", "Impasto"))
                            .size(10.0)
                            .color(p.text_muted),
                    );
                }
            });
            egui::CollapsingHeader::new(
                RichText::new(loc.pick("厚涂光照", "Impasto Lighting"))
                    .size(10.5)
                    .color(p.accent),
            )
            .icon(chevron_collapsing_icon)
            .default_open(false)
            .show(ui, |ui| {
                let mut lighting = vm.impasto_lighting;
                let mut preview_changed = false;
                let mut commit_now = false;
                if toggle_switch(
                    ui,
                    p,
                    &mut lighting.enabled,
                    RichText::new(loc.pick("厚涂浮雕光照", "Impasto Relief Shading")).size(10.5),
                )
                .changed()
                {
                    commit_now = true;
                }
                let mut azimuth = lighting.azimuth_deg;
                let (az_changed, az_resp) = slider_row_response(
                    ui,
                    p,
                    loc.pick("光照方位角", "Light Azimuth"),
                    &format!("{azimuth:.0}°"),
                    &mut azimuth,
                    0.0..=360.0,
                );
                if az_changed {
                    lighting.azimuth_deg = azimuth;
                    if az_resp.dragged() {
                        preview_changed = true;
                    } else {
                        commit_now = true;
                    }
                }
                if az_resp.drag_stopped() {
                    commit_now = true;
                }

                let mut elevation = lighting.elevation_deg;
                let (el_changed, el_resp) = slider_row_response(
                    ui,
                    p,
                    loc.pick("光照仰角", "Light Elevation"),
                    &format!("{elevation:.0}°"),
                    &mut elevation,
                    10.0..=85.0,
                );
                if el_changed {
                    lighting.elevation_deg = elevation;
                    if el_resp.dragged() {
                        preview_changed = true;
                    } else {
                        commit_now = true;
                    }
                }
                if el_resp.drag_stopped() {
                    commit_now = true;
                }

                let mut strength = lighting.strength;
                let (st_changed, st_resp) = slider_row_response(
                    ui,
                    p,
                    loc.pick("浮雕强度", "Relief Strength"),
                    &format!("{:.0}%", strength * 100.0),
                    &mut strength,
                    0.0..=3.0,
                );
                if st_changed {
                    lighting.strength = strength;
                    if st_resp.dragged() {
                        preview_changed = true;
                    } else {
                        commit_now = true;
                    }
                }
                if st_resp.drag_stopped() {
                    commit_now = true;
                }

                let mut specular = lighting.specular;
                let (sp_changed, sp_resp) = slider_row_response(
                    ui,
                    p,
                    loc.pick("高光强度", "Specular"),
                    &format!("{:.0}%", specular * 100.0),
                    &mut specular,
                    0.0..=2.0,
                );
                if sp_changed {
                    lighting.specular = specular;
                    if sp_resp.dragged() {
                        preview_changed = true;
                    } else {
                        commit_now = true;
                    }
                }
                if sp_resp.drag_stopped() {
                    commit_now = true;
                }

                if commit_now {
                    actions.push(StudioAction::SetImpastoLighting(lighting));
                } else if preview_changed {
                    actions.push(StudioAction::PreviewImpastoLighting(lighting));
                }
            });
        }
        if vm.selected_layer_ids.len() >= 2 {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        loc.pick("多选", "Sel"),
                        vm.selected_layer_ids.len()
                    ))
                    .size(10.5)
                    .color(p.accent),
                );
                if ui.compact_button(p, loc.pick("编组", "Group")).clicked() {
                    actions.push(StudioAction::GroupSelectedLayers);
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 3.0);
            if !active.has_mask {
                if ui.compact_button(p, loc.pick("+ 蒙版", "+ Mask")).clicked() {
                    actions.push(StudioAction::AddLayerMask(active.id));
                }
            } else {
                if ui
                    .selectable_label(active.editing_mask, loc.pick("画蒙版", "Edit Mask"))
                    .clicked()
                {
                    actions.push(StudioAction::ToggleEditLayerMask(active.id));
                }
                if ui
                    .selectable_label(active.mask_enabled, loc.pick("启用蒙版", "Mask On"))
                    .clicked()
                {
                    actions.push(StudioAction::ToggleLayerMaskEnabled(active.id));
                }
                if ui
                    .compact_button(p, loc.pick("删蒙版", "Del Mask"))
                    .clicked()
                {
                    actions.push(StudioAction::DeleteLayerMask(active.id));
                }
            }
            if active.depth > 0 && ui.compact_button(p, loc.pick("移出组", "Unnest")).clicked() {
                actions.push(StudioAction::MoveLayerOutOfGroup(active.id));
            }
            if let Some(target_group) = vm
                .layers
                .iter()
                .find(|l| l.is_group && l.id != active.id && active.parent_id != Some(l.id))
            {
                if ui
                    .compact_button(p, loc.pick("入组", "Nest"))
                    .on_hover_text(&target_group.name)
                    .clicked()
                {
                    actions.push(StudioAction::MoveLayerIntoGroup {
                        layer_id: active.id,
                        group_id: target_group.id,
                    });
                }
            }
        });
        if let Some(spec) = &active.adjustment_spec {
            match spec.clone() {
                AdjustmentSpec::HueSaturation {
                    mut hue,
                    mut saturation,
                    mut lightness,
                } => {
                    let mut changed = false;
                    changed |= ui
                        .add(StudioSlider(
                            egui::Slider::new(&mut hue, -180.0..=180.0).text("H"),
                            p,
                        ))
                        .changed();
                    changed |= ui
                        .add(StudioSlider(
                            egui::Slider::new(&mut saturation, -1.0..=1.0).text("S"),
                            p,
                        ))
                        .changed();
                    changed |= ui
                        .add(StudioSlider(
                            egui::Slider::new(&mut lightness, -1.0..=1.0).text("L"),
                            p,
                        ))
                        .changed();
                    if changed {
                        actions.push(StudioAction::UpdateAdjustmentLayer {
                            id: active.id,
                            spec: AdjustmentSpec::HueSaturation {
                                hue,
                                saturation,
                                lightness,
                            },
                        });
                    }
                }
                AdjustmentSpec::BrightnessContrast {
                    mut brightness,
                    mut contrast,
                } => {
                    let mut changed = false;
                    changed |= ui
                        .add(StudioSlider(
                            egui::Slider::new(&mut brightness, -0.5..=0.5).text("B"),
                            p,
                        ))
                        .changed();
                    changed |= ui
                        .add(StudioSlider(
                            egui::Slider::new(&mut contrast, -0.5..=1.0).text("C"),
                            p,
                        ))
                        .changed();
                    if changed {
                        actions.push(StudioAction::UpdateAdjustmentLayer {
                            id: active.id,
                            spec: AdjustmentSpec::BrightnessContrast {
                                brightness,
                                contrast,
                            },
                        });
                    }
                }
                AdjustmentSpec::Levels {
                    mut black,
                    mut gamma,
                    mut white,
                } => {
                    let mut changed = false;
                    changed |= ui
                        .add(StudioSlider(
                            egui::Slider::new(&mut black, 0.0..=0.45).text("Blk"),
                            p,
                        ))
                        .changed();
                    changed |= ui
                        .add(StudioSlider(
                            egui::Slider::new(&mut gamma, 0.2..=3.0).text("Gam"),
                            p,
                        ))
                        .changed();
                    changed |= ui
                        .add(StudioSlider(
                            egui::Slider::new(&mut white, 0.55..=1.0).text("Wht"),
                            p,
                        ))
                        .changed();
                    if changed {
                        actions.push(StudioAction::UpdateAdjustmentLayer {
                            id: active.id,
                            spec: AdjustmentSpec::Levels {
                                black,
                                gamma,
                                white,
                            },
                        });
                    }
                }
                AdjustmentSpec::GradientMap { stops } => {
                    ui.label(
                        RichText::new(loc.pick("渐变映射", "Gradient Map"))
                            .size(11.0)
                            .color(p.accent),
                    );
                    let reset = state
                        .layer_gradient_map
                        .as_ref()
                        .is_none_or(|draft| draft.layer_id != active.id || draft.applied != stops);
                    if reset {
                        if state
                            .layer_gradient_map
                            .as_ref()
                            .is_some_and(|draft| draft.previewing)
                        {
                            actions.push(StudioAction::ClearFilterPreview);
                        }
                        state.layer_gradient_map = Some(LayerGradientMapEditor {
                            layer_id: active.id,
                            document_generation: active_document_generation(vm),
                            editor: GradientMapEditor::new(stops.clone()),
                            applied: stops,
                            pending: false,
                            previewing: false,
                            visible: true,
                        });
                    }
                    if let Some(draft) = &mut state.layer_gradient_map {
                        draft.visible = true;
                        let changed = ui
                            .add_enabled_ui(!active.locked, |ui| {
                                render_gradient_map_editor(ui, p, loc, &mut draft.editor)
                            })
                            .inner;
                        draft.pending |= changed;
                        if changed && (draft.editor.dragging || draft.editor.editing_color) {
                            actions.push(StudioAction::PreviewGradientMapLayer {
                                id: active.id,
                                stops: draft.editor.stops.clone(),
                            });
                            draft.previewing = true;
                        } else if !draft.editor.dragging
                            && !draft.editor.editing_color
                            && draft.pending
                        {
                            draft.pending = false;
                            if draft.previewing {
                                actions.push(StudioAction::ClearFilterPreview);
                                draft.previewing = false;
                            }
                            if draft.applied != draft.editor.stops {
                                draft.applied.clone_from(&draft.editor.stops);
                                actions.push(StudioAction::UpdateAdjustmentLayer {
                                    id: active.id,
                                    spec: AdjustmentSpec::GradientMap {
                                        stops: draft.applied.clone(),
                                    },
                                });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if vm.active_layer_is_vector {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(5.0, 3.0);
                if ui
                    .compact_button(p, loc.pick("前景色统一改线色", "Recolor Strokes"))
                    .clicked()
                {
                    actions.push(StudioAction::RecolorActiveVectorLayer(vm.color));
                }
                if ui
                    .compact_button(p, loc.pick("栅格化图层", "Rasterize"))
                    .clicked()
                {
                    actions.push(StudioAction::RasterizeVectorLayer(active.id));
                }
                if vm.has_active_vector_curve
                    && matches!(vm.tool, ActiveTool::VectorCurve | ActiveTool::VectorLine)
                    && ui
                        .compact_button(p, loc.pick("确认路径 (Enter)", "Commit Path"))
                        .clicked()
                {
                    actions.push(StudioAction::CommitActiveVectorCurve);
                }
                if !vm.selected_vector_stroke_ids.is_empty() || vm.selected_vector_anchor.is_some()
                {
                    if let Some(width) = vm.selected_vector_stroke_width {
                        ui.label(format!(
                            "{}: {:.1} px",
                            loc.pick("选中线宽", "Selected Width"),
                            width
                        ));
                    }
                    if ui
                        .compact_button(p, loc.pick("改选中线色", "Color Selected"))
                        .clicked()
                    {
                        actions.push(StudioAction::SetSelectedVectorStrokesColor(vm.color));
                    }
                    if ui
                        .compact_button(p, loc.pick("应用当前笔宽", "Apply Width"))
                        .clicked()
                    {
                        actions.push(StudioAction::SetSelectedVectorStrokesWidth(
                            vm.brush_radius * 2.0,
                        ));
                    }
                    if ui
                        .compact_button(p, loc.pick("删除选中路径", "Delete Selected"))
                        .clicked()
                    {
                        actions.push(StudioAction::DeleteSelectedVectorStrokes);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(loc.pick("路径笔刷", "Stroke Brush"));
                        for (preset_id, zh, en) in [
                            ("pen", "钢笔", "Pen"),
                            ("pencil", "铅笔", "Pencil"),
                            ("marker", "马克笔", "Marker"),
                            ("airbrush", "喷枪", "Airbrush"),
                            ("binary_pen", "二值笔", "Binary"),
                        ] {
                            let is_current =
                                vm.selected_vector_stroke_preset.as_deref() == Some(preset_id);
                            if ui.selectable_label(is_current, loc.pick(zh, en)).clicked() {
                                actions.push(StudioAction::SetSelectedVectorStrokesBrushPreset(
                                    preset_id.to_owned(),
                                ));
                            }
                        }
                    });
                }
                if vm.selected_vector_anchor.is_some() {
                    let corner_lbl = match vm.selected_vector_anchor_corner {
                        Some(true) => loc.pick("切换平滑", "Make Smooth"),
                        _ => loc.pick("切换尖角", "Make Corner"),
                    };
                    if ui.compact_button(p, corner_lbl).clicked() {
                        actions.push(StudioAction::ToggleSelectedVectorAnchorCorner);
                    }
                    if ui
                        .compact_button(p, loc.pick("在此拆分路径", "Split at Anchor"))
                        .clicked()
                    {
                        actions.push(StudioAction::SplitSelectedVectorStroke);
                    }
                }
                if vm.selected_vector_stroke_ids.len() >= 2
                    && ui
                        .compact_button(p, loc.pick("合并选中路径", "Join Strokes"))
                        .clicked()
                {
                    actions.push(StudioAction::JoinSelectedVectorStrokes);
                }
            });
        }
        if let Some(spec) = &active.text_spec {
            let live_editing_this = vm
                .text_edit_overlay
                .as_ref()
                .is_some_and(|o| o.layer_id == active.id);
            let mut next = vm
                .text_edit_overlay
                .as_ref()
                .filter(|o| o.layer_id == active.id)
                .map_or_else(|| spec.clone(), |o| o.spec.clone());
            let mut changed = false;
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(loc.pick("文字图层属性", "Text Layer"))
                        .size(10.5)
                        .color(p.accent),
                );
                if live_editing_this {
                    if ui.compact_button(p, loc.pick("完成编辑", "Done")).clicked() {
                        actions.push(StudioAction::CommitTextEdit);
                    }
                } else if ui
                    .compact_button(p, loc.pick("画布编辑", "Edit on Canvas"))
                    .clicked()
                {
                    actions.push(StudioAction::BeginTextEdit(active.id));
                }
            });
            changed |= ui
                .add(
                    egui::TextEdit::multiline(&mut next.text)
                        .desired_rows(3)
                        .desired_width((inner_w - 8.0).max(80.0)),
                )
                .changed();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(loc.pick("字体", "Font"))
                        .size(10.5)
                        .color(p.text_muted),
                );
                studio_combo(
                    ui,
                    p,
                    egui::ComboBox::from_id_salt("active_text_font_combo")
                        .width((inner_w - 64.0).max(80.0))
                        .selected_text(RichText::new(&next.font_family).size(10.5)),
                    |ui| {
                        for font in &vm.system_fonts {
                            if ui
                                .selectable_label(next.font_family == *font, font)
                                .clicked()
                            {
                                next.font_family = font.clone();
                                changed = true;
                            }
                        }
                    },
                );
            });
            ui.horizontal(|ui| {
                let bold_on = next.font_weight >= 600;
                if ui
                    .selectable_label(bold_on, RichText::new("B").strong())
                    .on_hover_text(loc.pick("粗体", "Bold"))
                    .clicked()
                {
                    next.font_weight = if bold_on { 400 } else { 700 };
                    changed = true;
                }
                if ui
                    .selectable_label(next.italic, RichText::new("I").italics())
                    .on_hover_text(loc.pick("斜体", "Italic"))
                    .clicked()
                {
                    next.italic = !next.italic;
                    changed = true;
                }
                ui.separator();
                for (align, lbl) in [
                    (TextAlign::Left, loc.pick("左", "L")),
                    (TextAlign::Center, loc.pick("中", "C")),
                    (TextAlign::Right, loc.pick("右", "R")),
                ] {
                    if ui.selectable_label(next.align == align, lbl).clicked() {
                        next.align = align;
                        changed = true;
                    }
                }
            });
            changed |= ui
                .add(StudioSlider(
                    egui::Slider::new(&mut next.font_size, 8.0..=200.0)
                        .text(loc.pick("字号", "Size")),
                    p,
                ))
                .changed();
            changed |= ui
                .add(StudioSlider(
                    egui::Slider::new(&mut next.letter_spacing, -4.0..=48.0)
                        .text(loc.pick("字距", "Tracking")),
                    p,
                ))
                .changed();
            changed |= ui
                .add(StudioSlider(
                    egui::Slider::new(&mut next.line_height, 0.8..=3.0)
                        .text(loc.pick("行高", "Leading")),
                    p,
                ))
                .changed();
            changed |= ui
                .add(StudioSlider(
                    egui::Slider::new(&mut next.outline_width, 0.0..=16.0)
                        .text(loc.pick("描边", "Outline")),
                    p,
                ))
                .changed();
            changed |= ui
                .add(StudioSlider(
                    egui::Slider::new(&mut next.rotation_deg, -180.0..=180.0)
                        .suffix("°")
                        .text(loc.pick("旋转", "Rotate")),
                    p,
                ))
                .changed();
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(
                        next.orientation == TextOrientation::Horizontal,
                        loc.pick("横排", "Horiz"),
                    )
                    .clicked()
                {
                    next.orientation = TextOrientation::Horizontal;
                    changed = true;
                }
                if ui
                    .selectable_label(
                        next.orientation == TextOrientation::Vertical,
                        loc.pick("竖排", "Vert"),
                    )
                    .clicked()
                {
                    next.orientation = TextOrientation::Vertical;
                    changed = true;
                }
                if ui
                    .compact_button(p, loc.pick("栅格化", "Rasterize"))
                    .clicked()
                {
                    actions.push(StudioAction::RasterizeTextLayer(active.id));
                }
            });
            if changed {
                if live_editing_this {
                    actions.push(StudioAction::UpdateActiveTextEditSpec(next));
                } else {
                    actions.push(StudioAction::UpdateTextLayer {
                        id: active.id,
                        spec: next,
                    });
                }
            }
        }
        if let Some(spec) = &active.ruler_spec {
            let mut next = spec.clone();
            let mut changed = false;
            ui.add_space(4.0);
            ui.label(
                RichText::new(loc.pick("尺规图层属性", "Ruler Layer"))
                    .size(10.5)
                    .color(p.accent),
            );
            let kind_label = |k: RulerLayerKind| match k {
                RulerLayerKind::Parallel => loc.pick("平行线尺", "Parallel"),
                RulerLayerKind::Ellipse => loc.pick("椭圆尺", "Ellipse"),
                RulerLayerKind::Concentric => loc.pick("同心圆尺", "Concentric"),
                RulerLayerKind::Radial => loc.pick("放射线尺", "Radial"),
                RulerLayerKind::Perspective1P => loc.pick("一点透视", "1P Perspective"),
                RulerLayerKind::Perspective2P => loc.pick("两点透视", "2P Perspective"),
                RulerLayerKind::Perspective3P => loc.pick("三点透视", "3P Perspective"),
            };
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(loc.pick("类型", "Kind"))
                        .size(10.5)
                        .color(p.text_muted),
                );
                studio_combo(
                    ui,
                    p,
                    egui::ComboBox::from_id_salt("active_ruler_kind_combo")
                        .width((inner_w - 64.0).max(80.0))
                        .selected_text(RichText::new(kind_label(next.kind)).size(10.5)),
                    |ui| {
                        for k in [
                            RulerLayerKind::Parallel,
                            RulerLayerKind::Ellipse,
                            RulerLayerKind::Concentric,
                            RulerLayerKind::Radial,
                            RulerLayerKind::Perspective1P,
                            RulerLayerKind::Perspective2P,
                            RulerLayerKind::Perspective3P,
                        ] {
                            if ui.selectable_label(next.kind == k, kind_label(k)).clicked() {
                                next.kind = k;
                                changed = true;
                            }
                        }
                    },
                );
            });
            changed |= toggle_switch(
                ui,
                p,
                &mut next.snap_enabled,
                loc.pick("启用笔刷吸附", "Snap Strokes"),
            )
            .changed();
            changed |= toggle_switch(
                ui,
                p,
                &mut next.snap_vertical,
                loc.pick("透视垂直线吸附", "Vertical Snap"),
            )
            .changed();
            let mut preview_changed = false;
            if matches!(
                next.kind,
                RulerLayerKind::Parallel | RulerLayerKind::Ellipse | RulerLayerKind::Perspective1P
            ) {
                let mut deg = next.angle_rad.to_degrees();
                let resp = ui.add(StudioSlider(
                    egui::Slider::new(&mut deg, -180.0..=180.0).text(loc.pick("角度°", "Angle°")),
                    p,
                ));
                if resp.changed() || resp.drag_stopped() {
                    next.angle_rad = deg.to_radians();
                    if resp.drag_stopped() || !resp.dragged() {
                        changed = true;
                    } else {
                        preview_changed = true;
                    }
                }
            }
            if matches!(
                next.kind,
                RulerLayerKind::Parallel
                    | RulerLayerKind::Radial
                    | RulerLayerKind::Perspective1P
                    | RulerLayerKind::Perspective2P
                    | RulerLayerKind::Perspective3P
            ) {
                let mut density = i32::from(next.grid_density.clamp(2, 32));
                let resp = ui.add(StudioSlider(
                    egui::Slider::new(&mut density, 2..=32)
                        .text(loc.pick("网格密度", "Grid Density")),
                    p,
                ));
                if resp.changed() || resp.drag_stopped() {
                    next.grid_density = density as u8;
                    if resp.drag_stopped() || !resp.dragged() {
                        changed = true;
                    } else {
                        preview_changed = true;
                    }
                }
            }
            if matches!(
                next.kind,
                RulerLayerKind::Perspective1P
                    | RulerLayerKind::Perspective2P
                    | RulerLayerKind::Perspective3P
            ) && ui
                .compact_button(p, loc.pick("水平归零", "Level Horizon"))
                .clicked()
            {
                level_ruler_horizon(&mut next);
                changed = true;
            }
            if vm.ruler_layers.len() > 1 {
                let focused_now = vm.focused_ruler_layer == Some(active.id);
                if ui
                    .selectable_label(focused_now, loc.pick("画布当前焦点尺规", "Canvas Focus"))
                    .clicked()
                {
                    actions.push(StudioAction::FocusRulerLayer(active.id));
                }
            }
            if changed {
                if &next != spec {
                    actions.push(StudioAction::UpdateRulerLayer {
                        id: active.id,
                        spec: next,
                    });
                } else {
                    actions.push(StudioAction::PreviewRulerLayer {
                        id: active.id,
                        spec: spec.clone(),
                    });
                }
            } else if preview_changed {
                actions.push(StudioAction::PreviewRulerLayer {
                    id: active.id,
                    spec: next,
                });
            }
        }
    }

    ui.add_space(4.0);

    // Reserve bounded height for layer rows so ScrollArea fills the dedicated lower slot cleanly
    let bottom_actions_h = if vm.active_layer.is_some() { 36.0 } else { 4.0 };
    let list_max_h = (ui.available_height() - bottom_actions_h).max(140.0);

    ScrollArea::vertical()
        .id_salt("layers_list_scroll")
        .max_height(list_max_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let is_dark = vm.dark_theme;
            let blend_accent = if is_dark {
                Color32::from_rgb(192, 132, 252)
            } else {
                Color32::from_rgb(126, 34, 206)
            };
            let opacity_accent = if is_dark {
                Color32::from_rgb(45, 212, 191)
            } else {
                Color32::from_rgb(15, 118, 110)
            };
            for layer in &vm.layers {
                let row_fill = if layer.is_active {
                    p.accent_fill
                } else if layer.is_selected {
                    p.control_hover
                } else if layer.is_group {
                    p.control_hover.gamma_multiply(0.65)
                } else {
                    p.control_bg
                };
                let row_stroke = if layer.is_active {
                    Stroke::new(1.2, p.accent)
                } else if layer.is_selected {
                    Stroke::new(1.0, p.accent.linear_multiply(0.7))
                } else {
                    Stroke::new(1.0, p.border_control)
                };
                ui.horizontal(|ui| {
                    if layer.depth > 0 {
                        let indent_w = (layer.depth as f32) * 14.0;
                        let (indent_rect, _) =
                            ui.allocate_exact_size(Vec2::new(indent_w, 34.0), egui::Sense::hover());
                        let guide_x = indent_rect.max.x - 6.0;
                        ui.painter().line_segment(
                            [
                                Pos2::new(guide_x, indent_rect.min.y + 2.0),
                                Pos2::new(guide_x, indent_rect.max.y - 2.0),
                            ],
                            Stroke::new(1.5, p.border_control),
                        );
                    }
                    Frame::new()
                        .fill(row_fill)
                        .stroke(row_stroke)
                        .shadow(p.control_shadow)
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(6, 5))
                        .show(ui, |ui| {
                            let row_w = ui.available_width();
                            let group_w = if layer.is_group { 18.0 } else { 0.0 };
                            let text_w = (row_w - 23.0 - 30.0 - 16.0 - group_w).max(52.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                // SAI2-style dual stacked square icon toggles on the left edge
                                let ppp = ui.ctx().pixels_per_point();
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    // Top box: visibility eye toggle
                                    let (eye_rect, eye_resp) = ui.allocate_exact_size(
                                        Vec2::new(18.0, 15.0),
                                        egui::Sense::click(),
                                    );
                                    ui.painter().rect_filled(
                                        eye_rect,
                                        CornerRadius::same(3),
                                        if eye_resp.hovered() {
                                            p.control_hover
                                        } else if layer.visible {
                                            p.control_bg
                                        } else {
                                            p.panel_bg.gamma_multiply(0.5)
                                        },
                                    );
                                    ui.painter().rect_stroke(
                                        eye_rect,
                                        CornerRadius::same(3),
                                        stroke_control(p, false, eye_resp.hovered(), ppp),
                                        egui::StrokeKind::Inside,
                                    );
                                    if layer.visible {
                                        paint_icon(
                                            ui.painter(),
                                            eye_rect.shrink(1.5),
                                            IconKind::Eye,
                                            p.text_primary,
                                            1.2,
                                        );
                                    }
                                    if eye_resp
                                        .on_hover_text(if layer.visible {
                                            loc.pick("隐藏图层", "Hide Layer")
                                        } else {
                                            loc.pick("显示图层", "Show Layer")
                                        })
                                        .clicked()
                                    {
                                        actions.push(StudioAction::SetLayerVisible(
                                            layer.id,
                                            !layer.visible,
                                        ));
                                    }

                                    // Bottom box: locked -> unlock, active -> edit pen, multi-selected -> check, else empty
                                    let (tgt_rect, tgt_resp) = ui.allocate_exact_size(
                                        Vec2::new(18.0, 15.0),
                                        egui::Sense::click(),
                                    );
                                    let tgt_active = layer.is_active || layer.is_selected;
                                    ui.painter().rect_filled(
                                        tgt_rect,
                                        CornerRadius::same(3),
                                        if tgt_resp.hovered() {
                                            p.control_hover
                                        } else if tgt_active {
                                            p.accent_fill
                                        } else {
                                            p.control_bg
                                        },
                                    );
                                    ui.painter().rect_stroke(
                                        tgt_rect,
                                        CornerRadius::same(3),
                                        stroke_control(
                                            p,
                                            tgt_active && !layer.locked,
                                            tgt_resp.hovered(),
                                            ppp,
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                    if layer.locked {
                                        let c = tgt_rect.center();
                                        let body = Rect::from_center_size(
                                            Pos2::new(c.x, c.y + 1.5),
                                            Vec2::new(7.5, 5.5),
                                        );
                                        ui.painter().rect_filled(
                                            body,
                                            CornerRadius::same(1),
                                            p.text_primary,
                                        );
                                        let shackle = [
                                            Pos2::new(c.x - 2.2, c.y - 1.0),
                                            Pos2::new(c.x - 2.2, c.y - 3.2),
                                            Pos2::new(c.x - 1.0, c.y - 4.2),
                                            Pos2::new(c.x + 1.0, c.y - 4.2),
                                            Pos2::new(c.x + 2.2, c.y - 3.2),
                                            Pos2::new(c.x + 2.2, c.y - 1.0),
                                        ];
                                        ui.painter().add(Shape::line(
                                            shackle.to_vec(),
                                            Stroke::new(1.2, p.text_primary),
                                        ));
                                    } else if layer.is_active {
                                        paint_icon(
                                            ui.painter(),
                                            tgt_rect.shrink(1.8),
                                            IconKind::Pencil,
                                            p.accent,
                                            1.2,
                                        );
                                    } else if layer.is_selected {
                                        paint_glyph(
                                            ui.painter(),
                                            tgt_rect.shrink(2.0),
                                            GlyphKind::Check,
                                            p.accent,
                                        );
                                    }
                                    let tgt_tip = if layer.locked {
                                        loc.pick("已锁定 · 点击解锁", "Locked · Click to unlock")
                                    } else if layer.is_active {
                                        loc.pick(
                                            "当前编辑图层（点击切换多选）",
                                            "Active edit layer (click to toggle multi-select)",
                                        )
                                    } else if layer.is_selected {
                                        loc.pick(
                                            "已多选 · 点击取消",
                                            "Multi-selected · Click to remove",
                                        )
                                    } else {
                                        loc.pick(
                                            "点击加入多选图层",
                                            "Click to add to multi-selection",
                                        )
                                    };
                                    if tgt_resp.on_hover_text(tgt_tip).clicked() {
                                        if layer.locked {
                                            actions.push(StudioAction::SetLayerLocked(
                                                layer.id, false,
                                            ));
                                        } else {
                                            actions.push(StudioAction::SelectLayerMulti {
                                                id: layer.id,
                                                additive: true,
                                                range: false,
                                            });
                                        }
                                    }
                                });
                                if layer.is_group
                                    && chevron_toggle_button(
                                        ui,
                                        layer.collapsed,
                                        p.text_muted,
                                        p.control_hover,
                                        loc.pick("折叠 / 展开图层组", "Collapse / Expand Group"),
                                    )
                                    .clicked()
                                {
                                    actions.push(StudioAction::ToggleGroupCollapsed(layer.id));
                                }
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
                                    stroke_subtle(p, ui.ctx().pixels_per_point()),
                                    egui::StrokeKind::Inside,
                                );
                                if t_resp.clicked() {
                                    let mods = ui.input(|i| i.modifiers);
                                    if mods.command || mods.ctrl || mods.shift {
                                        actions.push(StudioAction::SelectLayerMulti {
                                            id: layer.id,
                                            additive: mods.command || mods.ctrl,
                                            range: mods.shift,
                                        });
                                    } else {
                                        actions.push(StudioAction::SelectLayer(layer.id));
                                    }
                                }

                                ui.allocate_ui(Vec2::new(text_w, 30.0), |ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 1.0;
                                        ui.horizontal(|ui| {
                                            if layer.clipping_mask {
                                                ui.label(
                                                    RichText::new("↳").color(p.accent).size(11.0),
                                                );
                                            }
                                            if layer.has_mask {
                                                let badge = if layer.editing_mask {
                                                    "[✎M]"
                                                } else if layer.mask_enabled {
                                                    "[M]"
                                                } else {
                                                    "[M✕]"
                                                };
                                                ui.label(
                                                    RichText::new(badge).color(p.accent).size(9.5),
                                                );
                                            }
                                            if layer.has_wet_media {
                                                ui.label(
                                                    RichText::new(loc.pick("[湿]", "[Wet]"))
                                                        .color(p.accent)
                                                        .size(9.5),
                                                );
                                            }
                                            if layer.has_impasto_media {
                                                ui.label(
                                                    RichText::new(loc.pick("[厚]", "[Imp]"))
                                                        .color(p.text_muted)
                                                        .size(9.5),
                                                );
                                            }
                                            let is_renaming = state
                                                .renaming_layer
                                                .as_ref()
                                                .is_some_and(|(rid, _)| *rid == layer.id);
                                            if is_renaming {
                                                if let Some((_, ref mut buf)) = state.renaming_layer
                                                {
                                                    let resp = ui.add(
                                                        egui::TextEdit::singleline(buf)
                                                            .desired_width(
                                                                (text_w - 20.0).max(60.0),
                                                            ),
                                                    );
                                                    let enter = ui
                                                        .input(|i| i.key_pressed(egui::Key::Enter));
                                                    let esc = ui.input(|i| {
                                                        i.key_pressed(egui::Key::Escape)
                                                    });
                                                    if esc {
                                                        state.renaming_layer = None;
                                                    } else if enter || resp.lost_focus() {
                                                        let name = buf.trim().to_owned();
                                                        if !name.is_empty() {
                                                            actions.push(
                                                                StudioAction::RenameLayer {
                                                                    id: layer.id,
                                                                    name,
                                                                },
                                                            );
                                                        }
                                                        state.renaming_layer = None;
                                                    } else {
                                                        resp.request_focus();
                                                    }
                                                }
                                            } else {
                                                let title_color = if layer.visible {
                                                    p.text_primary
                                                } else {
                                                    p.text_primary.gamma_multiply(0.55)
                                                };
                                                let mut title_rt = RichText::new(&layer.name)
                                                    .size(11.5)
                                                    .color(title_color);
                                                if layer.is_group || layer.is_active {
                                                    title_rt = title_rt.strong();
                                                }
                                                let name_resp = ui
                                                    .add(
                                                        egui::Label::new(title_rt)
                                                            .truncate()
                                                            .sense(egui::Sense::click()),
                                                    )
                                                    .on_hover_text(format!(
                                                        "{} ({})",
                                                        layer.name,
                                                        loc.pick(
                                                            "双击重命名",
                                                            "Double-click to rename"
                                                        )
                                                    ));
                                                if name_resp.double_clicked() {
                                                    state.renaming_layer =
                                                        Some((layer.id, layer.name.clone()));
                                                } else if name_resp.clicked() {
                                                    actions
                                                        .push(StudioAction::SelectLayer(layer.id));
                                                }
                                            }
                                        });
                                        let role_tag = i18n::role_label(loc, layer.role);
                                        let lock_tag = if layer.lock_alpha {
                                            loc.pick(" · 锁透", " · Lockα")
                                        } else {
                                            ""
                                        };
                                        let muted_col = if layer.visible {
                                            p.text_muted
                                        } else {
                                            p.text_muted.gamma_multiply(0.6)
                                        };
                                        let blend_col =
                                            if layer.blend_mode != saier_scene::BlendMode::Normal {
                                                if layer.visible {
                                                    blend_accent
                                                } else {
                                                    blend_accent.gamma_multiply(0.6)
                                                }
                                            } else {
                                                muted_col
                                            };
                                        let opacity_col = if layer.opacity < 0.995 {
                                            if layer.visible {
                                                opacity_accent
                                            } else {
                                                opacity_accent.gamma_multiply(0.6)
                                            }
                                        } else {
                                            muted_col
                                        };
                                        let sub_font = egui::FontId::proportional(9.5);
                                        let mut job = egui::text::LayoutJob {
                                            wrap: egui::text::TextWrapping::truncate_at_width(
                                                text_w.max(36.0),
                                            ),
                                            ..Default::default()
                                        };
                                        let append = |job: &mut egui::text::LayoutJob,
                                                      text: &str,
                                                      color: Color32| {
                                            job.append(
                                                text,
                                                0.0,
                                                egui::TextFormat::simple(sub_font.clone(), color),
                                            );
                                        };
                                        if role_tag.is_empty() {
                                            append(&mut job, layer.kind_label, muted_col);
                                            append(&mut job, " · ", muted_col);
                                            append(
                                                &mut job,
                                                i18n::blend_label(loc, layer.blend_mode),
                                                blend_col,
                                            );
                                            append(&mut job, " · ", muted_col);
                                            append(
                                                &mut job,
                                                &format!("{:.0}%", layer.opacity * 100.0),
                                                opacity_col,
                                            );
                                        } else {
                                            append(&mut job, role_tag, muted_col);
                                            append(&mut job, " · ", muted_col);
                                            append(
                                                &mut job,
                                                i18n::blend_label(loc, layer.blend_mode),
                                                blend_col,
                                            );
                                            append(&mut job, " · ", muted_col);
                                            append(&mut job, layer.kind_label, muted_col);
                                        }
                                        if !lock_tag.is_empty() {
                                            append(&mut job, lock_tag, muted_col);
                                        }
                                        ui.add(egui::Label::new(job).truncate());
                                    });
                                });
                            });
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
            if studio_icon_button(
                ui,
                p,
                ButtonVariant::Ghost,
                ButtonSize::Compact,
                GlyphKind::Duplicate,
                loc.pick("复制当前图层 (⌘J)", "Duplicate Layer (⌘J)"),
            )
            .clicked()
            {
                actions.push(StudioAction::DuplicateLayer(active.id));
            }
            if studio_icon_button(
                ui,
                p,
                ButtonVariant::Ghost,
                ButtonSize::Compact,
                GlyphKind::Icon(IconKind::VectorEdit),
                loc.pick("重命名图层", "Rename Layer"),
            )
            .clicked()
            {
                state.renaming_layer = Some((active.id, active.name.clone()));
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
                p.danger,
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

fn modern_slider(
    ui: &mut Ui,
    p: &ThemePalette,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: Option<f32>,
) -> bool {
    modern_slider_response(ui, p, val, range, step).0
}

fn modern_slider_response(
    ui: &mut Ui,
    p: &ThemePalette,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: Option<f32>,
) -> (bool, egui::Response) {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-6);
    let width = ui.available_width().max(64.0);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(width, 18.0), egui::Sense::click_and_drag());

    let pad = 7.0_f32;
    let track_left = rect.left() + pad;
    let track_right = (rect.right() - pad).max(track_left + 1.0);
    let track_w = track_right - track_left;

    let mut changed = false;
    if (resp.clicked() || resp.dragged()) && resp.interact_pointer_pos().is_some() {
        if let Some(pointer) = resp.interact_pointer_pos() {
            let t = ((pointer.x - track_left) / track_w).clamp(0.0, 1.0);
            let mut next = min + t * span;
            if let Some(s) = step {
                if s > 0.0 {
                    next = (next / s).round() * s;
                }
            }
            next = next.clamp(min, max);
            if (next - *val).abs() > 1e-6 {
                *val = next;
                changed = true;
            }
        }
    }

    if ui.is_rect_visible(rect) {
        let t = ((*val - min) / span).clamp(0.0, 1.0);
        let cy = rect.center().y;
        let thumb_x = track_left + t * track_w;
        let track_rect = Rect::from_min_max(
            Pos2::new(track_left, cy - 2.0),
            Pos2::new(track_right, cy + 2.0),
        );
        let fill_rect = Rect::from_min_max(
            Pos2::new(track_left, cy - 2.0),
            Pos2::new(thumb_x.max(track_left + 2.0), cy + 2.0),
        );
        let painter = ui.painter();
        painter.rect_filled(track_rect, CornerRadius::same(2), p.well_bg);
        if !p.is_dark {
            painter.rect_stroke(
                track_rect,
                CornerRadius::same(2),
                Stroke::new(0.6, p.border_subtle),
                egui::StrokeKind::Inside,
            );
        }
        if t > 0.005 {
            painter.rect_filled(fill_rect, CornerRadius::same(2), p.accent);
        }
        let hover_t = ui
            .ctx()
            .animate_bool(resp.id, resp.hovered() || resp.dragged());
        let r = 5.2 + 1.3 * hover_t;
        painter.circle_filled(
            Pos2::new(thumb_x, cy + 0.8),
            r + 1.0,
            Color32::from_black_alpha(if p.is_dark { 72 } else { 36 }),
        );
        painter.circle_filled(Pos2::new(thumb_x, cy), r, Color32::WHITE);
        let thumb_stroke = if hover_t > 0.05 {
            Stroke::new(1.2, p.accent.gamma_multiply(hover_t))
        } else {
            Stroke::new(1.0, p.border_control_hover)
        };
        painter.circle_stroke(Pos2::new(thumb_x, cy), r, thumb_stroke);
    }

    (changed, resp)
}

fn slider_row_response(
    ui: &mut Ui,
    p: &ThemePalette,
    label: &str,
    value_text: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> (bool, egui::Response) {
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
    modern_slider_response(ui, p, val, range, None)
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
    if modern_slider(ui, p, val, range, None) {
        on_change(*val);
    }
}

fn draw_gradient_preview_overlay(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
) {
    let Some(([x0, y0], [x1, y1])) = vm.gradient_preview_screen else {
        return;
    };
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_gradient_preview"),
        ))
        .with_clip_rect(canvas_rect);
    let a = Pos2::new(x0, y0);
    let b = Pos2::new(x1, y1);
    painter.line_segment([a, b], Stroke::new(2.0, p.accent));
    painter.circle_filled(a, 4.0, p.accent);
    painter.circle_stroke(b, 4.0, Stroke::new(1.5, Color32::WHITE));
}

fn draw_vector_overlay(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
) {
    if vm.vector_curve_preview_screen.is_empty() && vm.vector_control_points_screen.is_empty() {
        return;
    }
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_vector_overlay"),
        ))
        .with_clip_rect(canvas_rect);

    if vm.vector_curve_preview_screen.len() >= 2 {
        let pts: Vec<Pos2> = vm
            .vector_curve_preview_screen
            .iter()
            .map(|&[x, y]| Pos2::new(x, y))
            .collect();
        painter.add(Shape::line(
            pts,
            Stroke::new(1.8, Color32::from_rgba_unmultiplied(56, 189, 248, 225)),
        ));
    }

    for &([x, y], pressure, selected) in &vm.vector_control_points_screen {
        let c = Pos2::new(x, y);
        let r = if selected { 5.0 } else { 3.5 };
        let fill = if selected {
            p.accent
        } else {
            Color32::from_rgba_unmultiplied(56, 189, 248, 230)
        };
        painter.circle_filled(c, r, fill);
        painter.circle_stroke(c, r, Stroke::new(1.0, Color32::WHITE));
        if vm.tool == ActiveTool::VectorPressure && selected {
            painter.text(
                Pos2::new(c.x + 8.0, c.y - 8.0),
                Align2::LEFT_BOTTOM,
                format!("{:.0}%", pressure * 100.0),
                egui::FontId::monospace(10.0),
                Color32::WHITE,
            );
        }
    }
}

fn build_predicted_stroke_shape(
    predicted_stroke_screen: &[[f32; 2]],
    brush_color: [f32; 4],
    brush_opacity: f32,
    brush_radius: f32,
    zoom: f32,
    is_erase: bool,
) -> Option<Shape> {
    if predicted_stroke_screen.len() < 2 || is_erase {
        return None;
    }
    let alpha = ((brush_opacity * brush_color[3]).clamp(0.1, 1.0) * 140.0).round() as u8;
    let col = Color32::from_rgba_unmultiplied(
        linear_to_srgb_u8(brush_color[0]),
        linear_to_srgb_u8(brush_color[1]),
        linear_to_srgb_u8(brush_color[2]),
        alpha,
    );
    let width = (brush_radius * zoom * 1.4).max(1.5);
    let pts: Vec<Pos2> = predicted_stroke_screen
        .iter()
        .map(|&[x, y]| Pos2::new(x, y))
        .collect();
    Some(Shape::line(pts, Stroke::new(width, col)))
}

fn build_stabilizer_guide_shapes(
    guide: Option<([f32; 2], [f32; 2])>,
    accent: Color32,
) -> [Option<Shape>; 3] {
    let Some(([ix, iy], [rx, ry])) = guide else {
        return [None, None, None];
    };
    let ink = Pos2::new(ix, iy);
    let raw = Pos2::new(rx, ry);
    [
        Some(Shape::line_segment(
            [ink, raw],
            Stroke::new(1.4, Color32::from_rgba_unmultiplied(96, 165, 250, 210)),
        )),
        Some(Shape::circle_filled(ink, 3.0, accent)),
        Some(Shape::circle_stroke(
            raw,
            2.5,
            Stroke::new(1.0, Color32::from_white_alpha(190)),
        )),
    ]
}

/// Builds clipped egui overlay shapes for the fast drawing path without invoking `render_ui`.
#[must_use]
pub fn build_live_stroke_overlay_shapes(
    overlay: &LiveStrokeOverlayData,
    canvas_rect: Rect,
    accent: Color32,
) -> Vec<egui::epaint::ClippedShape> {
    let mut shapes = Vec::with_capacity(4);
    if let Some(shape) = build_predicted_stroke_shape(
        &overlay.predicted_stroke_screen,
        overlay.brush_color,
        overlay.brush_opacity,
        overlay.brush_radius,
        overlay.zoom,
        overlay.is_erase,
    ) {
        shapes.push(egui::epaint::ClippedShape {
            clip_rect: canvas_rect,
            shape,
            transform_after_tessellation: Default::default(),
        });
    }
    for shape in build_stabilizer_guide_shapes(overlay.stabilizer_guide_screen, accent)
        .into_iter()
        .flatten()
    {
        shapes.push(egui::epaint::ClippedShape {
            clip_rect: canvas_rect,
            shape,
            transform_after_tessellation: Default::default(),
        });
    }
    shapes
}

fn draw_predicted_stroke_overlay(ctx: &egui::Context, vm: &StudioViewModel, canvas_rect: Rect) {
    let Some(shape) = build_predicted_stroke_shape(
        &vm.predicted_stroke_screen,
        vm.color,
        vm.brush_opacity,
        vm.brush_radius,
        vm.zoom,
        vm.tool == ActiveTool::Eraser || vm.transparent_erase_mode,
    ) else {
        return;
    };
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_predicted_stroke"),
        ))
        .with_clip_rect(canvas_rect);
    painter.add(shape);
}

fn draw_brush_cursor(
    ctx: &egui::Context,
    vm: &StudioViewModel,
    canvas_rect: Rect,
    hw_brush_ring_active: bool,
) {
    if ctx.egui_wants_pointer_input() || ctx.is_pointer_over_egui() || vm.eyedropper_loupe.is_some()
    {
        return;
    }
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_brush_cursor"),
        ))
        .with_clip_rect(canvas_rect);

    if let Some(([x0, y0], [x1, y1])) = vm.straight_line_preview_screen {
        let p0 = Pos2::new(x0, y0);
        let p1 = Pos2::new(x1, y1);
        painter.add(Shape::dashed_line(
            &[p0, p1],
            Stroke::new(1.3, Color32::from_rgba_unmultiplied(96, 165, 250, 210)),
            6.0,
            4.0,
        ));
        painter.circle_filled(p0, 3.0, Color32::from_rgba_unmultiplied(96, 165, 250, 220));
    }

    if let Some(([ax, ay], radius_doc)) = vm.brush_resize_preview {
        let anchor = Pos2::new(ax, ay);
        let r = (radius_doc * vm.zoom).max(3.0);
        painter.circle_stroke(
            anchor,
            r + 1.0,
            Stroke::new(2.0, Color32::from_rgba_unmultiplied(15, 18, 24, 180)),
        );
        painter.circle_stroke(
            anchor,
            r,
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(96, 165, 250, 240)),
        );
        let label = format!("{radius_doc:.0} px");
        let label_center = Pos2::new(anchor.x, anchor.y - r - 18.0);
        let pill_rect = Rect::from_center_size(label_center, Vec2::new(62.0, 20.0));
        painter.rect_filled(
            pill_rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(18, 20, 26, 215),
        );
        painter.text(
            label_center,
            Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(11.5),
            Color32::from_rgba_unmultiplied(245, 248, 255, 245),
        );
        return;
    }

    if hw_brush_ring_active || !vm.show_brush_cursor_ring {
        return;
    }

    let Some([cx, cy]) = vm.cursor_screen_pos else {
        return;
    };
    let pos = Pos2::new(cx, cy);
    if !canvas_rect.contains(pos) {
        return;
    }

    let radius = (vm.brush_radius * vm.zoom).max(3.0);
    let roundness = vm.brush_roundness.clamp(0.05, 1.0);
    let draw_contour = |r_px: f32, stroke: Stroke| {
        if roundness >= 0.99 {
            painter.circle_stroke(pos, r_px, stroke);
        } else {
            let rot = vm.brush_rotation + vm.rotation_rad;
            let (sin_r, cos_r) = rot.sin_cos();
            let flip = if vm.flip_h { -1.0 } else { 1.0 };
            let mut pts = Vec::with_capacity(40);
            for i in 0..40 {
                let t = (i as f32 / 40.0) * std::f32::consts::TAU;
                let lx = t.cos() * r_px;
                let ly = t.sin() * r_px * roundness;
                let rx = (lx * cos_r - ly * sin_r) * flip;
                let ry = lx * sin_r + ly * cos_r;
                pts.push(Pos2::new(pos.x + rx, pos.y + ry));
            }
            painter.add(Shape::closed_line(pts, stroke));
        }
    };

    if vm.transparent_erase_mode {
        draw_contour(
            radius + 1.0,
            Stroke::new(1.6, Color32::from_rgba_unmultiplied(245, 158, 11, 215)),
        );
        draw_contour(
            (radius - 1.2).max(1.5),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 215)),
        );
    } else if vm.tool == ActiveTool::Eraser {
        draw_contour(
            radius + 0.9,
            Stroke::new(1.6, Color32::from_rgba_unmultiplied(15, 18, 24, 185)),
        );
        draw_contour(
            radius,
            Stroke::new(1.4, Color32::from_rgba_unmultiplied(251, 113, 133, 235)),
        );
        draw_contour(
            (radius - 2.2).max(1.5),
            Stroke::new(0.9, Color32::from_rgba_unmultiplied(255, 255, 255, 190)),
        );
    } else if vm.tool == ActiveTool::SelectionPen {
        draw_contour(
            radius + 0.8,
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(15, 18, 24, 180)),
        );
        draw_contour(
            radius,
            Stroke::new(1.3, Color32::from_rgba_unmultiplied(56, 189, 248, 235)),
        );
    } else if vm.tool == ActiveTool::SelectionEraser {
        draw_contour(
            radius + 0.8,
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(15, 18, 24, 180)),
        );
        draw_contour(
            radius,
            Stroke::new(1.3, Color32::from_rgba_unmultiplied(251, 146, 60, 235)),
        );
    } else {
        draw_contour(
            radius + 0.75,
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(15, 18, 24, 180)),
        );
        draw_contour(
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
    if vm.stabilizer_guide_screen.is_none() {
        return;
    }
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_stabilizer_guide"),
        ))
        .with_clip_rect(canvas_rect);
    for shape in build_stabilizer_guide_shapes(vm.stabilizer_guide_screen, p.accent)
        .into_iter()
        .flatten()
    {
        painter.add(shape);
    }
}

fn draw_eyedropper_loupe(ctx: &egui::Context, _p: &ThemePalette, vm: &StudioViewModel) {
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
        (ly - 46.0).max(screen.min.y + 36.0),
    );
    let sample_col = Color32::from_rgb(
        (sampled[0] * 255.0).round() as u8,
        (sampled[1] * 255.0).round() as u8,
        (sampled[2] * 255.0).round() as u8,
    );
    let prev = vm.eyedropper_compare_color.unwrap_or(vm.color);
    let prev_col = Color32::from_rgb(
        (prev[0] * 255.0).round() as u8,
        (prev[1] * 255.0).round() as u8,
        (prev[2] * 255.0).round() as u8,
    );
    let r = 24.0;
    let mut top_half = Vec::with_capacity(22);
    let mut bot_half = Vec::with_capacity(22);
    for i in 0..=20 {
        let t_top = std::f32::consts::PI + (i as f32 / 20.0) * std::f32::consts::PI;
        top_half.push(Pos2::new(
            center.x + t_top.cos() * r,
            center.y + t_top.sin() * r,
        ));
        let t_bot = (i as f32 / 20.0) * std::f32::consts::PI;
        bot_half.push(Pos2::new(
            center.x + t_bot.cos() * r,
            center.y + t_bot.sin() * r,
        ));
    }
    painter.add(Shape::convex_polygon(top_half, sample_col, Stroke::NONE));
    painter.add(Shape::convex_polygon(bot_half, prev_col, Stroke::NONE));
    painter.line_segment(
        [
            Pos2::new(center.x - r, center.y),
            Pos2::new(center.x + r, center.y),
        ],
        Stroke::new(1.0, Color32::from_white_alpha(200)),
    );
    painter.circle_stroke(center, r + 2.5, Stroke::new(3.0, Color32::WHITE));
    painter.circle_stroke(
        center,
        r + 4.0,
        Stroke::new(1.2, Color32::from_black_alpha(150)),
    );
    painter.circle_stroke(Pos2::new(lx, ly), 6.0, Stroke::new(1.5, Color32::WHITE));
    painter.circle_stroke(
        Pos2::new(lx, ly),
        7.2,
        Stroke::new(1.0, Color32::from_black_alpha(160)),
    );
    let hex = format!(
        "#{:02X}{:02X}{:02X}",
        sample_col.r(),
        sample_col.g(),
        sample_col.b()
    );
    let text_center = Pos2::new(center.x, center.y + r + 18.0);
    let pill = Rect::from_center_size(text_center, Vec2::new(66.0, 19.0));
    painter.rect_filled(
        pill,
        CornerRadius::same(6),
        Color32::from_rgba_unmultiplied(18, 20, 26, 220),
    );
    painter.text(
        text_center,
        Align2::CENTER_CENTER,
        hex,
        egui::FontId::monospace(11.0),
        Color32::from_rgb(245, 248, 255),
    );
}

fn draw_canvas_hud_badge(
    ctx: &egui::Context,
    _p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
) {
    let Some(text) = vm
        .canvas_hud_badge
        .as_ref()
        .or(vm.spring_loaded_label.as_ref())
    else {
        return;
    };
    if !canvas_rect.is_positive() {
        return;
    }
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_canvas_hud_badge"),
        ))
        .with_clip_rect(canvas_rect);
    let center = Pos2::new(canvas_rect.center().x, canvas_rect.min.y + 24.0);
    let pill_w = ((text.chars().count() as f32) * 8.0 + 24.0).max(76.0);
    let pill = Rect::from_center_size(center, Vec2::new(pill_w, 26.0));
    painter.rect_filled(
        pill,
        CornerRadius::same(13),
        Color32::from_rgba_unmultiplied(18, 20, 26, 220),
    );
    painter.rect_stroke(
        pill,
        CornerRadius::same(13),
        Stroke::new(1.0, Color32::from_white_alpha(38)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        center,
        Align2::CENTER_CENTER,
        text,
        egui::FontId::monospace(12.0),
        Color32::from_rgb(245, 248, 255),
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
                        RichText::new(match vm.replay_source {
                            ReplaySource::TimelapseFrames => format!(
                                "{} · {} {}",
                                loc.pick("延时回放", "Timelapse"),
                                vm.timelapse_frames,
                                loc.pick("帧", "frames")
                            ),
                            ReplaySource::StrokeTrajectory => format!(
                                "{} · {} {}",
                                loc.pick("轨迹回放", "Trajectory"),
                                vm.trajectory_strokes,
                                loc.pick("笔", "strokes")
                            ),
                        })
                        .strong()
                        .size(11.5)
                        .color(p.accent),
                    );
                    if ui
                        .selectable_label(
                            vm.replay_source == ReplaySource::TimelapseFrames,
                            RichText::new(loc.pick("完整画布", "Canvas")).size(10.5),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::SetReplaySource(ReplaySource::TimelapseFrames));
                    }
                    if ui
                        .selectable_label(
                            vm.replay_source == ReplaySource::StrokeTrajectory,
                            RichText::new(loc.pick("逐笔轨迹", "Strokes")).size(10.5),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::SetReplaySource(
                            ReplaySource::StrokeTrajectory,
                        ));
                    }
                    if vm.replay_source == ReplaySource::StrokeTrajectory
                        && ui
                            .selectable_label(
                                vm.replay_show_cursor,
                                RichText::new(loc.pick("显示笔尖", "Cursor")).size(10.5),
                            )
                            .clicked()
                    {
                        actions.push(StudioAction::ToggleReplayShowCursor);
                    }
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
                        .add(StudioSlider(
                            egui::Slider::new(&mut prog, 0.0..=1.0).show_value(false),
                            p,
                        ))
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

fn doc_pt_to_screen(vm: &StudioViewModel, dx: f32, dy: f32) -> Pos2 {
    let zoom = vm.zoom.max(0.05);
    let cx = (vm.canvas_width as f32) * 0.5;
    let cy = (vm.canvas_height as f32) * 0.5;
    let mut fx = dx - cx;
    let fy = dy - cy;
    if vm.flip_h {
        fx = -fx;
    }
    let (s, c) = vm.rotation_rad.sin_cos();
    let rx = fx * c - fy * s;
    let ry = fx * s + fy * c;
    Pos2::new(
        vm.canvas_bounds_screen[0] + (cx + rx) * zoom,
        vm.canvas_bounds_screen[1] + (cy + ry) * zoom,
    )
}

fn draw_ai_cleanup_roi_overlay(ctx: &egui::Context, vm: &StudioViewModel, canvas_rect: Rect) {
    let Some(roi) = vm.ai_cleanup_roi else {
        return;
    };
    if roi.width == 0 || roi.height == 0 {
        return;
    }
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_ai_cleanup_roi_overlay"),
        ))
        .with_clip_rect(canvas_rect);

    let x0 = roi.x as f32;
    let y0 = roi.y as f32;
    let x1 = (roi.x + roi.width) as f32;
    let y1 = (roi.y + roi.height) as f32;
    let pts = vec![
        doc_pt_to_screen(vm, x0, y0),
        doc_pt_to_screen(vm, x1, y0),
        doc_pt_to_screen(vm, x1, y1),
        doc_pt_to_screen(vm, x0, y1),
    ];
    let phase = -((ctx.input(|i| i.time) * 20.0) as f32).rem_euclid(12.0);
    let pulse = 0.65 + 0.35 * ((ctx.input(|i| i.time) * 3.5).sin() as f32);
    let cyan = Color32::from_rgba_unmultiplied(6, 182, 212, (pulse * 220.0).round() as u8);
    let dark_stroke = Stroke::new(1.5, Color32::from_black_alpha(150));
    let cyan_stroke = Stroke::new(1.5, cyan);

    painter.add(Shape::closed_line(pts.clone(), dark_stroke));
    stroke_dashed_polyline(
        &painter,
        &pts,
        true,
        6.0,
        6.0,
        phase,
        cyan_stroke,
        canvas_rect,
    );
}

fn render_ai_cleanup_progress_capsule(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let pulse = 0.55 + 0.45 * ((ctx.input(|i| i.time) * 4.5).sin() as f32);
    let cyan = Color32::from_rgba_unmultiplied(6, 182, 212, (pulse * 255.0).round() as u8);

    Area::new(Id::unique("saier_ai_cleanup_progress_capsule"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 74.0))
        .show(ctx, |ui| {
            floating_pill_frame(p, (12, 6), 14).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let (dot_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 4.5, cyan);

                    let status = vm
                        .ai_cleanup_status_text
                        .as_deref()
                        .unwrap_or_else(|| loc.pick("AI 正在清稿中...", "AI cleanup running..."));
                    ui.label(RichText::new(status).size(11.5).strong());

                    if ui
                        .compact_button(p, RichText::new(loc.pick("取消", "Cancel")).size(11.0))
                        .clicked()
                    {
                        actions.push(StudioAction::CancelAiLineartCleanup);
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
    let compare_mode = vm.proposal_compare_mode;
    Area::new(Id::unique("saier_ai_proposal_bar"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, offset_y))
        .show(ctx, |ui| {
            floating_pill_frame(p, (14, 7), 12).show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        ui.label(
                            RichText::new(loc.pick("✨ AI 提案待验收", "✨ AI Proposal"))
                                .strong()
                                .color(p.accent),
                        );

                        ui.separator();

                        if ui
                            .selectable_label(
                                compare_mode == ProposalCompareMode::RedBlue,
                                loc.pick("红蓝对比", "Red/Blue"),
                            )
                            .clicked()
                        {
                            actions.push(StudioAction::ProposalSetCompareMode(
                                ProposalCompareMode::RedBlue,
                            ));
                        }
                        if ui
                            .selectable_label(
                                compare_mode == ProposalCompareMode::Overlay,
                                loc.pick("叠加", "Overlay"),
                            )
                            .clicked()
                        {
                            actions.push(StudioAction::ProposalSetCompareMode(
                                ProposalCompareMode::Overlay,
                            ));
                        }
                        if ui
                            .selectable_label(
                                compare_mode == ProposalCompareMode::Split,
                                loc.pick("卷帘", "Split"),
                            )
                            .clicked()
                        {
                            actions.push(StudioAction::ProposalSetCompareMode(
                                ProposalCompareMode::Split,
                            ));
                        }

                        if compare_mode == ProposalCompareMode::Split {
                            let mut sx = vm.proposal_split_x;
                            if ui
                                .add(StudioSlider(
                                    egui::Slider::new(&mut sx, 0.05..=0.95).show_value(false),
                                    p,
                                ))
                                .changed()
                            {
                                actions.push(StudioAction::ProposalSetSplitX(sx));
                            }
                        } else {
                            let mut alpha = vm.proposal_opacity;
                            if ui
                                .add(StudioSlider(
                                    egui::Slider::new(&mut alpha, 0.0..=1.0).show_value(false),
                                    p,
                                ))
                                .changed()
                            {
                                actions.push(StudioAction::ProposalSetOpacity(alpha));
                            }
                        }

                        ui.separator();

                        let accept_btn = egui::Button::new(
                            RichText::new(loc.pick("采纳 (Enter)", "Accept (Enter)"))
                                .strong()
                                .color(p.on_accent),
                        )
                        .fill(p.accent);
                        if DialogButtonOrder::current().primary_on_right() {
                            if ui.button(loc.pick("放弃 (Esc)", "Discard (Esc)")).clicked() {
                                actions.push(StudioAction::ProposalReject);
                            }
                            if ui.button(loc.pick("分叉草稿", "Fork")).clicked() {
                                actions.push(StudioAction::ProposalFork);
                            }
                            if ui.add(accept_btn).clicked() {
                                actions.push(StudioAction::ProposalAccept);
                            }
                        } else {
                            if ui.add(accept_btn).clicked() {
                                actions.push(StudioAction::ProposalAccept);
                            }
                            if ui.button(loc.pick("分叉草稿", "Fork")).clicked() {
                                actions.push(StudioAction::ProposalFork);
                            }
                            if ui.button(loc.pick("放弃 (Esc)", "Discard (Esc)")).clicked() {
                                actions.push(StudioAction::ProposalReject);
                            }
                        }
                    });

                    if vm.proposal_is_ai_cleanup {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if !vm.proposal_is_vector {
                                ui.label(
                                    RichText::new(loc.pick("对齐微调:", "Nudge:"))
                                        .size(11.0)
                                        .color(p.text_muted),
                                );
                                let nudge = |ui: &mut egui::Ui, glyph: GlyphKind, tip: &str| {
                                    studio_icon_button(
                                        ui,
                                        p,
                                        ButtonVariant::Ghost,
                                        ButtonSize::Compact,
                                        glyph,
                                        tip,
                                    )
                                    .clicked()
                                };
                                if nudge(
                                    ui,
                                    GlyphKind::ArrowLeft,
                                    loc.pick("左移 1px", "Nudge left"),
                                ) {
                                    actions
                                        .push(StudioAction::ProposalNudgeOffset { dx: -1, dy: 0 });
                                }
                                if nudge(
                                    ui,
                                    GlyphKind::ArrowRight,
                                    loc.pick("右移 1px", "Nudge right"),
                                ) {
                                    actions
                                        .push(StudioAction::ProposalNudgeOffset { dx: 1, dy: 0 });
                                }
                                if nudge(ui, GlyphKind::ArrowUp, loc.pick("上移 1px", "Nudge up"))
                                {
                                    actions
                                        .push(StudioAction::ProposalNudgeOffset { dx: 0, dy: -1 });
                                }
                                if nudge(
                                    ui,
                                    GlyphKind::ArrowDown,
                                    loc.pick("下移 1px", "Nudge down"),
                                ) {
                                    actions
                                        .push(StudioAction::ProposalNudgeOffset { dx: 0, dy: 1 });
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "({}, {})",
                                        vm.proposal_nudge_x, vm.proposal_nudge_y
                                    ))
                                    .monospace()
                                    .size(10.5)
                                    .color(p.text_muted),
                                );
                                if (vm.proposal_nudge_x != 0 || vm.proposal_nudge_y != 0)
                                    && ui.compact_button(p, loc.pick("重置", "Reset")).clicked()
                                {
                                    actions.push(StudioAction::ProposalResetOffset);
                                }

                                ui.separator();

                                let mut force_luma = vm.proposal_force_luma_alpha;
                                if studio_checkbox(
                                    ui,
                                    p,
                                    &mut force_luma,
                                    RichText::new(loc.pick("去白底", "Luma Alpha")).size(11.0),
                                )
                                .changed()
                                {
                                    actions
                                        .push(StudioAction::ProposalSetForceLumaAlpha(force_luma));
                                }
                                let alpha_badge = if vm.proposal_had_native_alpha
                                    && !vm.proposal_force_luma_alpha
                                {
                                    loc.pick("原生透明", "Native Alpha")
                                } else {
                                    loc.pick("亮度提纯", "Luma Alpha")
                                };
                                ui.label(RichText::new(alpha_badge).size(10.0).color(p.text_muted));

                                ui.separator();

                                let vec_btn = egui::Button::new(
                                    RichText::new(loc.pick("转为矢量重绘", "Vectorize & Re-ink"))
                                        .strong()
                                        .size(11.5)
                                        .color(p.on_accent),
                                )
                                .fill(p.accent);
                                if ui.add(vec_btn).clicked() {
                                    actions.push(StudioAction::ProposalVectorizeWithCurrentBrush);
                                }
                            } else {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {}",
                                        vm.proposal_vector_stroke_count,
                                        loc.pick("笔矢量笔画", "vector strokes")
                                    ))
                                    .size(11.0)
                                    .color(p.accent),
                                );
                                ui.separator();
                                if let Some(progress) = vm.proposal_inking_anim_progress {
                                    ui.add(
                                        egui::ProgressBar::new(progress)
                                            .desired_width(110.0)
                                            .show_percentage(),
                                    );
                                    if ui.compact_button(p, loc.pick("跳过动画", "Skip")).clicked()
                                    {
                                        actions.push(StudioAction::ProposalSkipInkingAnimation);
                                    }
                                } else if ui
                                    .compact_button(p, loc.pick("重播勾线", "Replay Inking"))
                                    .clicked()
                                {
                                    actions.push(StudioAction::ProposalReplayInkingAnimation);
                                }
                            }
                        });
                    }
                });
            });
        });
}

fn clip_segment_to_rect(a: Pos2, b: Pos2, rect: Rect) -> Option<(f32, f32)> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    let checks = [
        (-dx, a.x - rect.min.x),
        (dx, rect.max.x - a.x),
        (-dy, a.y - rect.min.y),
        (dy, rect.max.y - a.y),
    ];
    for (p, q) in checks {
        if p.abs() <= 1e-6 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return None;
                }
                t1 = t1.min(r);
            }
        }
    }
    (t0 < t1).then_some((t0, t1))
}

#[allow(clippy::too_many_arguments)]
fn stroke_dashed_polyline(
    painter: &egui::Painter,
    pts: &[Pos2],
    closed: bool,
    dash_len: f32,
    gap_len: f32,
    phase: f32,
    stroke: Stroke,
    clip_rect: Rect,
) {
    let n = pts.len();
    if n < 2 || dash_len <= 0.0 {
        return;
    }
    let period = dash_len + gap_len.max(0.0);
    if period <= 1e-4 {
        return;
    }
    let padded_clip = clip_rect.expand(stroke.width.max(2.0));
    let edge_count = if closed { n } else { n - 1 };
    let mut total_dist = 0.0_f32;

    for i in 0..edge_count {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let edge_len = a.distance(b);
        if edge_len <= 1e-4 {
            continue;
        }
        if let Some((t_enter, t_exit)) = clip_segment_to_rect(a, b, padded_clip) {
            let mut along = t_enter * edge_len;
            let end_along = t_exit * edge_len;
            let mut cursor = (total_dist + along + phase).rem_euclid(period);
            while along < end_along - 1e-4 {
                let rem_edge = end_along - along;
                if cursor < dash_len {
                    let step = rem_edge.min(dash_len - cursor);
                    let t0 = along / edge_len;
                    let t1 = (along + step) / edge_len;
                    painter.line_segment([a.lerp(b, t0), a.lerp(b, t1)], stroke);
                    along += step;
                    cursor = (cursor + step).rem_euclid(period);
                } else {
                    let step = rem_edge.min(period - cursor);
                    along += step;
                    cursor = (cursor + step).rem_euclid(period);
                }
            }
        }
        total_dist += edge_len;
    }
}

fn paint_even_odd_polygon(painter: &egui::Painter, points: &[Pos2], clip: Rect, fill: Color32) {
    if points.len() < 3 {
        return;
    }
    let mut edges: Vec<_> = points
        .iter()
        .copied()
        .zip(points.iter().copied().cycle().skip(1))
        .filter(|(a, b)| a.y != b.y)
        .map(|(a, b)| if a.y < b.y { (a, b) } else { (b, a) })
        .filter(|(a, b)| b.y > clip.min.y && a.y < clip.max.y)
        .collect();
    edges.sort_by(|(a, _), (b, _)| a.y.total_cmp(&b.y));
    let Some(&(first, _)) = edges.first() else {
        return;
    };
    let bottom = edges
        .iter()
        .map(|(_, b)| b.y)
        .fold(f32::NEG_INFINITY, f32::max)
        .min(clip.max.y);
    let top = first.y.max(clip.min.y).floor() as i32;
    let mut active = Vec::<(Pos2, Pos2)>::new();
    let mut next = 0;
    let mut xs = Vec::new();
    let mut mesh = egui::Mesh::default();
    for row in top..(bottom.ceil() as i32) {
        let y = row as f32 + 0.5;
        while next < edges.len() && edges[next].0.y <= y {
            active.push(edges[next]);
            next += 1;
        }
        active.retain(|(_, b)| b.y > y);
        xs.clear();
        xs.extend(
            active
                .iter()
                .map(|(a, b)| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y)),
        );
        xs.sort_by(f32::total_cmp);
        for pair in xs.as_chunks::<2>().0 {
            let left = pair[0].max(clip.min.x);
            let right = pair[1].min(clip.max.x);
            if left < right {
                mesh.add_colored_rect(
                    Rect::from_min_max(
                        Pos2::new(left, row as f32),
                        Pos2::new(right, row as f32 + 1.0),
                    ),
                    fill,
                );
            }
        }
    }
    painter.add(Shape::mesh(mesh));
}

fn draw_selection_overlay(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
) {
    let has_committed = !vm.selection_loops_screen.is_empty();
    let has_rect_preview = vm.active_rect_preview_screen.is_some();
    let has_lasso_preview = vm.active_lasso_preview_screen.len() >= 2;
    if !has_committed && !has_rect_preview && !has_lasso_preview {
        return;
    }

    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_selection_overlay"),
        ))
        .with_clip_rect(canvas_rect);

    let ants_period = 10.0_f32;
    let ants_phase = -((ctx.input(|i| i.time) * 16.0) as f32).rem_euclid(ants_period);
    let dark_stroke = Stroke::new(1.2, Color32::from_black_alpha(205));
    let light_stroke = Stroke::new(1.0, Color32::from_white_alpha(245));

    // 1. Committed selection marching ants (continuous closed pixel-grid loops)
    for loop_pts in &vm.selection_loops_screen {
        if loop_pts.len() < 3 {
            continue;
        }
        let pts: Vec<Pos2> = loop_pts.iter().map(|&[x, y]| Pos2::new(x, y)).collect();
        painter.add(Shape::closed_line(pts.clone(), dark_stroke));
        stroke_dashed_polyline(
            &painter,
            &pts,
            true,
            5.0,
            5.0,
            ants_phase,
            light_stroke,
            canvas_rect,
        );
    }

    // 2. Real-time active drag preview (dashed dual-contrast outline + subtle fill tint + live HUD)
    let is_subtract = vm.active_selection_drag_op == Some(SelectionOp::Subtract);
    let preview_fill = if vm.active_lasso_fill_mode {
        if vm.transparent_erase_mode {
            p.danger.gamma_multiply(0.24)
        } else {
            let [r, g, b, _] = vm.color;
            Color32::from_rgba_unmultiplied(
                (r * 255.0).round() as u8,
                (g * 255.0).round() as u8,
                (b * 255.0).round() as u8,
                70,
            )
        }
    } else if is_subtract {
        p.danger.gamma_multiply(0.10)
    } else {
        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 22)
    };
    let mut hud_anchor: Option<Pos2> = None;

    if let Some(quad) = vm.active_rect_preview_screen {
        let pts: Vec<Pos2> = quad.iter().map(|&[x, y]| Pos2::new(x, y)).collect();
        painter.add(Shape::convex_polygon(
            pts.clone(),
            preview_fill,
            Stroke::NONE,
        ));
        painter.add(Shape::closed_line(pts.clone(), dark_stroke));
        stroke_dashed_polyline(
            &painter,
            &pts,
            true,
            5.0,
            4.0,
            ants_phase,
            light_stroke,
            canvas_rect,
        );
        hud_anchor = Some(pts[2]);
    }

    if has_lasso_preview {
        let pts: Vec<Pos2> = vm
            .active_lasso_preview_screen
            .iter()
            .map(|&[x, y]| Pos2::new(x, y))
            .collect();
        if vm.active_selection_preview_closed {
            paint_even_odd_polygon(&painter, &pts, canvas_rect, preview_fill);
            painter.add(Shape::closed_line(pts.clone(), dark_stroke));
            stroke_dashed_polyline(
                &painter,
                &pts,
                true,
                5.0,
                4.0,
                ants_phase,
                light_stroke,
                canvas_rect,
            );
            let mut max_x = f32::NEG_INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            for pt in &pts {
                max_x = max_x.max(pt.x);
                max_y = max_y.max(pt.y);
            }
            hud_anchor = Some(Pos2::new(max_x, max_y));
        } else {
            // Subtle closing chord so the user sees how the lasso polygon will close on release.
            if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
                let chord = [last, first];
                stroke_dashed_polyline(
                    &painter,
                    &chord,
                    false,
                    3.0,
                    4.0,
                    0.0,
                    Stroke::new(1.0, Color32::from_black_alpha(110)),
                    canvas_rect,
                );
                stroke_dashed_polyline(
                    &painter,
                    &chord,
                    false,
                    3.0,
                    4.0,
                    1.5,
                    Stroke::new(1.0, Color32::from_white_alpha(165)),
                    canvas_rect,
                );
                painter.circle(
                    first,
                    3.0,
                    Color32::from_white_alpha(235),
                    Stroke::new(1.2, Color32::from_black_alpha(200)),
                );
                hud_anchor = Some(last);
            }
            painter.add(Shape::line(pts.clone(), dark_stroke));
            stroke_dashed_polyline(
                &painter,
                &pts,
                false,
                5.0,
                4.0,
                ants_phase,
                light_stroke,
                canvas_rect,
            );
        }
    }

    if let (Some([w, h]), Some(anchor)) = (vm.active_selection_size_doc, hud_anchor) {
        if w > 0 || h > 0 {
            let prefix = match vm.active_selection_drag_op {
                Some(SelectionOp::Add) => "+ ",
                Some(SelectionOp::Subtract) => "− ",
                _ => "",
            };
            let label = format!("{prefix}{w} × {h} px");
            let font_id = egui::FontId::new(11.0, FontFamily::Monospace);
            let galley = painter.layout_no_wrap(label, font_id, Color32::from_white_alpha(245));
            let pad = Vec2::new(7.0, 3.5);
            let pill_size = galley.size() + pad * 2.0;
            let raw_pos = Pos2::new(anchor.x + 12.0, anchor.y + 12.0);
            let min_x = canvas_rect.min.x + 8.0;
            let min_y = canvas_rect.min.y + 8.0;
            let max_x = (canvas_rect.max.x - pill_size.x - 8.0).max(min_x);
            let max_y = (canvas_rect.max.y - pill_size.y - 8.0).max(min_y);
            let pill_min = Pos2::new(raw_pos.x.clamp(min_x, max_x), raw_pos.y.clamp(min_y, max_y));
            let pill_rect = Rect::from_min_size(pill_min, pill_size);
            painter.rect(
                pill_rect,
                CornerRadius::same(6),
                Color32::from_black_alpha(190),
                Stroke::new(1.0, Color32::from_white_alpha(48)),
                egui::StrokeKind::Inside,
            );
            painter.galley(pill_min + pad, galley, Color32::WHITE);
        }
    }
}

fn draw_text_edit_overlay(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
    actions: &mut Vec<StudioAction>,
) {
    let Some(overlay) = &vm.text_edit_overlay else {
        return;
    };
    let loc = vm.locale;
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_text_edit_overlay"),
        ))
        .with_clip_rect(canvas_rect);

    let sel_fill = Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 72);
    for quad in &overlay.selection_quads_screen {
        let pts: Vec<Pos2> = quad.iter().map(|&[x, y]| Pos2::new(x, y)).collect();
        painter.add(Shape::convex_polygon(pts, sel_fill, Stroke::NONE));
    }

    let pre_fill = Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 36);
    for quad in &overlay.preedit_quads_screen {
        let pts: Vec<Pos2> = quad.iter().map(|&[x, y]| Pos2::new(x, y)).collect();
        let bl = pts[3];
        let br = pts[2];
        painter.add(Shape::convex_polygon(pts, pre_fill, Stroke::NONE));
        painter.line_segment([bl, br], Stroke::new(2.0, p.accent));
    }

    let pts: Vec<Pos2> = overlay
        .box_corners_screen
        .iter()
        .map(|&[x, y]| Pos2::new(x, y))
        .collect();
    painter.add(Shape::closed_line(pts.clone(), Stroke::new(1.5, p.accent)));

    let top_mid = Pos2::new((pts[0].x + pts[1].x) * 0.5, (pts[0].y + pts[1].y) * 0.5);
    let knob = Pos2::new(overlay.rotate_knob_screen[0], overlay.rotate_knob_screen[1]);
    painter.line_segment([top_mid, knob], Stroke::new(1.4, p.accent));
    painter.circle_filled(knob, 5.0, Color32::WHITE);
    painter.circle_stroke(knob, 5.0, Stroke::new(1.6, p.accent));

    for pt in pts {
        let r = Rect::from_center_size(pt, Vec2::splat(8.0));
        painter.rect_filled(r, CornerRadius::same(2), Color32::WHITE);
        painter.rect_stroke(
            r,
            CornerRadius::same(2),
            Stroke::new(1.5, p.accent),
            egui::StrokeKind::Inside,
        );
    }

    let phase = (ctx.input(|i| i.time) * 1.8).fract();
    let blink_on = overlay.has_preedit || phase < 0.55;
    if !overlay.has_preedit {
        let secs_to_toggle = if phase < 0.55 {
            (0.55 - phase) / 1.8
        } else {
            (1.0 - phase) / 1.8
        };
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(
            secs_to_toggle.clamp(0.02, 0.35),
        ));
    }
    if blink_on {
        let c0 = Pos2::new(overlay.caret_screen.0[0], overlay.caret_screen.0[1]);
        let c1 = Pos2::new(overlay.caret_screen.1[0], overlay.caret_screen.1[1]);
        painter.line_segment(
            [c0, c1],
            Stroke::new(3.2, Color32::from_rgba_unmultiplied(255, 255, 255, 190)),
        );
        painter.line_segment([c0, c1], Stroke::new(1.8, p.accent));
    }

    Area::new(Id::unique("saier_text_edit_bar"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -34.0))
        .show(ctx, |ui| {
            floating_pill_frame(p, (12, 6), 12).show(ui, |ui| {
                let mut next = overlay.spec.clone();
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(
                        RichText::new(loc.pick("文字", "Text"))
                            .strong()
                            .color(p.accent),
                    );
                    let bold_on = next.font_weight >= 600;
                    if ui
                        .selectable_label(bold_on, RichText::new("B").strong())
                        .on_hover_text(loc.pick("粗体", "Bold"))
                        .clicked()
                    {
                        next.font_weight = if bold_on { 400 } else { 700 };
                        changed = true;
                    }
                    if ui
                        .selectable_label(next.italic, RichText::new("I").italics())
                        .on_hover_text(loc.pick("斜体", "Italic"))
                        .clicked()
                    {
                        next.italic = !next.italic;
                        changed = true;
                    }
                    ui.separator();
                    for (align, lbl) in [
                        (TextAlign::Left, loc.pick("左", "L")),
                        (TextAlign::Center, loc.pick("中", "C")),
                        (TextAlign::Right, loc.pick("右", "R")),
                    ] {
                        if ui.selectable_label(next.align == align, lbl).clicked() {
                            next.align = align;
                            changed = true;
                        }
                    }
                    let orient_lbl = if next.orientation == TextOrientation::Horizontal {
                        loc.pick("横", "H")
                    } else {
                        loc.pick("竖", "V")
                    };
                    if ui
                        .add(
                            StudioButton::new(
                                p,
                                ButtonVariant::Ghost,
                                ButtonSize::Compact,
                                orient_lbl,
                            )
                            .selected(next.orientation == TextOrientation::Vertical),
                        )
                        .on_hover_text(loc.pick("横排 / 竖排", "Horizontal / Vertical"))
                        .clicked()
                    {
                        next.orientation = match next.orientation {
                            TextOrientation::Horizontal => TextOrientation::Vertical,
                            TextOrientation::Vertical => TextOrientation::Horizontal,
                        };
                        changed = true;
                    }
                    ui.separator();
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut next.font_size)
                                .range(8.0..=200.0)
                                .speed(0.5)
                                .suffix("pt"),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut next.letter_spacing)
                                .range(-4.0..=48.0)
                                .speed(0.2)
                                .prefix(loc.pick("距", "Tr")),
                        )
                        .changed();
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut next.line_height)
                                .range(0.8..=3.0)
                                .speed(0.05)
                                .prefix(loc.pick("行", "Ln")),
                        )
                        .changed();
                    ui.separator();
                    if studio_icon_button(
                        ui,
                        p,
                        ButtonVariant::Ghost,
                        ButtonSize::Compact,
                        GlyphKind::Close,
                        loc.pick("取消", "Cancel"),
                    )
                    .clicked()
                    {
                        actions.push(StudioAction::CancelTextEdit);
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new(loc.pick("✓ 完成", "✓ Done")).strong())
                                .fill(p.accent),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::CommitTextEdit);
                    }
                });
                if changed {
                    actions.push(StudioAction::UpdateActiveTextEditSpec(next));
                }
            });
        });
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
    let mesh_cols = vm.transform_mesh_cols.clamp(2, 8);
    let mesh_rows = vm.transform_mesh_rows.clamp(2, 8);
    if !vm.transform_mesh_points_screen.is_empty()
        && vm.transform_mesh_points_screen.len() == mesh_cols * mesh_rows
    {
        let painter = ctx
            .layer_painter(LayerId::new(
                Order::Foreground,
                Id::unique("saier_mesh_warp_overlay"),
            ))
            .with_clip_rect(canvas_rect);
        let pts = &vm.transform_mesh_points_screen;
        for row in 0..mesh_rows {
            let line: Vec<Pos2> = (0..mesh_cols)
                .map(|col| Pos2::new(pts[row * mesh_cols + col][0], pts[row * mesh_cols + col][1]))
                .collect();
            painter.add(Shape::line(line, Stroke::new(1.4, p.accent)));
        }
        for col in 0..mesh_cols {
            let line: Vec<Pos2> = (0..mesh_rows)
                .map(|row| Pos2::new(pts[row * mesh_cols + col][0], pts[row * mesh_cols + col][1]))
                .collect();
            painter.add(Shape::line(line, Stroke::new(1.4, p.accent)));
        }
        for &[mx, my] in pts {
            let pos = Pos2::new(mx, my);
            painter.circle_filled(pos, 4.5, Color32::WHITE);
            painter.circle_stroke(pos, 4.5, Stroke::new(1.5, p.accent));
        }
    } else if let Some(corners) = vm.transform_corners_screen {
        let painter = ctx
            .layer_painter(LayerId::new(
                Order::Foreground,
                Id::unique("saier_transform_overlay"),
            ))
            .with_clip_rect(canvas_rect);
        let pts: Vec<Pos2> = corners.iter().map(|&[x, y]| Pos2::new(x, y)).collect();
        painter.add(Shape::closed_line(pts.clone(), Stroke::new(1.8, p.accent)));

        let top_mid = Pos2::new((pts[0].x + pts[1].x) * 0.5, (pts[0].y + pts[1].y) * 0.5);
        if vm.transform_mode == TransformMode::ScaleRotate {
            if let Some([rx, ry]) = vm.transform_rotate_knob_screen {
                let knob = Pos2::new(rx, ry);
                painter.line_segment([top_mid, knob], Stroke::new(1.5, p.accent));
                painter.circle_filled(knob, 5.5, Color32::WHITE);
                painter.circle_stroke(knob, 5.5, Stroke::new(1.8, p.accent));
            }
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
                    let is_scale = vm.transform_mode == TransformMode::ScaleRotate;
                    let is_persp = vm.transform_mode == TransformMode::PerspectiveDeform;
                    let is_mesh = vm.transform_mode == TransformMode::MeshWarp;
                    if ui
                        .selectable_label(is_scale, loc.pick("缩放旋转", "Scale/Rot"))
                        .clicked()
                    {
                        actions.push(StudioAction::SetTransformMode(TransformMode::ScaleRotate));
                    }
                    if ui
                        .selectable_label(is_persp, loc.pick("透视变形", "Perspective"))
                        .clicked()
                    {
                        actions.push(StudioAction::SetTransformMode(
                            TransformMode::PerspectiveDeform,
                        ));
                    }
                    if ui
                        .selectable_label(is_mesh, loc.pick("网格变形", "Mesh Warp"))
                        .clicked()
                    {
                        actions.push(StudioAction::SetTransformMode(TransformMode::MeshWarp));
                    }
                    if is_mesh {
                        for n in [2usize, 3, 4, 6] {
                            if ui
                                .selectable_label(
                                    vm.transform_mesh_cols == n && vm.transform_mesh_rows == n,
                                    format!("{n}×{n}"),
                                )
                                .clicked()
                            {
                                actions
                                    .push(StudioAction::SetTransformMeshGrid { cols: n, rows: n });
                            }
                        }
                    }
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
                    if ui.button(loc.pick("水平翻", "Flip H")).clicked() {
                        actions.push(StudioAction::FlipTransformHorizontal);
                    }
                    if ui.button(loc.pick("垂直翻", "Flip V")).clicked() {
                        actions.push(StudioAction::FlipTransformVertical);
                    }
                    let apply_btn = egui::Button::new(
                        RichText::new(loc.pick("确认 (Enter)", "Apply (Enter)"))
                            .strong()
                            .color(p.on_accent),
                    )
                    .fill(p.accent);
                    if DialogButtonOrder::current().primary_on_right() {
                        if ui.button(loc.pick("取消 (Esc)", "Cancel (Esc)")).clicked() {
                            actions.push(StudioAction::CancelFreeTransform);
                        }
                        if ui.add(apply_btn).clicked() {
                            actions.push(StudioAction::CommitFreeTransform);
                        }
                    } else {
                        if ui.add(apply_btn).clicked() {
                            actions.push(StudioAction::CommitFreeTransform);
                        }
                        if ui.button(loc.pick("取消 (Esc)", "Cancel (Esc)")).clicked() {
                            actions.push(StudioAction::CancelFreeTransform);
                        }
                    }
                });
            });
        });
}

fn render_actions_popover(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    let pop_w = (screen.width() - 32.0).clamp(280.0, 340.0);
    let pop_h = clamp_modal_height(screen.height(), 120.0, 220.0, 560.0);

    Area::new(Id::unique("saier_actions_popover"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::LEFT_TOP, Vec2::new(64.0, 66.0))
        .show(ctx, |ui| {
            modal_card_frame_padded(p, (14, 12)).show(ui, |ui| {
                ui.set_width(pop_w);
                let mut closed = false;
                ui.horizontal(|ui| {
                    ui.label(title_text(
                        ui.ctx(),
                        loc.pick("画布与工程文件", "Canvas & Files"),
                        13.0,
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_tip = loc.pick("关闭", "Close");
                        closed = ghost_icon_button(ui, p, GlyphKind::Close, 22.0, close_tip).clicked();
                    });
                });
                if closed {
                    if state.gradient_map_preview_layer.take().is_some() {
                        actions.push(StudioAction::ClearFilterPreview);
                    }
                    actions.push(StudioAction::ClosePopovers);
                    return;
                }
                ui.separator();

                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut state.gradient_map_tab_selected,
                        false,
                        loc.pick("画布与滤镜", "Canvas & Filters"),
                    );
                    ui.selectable_value(
                        &mut state.gradient_map_tab_selected,
                        true,
                        loc.pick("渐变映射", "Gradient Map"),
                    );
                });
                if state.gradient_map_tab_selected {
                    ScrollArea::vertical()
                        .id_salt("saier_gradient_map_scroll")
                        .max_height(pop_h)
                        .show(ui, |ui| render_gradient_map_filter(ui, p, vm, state, actions));
                    return;
                }
                if state.gradient_map_preview_layer.take().is_some() {
                    actions.push(StudioAction::ClearFilterPreview);
                }

                ScrollArea::vertical()
                    .id_salt("saier_actions_scroll")
                    .max_height(pop_h)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}: {}×{}",
                                loc.pick("画布文档", "Canvas Document"),
                                vm.canvas_width,
                                vm.canvas_height
                            ))
                            .size(11.0)
                            .color(p.accent),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                            for (label, w, h) in [
                        ("1024²", 1024u32, 1024u32),
                        ("1080p", 1920, 1080),
                        ("2048²", 2048, 2048),
                        ("4K", 3840, 2160),
                    ] {
                        if studio_button(ui, p, ButtonVariant::Ghost, ButtonSize::Compact, label)
                            .clicked()
                        {
                            state.doc_edit_w = w;
                            state.doc_edit_h = h;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("W:").size(10.5));
                    ui.add(
                        egui::DragValue::new(&mut state.doc_edit_w)
                            .range(64..=32768)
                            .speed(8.0),
                    );
                    ui.label(RichText::new("H:").size(10.5));
                    ui.add(
                        egui::DragValue::new(&mut state.doc_edit_h)
                            .range(64..=32768)
                            .speed(8.0),
                    );
                    studio_checkbox(
                        ui,
                        p,
                        &mut state.resize_anchor_center,
                        loc.pick("居中", "Center"),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    if ui.compact_button(p, loc.pick("新建画布", "New")).clicked() {
                        actions.push(StudioAction::NewCanvas {
                            width: state.doc_edit_w,
                            height: state.doc_edit_h,
                        });
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui.compact_button(p, loc.pick("改画布尺寸", "Resize")).clicked() {
                        actions.push(StudioAction::ResizeCanvas {
                            width: state.doc_edit_w,
                            height: state.doc_edit_h,
                            anchor_center: state.resize_anchor_center,
                        });
                    }
                    if ui.compact_button(p, loc.pick("缩放分辨率", "Rescale")).clicked() {
                        actions.push(StudioAction::RescaleImage {
                            width: state.doc_edit_w,
                            height: state.doc_edit_h,
                        });
                    }
                    if ui
                        .add_enabled(
                            vm.has_selection,
                            StudioButton::new(p, ButtonVariant::Secondary, ButtonSize::Compact, loc.pick("按选区裁剪", "Crop")),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::CropToSelection);
                    }
                    if ui.compact_button(p, loc.pick("全图水平翻", "Flip H")).clicked() {
                        actions.push(StudioAction::FlipCanvasDocumentHorizontal);
                    }
                    if ui.compact_button(p, loc.pick("全图垂直翻", "Flip V")).clicked() {
                        actions.push(StudioAction::FlipCanvasDocumentVertical);
                    }
                    if ui.compact_button(p, loc.pick("全图旋 90°", "Rot 90°")).clicked() {
                        actions.push(StudioAction::RotateCanvasDocument90Cw);
                    }
                });

                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new(loc.pick("制品模板（吧唧 / 本子 / 立牌 / 纸品）", "Print & Merch Templates"))
                        .size(11.0)
                        .color(p.accent),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (cat, zh, en) in [
                        (PrintTemplateCategory::Badge, "吧唧", "Badge"),
                        (PrintTemplateCategory::Book, "本子", "Book"),
                        (PrintTemplateCategory::Acrylic, "立牌/挂件", "Acrylic"),
                        (PrintTemplateCategory::Paper, "纸品/票根", "Paper"),
                    ] {
                        if ui
                            .selectable_label(state.print_template_category == cat, loc.pick(zh, en))
                            .clicked()
                        {
                            state.print_template_category = cat;
                        }
                    }
                });
                studio_checkbox(
                    ui,
                    p,
                    &mut state.print_template_soft_proof,
                    loc.pick("同时开启 CMYK 软打样", "Enable CMYK soft proof"),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for preset in builtin_print_templates()
                        .iter()
                        .filter(|tpl| tpl.spec.category == state.print_template_category)
                    {
                        let label = loc.pick(&preset.spec.name_zh, &preset.spec.name_en);
                        if studio_button(ui, p, ButtonVariant::Ghost, ButtonSize::Compact, label)
                            .on_hover_text(format!(
                                "{} · {}×{}px · {:.0} DPI",
                                loc.pick(&preset.spec.note_zh, &preset.spec.note_en),
                                preset.recommended_width_px,
                                preset.recommended_height_px,
                                preset.spec.dpi
                            ))
                            .clicked()
                        {
                            let (w, h) = resolve_canvas_size(&preset.spec, 16384);
                            actions.push(StudioAction::NewDocumentTabWithTemplate {
                                width: w,
                                height: h,
                                dpi: Some(preset.spec.dpi),
                                transparent_bg: preset.spec.transparent_background,
                                print_template: Some(preset.spec.clone()),
                                enable_soft_proof: state.print_template_soft_proof
                                    && preset.spec.recommended_soft_proof != "off",
                                title: Some(label.to_owned()),
                            });
                            actions.push(StudioAction::ClosePopovers);
                        }
                    }
                });
                if let Some(active_tpl) = &vm.print_template {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        if ui
                            .compact_button(
                                p,
                                if active_tpl.visible {
                                    loc.pick("隐藏参考线", "Hide Guides")
                                } else {
                                    loc.pick("显示参考线", "Show Guides")
                                },
                            )
                            .clicked()
                        {
                            actions.push(StudioAction::TogglePrintTemplateGuides);
                        }
                        if ui
                            .compact_button(
                                p,
                                if active_tpl.show_trim_mask {
                                    loc.pick("关成品遮罩", "Hide Mask")
                                } else {
                                    loc.pick("开成品遮罩", "Show Mask")
                                },
                            )
                            .clicked()
                        {
                            actions.push(StudioAction::TogglePrintTemplateMask);
                        }
                        if ui
                            .compact_button(p, loc.pick("清除模板", "Clear Template"))
                            .clicked()
                        {
                            actions.push(StudioAction::SetPrintTemplate(None));
                        }
                    });
                }

                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new(loc.pick("工程文件 (.saier) 与图片", "Projects & Images"))
                        .size(11.0)
                        .color(p.accent),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    if ui.button(loc.pick("保存 (⌘S)", "Save (⌘S)")).clicked() {
                        actions.push(StudioAction::SaveProject);
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui.button(loc.pick("另存为...", "Save As...")).clicked() {
                        if let Some(path) = pick_save_file(
                            loc.pick("另存为云绘工程", "Save Saier Project"),
                            "artwork.saier",
                            &["saier"],
                        ) {
                            actions.push(StudioAction::SaveProjectAs(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui.button(loc.pick("打开工程...", "Open...")).clicked() {
                        if let Some(path) = pick_open_file(
                            loc.pick("打开云绘工程", "Open Saier Project"),
                            &["saier"],
                        ) {
                            actions.push(StudioAction::LoadProjectFrom(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .button(loc.pick("导出 PNG...", "Export PNG..."))
                        .clicked()
                    {
                        if let Some(path) = pick_save_file(
                            loc.pick("导出 PNG 图像", "Export PNG Image"),
                            "artwork.png",
                            &["png"],
                        ) {
                            actions.push(StudioAction::ExportPngTo(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .button(loc.pick("导出 JPEG...", "Export JPEG..."))
                        .clicked()
                    {
                        if let Some(path) = pick_save_file(
                            loc.pick("导出 JPEG 图像", "Export JPEG Image"),
                            "artwork.jpg",
                            &["jpg", "jpeg"],
                        ) {
                            actions.push(StudioAction::ExportJpegTo(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .button(loc.pick("导入图片图层...", "Import Image..."))
                        .clicked()
                    {
                        if let Some(path) = pick_open_file(
                            loc.pick("导入图片为新图层", "Import Image as Layer"),
                            &["png", "jpg", "jpeg", "webp", "bmp"],
                        ) {
                            actions.push(StudioAction::ImportImageAsLayer(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    if ui
                        .compact_button(p, loc.pick("复制 (⌘C)", "Copy (⌘C)"))
                        .clicked()
                    {
                        actions.push(StudioAction::CopySelection);
                    }
                    if ui.compact_button(p, loc.pick("剪切 (⌘X)", "Cut (⌘X)")).clicked() {
                        actions.push(StudioAction::CutSelection);
                    }
                    if ui
                        .add_enabled(
                            vm.has_clipboard,
                            StudioButton::new(p, ButtonVariant::Secondary, ButtonSize::Compact, loc.pick("粘贴 (⌘V)", "Paste (⌘V)")),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::PasteClipboard);
                    }
                });
                if !vm.recent_files.is_empty() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(loc.pick("最近打开", "Recent Files"))
                            .size(10.5)
                            .color(p.text_muted),
                    );
                    for recent in vm.recent_files.iter().take(5) {
                        let name = std::path::Path::new(recent)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or(recent.as_str());
                        if studio_button(ui, p, ButtonVariant::Ghost, ButtonSize::Compact, name)
                            .on_hover_text(recent)
                            .clicked()
                        {
                            actions.push(StudioAction::LoadProjectFrom(std::path::PathBuf::from(
                                recent,
                            )));
                            actions.push(StudioAction::ClosePopovers);
                        }
                    }
                }

                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new(loc.pick("Adobe PSD 多图层互通", "Adobe PSD Interchange"))
                        .size(11.0)
                        .color(p.accent),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    if ui
                        .button(loc.pick("导出 PSD...", "Export .psd..."))
                        .clicked()
                    {
                        if !vm.psd_export_warnings.is_empty() {
                            state.pending_psd_export_confirm = true;
                        } else if let Some(path) = pick_save_file(
                            loc.pick("导出 Adobe PSD", "Export Adobe PSD"),
                            "artwork.psd",
                            &["psd"],
                        ) {
                            actions.push(StudioAction::ExportPsdTo(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .button(loc.pick("导入 PSD...", "Import .psd..."))
                        .clicked()
                    {
                        if let Some(path) =
                            pick_open_file(loc.pick("导入 Adobe PSD", "Import Adobe PSD"), &["psd"])
                        {
                            actions.push(StudioAction::ImportPsdFrom(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .button(loc.pick("导入 SAI2...", "Import .sai2..."))
                        .clicked()
                    {
                        if let Some(path) = pick_open_file(
                            loc.pick("导入 PaintTool SAI 2", "Import PaintTool SAI 2"),
                            &["sai2"],
                        ) {
                            actions.push(StudioAction::ImportSai2From(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                });

                ui.add_space(6.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(loc.pick("延时摄影与轨迹视频", "Timelapse & Replay Export"))
                            .size(11.0)
                            .color(p.accent),
                    );
                    let rec_label = if vm.timelapse_recording {
                        loc.pick("● 录制中 (暂停)", "● Rec (Pause)")
                    } else {
                        loc.pick("⏸ 已暂停 (恢复)", "⏸ Paused (Resume)")
                    };
                    if ui.compact_button(p, rec_label).clicked() {
                        actions.push(StudioAction::ToggleTimelapseRecording);
                    }
                    if ui
                        .selectable_label(
                            vm.hover_trajectory_enabled,
                            RichText::new(loc.pick("含抬笔移动", "Hover Travel")).size(10.5),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::ToggleHoverTrajectory);
                    }
                    if ui
                        .compact_button(p, loc.pick("清空", "Clear"))
                        .clicked()
                    {
                        actions.push(StudioAction::ClearTimelapseRecording);
                    }
                });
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
                let zh = matches!(loc, Locale::ZhCn);
                let backend_color = match vm.video_backend {
                    VideoEncoderBackend::Ffmpeg
                    | VideoEncoderBackend::MacOsAvConvert
                    | VideoEncoderBackend::WindowsMediaFoundation => {
                        Color32::from_rgb(0x22, 0xc5, 0x5e)
                    }
                    VideoEncoderBackend::BuiltinMov => Color32::from_rgb(0xf5, 0x9e, 0x0b),
                };
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    ui.label(
                        RichText::new(format!(
                            "{}: {}",
                            loc.pick("编码器", "Encoder"),
                            vm.video_backend.label(zh)
                        ))
                        .size(10.0)
                        .color(backend_color),
                    );
                    if vm.video_backend != VideoEncoderBackend::Ffmpeg {
                        let busy = vm.background_job_label.is_some();
                        if ui
                            .add_enabled(
                                !busy,
                                StudioButton::new(p, ButtonVariant::Secondary, ButtonSize::Compact, loc.pick("按需安装 FFmpeg", "Install FFmpeg")),
                            )
                            .on_hover_text(loc.pick(
                                "按需下载独立 FFmpeg 至应用数据目录以获得最高压缩比 H.264 MP4；不安装也可直接导出",
                                "Download standalone FFmpeg into app data dir for high-compression H.264 MP4 (built-in export works without it)",
                            ))
                            .clicked()
                        {
                            actions.push(StudioAction::InstallFfmpegOnDemand);
                        }
                    }
                });
                if let Some(job) = &vm.background_job_label {
                    ui.label(RichText::new(job).size(10.0).color(p.accent));
                }
                ui.add_space(4.0);
                let default_vid_ext = match vm.video_backend {
                    VideoEncoderBackend::BuiltinMov => "mov",
                    _ => "mp4",
                };
                let vid_exts = &["mp4", "mov"];
                let job_busy = vm.background_job_label.is_some();
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                    if ui
                        .add_enabled(
                            !job_busy,
                            egui::Button::new(loc.pick("15s 延时视频...", "15s Timelapse...")),
                        )
                        .clicked()
                    {
                        let def = format!("saier-timelapse-15s.{default_vid_ext}");
                        if let Some(path) = pick_save_file(
                            loc.pick("导出 15s 延时摄影视频", "Export 15s Timelapse Video"),
                            &def,
                            vid_exts,
                        ) {
                            actions.push(StudioAction::ExportTimelapseMp4To {
                                path,
                                target_secs: Some(15),
                            });
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .add_enabled(
                            !job_busy,
                            egui::Button::new(loc.pick("30s 延时视频...", "30s Timelapse...")),
                        )
                        .clicked()
                    {
                        let def = format!("saier-timelapse-30s.{default_vid_ext}");
                        if let Some(path) = pick_save_file(
                            loc.pick("导出 30s 延时摄影视频", "Export 30s Timelapse Video"),
                            &def,
                            vid_exts,
                        ) {
                            actions.push(StudioAction::ExportTimelapseMp4To {
                                path,
                                target_secs: Some(30),
                            });
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .add_enabled(
                            !job_busy,
                            egui::Button::new(loc.pick("完整延时视频...", "Full Timelapse...")),
                        )
                        .clicked()
                    {
                        let def = format!("saier-timelapse-full.{default_vid_ext}");
                        if let Some(path) = pick_save_file(
                            loc.pick("导出完整延时摄影视频", "Export Full Timelapse Video"),
                            &def,
                            vid_exts,
                        ) {
                            actions.push(StudioAction::ExportTimelapseMp4To {
                                path,
                                target_secs: None,
                            });
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .add_enabled(
                            !job_busy,
                            egui::Button::new(loc.pick("逐笔轨迹视频...", "Trajectory Video...")),
                        )
                        .clicked()
                    {
                        let def = format!("saier-trajectory-replay.{default_vid_ext}");
                        if let Some(path) = pick_save_file(
                            loc.pick("导出逐笔轨迹回放视频", "Export Stroke Trajectory Video"),
                            &def,
                            vid_exts,
                        ) {
                            actions.push(StudioAction::ExportTrajectoryMp4To(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .add_enabled(
                            !job_busy,
                            egui::Button::new(
                                loc.pick("导出轨迹 JSON...", "Export Trajectory JSON..."),
                            ),
                        )
                        .clicked()
                    {
                        if let Some(path) = pick_save_file(
                            loc.pick(
                                "导出统一绘制轨迹 JSON",
                                "Export Trajectory JSON",
                            ),
                            "artwork.saier.trajectory.json",
                            &["json"],
                        ) {
                            actions.push(StudioAction::ExportTrajectoryJsonTo(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .add_enabled(
                            !job_busy,
                            egui::Button::new(
                                loc.pick("载入轨迹回放...", "Load Trajectory Replay..."),
                            ),
                        )
                        .clicked()
                    {
                        if let Some(path) = pick_open_file(
                            loc.pick(
                                "载入轨迹 JSON 仅用于回放",
                                "Load Trajectory JSON for Replay",
                            ),
                            &["json"],
                        ) {
                            actions.push(StudioAction::ImportTrajectoryJsonForReplay(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .add_enabled(
                            !job_busy,
                            egui::Button::new(
                                loc.pick("导入轨迹并重绘到画布...", "Import & Redraw Trajectory..."),
                            ),
                        )
                        .clicked()
                    {
                        if let Some(path) = pick_open_file(
                            loc.pick(
                                "导入轨迹 JSON 并重绘到画布",
                                "Import Trajectory JSON & Redraw to Canvas",
                            ),
                            &["json"],
                        ) {
                            actions.push(StudioAction::ImportTrajectoryJsonRedrawToCanvas(path));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                    if ui
                        .add_enabled(
                            !job_busy,
                            egui::Button::new(loc.pick("PNG 帧序列...", "PNG Sequence...")),
                        )
                        .clicked()
                    {
                        if let Some(dir) = pick_folder(loc.pick(
                            "选择延时 PNG 帧序列导出目录",
                            "Choose Timelapse PNG Export Folder",
                        )) {
                            actions.push(StudioAction::ExportTimelapsePngDir(dir));
                        }
                        actions.push(StudioAction::ClosePopovers);
                    }
                });

                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new(loc.pick("尺规与对称绘图", "Rulers & Symmetry"))
                        .size(11.0)
                        .color(p.accent),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (mode, lbl) in [
                        (RulerMode::None, loc.pick("无尺规", "No Ruler")),
                        (RulerMode::Straight, loc.pick("直线尺", "Straight")),
                        (RulerMode::Ellipse, loc.pick("椭圆尺", "Ellipse")),
                        (
                            RulerMode::PerspectiveSnap,
                            loc.pick("透视吸附", "Persp Snap"),
                        ),
                    ] {
                        if ui.selectable_label(vm.ruler_mode == mode, lbl).clicked() {
                            actions.push(StudioAction::SetRulerMode(mode));
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (mode, lbl) in [
                        (SymmetryMode::None, loc.pick("无对称", "No Sym")),
                        (SymmetryMode::Vertical, loc.pick("垂直镜像", "Vert")),
                        (SymmetryMode::Horizontal, loc.pick("水平镜像", "Horiz")),
                        (SymmetryMode::Quad, loc.pick("四象限", "Quad")),
                        (SymmetryMode::Radial, loc.pick("万花筒", "Radial")),
                    ] {
                        if ui.selectable_label(vm.symmetry_mode == mode, lbl).clicked() {
                            actions.push(StudioAction::SetSymmetryMode(mode));
                        }
                    }
                    if vm.symmetry_mode == SymmetryMode::Radial {
                        let mut cnt = vm.symmetry_radial_count;
                        if ui
                            .add(egui::DragValue::new(&mut cnt).range(2..=16).suffix("x"))
                            .changed()
                        {
                            actions.push(StudioAction::SetSymmetryRadialCount(cnt));
                        }
                    }
                });

                ui.add_space(6.0);
                ui.separator();
                ui.label(
                    RichText::new(loc.pick("图像滤镜 (当前栅格图层)", "Filters (Active Raster)"))
                        .size(11.0)
                        .color(p.accent),
                );
                ui.horizontal(|ui| {
                    ui.add(
                        StudioSlider(egui::Slider::new(&mut state.filter_hue_deg, -180.0..=180.0)
                            .text(loc.pick("色相", "H")), p),
                    );
                    if ui.compact_button(p, loc.pick("应用HSL", "Apply HSL")).clicked() {
                        actions.push(StudioAction::ApplyHueSaturation {
                            hue_deg: state.filter_hue_deg,
                            sat_delta: state.filter_sat_delta,
                            light_delta: state.filter_light_delta,
                        });
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        StudioSlider(egui::Slider::new(&mut state.filter_sat_delta, -1.0..=1.0)
                            .text(loc.pick("饱和", "S")), p),
                    );
                    ui.add(
                        StudioSlider(egui::Slider::new(&mut state.filter_light_delta, -1.0..=1.0)
                            .text(loc.pick("明度", "L")), p),
                    );
                });
                ui.horizontal(|ui| {
                    ui.add(
                        StudioSlider(egui::Slider::new(&mut state.filter_blur_radius, 0.5..=24.0)
                            .text(loc.pick("模糊", "Blur")), p),
                    );
                    if ui.compact_button(p, loc.pick("模糊", "Blur")).clicked() {
                        actions.push(StudioAction::ApplyGaussianBlur(state.filter_blur_radius));
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        StudioSlider(egui::Slider::new(&mut state.filter_brightness, -0.5..=0.5)
                            .text(loc.pick("亮度", "Bright")), p),
                    );
                    ui.add(
                        StudioSlider(egui::Slider::new(&mut state.filter_contrast, -0.5..=1.0)
                            .text(loc.pick("对比", "Cont")), p),
                    );
                    if ui.compact_button(p, loc.pick("明暗", "B/C")).clicked() {
                        actions.push(StudioAction::ApplyBrightnessContrast {
                            brightness: state.filter_brightness,
                            contrast: state.filter_contrast,
                        });
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    if ui.compact_button(p, loc.pick("描边", "Outline")).clicked() {
                        actions.push(StudioAction::ApplyOutlineStroke {
                            width_px: state.filter_outline_width,
                            color: vm.color,
                        });
                    }
                    if ui.compact_button(p, loc.pick("投影", "Shadow")).clicked() {
                        actions.push(StudioAction::ApplyDropShadow {
                            offset_x: state.filter_shadow_offset,
                            offset_y: state.filter_shadow_offset,
                            blur_radius: state.filter_shadow_blur,
                            color: [0.0, 0.0, 0.0, 0.72],
                        });
                    }
                    if ui.compact_button(p, loc.pick("纸纹噪点", "Grain")).clicked() {
                        actions.push(StudioAction::ApplyFilmGrain {
                            amount: state.filter_grain_amount,
                            monochrome: true,
                            seed: 42,
                        });
                    }
                    if ui.compact_button(p, loc.pick("色散", "Chromatic")).clicked() {
                        actions.push(StudioAction::ApplyChromaticAberration {
                            shift_px: state.filter_aberration_shift,
                            radial: false,
                        });
                    }
                    if ui.compact_button(p, loc.pick("半调网点", "Halftone")).clicked() {
                        actions.push(StudioAction::ApplyHalftoneDots {
                            cell_size: state.filter_halftone_cell,
                            contrast: 0.75,
                            angle_deg: 30.0,
                        });
                    }
                    if ui.compact_button(p, loc.pick("反相", "Invert")).clicked() {
                        actions.push(StudioAction::ApplyInvertColors);
                    }
                    if ui.compact_button(p, loc.pick("自动色阶", "Levels")).clicked() {
                        actions.push(StudioAction::ApplyLevels {
                            black: 0.05,
                            gamma: 1.0,
                            white: 0.95,
                        });
                    }
                });

                render_tone_curves_section(ui, p, vm, state, actions);
                    });
            });
        });
}

fn draw_print_template_overlay(ctx: &egui::Context, vm: &StudioViewModel, canvas_rect: Rect) {
    let Some(ov) = &vm.print_template_overlay else {
        return;
    };
    if !ov.visible {
        return;
    }
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_print_template_overlay"),
        ))
        .with_clip_rect(canvas_rect);

    if ov.show_trim_mask && ov.trim_mask_screen.len() >= 3 && ov.mask_opacity > 0.01 {
        let alpha = (ov.mask_opacity.clamp(0.0, 0.95) * 255.0).round() as u8;
        let mask_color = Color32::from_rgba_unmultiplied(12, 14, 18, alpha);
        let quad = ov.canvas_quad_screen;
        let center = Pos2::new(
            (quad[0][0] + quad[1][0] + quad[2][0] + quad[3][0]) * 0.25,
            (quad[0][1] + quad[1][1] + quad[2][1] + quad[3][1]) * 0.25,
        );
        let ray_hit_quad = |pt: Pos2| -> Pos2 {
            let dx = pt.x - center.x;
            let dy = pt.y - center.y;
            let mut best_t = f32::INFINITY;
            for i in 0..4 {
                let a = Pos2::new(quad[i][0], quad[i][1]);
                let b = Pos2::new(quad[(i + 1) % 4][0], quad[(i + 1) % 4][1]);
                let sx = b.x - a.x;
                let sy = b.y - a.y;
                let denom = dx * sy - dy * sx;
                if denom.abs() <= 1e-6 {
                    continue;
                }
                let qx = a.x - center.x;
                let qy = a.y - center.y;
                let t = (qx * sy - qy * sx) / denom;
                let u = (qx * dy - qy * dx) / denom;
                if t >= 0.0 && (-1e-3..=1.001).contains(&u) && t < best_t {
                    best_t = t;
                }
            }
            if best_t.is_finite() {
                Pos2::new(center.x + dx * best_t, center.y + dy * best_t)
            } else {
                pt
            }
        };
        let mut mesh = egui::Mesh::default();
        let n = ov.trim_mask_screen.len();
        for i in 0..n {
            let p0 = Pos2::new(ov.trim_mask_screen[i][0], ov.trim_mask_screen[i][1]);
            let p1 = Pos2::new(
                ov.trim_mask_screen[(i + 1) % n][0],
                ov.trim_mask_screen[(i + 1) % n][1],
            );
            let o0 = ray_hit_quad(p0);
            let o1 = ray_hit_quad(p1);
            let base = mesh.vertices.len() as u32;
            mesh.vertices.push(egui::epaint::Vertex {
                pos: p0,
                uv: egui::epaint::WHITE_UV,
                color: mask_color,
            });
            mesh.vertices.push(egui::epaint::Vertex {
                pos: o0,
                uv: egui::epaint::WHITE_UV,
                color: mask_color,
            });
            mesh.vertices.push(egui::epaint::Vertex {
                pos: o1,
                uv: egui::epaint::WHITE_UV,
                color: mask_color,
            });
            mesh.vertices.push(egui::epaint::Vertex {
                pos: p1,
                uv: egui::epaint::WHITE_UV,
                color: mask_color,
            });
            mesh.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        painter.add(Shape::mesh(mesh));
    }

    for guide in &ov.guides {
        if guide.points_screen.len() < 2 {
            continue;
        }
        let (color, width, dashed) = match guide.role {
            PrintGuideRole::Bleed => (
                Color32::from_rgba_unmultiplied(0xef, 0x44, 0x44, 215),
                1.3,
                true,
            ),
            PrintGuideRole::Trim => (
                Color32::from_rgba_unmultiplied(0x06, 0xb6, 0xd4, 235),
                1.6,
                false,
            ),
            PrintGuideRole::Safe => (
                Color32::from_rgba_unmultiplied(0x22, 0xc5, 0x5e, 210),
                1.2,
                true,
            ),
            PrintGuideRole::Fold => (
                Color32::from_rgba_unmultiplied(0xf5, 0x9e, 0x0b, 225),
                1.3,
                true,
            ),
            PrintGuideRole::Punch | PrintGuideRole::Slot => (
                Color32::from_rgba_unmultiplied(0xa8, 0x55, 0xf7, 225),
                1.3,
                true,
            ),
        };
        let mut pts: Vec<Pos2> = guide
            .points_screen
            .iter()
            .map(|p| Pos2::new(p[0], p[1]))
            .collect();
        if guide.closed {
            pts.push(pts[0]);
        }
        if dashed {
            let stroke = Stroke::new(width, color);
            for seg in pts.windows(2) {
                painter.extend(Shape::dashed_line(&[seg[0], seg[1]], stroke, 6.0, 4.0));
            }
        } else {
            painter.add(Shape::line(pts, Stroke::new(width, color)));
        }
    }
}

fn draw_ruler_and_symmetry_overlay(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    canvas_rect: Rect,
) {
    if vm.ruler_mode == RulerMode::None
        && vm.symmetry_mode == SymmetryMode::None
        && !vm.ruler_layers.iter().any(|r| r.visible)
    {
        return;
    }
    let painter = ctx
        .layer_painter(LayerId::new(
            Order::Foreground,
            Id::unique("saier_ruler_symmetry_overlay"),
        ))
        .with_clip_rect(canvas_rect);
    let guide_color = Color32::from_rgba_unmultiplied(0x06, 0xb6, 0xd4, 150);
    let sym_color = Color32::from_rgba_unmultiplied(0xec, 0x48, 0x99, 145);

    match vm.ruler_mode {
        RulerMode::None => {}
        RulerMode::Straight => {
            let [ox, oy] = vm.ruler_origin_screen;
            let ang = vm.ruler_angle_rad + vm.rotation_rad;
            let (s, c) = ang.sin_cos();
            let span = canvas_rect.width().hypot(canvas_rect.height());
            painter.line_segment(
                [
                    Pos2::new(ox - c * span, oy - s * span),
                    Pos2::new(ox + c * span, oy + s * span),
                ],
                Stroke::new(1.4, guide_color),
            );
        }
        RulerMode::Ellipse => {
            let [ox, oy] = vm.ruler_origin_screen;
            let [rx, ry] = vm.ruler_radii;
            let (rs, rc) = vm.ruler_angle_rad.sin_cos();
            let mut pts = Vec::with_capacity(65);
            for i in 0..=64 {
                let t = (i as f32 / 64.0) * std::f32::consts::TAU;
                let ex = rx * t.cos();
                let ey = ry * t.sin();
                pts.push(Pos2::new(ox + ex * rc - ey * rs, oy + ex * rs + ey * rc));
            }
            painter.add(Shape::line(pts, Stroke::new(1.4, guide_color)));
        }
        RulerMode::PerspectiveSnap => {
            let ([ax, ay], [bx, by]) = vm.ruler_vps_screen;
            let va = Pos2::new(ax, ay);
            let vb = Pos2::new(bx, by);
            painter.line_segment([va, vb], Stroke::new(1.2, guide_color));
            painter.circle_filled(va, 5.0, p.accent);
            painter.circle_filled(vb, 5.0, p.accent);
        }
    }

    for ruler_layer in vm.ruler_layers.iter().filter(|r| r.visible) {
        let base_alpha = if ruler_layer.is_focused {
            ruler_layer.spec.guide_opacity.clamp(0.1, 1.0) * 210.0
        } else {
            ruler_layer.spec.guide_opacity.clamp(0.1, 1.0) * 115.0
        };
        let alpha = base_alpha as u8;
        let ray_alpha = ((base_alpha * 0.72) as u8).max(24);
        let r_u8 = (ruler_layer.spec.guide_color[0].clamp(0.0, 1.0) * 255.0) as u8;
        let g_u8 = (ruler_layer.spec.guide_color[1].clamp(0.0, 1.0) * 255.0) as u8;
        let b_u8 = (ruler_layer.spec.guide_color[2].clamp(0.0, 1.0) * 255.0) as u8;
        let gc = Color32::from_rgba_unmultiplied(r_u8, g_u8, b_u8, alpha);
        let stroke = Stroke::new(if ruler_layer.is_focused { 1.5 } else { 1.0 }, gc);
        let [ox, oy] = ruler_layer.origin_screen;

        for &(axis, p0, p1) in &ruler_layer.rays_screen {
            let ray_col = match axis {
                1 => Color32::from_rgba_unmultiplied(0x06, 0xb6, 0xd4, ray_alpha),
                2 => Color32::from_rgba_unmultiplied(0xa8, 0x55, 0xf7, ray_alpha),
                _ => Color32::from_rgba_unmultiplied(r_u8, g_u8, b_u8, ray_alpha),
            };
            painter.line_segment(
                [Pos2::new(p0[0], p0[1]), Pos2::new(p1[0], p1[1])],
                Stroke::new(1.0, ray_col),
            );
        }

        if let Some((ha, hb)) = ruler_layer.horizon_screen {
            let h_halo = Color32::from_rgba_unmultiplied(0, 0, 0, (alpha / 2).max(40));
            let h_col = Color32::from_rgba_unmultiplied(0xf5, 0x9e, 0x0b, alpha);
            painter.line_segment(
                [Pos2::new(ha[0], ha[1]), Pos2::new(hb[0], hb[1])],
                Stroke::new(3.0, h_halo),
            );
            painter.line_segment(
                [Pos2::new(ha[0], ha[1]), Pos2::new(hb[0], hb[1])],
                Stroke::new(if ruler_layer.is_focused { 1.75 } else { 1.1 }, h_col),
            );
        }

        match ruler_layer.spec.kind {
            RulerLayerKind::Parallel
            | RulerLayerKind::Radial
            | RulerLayerKind::Perspective1P
            | RulerLayerKind::Perspective2P
            | RulerLayerKind::Perspective3P => {}
            RulerLayerKind::Ellipse => {
                let rx = ruler_layer.radii_screen[0].max(0.5);
                let ry = ruler_layer.radii_screen[1].max(0.5);
                let (as_, ac) = ruler_layer.spec.angle_rad.sin_cos();
                let (rs, rc) = vm.rotation_rad.sin_cos();
                let fx = if vm.flip_h { -1.0_f32 } else { 1.0_f32 };
                let xform = |vx: f32, vy: f32| -> [f32; 2] {
                    let mvx = vx * fx;
                    [mvx * rc - vy * rs, mvx * rs + vy * rc]
                };
                let ux = xform(rx * ac, rx * as_);
                let uy = xform(-ry * as_, ry * ac);
                let pts: Vec<Pos2> = (0..=64)
                    .map(|i| {
                        let t = (i as f32 / 64.0) * std::f32::consts::TAU;
                        let ct = t.cos();
                        let st = t.sin();
                        Pos2::new(ox + ux[0] * ct + uy[0] * st, oy + ux[1] * ct + uy[1] * st)
                    })
                    .collect();
                painter.add(Shape::line(pts, stroke));
                if ruler_layer.is_focused {
                    let axis_col =
                        Color32::from_rgba_unmultiplied(r_u8, g_u8, b_u8, (alpha / 2).max(40));
                    painter.line_segment(
                        [
                            Pos2::new(ox - ux[0], oy - ux[1]),
                            Pos2::new(ox + ux[0], oy + ux[1]),
                        ],
                        Stroke::new(1.0, axis_col),
                    );
                    painter.line_segment(
                        [
                            Pos2::new(ox - uy[0], oy - uy[1]),
                            Pos2::new(ox + uy[0], oy + uy[1]),
                        ],
                        Stroke::new(1.0, axis_col),
                    );
                    if let Some(rot_h) = ruler_layer
                        .handles
                        .iter()
                        .find(|h| h.kind == RulerHandleKind::Rotate)
                    {
                        painter.line_segment(
                            [
                                Pos2::new(ox - uy[0], oy - uy[1]),
                                Pos2::new(rot_h.pos_screen[0], rot_h.pos_screen[1]),
                            ],
                            Stroke::new(1.2, gc),
                        );
                    }
                }
            }
            RulerLayerKind::Concentric => {
                let base_r = ruler_layer.radii_screen[0].max(16.0);
                for k in 1..=3 {
                    let r = base_r * (k as f32 * 0.5);
                    painter.circle_stroke(Pos2::new(ox, oy), r, stroke);
                }
            }
        }

        if let (Some(h_mv), Some(h_rot)) = (
            ruler_layer
                .handles
                .iter()
                .find(|h| h.kind == RulerHandleKind::HorizonMove),
            ruler_layer
                .handles
                .iter()
                .find(|h| h.kind == RulerHandleKind::HorizonRotate),
        ) {
            painter.line_segment(
                [
                    Pos2::new(h_mv.pos_screen[0], h_mv.pos_screen[1]),
                    Pos2::new(h_rot.pos_screen[0], h_rot.pos_screen[1]),
                ],
                Stroke::new(
                    1.25,
                    Color32::from_rgba_unmultiplied(0xf5, 0x9e, 0x0b, alpha),
                ),
            );
        }

        for h in &ruler_layer.handles {
            let hp = Pos2::new(h.pos_screen[0], h.pos_screen[1]);
            let r = if h.active || h.hovered { 6.5 } else { 5.0 };
            let fill = if h.active {
                p.accent
            } else if h.hovered
                || matches!(
                    h.kind,
                    RulerHandleKind::HorizonMove | RulerHandleKind::HorizonRotate
                )
            {
                Color32::from_rgb(0xf5, 0x9e, 0x0b)
            } else {
                Color32::from_rgb(r_u8, g_u8, b_u8)
            };
            if matches!(
                h.kind,
                RulerHandleKind::HorizonMove | RulerHandleKind::HorizonRotate
            ) {
                let diamond = vec![
                    Pos2::new(hp.x, hp.y - r),
                    Pos2::new(hp.x + r, hp.y),
                    Pos2::new(hp.x, hp.y + r),
                    Pos2::new(hp.x - r, hp.y),
                ];
                painter.add(Shape::convex_polygon(
                    diamond,
                    fill,
                    Stroke::new(1.4, Color32::WHITE),
                ));
            } else {
                painter.circle(hp, r, fill, Stroke::new(1.4, Color32::WHITE));
            }
            if ruler_layer.is_focused && !h.label.is_empty() {
                painter.text(
                    Pos2::new(hp.x + 8.0, hp.y - 8.0),
                    Align2::LEFT_BOTTOM,
                    &h.label,
                    egui::FontId::proportional(10.0),
                    Color32::WHITE,
                );
            }
        }
    }

    let [sx, sy] = vm.symmetry_axis_screen;
    match vm.symmetry_mode {
        SymmetryMode::None => {}
        SymmetryMode::Vertical => {
            painter.line_segment(
                [
                    Pos2::new(sx, canvas_rect.min.y),
                    Pos2::new(sx, canvas_rect.max.y),
                ],
                Stroke::new(1.3, sym_color),
            );
        }
        SymmetryMode::Horizontal => {
            painter.line_segment(
                [
                    Pos2::new(canvas_rect.min.x, sy),
                    Pos2::new(canvas_rect.max.x, sy),
                ],
                Stroke::new(1.3, sym_color),
            );
        }
        SymmetryMode::Quad => {
            painter.line_segment(
                [
                    Pos2::new(sx, canvas_rect.min.y),
                    Pos2::new(sx, canvas_rect.max.y),
                ],
                Stroke::new(1.3, sym_color),
            );
            painter.line_segment(
                [
                    Pos2::new(canvas_rect.min.x, sy),
                    Pos2::new(canvas_rect.max.x, sy),
                ],
                Stroke::new(1.3, sym_color),
            );
        }
        SymmetryMode::Radial => {
            let cnt = vm.symmetry_radial_count.max(2);
            let span = canvas_rect.width().max(canvas_rect.height());
            for k in 0..cnt {
                let ang = std::f32::consts::TAU * (f32::from(k) / f32::from(cnt));
                let (s, c) = ang.sin_cos();
                painter.line_segment(
                    [Pos2::new(sx, sy), Pos2::new(sx + c * span, sy + s * span)],
                    Stroke::new(1.1, sym_color),
                );
            }
        }
    }
}

fn render_plugins_keys_popover(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    let pop_w = (screen.width() - 32.0).clamp(260.0, 352.0);
    let pop_h = clamp_modal_height(screen.height(), 108.0, 220.0, 480.0);

    Area::new(Id::unique("saier_plugins_keys_popover"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::RIGHT_TOP, Vec2::new(-16.0, 68.0))
        .show(ctx, |ui| {
            modal_card_frame_padded(p, (14, 12)).show(ui, |ui| {
                ui.set_width(pop_w);
                ui.horizontal(|ui| {
                    ui.label(title_text(
                        ui.ctx(),
                        loc.pick(
                            "语言 · 皮肤 · 快捷键 · 插件",
                            "Language · Skins · Keymap · Plugins",
                        ),
                        13.0,
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_tip = loc.pick("关闭", "Close");
                        if ghost_icon_button(ui, p, GlyphKind::Close, 22.0, close_tip).clicked() {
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
                        ui.horizontal(|ui| {
                            if ui
                                .button(
                                    RichText::new(loc.pick(
                                        "打开完整快捷键管理与手势速查...",
                                        "Open Full Shortcuts & Gestures...",
                                    ))
                                    .size(11.0),
                                )
                                .clicked()
                            {
                                actions.push(StudioAction::TogglePopover(ActivePopover::Shortcuts));
                            }
                            ui.label(
                                RichText::new(vm.shortcut_for(KeyCommand::OpenShortcuts))
                                    .monospace()
                                    .size(10.5)
                                    .color(p.text_muted),
                            );
                        });

                        ui.add_space(6.0);
                        ui.separator();

                        // 2.5 Syncable Artist Library (Cloud Drive / Local Folder)
                        ui.label(
                            RichText::new(loc.pick(
                                "云盘同步资源库 (笔刷 / 色板 / 快捷键 / 压感)",
                                "Syncable Library (Brushes / Swatches / Keymap / Stylus)",
                            ))
                            .size(11.5)
                            .color(p.accent),
                        );
                        ui.label(
                            RichText::new(loc.pick(
                                "按设备独立写入增量副本，避免多端同时覆写冲突（兼容 iCloud Drive / OneDrive / Dropbox）。",
                                "Writes per-device replicas to avoid cloud-sync overwrite conflicts (works with iCloud Drive / OneDrive / Dropbox).",
                            ))
                            .size(10.0)
                            .color(p.text_muted),
                        );
                        let current_lib_label = vm.sync_library_dir.as_deref().unwrap_or_else(|| {
                            loc.pick("本地默认目录（未同步）", "Local Default (Not Synced)")
                        });
                        ui.label(
                            RichText::new(format!(
                                "{}: {}",
                                loc.pick("当前目录", "Folder"),
                                current_lib_label
                            ))
                            .monospace()
                            .size(10.0)
                            .color(p.text_muted),
                        );
                        if !vm.sync_library_status.is_empty() {
                            ui.label(
                                RichText::new(&vm.sync_library_status)
                                    .size(10.0)
                                    .color(p.text_muted),
                            );
                        }
                        ui.horizontal_wrapped(|ui| {
                            if let (Some(provider), Some(suggested_dir)) = (
                                vm.suggested_cloud_provider.as_deref(),
                                vm.suggested_cloud_library_dir.as_deref(),
                            ) {
                                let already_using =
                                    vm.sync_library_dir.as_deref() == Some(suggested_dir);
                                if !already_using
                                    && ui
                                        .button(
                                            RichText::new(format!(
                                                "{} ({})",
                                                loc.pick("一键启用", "Use"),
                                                provider
                                            ))
                                            .size(11.0),
                                        )
                                        .clicked()
                                {
                                    actions.push(StudioAction::SetSyncLibraryDir(Some(
                                        std::path::PathBuf::from(suggested_dir),
                                    )));
                                }
                            }
                            if ui
                                .button(
                                    RichText::new(loc.pick("选择同步文件夹...", "Choose Folder..."))
                                        .size(11.0),
                                )
                                .clicked()
                            {
                                let title = loc.pick(
                                    "选择云盘同步资源库目录",
                                    "Choose Syncable Library Folder",
                                );
                                if let Some(dir) = pick_folder(title) {
                                    actions.push(StudioAction::SetSyncLibraryDir(Some(dir)));
                                }
                            }
                            if ui
                                .button(RichText::new(loc.pick("立即刷新", "Refresh")).size(11.0))
                                .clicked()
                            {
                                actions.push(StudioAction::SyncLibraryNow);
                            }
                            if ui
                                .button(
                                    RichText::new(loc.pick("打开目录", "Reveal")).size(11.0),
                                )
                                .clicked()
                            {
                                actions.push(StudioAction::RevealSyncLibraryDir);
                            }
                            if vm.sync_library_dir.is_some()
                                && ui
                                    .button(
                                        RichText::new(loc.pick("切回本地默认", "Use Local Default"))
                                            .size(11.0),
                                    )
                                    .clicked()
                            {
                                actions.push(StudioAction::SetSyncLibraryDir(None));
                            }
                        });

                        ui.add_space(6.0);
                        ui.separator();

                        // 2.8 AI Assist (Optional)
                        render_ai_assist_settings_section(ui, ctx, p, vm, actions);

                        ui.add_space(6.0);
                        ui.separator();

                        // 3. Extensions (.saierext) & First-Party On-Demand Components (ADR D20)
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(loc.pick("扩展插件 (.saierext)", "Extensions (.saierext)"))
                                    .size(11.5)
                                    .color(p.accent),
                            );
                            if ui
                                .button(RichText::new(loc.pick("安装扩展…", "Install…")).size(10.5))
                                .clicked()
                            {
                                if let Some(path) = saier_studio::native_dialog::pick_open_file(
                                    loc.pick("选择 .saierext 扩展包", "Select .saierext Extension"),
                                    &["saierext", "json", "zip"],
                                ) {
                                    actions.push(StudioAction::InstallPluginFromPath(path));
                                }
                            }
                            if ui
                                .button(RichText::new(loc.pick("重载", "Reload")).size(10.5))
                                .clicked()
                            {
                                actions.push(StudioAction::ReloadPlugins);
                            }
                            if ui
                                .button(RichText::new(loc.pick("打开目录", "Open Folder")).size(10.5))
                                .clicked()
                            {
                                actions.push(StudioAction::RevealPluginsDir);
                            }
                            if ui
                                .button(RichText::new(loc.pick("导出模板…", "Starter…")).size(10.5))
                                .clicked()
                            {
                                if let Some(path) = saier_studio::native_dialog::pick_save_file(
                                    loc.pick("导出示例 .saierext 扩展", "Export Starter .saierext"),
                                    "starter-pack.saierext",
                                    &["saierext"],
                                ) {
                                    actions.push(StudioAction::ExportStarterPluginTemplate(path));
                                }
                            }
                        });
                        if !vm.plugin_errors.is_empty() {
                            ui.add_space(4.0);
                            card_frame(p, 8).show(ui, |ui| {
                                ui.label(
                                    RichText::new(loc.pick("扩展加载错误", "Extension Load Errors"))
                                        .strong()
                                        .size(10.5)
                                        .color(egui::Color32::from_rgb(0xd9, 0x77, 0x06)),
                                );
                                for err in &vm.plugin_errors {
                                    ui.label(
                                        RichText::new(format!("{}: {}", err.path, err.message))
                                            .size(10.0)
                                            .color(p.text_muted),
                                    );
                                }
                            });
                        }
                        for rec in &vm.plugin_records {
                            let manifest = &rec.manifest;
                            let enabled = rec.enabled;
                            let is_user =
                                rec.source == saier_studio::plugin::PluginSource::UserInstalled;
                            ui.add_space(4.0);
                            card_frame(p, 8).show(ui, |ui| {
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
                                    ui.label(
                                        RichText::new(if is_user {
                                            loc.pick("[已安装]", "[Installed]")
                                        } else {
                                            loc.pick("[内置]", "[Built-in]")
                                        })
                                        .size(9.5)
                                        .color(p.text_muted),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let mut on = enabled;
                                            if toggle_switch(
                                                ui,
                                                p,
                                                &mut on,
                                                loc.pick("启用", "Enable"),
                                            )
                                            .changed()
                                            {
                                                actions.push(StudioAction::TogglePluginEnabled(
                                                    manifest.id.clone(),
                                                ));
                                            }
                                            if is_user
                                                && ui
                                                    .button(
                                                        RichText::new(loc.pick("卸载", "Remove"))
                                                            .size(10.0),
                                                    )
                                                    .clicked()
                                            {
                                                actions.push(StudioAction::UninstallPlugin(
                                                    manifest.id.clone(),
                                                ));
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
                                        let label = if act.params.is_empty() {
                                            act.label.clone()
                                        } else {
                                            format!("{}…", act.label)
                                        };
                                        if ui
                                            .add_enabled(
                                                enabled,
                                                egui::Button::new(RichText::new(label).size(10.5)),
                                            )
                                            .on_hover_text(&act.description)
                                            .clicked()
                                        {
                                            if act.params.is_empty() {
                                                actions.push(StudioAction::RunPluginAction {
                                                    plugin_id: manifest.id.clone(),
                                                    action_id: act.id.clone(),
                                                    params: serde_json::Value::Object(
                                                        Default::default(),
                                                    ),
                                                });
                                            } else {
                                                let mut defaults = serde_json::Map::new();
                                                for ps in &act.params {
                                                    defaults.insert(
                                                        ps.id.clone(),
                                                        ps.default_value.clone(),
                                                    );
                                                }
                                                state.pending_plugin_action = Some((
                                                    manifest.id.clone(),
                                                    act.id.clone(),
                                                    defaults,
                                                ));
                                            }
                                        }
                                    }
                                });
                            });
                        }

                        if let Some((pid, aid, mut param_map)) =
                            state.pending_plugin_action.clone()
                        {
                            if let Some(act_spec) = vm
                                .plugin_records
                                .iter()
                                .find(|r| r.manifest.id == pid)
                                .and_then(|r| r.manifest.actions.iter().find(|a| a.id == aid))
                            {
                                ui.add_space(6.0);
                                card_frame(p, 8).show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!("{} — {}", loc.pick("参数", "Parameters"), act_spec.label))
                                            .strong()
                                            .size(11.0),
                                    );
                                    for ps in &act_spec.params {
                                        let entry = param_map
                                            .entry(ps.id.clone())
                                            .or_insert_with(|| ps.default_value.clone());
                                        match ps.kind {
                                            saier_studio::plugin::PluginParamKind::Number => {
                                                let mut v = entry.as_f64().unwrap_or(0.0);
                                                let lo = ps.min.unwrap_or(0.0);
                                                let hi = ps.max.unwrap_or(1.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new(&ps.label).size(10.5));
                                                    if ui.add(egui::Slider::new(&mut v, lo..=hi)).changed() {
                                                        *entry = serde_json::json!(v);
                                                    }
                                                });
                                            }
                                            saier_studio::plugin::PluginParamKind::Int => {
                                                let mut v = entry.as_i64().unwrap_or(0);
                                                let lo = ps.min.unwrap_or(0.0).round() as i64;
                                                let hi = ps.max.unwrap_or(100.0).round() as i64;
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new(&ps.label).size(10.5));
                                                    if ui.add(egui::Slider::new(&mut v, lo..=hi)).changed() {
                                                        *entry = serde_json::json!(v);
                                                    }
                                                });
                                            }
                                            saier_studio::plugin::PluginParamKind::Bool => {
                                                let mut b = entry.as_bool().unwrap_or(false);
                                                if ui.checkbox(&mut b, &ps.label).changed() {
                                                    *entry = serde_json::Value::Bool(b);
                                                }
                                            }
                                            saier_studio::plugin::PluginParamKind::Enum => {
                                                let cur = entry.as_str().unwrap_or("").to_owned();
                                                let mut next_val = cur.clone();
                                                egui::ComboBox::from_id_salt(("ext_param", &pid, &aid, &ps.id))
                                                    .selected_text(
                                                        ps.options
                                                            .iter()
                                                            .find(|o| o.value == cur)
                                                            .map_or(cur.as_str(), |o| o.label.as_str()),
                                                    )
                                                    .show_ui(ui, |ui| {
                                                        for opt in &ps.options {
                                                            ui.selectable_value(&mut next_val, opt.value.clone(), &opt.label);
                                                        }
                                                    });
                                                if next_val != cur {
                                                    *entry = serde_json::Value::String(next_val);
                                                }
                                            }
                                            saier_studio::plugin::PluginParamKind::Color => {
                                                let arr = entry.as_array();
                                                let mut rgba = [
                                                    arr.and_then(|a| a.first()).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                                                    arr.and_then(|a| a.get(1)).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                                                    arr.and_then(|a| a.get(2)).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                                                    arr.and_then(|a| a.get(3)).and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                                                ];
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new(&ps.label).size(10.5));
                                                    if ui.color_edit_button_rgba_unmultiplied(&mut rgba).changed() {
                                                        *entry = serde_json::json!(rgba);
                                                    }
                                                });
                                            }
                                            saier_studio::plugin::PluginParamKind::Text => {
                                                let mut s = entry.as_str().unwrap_or("").to_owned();
                                                let max_chars = ps
                                                    .max
                                                    .map(|m| m.round() as usize)
                                                    .unwrap_or(128)
                                                    .clamp(1, 256);
                                                ui.horizontal(|ui| {
                                                    ui.label(RichText::new(&ps.label).size(10.5));
                                                    if ui
                                                        .add(
                                                            egui::TextEdit::singleline(&mut s)
                                                                .char_limit(max_chars)
                                                                .desired_width(180.0),
                                                        )
                                                        .changed()
                                                    {
                                                        *entry = serde_json::Value::String(s);
                                                    }
                                                });
                                            }
                                        }
                                    }
                                    ui.horizontal(|ui| {
                                        if ui.button(loc.pick("运行", "Run")).clicked() {
                                            actions.push(StudioAction::RunPluginAction {
                                                plugin_id: pid.clone(),
                                                action_id: aid.clone(),
                                                params: serde_json::Value::Object(param_map.clone()),
                                            });
                                            state.pending_plugin_action = None;
                                        } else if ui.button(loc.pick("取消", "Cancel")).clicked() {
                                            state.pending_plugin_action = None;
                                        } else {
                                            state.pending_plugin_action = Some((pid, aid, param_map));
                                        }
                                    });
                                });
                            } else {
                                state.pending_plugin_action = None;
                            }
                        }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(loc.pick("按需组件 (FFmpeg / Blender)", "On-Demand Components"))
                                    .size(11.5)
                                    .color(p.accent),
                            );
                            if ui
                                .button(RichText::new(loc.pick("刷新", "Refresh")).size(10.5))
                                .clicked()
                            {
                                actions.push(StudioAction::RefreshComponents);
                            }
                            if ui
                                .button(RichText::new(loc.pick("打开目录", "Open Folder")).size(10.5))
                                .clicked()
                            {
                                actions.push(StudioAction::RevealComponentsDir);
                            }
                        });
                        for comp in &vm.components {
                            ui.add_space(4.0);
                            card_frame(p, 8).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&comp.name).strong().size(11.0));
                                    ui.label(
                                        RichText::new(comp.state.as_str())
                                            .monospace()
                                            .size(9.5)
                                            .color(p.text_muted),
                                    );
                                    if let Some(ver) = &comp.version {
                                        ui.label(RichText::new(format!("v{ver}")).monospace().size(9.5).color(p.text_muted));
                                    }
                                });
                                ui.label(RichText::new(&comp.description).size(10.0).color(p.text_muted));
                                if let Some(path) = &comp.resolved_path {
                                    ui.label(RichText::new(path).monospace().size(9.5).color(p.text_muted));
                                }
                                ui.horizontal_wrapped(|ui| {
                                    if comp.state == saier_studio::components::ComponentState::Installing {
                                        if ui.button(loc.pick("取消下载", "Cancel")).clicked() {
                                            actions.push(StudioAction::CancelComponentJob);
                                        }
                                    } else {
                                        if ui.button(RichText::new(loc.pick("从本地包安装…", "Install File…")).size(10.0)).clicked() {
                                            if let Some(path) = saier_studio::native_dialog::pick_open_file(
                                                &format!("Install {}", comp.name),
                                                &["exe", "bin", "app"],
                                            ) {
                                                actions.push(StudioAction::InstallComponentFromPath {
                                                    component_id: comp.id.clone(),
                                                    path,
                                                    version: state.component_install_version_input.clone(),
                                                    sha256: None,
                                                });
                                            }
                                        }
                                        if comp.can_rollback
                                            && ui.button(RichText::new(loc.pick("回滚", "Rollback")).size(10.0)).clicked()
                                        {
                                            actions.push(StudioAction::RollbackComponent(comp.id.clone()));
                                        }
                                        if comp.managed
                                            && ui.button(RichText::new(loc.pick("卸载", "Uninstall")).size(10.0)).clicked()
                                        {
                                            actions.push(StudioAction::UninstallComponent(comp.id.clone()));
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

fn render_blender_bridge_popover(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    let pop_w = (screen.width() - 32.0).clamp(320.0, 440.0);
    let pop_h = clamp_modal_height(screen.height(), 108.0, 280.0, 560.0);

    Area::new(Id::unique("saier_blender_bridge_popover"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 66.0))
        .show(ctx, |ui| {
            modal_card_frame_padded(p, (14, 12)).show(ui, |ui| {
                ui.set_width(pop_w);
                ui.horizontal(|ui| {
                    ui.label(title_text(
                        ui.ctx(),
                        loc.pick(
                            "Blender 3D 联动 · 空间白模与 2D 融合",
                            "Blender 3D Bridge · 2D/3D Interleaving",
                        ),
                        13.0,
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_tip = loc.pick("关闭", "Close");
                        if ghost_icon_button(ui, p, GlyphKind::Close, 22.0, close_tip).clicked() {
                            actions.push(StudioAction::ClosePopovers);
                        }
                    });
                });
                ui.separator();

                ScrollArea::vertical()
                    .id_salt("saier_blender_bridge_scroll")
                    .max_height(pop_h)
                    .show(ui, |ui| {
                        let b = &vm.blender_bridge;

                        // 1. Local Blender Environment & One-Click Installer
                        card_frame(p, 10).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let env_col = if b.blender_detected {
                                        p.success
                                    } else {
                                        p.accent
                                    };
                                    let (dot_rect, _) =
                                        ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                                    ui.painter().circle_filled(dot_rect.center(), 4.5, env_col);
                                    let title = if b.blender_detected {
                                        format!(
                                            "{} {}",
                                            loc.pick("Blender 就绪", "Blender Ready"),
                                            b.blender_version.as_deref().unwrap_or("")
                                        )
                                    } else {
                                        loc.pick(
                                            "未检测到本地 Blender",
                                            "Local Blender Not Found",
                                        )
                                        .to_owned()
                                    };
                                    ui.label(RichText::new(title).strong().size(12.0));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .compact_button(p, loc.pick("检测", "Scan"))
                                                .clicked()
                                            {
                                                actions.push(StudioAction::RefreshBlenderDetection);
                                            }
                                        },
                                    );
                                });
                                if let Some(path) = &b.blender_path {
                                    ui.label(
                                        RichText::new(path)
                                            .monospace()
                                            .size(10.0)
                                            .color(p.text_muted),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new(loc.pick(
                                            "可一键下载便携版 Blender LTS 到应用目录（无需管理员权限），或手动绑定已有路径。",
                                            "Download standalone Blender LTS on demand (no admin needed), or pick an existing install.",
                                        ))
                                        .size(10.5)
                                        .color(p.text_muted),
                                    );
                                }
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 5.0);
                                    if b.install_in_progress {
                                        ui.label(
                                            RichText::new(loc.pick(
                                                "正在后台下载/安装 Blender 组件…",
                                                "Installing Blender component in background…",
                                            ))
                                            .size(11.0)
                                            .color(p.accent),
                                        );
                                    } else {
                                        if !b.blender_detected
                                            && ui
                                                .button(
                                                    RichText::new(loc.pick(
                                                        "一键按需安装 Blender",
                                                        "Install Blender On Demand",
                                                    ))
                                                    .strong(),
                                                )
                                                .clicked()
                                        {
                                            actions.push(StudioAction::InstallBlenderOnDemand);
                                        }
                                        if ui
                                            .button(loc.pick("指定路径…", "Locate…"))
                                            .clicked()
                                        {
                                            if let Some(path) = pick_open_file(
                                                loc.pick(
                                                    "选择 Blender 程序 (.app / 可执行文件)",
                                                    "Select Blender (.app / executable)",
                                                ),
                                                &["app", "exe"],
                                            ) {
                                                actions.push(StudioAction::SetCustomBlenderPath(
                                                    Some(path.to_string_lossy().into_owned()),
                                                ));
                                            }
                                        }
                                        if b.blender_detected {
                                            if ui
                                                .button(
                                                    RichText::new(loc.pick(
                                                        "在 Blender 中打开并联动",
                                                        "Launch Blender + Sync",
                                                    ))
                                                    .strong(),
                                                )
                                                .clicked()
                                            {
                                                actions.push(StudioAction::LaunchBlenderWithBridge {
                                                    blend_path: None,
                                                });
                                            }
                                            if ui
                                                .button(loc.pick("打开 .blend…", "Open .blend…"))
                                                .clicked()
                                            {
                                                if let Some(path) = pick_open_file(
                                                    loc.pick(
                                                        "选择 Blender 工程文件",
                                                        "Select Blender Scene (.blend)",
                                                    ),
                                                    &["blend"],
                                                ) {
                                                    actions.push(
                                                        StudioAction::LaunchBlenderWithBridge {
                                                            blend_path: Some(
                                                                path.to_string_lossy().into_owned(),
                                                            ),
                                                        },
                                                    );
                                                }
                                            }
                                            let ext_lbl = if b.extension_installed {
                                                loc.pick("更新桥接插件", "Update Add-on")
                                            } else {
                                                loc.pick("安装桥接插件", "Install Add-on")
                                            };
                                            if ui.button(ext_lbl).clicked() {
                                                actions.push(
                                                    StudioAction::InstallBlenderBridgeExtension,
                                                );
                                            }
                                        }
                                    }
                                });
                            });

                        ui.add_space(8.0);

                        // 2. Live Bridge Server Card
                        card_frame(p, 10).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let dot_col = if b.running {
                                        p.success
                                    } else {
                                        p.text_muted
                                    };
                                    let (dot_rect, _) = ui.allocate_exact_size(
                                        Vec2::splat(10.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().circle_filled(dot_rect.center(), 4.5, dot_col);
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
                            RichText::new(loc.pick("3D/2D 层级融合与透视尺", "Layer Interleaving & Perspective"))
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
                                .add(StudioSlider(
                                    egui::Slider::new(&mut persp_op, 0.1..=1.0).show_value(false),
                                    p,
                                ))
                                .changed()
                            {
                                actions.push(StudioAction::SetPerspectiveGuideOpacity(persp_op));
                            }
                        });

                        if b.has_depth_pass {
                            let mut b_split = b.depth_split_t;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} {:.0}%",
                                        loc.pick("Blender 深度前后切分", "Depth Slice"),
                                        b_split * 100.0
                                    ))
                                    .size(11.0)
                                    .color(p.accent),
                                );
                                if ui
                                    .add(StudioSlider(
                                        egui::Slider::new(&mut b_split, 0.05..=0.95).show_value(false),
                                        p,
                                    ))
                                    .changed()
                                {
                                    actions.push(StudioAction::SplitBlenderByDepth(b_split));
                                }
                            });
                        }

                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                            ui.label(
                                RichText::new(loc.pick("白膜转色调:", "Poster Map:"))
                                    .size(10.5)
                                    .color(p.text_muted),
                            );
                            for (preset, lbl_zh, lbl_en) in [
                                ("gradient_map_cyber_blue", "赛博蓝", "Cyber"),
                                ("gradient_map_retro_warm", "暖红胶片", "Retro"),
                                ("gradient_map_angel_cyan", "青柠", "Cyan"),
                                ("gradient_map_acid_pop", "霓虹", "Acid"),
                            ] {
                                if studio_button(
                                    ui,
                                    p,
                                    ButtonVariant::Ghost,
                                    ButtonSize::Compact,
                                    loc.pick(lbl_zh, lbl_en),
                                )
                                .clicked()
                                {
                                    actions.push(StudioAction::ApplyPosterGradientMapPreset(
                                        preset.to_owned(),
                                    ));
                                }
                            }
                        });

                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(loc.pick(
                                "工作流: 在 Blender 侧边栏 N → Saier 点「Pull」可将当前 2D 角色放入 3D 空间透明卡片调整前后穿插；再选 Holdout 集合/深度/阴影/自发光推回 Saier，自动夹住 2D 角色。",
                                "Workflow: In Blender sidebar (N -> Saier), Pull puts your 2D art on a camera-locked card in 3D space; Push sends Holdout collections, Depth, Shadow/AO & Emission back to bracket your 2D layers.",
                            ))
                            .size(10.5)
                            .color(p.text_muted),
                        );
                    });
            });
        });
}

fn ai_line_style_label(loc: Locale, style: CleanupLineStyle) -> &'static str {
    match style {
        CleanupLineStyle::CelClosed => loc.pick("赛璐璐闭口", "Cel Closed"),
        CleanupLineStyle::MangaDynamic => loc.pick("漫画外粗内细", "Manga Dynamic"),
        CleanupLineStyle::SketchPencil => loc.pick("铅笔精修", "Sketch Pencil"),
        CleanupLineStyle::KeepHandDrawn => loc.pick("保留手绘感", "Keep Hand-Drawn"),
    }
}

fn render_ai_assist_settings_section(
    ui: &mut Ui,
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    ui.label(
        RichText::new(loc.pick("AI 协同（可选）", "AI Assist (Optional)"))
            .size(11.5)
            .color(p.accent),
    );

    let mut ai_enabled = vm.ai_assist.enabled;
    if toggle_switch(
        ui,
        p,
        &mut ai_enabled,
        RichText::new(loc.pick("启用 AI 线稿清稿协同", "Enable AI Lineart Cleanup Assist"))
            .size(11.5),
    )
    .changed()
    {
        actions.push(StudioAction::SetAiAssistEnabled(ai_enabled));
    }

    if !vm.ai_assist.enabled {
        ui.label(
            RichText::new(loc.pick(
                "默认关闭。保持 Saier 100% 离线运行，不会发起任何外部网络请求。",
                "Disabled by default. Keeps Saier 100% offline with zero external requests.",
            ))
            .size(10.0)
            .color(p.text_muted),
        );
        return;
    }

    ui.add_space(4.0);
    card_frame(p, 8).show(ui, |ui| {
        // Provider selector
        ui.label(
            RichText::new(loc.pick("推理后端", "Provider"))
                .size(11.0)
                .color(p.text_muted),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
            if ui
                .selectable_label(
                    vm.ai_assist.provider == AiCleanupProviderKind::Gemini,
                    RichText::new("Gemini (Nano Banana 3)").size(11.0),
                )
                .clicked()
            {
                actions.push(StudioAction::SetAiCleanupProvider(
                    AiCleanupProviderKind::Gemini,
                ));
            }
            if ui
                .selectable_label(
                    vm.ai_assist.provider == AiCleanupProviderKind::Codex,
                    RichText::new(loc.pick("Codex (本机 CLI)", "Codex (Local CLI)")).size(11.0),
                )
                .clicked()
            {
                actions.push(StudioAction::SetAiCleanupProvider(
                    AiCleanupProviderKind::Codex,
                ));
            }
        });

        ui.add_space(4.0);

        match vm.ai_assist.provider {
            AiCleanupProviderKind::Gemini => {
                // Model presets + editable model input
                ui.label(
                    RichText::new(loc.pick("Gemini 模型", "Gemini Model"))
                        .size(10.5)
                        .color(p.text_muted),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for preset in [
                        "gemini-nano-banana-3",
                        "gemini-nano-banana-2.1",
                        "gemini-3.1-flash-image",
                    ] {
                        if ui
                            .selectable_label(
                                vm.ai_assist.gemini_model == preset,
                                RichText::new(preset).size(10.0),
                            )
                            .clicked()
                        {
                            actions.push(StudioAction::SetAiGeminiModel(preset.to_owned()));
                        }
                    }
                });
                let mut model_buf = vm.ai_assist.gemini_model.clone();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut model_buf)
                            .desired_width(f32::INFINITY)
                            .hint_text("gemini-nano-banana-3"),
                    )
                    .changed()
                {
                    actions.push(StudioAction::SetAiGeminiModel(model_buf));
                }

                ui.add_space(4.0);
                // Resolution selector
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(loc.pick("分辨率:", "Resolution:"))
                            .size(10.5)
                            .color(p.text_muted),
                    );
                    for (sz, lbl) in [
                        (GeminiImageSize::Size1K, "1K"),
                        (GeminiImageSize::Size2K, "2K"),
                        (GeminiImageSize::Size4K, "4K"),
                    ] {
                        if ui
                            .selectable_label(
                                vm.ai_assist.gemini_image_size == sz,
                                RichText::new(lbl).size(10.5),
                            )
                            .clicked()
                        {
                            actions.push(StudioAction::SetAiGeminiImageSize(sz));
                        }
                    }
                });

                // Thinking toggle
                let mut thinking = vm.ai_assist.gemini_thinking;
                if toggle_switch(
                    ui,
                    p,
                    &mut thinking,
                    RichText::new("Visual Thinking").size(10.5),
                )
                .changed()
                {
                    actions.push(StudioAction::SetAiGeminiThinking(thinking));
                }

                // Custom Base URL
                ui.label(
                    RichText::new(loc.pick("自定义 Base URL", "Custom Base URL"))
                        .size(10.5)
                        .color(p.text_muted),
                );
                let mut base_url_buf = vm.ai_assist.gemini_base_url.clone();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut base_url_buf)
                            .desired_width(f32::INFINITY)
                            .hint_text("https://generativelanguage.googleapis.com"),
                    )
                    .changed()
                {
                    actions.push(StudioAction::SetAiGeminiBaseUrl(base_url_buf));
                }

                ui.add_space(4.0);
                // Secure API Key input (stored only in egui transient UI memory)
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Gemini API Key")
                            .size(10.5)
                            .color(p.text_muted),
                    );
                    let (src_lbl, src_col) = match vm.ai_gemini_key_source {
                        CredentialSource::Keychain => {
                            (loc.pick("已存钥匙串", "Keychain"), p.success)
                        }
                        CredentialSource::Environment => (
                            loc.pick("Env: GEMINI_API_KEY", "Env: GEMINI_API_KEY"),
                            p.accent,
                        ),
                        CredentialSource::None => {
                            (loc.pick("未配置", "Not Configured"), p.text_muted)
                        }
                    };
                    ui.label(RichText::new(src_lbl).size(10.0).color(src_col));
                });

                let key_mem_id = Id::unique("saier_ai_gemini_key_transient");
                let mut key_buf =
                    ctx.data_mut(|d| d.get_temp::<String>(key_mem_id).unwrap_or_default());
                ui.add(
                    egui::TextEdit::singleline(&mut key_buf)
                        .password(true)
                        .desired_width(f32::INFINITY)
                        .hint_text(loc.pick(
                            "输入 Gemini API Key（仅存系统钥匙串）",
                            "Enter Gemini API Key (saved to OS keychain only)",
                        )),
                );
                ui.horizontal(|ui| {
                    let can_save = !key_buf.trim().is_empty();
                    if ui
                        .add_enabled(
                            can_save,
                            egui::Button::new(
                                RichText::new(loc.pick("保存到系统钥匙串", "Save to Keychain"))
                                    .size(10.5),
                            ),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::SaveGeminiApiKey(key_buf.clone()));
                        key_buf.clear();
                    }
                    if ui
                        .add_enabled(
                            vm.ai_gemini_key_source == CredentialSource::Keychain,
                            egui::Button::new(RichText::new(loc.pick("清除", "Clear")).size(10.5)),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::DeleteGeminiApiKey);
                    }
                });
                ctx.data_mut(|d| {
                    if key_buf.is_empty() {
                        d.remove::<String>(key_mem_id);
                    } else {
                        d.insert_temp(key_mem_id, key_buf);
                    }
                });
            }
            AiCleanupProviderKind::Codex => {
                ui.label(
                    RichText::new(
                        loc.pick("Codex 模型覆盖（可选）", "Codex Model Override (Optional)"),
                    )
                    .size(10.5)
                    .color(p.text_muted),
                );
                let mut codex_model = vm.ai_assist.codex_model.clone();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut codex_model)
                            .desired_width(f32::INFINITY)
                            .hint_text(loc.pick("留空使用默认模型", "Leave empty for default")),
                    )
                    .changed()
                {
                    actions.push(StudioAction::SetAiCodexModel(codex_model));
                }

                ui.label(
                    RichText::new(loc.pick(
                        "Codex 可执行文件路径（可选）",
                        "Codex Executable Path (Optional)",
                    ))
                    .size(10.5)
                    .color(p.text_muted),
                );
                let mut codex_exe = vm.ai_assist.codex_executable.clone();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut codex_exe)
                            .desired_width(f32::INFINITY)
                            .hint_text("codex"),
                    )
                    .changed()
                {
                    actions.push(StudioAction::SetAiCodexExecutable(codex_exe));
                }
            }
        }

        ui.add_space(4.0);
        ui.separator();

        // Shared preferences
        ui.label(
            RichText::new(loc.pick("默认勾线风格", "Default Line Style"))
                .size(10.5)
                .color(p.text_muted),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for style in [
                CleanupLineStyle::CelClosed,
                CleanupLineStyle::MangaDynamic,
                CleanupLineStyle::SketchPencil,
                CleanupLineStyle::KeepHandDrawn,
            ] {
                if ui
                    .selectable_label(
                        vm.ai_assist.line_style == style,
                        RichText::new(ai_line_style_label(loc, style)).size(10.5),
                    )
                    .clicked()
                {
                    actions.push(StudioAction::SetAiLineStyle(style));
                }
            }
        });

        let mut auto_align = vm.ai_assist.auto_align;
        if toggle_switch(
            ui,
            p,
            &mut auto_align,
            RichText::new(loc.pick("自动像素对齐 (±12px)", "Auto-Align (±12px)")).size(10.5),
        )
        .changed()
        {
            actions.push(StudioAction::SetAiAutoAlign(auto_align));
        }

        let mut show_anim = vm.ai_assist.show_inking_animation;
        if toggle_switch(
            ui,
            p,
            &mut show_anim,
            RichText::new(loc.pick("逐笔勾线演示动画", "Animated Inking Preview")).size(10.5),
        )
        .changed()
        {
            actions.push(StudioAction::SetAiShowInkingAnimation(show_anim));
        }

        let mut rec_strokes = vm.ai_assist.timelapse_record_strokes;
        if toggle_switch(
            ui,
            p,
            &mut rec_strokes,
            RichText::new(loc.pick("延时记录矢量笔顺", "Record Vector Strokes in Timelapse"))
                .size(10.5),
        )
        .changed()
        {
            actions.push(StudioAction::SetAiTimelapseRecordStrokes(rec_strokes));
        }
    });
}

fn render_ai_cleanup_popover(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    let pop_w = (screen.width() - 32.0).clamp(320.0, 430.0);
    let pop_h = clamp_modal_height(screen.height(), 108.0, 260.0, 520.0);

    Area::new(Id::unique("saier_ai_cleanup_popover"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 66.0))
        .show(ctx, |ui| {
            modal_card_frame_padded(p, (14, 12)).show(ui, |ui| {
                ui.set_width(pop_w);
                ui.horizontal(|ui| {
                    ui.label(title_text(
                        ui.ctx(),
                        loc.pick(
                            "AI 线稿清稿 · 矢量重绘",
                            "AI Lineart Cleanup & Vector Re-ink",
                        ),
                        13.0,
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_tip = loc.pick("关闭", "Close");
                        if ghost_icon_button(ui, p, GlyphKind::Close, 22.0, close_tip).clicked() {
                            actions.push(StudioAction::ClosePopovers);
                        }
                    });
                });
                ui.separator();

                ScrollArea::vertical()
                    .id_salt("saier_ai_cleanup_scroll")
                    .max_height(pop_h)
                    .show(ui, |ui| {
                        // Badges: Provider + Scope + Active Brush
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                            let provider_badge = match vm.ai_assist.provider {
                                AiCleanupProviderKind::Gemini => {
                                    format!("Gemini · {}", vm.ai_assist.gemini_model)
                                }
                                AiCleanupProviderKind::Codex => {
                                    if vm.ai_assist.codex_model.trim().is_empty() {
                                        "Codex CLI".to_owned()
                                    } else {
                                        format!("Codex · {}", vm.ai_assist.codex_model)
                                    }
                                }
                            };
                            well_frame(p, 6).show(ui, |ui| {
                                ui.label(RichText::new(provider_badge).size(10.5).color(p.accent));
                            });

                            let scope_badge = if vm.has_selection {
                                loc.pick("范围: 选区 ROI", "Scope: Selection ROI")
                            } else {
                                loc.pick("范围: 草稿包围盒", "Scope: Draft BBox")
                            };
                            well_frame(p, 6).show(ui, |ui| {
                                ui.label(RichText::new(scope_badge).size(10.5).color(p.text_muted));
                            });

                            let brush_badge = format!(
                                "{}: {} ({:.1}px)",
                                loc.pick("笔刷", "Brush"),
                                i18n::tool_label(loc, vm.tool),
                                vm.brush_radius * 2.0
                            );
                            well_frame(p, 6).show(ui, |ui| {
                                ui.label(RichText::new(brush_badge).size(10.5).color(p.text_muted));
                            });
                        });

                        ui.add_space(8.0);

                        // Line style selector
                        ui.label(
                            RichText::new(loc.pick("清稿线稿风格", "Line Style"))
                                .size(11.5)
                                .color(p.accent),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                            for style in [
                                CleanupLineStyle::CelClosed,
                                CleanupLineStyle::MangaDynamic,
                                CleanupLineStyle::SketchPencil,
                                CleanupLineStyle::KeepHandDrawn,
                            ] {
                                if ui
                                    .selectable_label(
                                        vm.ai_assist.line_style == style,
                                        RichText::new(ai_line_style_label(loc, style)).size(11.0),
                                    )
                                    .clicked()
                                {
                                    actions.push(StudioAction::SetAiLineStyle(style));
                                }
                            }
                        });

                        ui.add_space(8.0);

                        // Optional user prompt (transient egui buffer)
                        ui.label(
                            RichText::new(loc.pick("补充提示词（可选）", "Prompt (Optional)"))
                                .size(11.5)
                                .color(p.accent),
                        );
                        let prompt_id = Id::unique("saier_ai_cleanup_prompt_buf");
                        let mut prompt_buf = ctx.data_mut(|d| {
                            d.get_temp::<String>(prompt_id).unwrap_or_default()
                        });
                        ui.add(
                            egui::TextEdit::multiline(&mut prompt_buf)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .hint_text(loc.pick(
                                    "例如：强化外轮廓、保持闭口",
                                    "e.g. Sharpen outer contour, keep gaps closed",
                                )),
                        );
                        ctx.data_mut(|d| {
                            d.insert_temp(prompt_id, prompt_buf.clone());
                        });

                        ui.add_space(8.0);

                        if vm.ai_cleanup_running {
                            card_frame(p, 8).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let status = vm.ai_cleanup_status_text.as_deref().unwrap_or_else(
                                        || loc.pick("AI 正在清稿中...", "AI cleanup running..."),
                                    );
                                    ui.label(RichText::new(status).size(11.5).strong());
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .button(loc.pick("取消", "Cancel"))
                                                .clicked()
                                            {
                                                actions.push(StudioAction::CancelAiLineartCleanup);
                                            }
                                        },
                                    );
                                });
                            });
                        } else if !vm.ai_assist.privacy_acknowledged {
                            card_frame(p, 8).show(ui, |ui| {
                                ui.label(
                                    RichText::new(loc.pick("隐私与安全说明", "Privacy Notice"))
                                        .strong()
                                        .size(11.5)
                                        .color(p.accent),
                                );
                                ui.label(
                                    RichText::new(loc.pick(
                                        "将发送裁剪后的 ROI 草稿（以及同 ROI 内可见的参考线稿层，如有）与风格提示词给所选推理后端；隐藏图层与隐藏分组绝不上传，原始草稿图层不会被覆盖。",
                                        "Sends only the cropped ROI draft (and any visible reference lineart in the same ROI) plus style prompt to the selected provider; hidden layers/groups are never uploaded and your draft layer is never overwritten.",
                                    ))
                                    .size(10.5)
                                    .color(p.text_muted),
                                );
                                ui.add_space(6.0);
                                let agree_btn = egui::Button::new(
                                    RichText::new(loc.pick(
                                        "同意并开始清稿",
                                        "Agree & Run",
                                    ))
                                    .strong()
                                    .color(p.on_accent),
                                )
                                .fill(p.accent);
                                if ui.add(agree_btn).clicked() {
                                    actions.push(StudioAction::AcknowledgeAiPrivacy);
                                    actions.push(StudioAction::StartAiLineartCleanup {
                                        prompt: prompt_buf,
                                        style: Some(vm.ai_assist.line_style),
                                        provider: Some(vm.ai_assist.provider),
                                    });
                                }
                            });
                        } else {
                            let run_btn = egui::Button::new(
                                RichText::new(loc.pick(
                                    "开始清稿勾线",
                                    "Run Cleanup",
                                ))
                                .strong()
                                .color(p.on_accent),
                            )
                            .fill(p.accent);
                            if ui.add(run_btn).clicked() {
                                actions.push(StudioAction::StartAiLineartCleanup {
                                    prompt: prompt_buf,
                                    style: Some(vm.ai_assist.line_style),
                                    provider: Some(vm.ai_assist.provider),
                                });
                            }
                        }

                        if let Some(err) = &vm.ai_cleanup_error {
                            ui.add_space(6.0);
                            card_frame(p, 8).show(ui, |ui| {
                                ui.label(
                                    RichText::new(err)
                                        .size(10.5)
                                        .color(Color32::from_rgb(239, 68, 68)),
                                );
                            });
                        }
                    });
            });
        });
}

fn render_document_tabs_bar(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let scroll_out =
        ScrollArea::horizontal()
            .id_salt("saier_doc_tabs_scroll")
            .auto_shrink([false, true])
            .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.spacing_mut().interact_size.y = 18.0;
                    let home_active = vm.active_popover == ActivePopover::Welcome;
                    if ui
                        .add(
                            pill_button(
                                RichText::new(loc.pick("⌂ 最近画稿", "⌂ Recent"))
                                    .size(11.0)
                                    .color(if home_active {
                                        p.accent
                                    } else {
                                        p.text_primary
                                    }),
                                p,
                                home_active,
                            )
                            .min_size(Vec2::new(66.0, 20.0)),
                        )
                        .on_hover_text(
                            loc.pick("打开欢迎页与最近画稿画廊", "Open Welcome & Recent Artworks"),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::OpenWelcomeHub);
                    }
                    for tab in &vm.tabs {
                        tab_frame(p, tab.active).show(ui, |ui| {
                            ui.horizontal_centered(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.spacing_mut().interact_size.y = 15.0;
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(&tab.title).size(11.5).color(
                                                if tab.active { p.accent } else { p.text_primary },
                                            ),
                                        )
                                        .extend()
                                        .selectable(false)
                                        .sense(egui::Sense::click()),
                                    )
                                    .clicked()
                                {
                                    actions.push(StudioAction::SwitchDocumentTab(tab.index));
                                }
                                if tab.dirty {
                                    let (dot_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(6.0, 6.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter()
                                        .circle_filled(dot_rect.center(), 3.0, p.warning);
                                }
                                if vm.tabs.len() > 1
                                    && ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new("×").size(11.5).color(p.text_muted),
                                            )
                                            .selectable(false)
                                            .sense(egui::Sense::click()),
                                        )
                                        .on_hover_text(loc.pick("关闭标签页", "Close Tab"))
                                        .clicked()
                                {
                                    actions.push(StudioAction::RequestCloseDocumentTab(tab.index));
                                }
                            });
                        });
                    }
                    if ui
                        .add(
                            pill_button(
                                RichText::new("+").size(12.0).color(p.text_primary),
                                p,
                                false,
                            )
                            .min_size(Vec2::new(22.0, 20.0)),
                        )
                        .on_hover_text(loc.pick("新建文档标签页", "New Document Tab"))
                        .clicked()
                    {
                        actions.push(StudioAction::NewDocumentTab {
                            width: vm.canvas_width,
                            height: vm.canvas_height,
                        });
                    }
                });
            });
    paint_horizontal_scroll_right_fade(
        ui,
        scroll_out.inner_rect,
        scroll_out.content_size.x,
        scroll_out.state.clamped_offset().x,
        p.toolbar_bg,
    );
}

fn gradient_stop_color(color: [f32; 4]) -> Color32 {
    let [r, g, b, _] = color.map(|v| (v * 255.0).round() as u8);
    Color32::from_rgb(r, g, b)
}

fn gradient_color_at(stops: &[GradientStop], position: f32) -> [f32; 4] {
    let right = stops.partition_point(|stop| stop.0 <= position);
    if right == 0 {
        return stops[0].1;
    }
    if right == stops.len() {
        return stops[right - 1].1;
    }
    let (left_pos, left) = stops[right - 1];
    let (right_pos, right) = stops[right];
    let blend = (position - left_pos) / (right_pos - left_pos);
    std::array::from_fn(|i| left[i] + (right[i] - left[i]) * blend)
}

fn render_gradient_map_editor(
    ui: &mut Ui,
    p: &ThemePalette,
    loc: Locale,
    editor: &mut GradientMapEditor,
) -> bool {
    let previous = editor.stops.clone();
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 40.0),
        egui::Sense::click_and_drag(),
    );
    let bar = Rect::from_min_max(
        rect.min + Vec2::new(7.0, 0.0),
        Pos2::new((rect.max.x - 7.0).max(rect.min.x + 8.0), rect.min.y + 22.0),
    );
    let position_at = |x: f32| ((x - bar.min.x) / bar.width()).clamp(0.0, 1.0);
    let x_at = |position: f32| bar.min.x + bar.width() * position;
    let select_marker = |editor: &mut GradientMapEditor, at: Pos2| {
        if at.y < bar.max.y {
            return false;
        }
        let nearest = editor
            .stops
            .iter()
            .enumerate()
            .map(|(index, &(position, _))| (index, (x_at(position) - at.x).abs()))
            .filter(|&(_, distance)| distance <= 10.0)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((index, _)) = nearest {
            editor.selected = index;
        }
        nearest.is_some()
    };
    if response.drag_started() {
        editor.dragging = ui
            .input(|input| input.pointer.press_origin())
            .is_some_and(|position| select_marker(editor, position));
    }
    if response.dragged() && editor.dragging {
        if let Some(at) = response.interact_pointer_pos() {
            editor.move_selected(position_at(at.x));
        }
    }
    if response.drag_stopped() {
        editor.dragging = false;
    }
    if response.clicked() {
        if let Some(at) = response.interact_pointer_pos() {
            if bar.contains(at) && editor.stops.len() < MAX_GRADIENT_MAP_STOPS {
                let position = position_at(at.x);
                let color = gradient_color_at(&editor.stops, position);
                editor.selected = editor.stops.partition_point(|stop| stop.0 <= position);
                editor.stops.insert(editor.selected, (position, color));
            } else {
                select_marker(editor, at);
            }
        }
    }
    response.on_hover_text(loc.pick(
        "单击色条添加色标，拖动下方色标调整位置",
        "Click the bar to add a stop. Drag a stop below the bar to move it.",
    ));

    let mut mesh = egui::Mesh::default();
    let mut left = (0.0, editor.stops[0].1);
    for right in editor.stops.iter().copied().chain(std::iter::once((
        1.0,
        editor.stops[editor.stops.len() - 1].1,
    ))) {
        if right.0 > left.0 {
            let lx = x_at(left.0);
            let rx = x_at(right.0);
            let lc = gradient_stop_color(left.1);
            let rc = gradient_stop_color(right.1);
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(Pos2::new(lx, bar.min.y), lc);
            mesh.colored_vertex(Pos2::new(rx, bar.min.y), rc);
            mesh.colored_vertex(Pos2::new(rx, bar.max.y), rc);
            mesh.colored_vertex(Pos2::new(lx, bar.max.y), lc);
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        }
        left = right;
    }
    ui.painter().add(Shape::mesh(mesh));
    ui.painter().rect_stroke(
        bar,
        CornerRadius::ZERO,
        stroke_subtle(p, ui.ctx().pixels_per_point()),
        egui::StrokeKind::Inside,
    );
    for (index, &(pos, rgba)) in editor.stops.iter().enumerate() {
        let x = x_at(pos);
        let y = bar.max.y;
        let selected = index == editor.selected;
        ui.painter().add(Shape::convex_polygon(
            vec![
                Pos2::new(x, y + 1.0),
                Pos2::new(x + 6.0, y + 7.0),
                Pos2::new(x + 6.0, y + 16.0),
                Pos2::new(x - 6.0, y + 16.0),
                Pos2::new(x - 6.0, y + 7.0),
            ],
            gradient_stop_color(rgba),
            Stroke::new(
                if selected { 2.0 } else { 1.0 },
                if selected { p.accent } else { p.border_control },
            ),
        ));
    }

    ui.horizontal_wrapped(|ui| {
        let popup_id = ui.scope_id().with("gradient_stop_color");
        let mut color = gradient_stop_color(editor.stops[editor.selected].1);
        let button = ui
            .add(StudioButton::new(
                p,
                ButtonVariant::Secondary,
                ButtonSize::Compact,
                loc.pick("色标颜色", "Stop Color"),
            ))
            .on_hover_text(format!(
                "#{:02X}{:02X}{:02X}",
                color.r(),
                color.g(),
                color.b()
            ));
        egui::Popup::menu(&button)
            .id(popup_id)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                if egui::widgets::color_picker::color_picker_color32(
                    ui,
                    &mut color,
                    egui::widgets::color_picker::Alpha::Opaque,
                ) {
                    editor.stops[editor.selected].1 = [
                        f32::from(color.r()) / 255.0,
                        f32::from(color.g()) / 255.0,
                        f32::from(color.b()) / 255.0,
                        1.0,
                    ];
                }
            });
        editor.editing_color = egui::Popup::is_id_open(ui.ctx(), popup_id);

        let mut position_percent = editor.stops[editor.selected].0 * 100.0;
        let position_edit = ui
            .add(
                egui::DragValue::new(&mut position_percent)
                    .range(0.0..=100.0)
                    .fixed_decimals(1)
                    .update_while_editing(false)
                    .suffix("%"),
            )
            .on_hover_text(loc.pick("色标位置", "Stop Position"));
        if position_edit.changed() {
            editor.move_selected(position_percent / 100.0);
        }
        editor.dragging |= position_edit.dragged();
        if position_edit.drag_stopped() {
            editor.dragging = false;
        }
        if ui.compact_button(p, loc.pick("反转", "Reverse")).clicked() {
            editor.stops.reverse();
            for (position, _) in &mut editor.stops {
                *position = 1.0 - *position;
            }
            editor.selected = editor.stops.len() - 1 - editor.selected;
        }
        if ui
            .add_enabled(
                editor.stops.len() > 2,
                StudioButton::new(
                    p,
                    ButtonVariant::Secondary,
                    ButtonSize::Compact,
                    loc.pick("删除色标", "Delete Stop"),
                ),
            )
            .clicked()
        {
            editor.stops.remove(editor.selected);
            editor.selected = editor.selected.min(editor.stops.len() - 1);
        }
    });
    studio_combo(
        ui,
        p,
        egui::ComboBox::from_id_salt("gradient_map_presets")
            .selected_text(loc.pick("渐变预设", "Gradient Presets")),
        |ui| {
            for &(id, zh, en) in GRADIENT_MAP_PRESETS {
                if ui.selectable_label(false, loc.pick(zh, en)).clicked() {
                    if let Some(AdjustmentSpec::GradientMap { stops }) =
                        poster_gradient_map_spec(id)
                    {
                        *editor = GradientMapEditor::new(stops);
                    }
                }
            }
        },
    );
    previous != editor.stops
}

fn render_gradient_map_filter(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let raster_layer = vm
        .active_layer
        .as_ref()
        .filter(|layer| {
            layer.kind_id == "raster" && !layer.locked && layer.visible && !layer.editing_mask
        })
        .map(|layer| layer.id);
    let changed = render_gradient_map_editor(ui, p, loc, &mut state.filter_gradient_map);
    if let Some(id) = raster_layer {
        let target = (active_document_generation(vm), id);
        if changed || state.gradient_map_preview_layer != Some(target) {
            actions.push(StudioAction::PreviewGradientMap(
                state.filter_gradient_map.stops.clone(),
            ));
            state.gradient_map_preview_layer = Some(target);
        }
    } else if state.gradient_map_preview_layer.take().is_some() {
        actions.push(StudioAction::ClearFilterPreview);
    }
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(
                raster_layer.is_some(),
                StudioButton::new(
                    p,
                    ButtonVariant::Secondary,
                    ButtonSize::Compact,
                    loc.pick("应用到当前图层", "Apply to Layer"),
                ),
            )
            .clicked()
        {
            actions.push(StudioAction::ApplyGradientMap(
                state.filter_gradient_map.stops.clone(),
            ));
        }
        if ui
            .compact_button(p, loc.pick("新建为调整层", "Add Adjustment Layer"))
            .clicked()
        {
            actions.push(StudioAction::ClearFilterPreview);
            actions.push(StudioAction::AddAdjustmentLayer(
                AdjustmentSpec::GradientMap {
                    stops: state.filter_gradient_map.stops.clone(),
                },
            ));
        }
    });
}

fn render_tone_curves_section(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    ui.add_space(6.0);
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(loc.pick("色调曲线 (Curves)", "Tone Curves"))
                .size(11.0)
                .color(p.accent),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.compact_button(p, loc.pick("重置", "Reset")).clicked() {
                state.curve_rgb = vec![[0.0, 0.0], [1.0, 1.0]];
                state.curve_r = vec![[0.0, 0.0], [1.0, 1.0]];
                state.curve_g = vec![[0.0, 0.0], [1.0, 1.0]];
                state.curve_b = vec![[0.0, 0.0], [1.0, 1.0]];
                state.curve_drag_idx = None;
            }
        });
    });

    ui.horizontal(|ui| {
        for (idx, lbl) in [(0usize, "RGB"), (1, "R"), (2, "G"), (3, "B")] {
            if ui
                .selectable_label(state.curve_channel == idx, lbl)
                .clicked()
            {
                state.curve_channel = idx;
                state.curve_drag_idx = None;
            }
        }
    });

    let active_pts: &mut Vec<[f32; 2]> = match state.curve_channel {
        1 => &mut state.curve_r,
        2 => &mut state.curve_g,
        3 => &mut state.curve_b,
        _ => &mut state.curve_rgb,
    };

    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(180.0, 110.0), egui::Sense::click_and_drag());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), p.well_bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(4),
        stroke_subtle(p, ui.ctx().pixels_per_point()),
        egui::StrokeKind::Inside,
    );

    for k in 1..4 {
        let f = k as f32 * 0.25;
        let gx = rect.min.x + rect.width() * f;
        let gy = rect.min.y + rect.height() * f;
        ui.painter().line_segment(
            [Pos2::new(gx, rect.min.y), Pos2::new(gx, rect.max.y)],
            Stroke::new(0.6, p.border_subtle),
        );
        ui.painter().line_segment(
            [Pos2::new(rect.min.x, gy), Pos2::new(rect.max.x, gy)],
            Stroke::new(0.6, p.border_subtle),
        );
    }

    if resp.drag_started() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let nx = ((pos.x - rect.min.x) / rect.width()).clamp(0.0, 1.0);
            let ny = (1.0 - (pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
            let nearest = active_pts.iter().enumerate().min_by(|(_, a), (_, b)| {
                let da = (a[0] - nx).hypot(a[1] - ny);
                let db = (b[0] - nx).hypot(b[1] - ny);
                da.total_cmp(&db)
            });
            if let Some((i, p_near)) = nearest {
                if (p_near[0] - nx).hypot(p_near[1] - ny) < 0.08 {
                    state.curve_drag_idx = Some(i);
                } else {
                    active_pts.push([nx, ny]);
                    active_pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
                    state.curve_drag_idx = active_pts
                        .iter()
                        .position(|p| (p[0] - nx).abs() < 1e-4 && (p[1] - ny).abs() < 1e-4);
                }
            }
        }
    }
    if resp.dragged() {
        if let (Some(idx), Some(pos)) = (state.curve_drag_idx, resp.interact_pointer_pos()) {
            let pts_len = active_pts.len();
            if let Some(pt) = active_pts.get_mut(idx) {
                pt[0] = if idx == 0 {
                    0.0
                } else if idx + 1 == pts_len {
                    1.0
                } else {
                    ((pos.x - rect.min.x) / rect.width()).clamp(0.02, 0.98)
                };
                pt[1] = (1.0 - (pos.y - rect.min.y) / rect.height()).clamp(0.0, 1.0);
            }
        }
    }
    if resp.drag_stopped() {
        state.curve_drag_idx = None;
    }

    let lut = build_curve_lut(active_pts);
    let curve_col = match state.curve_channel {
        1 => Color32::from_rgb(0xef, 0x44, 0x44),
        2 => Color32::from_rgb(0x22, 0xc5, 0x5e),
        3 => Color32::from_rgb(0x3b, 0x82, 0xf6),
        _ => p.accent,
    };
    let line_pts: Vec<Pos2> = (0..64)
        .map(|i| {
            let x = i as f32 / 63.0;
            let li = ((x * 255.0).round() as usize).min(255);
            Pos2::new(
                rect.min.x + x * rect.width(),
                rect.max.y - lut[li] * rect.height(),
            )
        })
        .collect();
    ui.painter()
        .add(Shape::line(line_pts, Stroke::new(1.8, curve_col)));
    for pt in active_pts.iter() {
        let sc = Pos2::new(
            rect.min.x + pt[0] * rect.width(),
            rect.max.y - pt[1] * rect.height(),
        );
        ui.painter().circle_filled(sc, 3.8, Color32::WHITE);
        ui.painter()
            .circle_stroke(sc, 3.8, Stroke::new(1.4, curve_col));
    }

    ui.horizontal(|ui| {
        if ui
            .compact_button(p, loc.pick("应用曲线", "Apply Curves"))
            .clicked()
        {
            actions.push(StudioAction::ApplyToneCurves {
                rgb: state.curve_rgb.clone(),
                r: state.curve_r.clone(),
                g: state.curve_g.clone(),
                b: state.curve_b.clone(),
            });
        }
        if ui
            .compact_button(p, loc.pick("添加曲线调整层", "+ Curves Layer"))
            .clicked()
        {
            actions.push(StudioAction::AddAdjustmentLayer(AdjustmentSpec::Curves {
                rgb: state.curve_rgb.clone(),
                r: state.curve_r.clone(),
                g: state.curve_g.clone(),
                b: state.curve_b.clone(),
            }));
        }
    });
}

fn render_reference_image_contents(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &UiRuntimeState,
    actions: &mut Vec<StudioAction>,
    docked: bool,
) {
    let loc = vm.locale;
    ui.horizontal_wrapped(|ui| {
        if ui
            .compact_button(p, loc.pick("打开图片...", "Load..."))
            .clicked()
        {
            if let Some(path) = pick_open_file(
                loc.pick("选择参考图像", "Open Reference Image"),
                &["png", "jpg", "jpeg", "webp", "bmp"],
            ) {
                actions.push(StudioAction::LoadReferenceImage(path));
            }
        }
        if ui
            .selectable_label(vm.ref_image.flip_h, loc.pick("水平翻", "Flip H"))
            .clicked()
        {
            actions.push(StudioAction::ToggleReferenceFlipH);
        }
        if ui
            .selectable_label(vm.ref_image.grayscale, loc.pick("灰度", "Gray"))
            .clicked()
        {
            actions.push(StudioAction::ToggleReferenceGrayscale);
        }
        if vm.ref_image.loaded && ui.compact_button(p, loc.pick("清空", "Clear")).clicked() {
            actions.push(StudioAction::ClearReferenceImage);
        }
        if !docked
            && ghost_icon_button(ui, p, GlyphKind::Close, 20.0, loc.pick("关闭", "Close")).clicked()
        {
            actions.push(StudioAction::ToggleReferenceWindow);
        }
    });

    if let Some(tex) = &state.ref_img_tex {
        let mut z = vm.ref_image.zoom;
        ui.horizontal(|ui| {
            ui.label(RichText::new(loc.pick("缩放", "Zoom")).size(10.5));
            if ui
                .add(StudioSlider(
                    egui::Slider::new(&mut z, 0.25..=3.0).show_value(false),
                    p,
                ))
                .changed()
            {
                actions.push(StudioAction::SetReferenceZoom(z));
            }
            ui.label(
                RichText::new(loc.pick("点击吸色", "Click to Pick"))
                    .size(10.0)
                    .color(p.text_muted),
            );
        });
        let max_w = ui.available_width().clamp(140.0, 340.0);
        let aspect = if vm.ref_image.width > 0 {
            vm.ref_image.height as f32 / vm.ref_image.width as f32
        } else {
            1.0
        };
        let draw_w = (max_w * z).clamp(80.0, 460.0);
        let draw_h = (draw_w * aspect).clamp(60.0, 420.0);
        let resp = ui.add(
            egui::Image::new(tex)
                .fit_to_exact_size(Vec2::new(draw_w, draw_h))
                .sense(egui::Sense::click()),
        );
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let u = ((pos.x - resp.rect.min.x) / resp.rect.width()).clamp(0.0, 0.9999);
                let v = ((pos.y - resp.rect.min.y) / resp.rect.height()).clamp(0.0, 0.9999);
                let px = (u * vm.ref_image.width as f32) as u32;
                let py = (v * vm.ref_image.height as f32) as u32;
                actions.push(StudioAction::PickReferenceColor { x: px, y: py });
            }
        }
    } else {
        ui.label(
            RichText::new(loc.pick(
                "尚未载入参考图 · 点击「打开图片...」加载 PNG/JPG/WebP",
                "No reference loaded · Click Load for PNG/JPG/WebP",
            ))
            .size(11.0)
            .color(p.text_muted),
        );
    }
}

fn render_reference_image_window(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    egui::Window::new(loc.pick("参考图浮窗", "Reference Image"))
        .default_width(260.0)
        .resizable(true)
        .show(ctx, |ui| {
            render_reference_image_contents(ui, p, vm, state, actions, false);
        });
}

fn spawn_marketplace_refresh(state: &mut UiRuntimeState) {
    if state.brush_marketplace_loading || state.brush_marketplace_rx.is_some() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    state.brush_marketplace_loading = true;
    state.brush_marketplace_rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(fetch_marketplace_catalog(None, None));
    });
}

fn render_brush_marketplace_window(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let is_zh = loc == Locale::ZhCn;
    let is_dark = p.is_dark;

    if let Some(rx) = state.brush_marketplace_rx.take() {
        match rx.try_recv() {
            Ok(resp) => {
                state.brush_marketplace_entries = resp.entries;
                state.brush_marketplace_offline = resp.offline;
                state.brush_marketplace_loading = false;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                state.brush_marketplace_rx = Some(rx);
                ctx.request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                state.brush_marketplace_loading = false;
            }
        }
    }

    let max_h = clamp_modal_height(ctx.content_rect().height(), 48.0, 280.0, 640.0);
    let mut open = state.brush_marketplace_open;
    let mut close_requested = false;
    egui::Window::new(loc.pick("开源笔刷市场", "Open-Source Brush Marketplace"))
        .open(&mut open)
        .default_width(720.0)
        .max_height(max_h)
        .resizable(true)
        .collapsible(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.brush_marketplace_query)
                        .hint_text(
                            loc.pick("搜索笔刷名、作者或标签…", "Search brushes, authors, tags…"),
                        )
                        .desired_width(240.0),
                );
                egui::ComboBox::from_id_salt("market_cat_combo")
                    .selected_text(match state.brush_marketplace_category.as_str() {
                        "lineart" => loc.pick("勾线", "Lineart"),
                        "sketch" => loc.pick("草稿", "Sketch"),
                        "painting" => loc.pick("厚涂", "Painting"),
                        "watercolor" => loc.pick("水彩", "Watercolor"),
                        "texture" => loc.pick("肌理", "Texture"),
                        "fx" => loc.pick("特效", "FX"),
                        "community" => loc.pick("社区", "Community"),
                        _ => loc.pick("全部分类", "All categories"),
                    })
                    .show_ui(ui, |ui| {
                        for (id, zh, en) in [
                            ("all", "全部分类", "All categories"),
                            ("lineart", "勾线", "Lineart"),
                            ("sketch", "草稿", "Sketch"),
                            ("painting", "厚涂", "Painting"),
                            ("watercolor", "水彩", "Watercolor"),
                            ("texture", "肌理", "Texture"),
                            ("fx", "特效", "FX"),
                            ("community", "社区", "Community"),
                        ] {
                            ui.selectable_value(
                                &mut state.brush_marketplace_category,
                                id.to_owned(),
                                loc.pick(zh, en),
                            );
                        }
                    });
                egui::ComboBox::from_id_salt("market_edition_combo")
                    .selected_text(match state.brush_marketplace_edition.as_str() {
                        "free" => loc.pick("纯开源免费", "Free OSS"),
                        "sample" => loc.pick("免费试画版", "Sample (+ Full)"),
                        _ => loc.pick("全部版本", "All editions"),
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.brush_marketplace_edition,
                            "all".to_owned(),
                            loc.pick("全部版本", "All editions"),
                        );
                        ui.selectable_value(
                            &mut state.brush_marketplace_edition,
                            "free".to_owned(),
                            loc.pick("纯开源免费", "Free OSS"),
                        );
                        ui.selectable_value(
                            &mut state.brush_marketplace_edition,
                            "sample".to_owned(),
                            loc.pick("免费试画版", "Sample (+ Full)"),
                        );
                    });
                if ui
                    .add_enabled(
                        !state.brush_marketplace_loading,
                        egui::Button::new(if state.brush_marketplace_loading {
                            loc.pick("加载中…", "Loading…")
                        } else {
                            loc.pick("刷新", "Refresh")
                        }),
                    )
                    .clicked()
                {
                    spawn_marketplace_refresh(state);
                }
            });

            if state.brush_marketplace_offline {
                ui.colored_label(
                    p.warning,
                    loc.pick(
                        "社区暂不可用，当前显示内置开源精选目录。",
                        "Community unavailable. Showing built-in curated catalog.",
                    ),
                );
            }

            ui.separator();

            let q = state.brush_marketplace_query.trim().to_ascii_lowercase();
            let cat = state.brush_marketplace_category.as_str();
            let ed = state.brush_marketplace_edition.as_str();
            let filtered: Vec<MarketplaceCatalogItem> = state
                .brush_marketplace_entries
                .iter()
                .filter(|item| {
                    let is_sample = item.distribution == BrushDistributionMode::Sample
                        || item.full_pack_url.is_some();
                    if cat != "all" && item.category != cat {
                        return false;
                    }
                    if ed == "free" && is_sample {
                        return false;
                    }
                    if ed == "sample" && !is_sample {
                        return false;
                    }
                    if q.is_empty() {
                        return true;
                    }
                    let hay = format!(
                        "{} {} {} {} {} {}",
                        item.name,
                        item.name_zh.as_deref().unwrap_or(""),
                        item.description,
                        item.description_zh.as_deref().unwrap_or(""),
                        item.author_name,
                        item.tags.join(" ")
                    )
                    .to_ascii_lowercase();
                    hay.contains(&q)
                })
                .cloned()
                .collect();

            ScrollArea::vertical()
                .max_height((max_h - 120.0).max(200.0))
                .show(ui, |ui| {
                    if filtered.is_empty() {
                        ui.label(
                            RichText::new(
                                loc.pick("没有找到匹配的笔刷。", "No matching brushes found."),
                            )
                            .color(p.text_muted),
                        );
                        return;
                    }
                    for item in &filtered {
                        let is_sample = item.distribution == BrushDistributionMode::Sample
                            || item.full_pack_url.is_some();
                        let key = format!("{}:{}:{}", item.slug, item.revision, is_dark);
                        let tex_handle = state
                            .brush_marketplace_previews
                            .entry(key.clone())
                            .or_insert_with(|| {
                                let (w, h, rgba) =
                                    saier_brush::parse_brush_package_json(&item.package_json)
                                        .map(|decoded| {
                                            render_brush_package_preview_rgba(
                                                &decoded, 200, 50, is_dark,
                                            )
                                        })
                                        .unwrap_or_else(|_| (200, 50, vec![0u8; 200 * 50 * 4]));
                                let img = ColorImage::from_rgba_unmultiplied(
                                    [w as usize, h as usize],
                                    &rgba,
                                );
                                ctx.load_texture(key, img, TextureOptions::LINEAR)
                            })
                            .clone();

                        let installed = state.brush_marketplace_installed.contains(&item.slug)
                            || item
                                .preset_ids
                                .iter()
                                .any(|pid| vm.custom_presets.iter().any(|cp| cp.id == *pid));

                        card_frame(p, 8).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                well_frame(p, 4).show(ui, |ui| {
                                    ui.image((tex_handle.id(), Vec2::new(180.0, 45.0)));
                                });
                                ui.vertical(|ui| {
                                    let title = if is_zh {
                                        item.name_zh.as_deref().unwrap_or(&item.name)
                                    } else {
                                        &item.name
                                    };
                                    let desc = if is_zh {
                                        item.description_zh.as_deref().unwrap_or(&item.description)
                                    } else {
                                        &item.description
                                    };
                                    ui.horizontal(|ui| {
                                        ui.strong(title);
                                        if is_sample {
                                            ui.colored_label(
                                                p.accent,
                                                loc.pick("[试画版]", "[Sample]"),
                                            );
                                        }
                                        ui.label(
                                            RichText::new(&item.license)
                                                .size(10.0)
                                                .color(p.text_muted),
                                        );
                                    });
                                    ui.label(RichText::new(desc).size(11.0).color(p.text_muted));
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {} {}",
                                                item.author_name,
                                                item.downloads,
                                                loc.pick("次安装", "installs")
                                            ))
                                            .size(10.0)
                                            .color(p.text_muted),
                                        );
                                        if let Some(ref full_url) = item.full_pack_url {
                                            if let Some(safe) = sanitize_https_url(full_url) {
                                                let platform =
                                                    saier_brush::classify_support_platform(&safe)
                                                        .display_label(is_zh, &safe);
                                                let btn_label = match item.full_pack_label {
                                                    Some(ref lbl) => {
                                                        format!("{lbl} · {platform} ↗")
                                                    }
                                                    None => format!(
                                                        "{} · {platform} ↗",
                                                        loc.pick("完整包", "Full Pack")
                                                    ),
                                                };
                                                if ui
                                                    .small_button(btn_label)
                                                    .on_hover_text(&safe)
                                                    .clicked()
                                                {
                                                    let _ = open_external_url(&safe);
                                                }
                                            }
                                        }
                                        for link in &item.support_links {
                                            if let Some(safe) = sanitize_https_url(&link.url) {
                                                let text = link
                                                    .label
                                                    .as_deref()
                                                    .filter(|s| !s.is_empty())
                                                    .map(str::to_owned)
                                                    .unwrap_or_else(|| {
                                                        link.platform.display_label(is_zh, &safe)
                                                    });
                                                if ui
                                                    .small_button(format!("{text} ↗"))
                                                    .on_hover_text(&safe)
                                                    .clicked()
                                                {
                                                    let _ = open_external_url(&safe);
                                                }
                                            }
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        if ui
                                            .button(if installed {
                                                loc.pick("已安装", "Installed")
                                            } else {
                                                loc.pick("一键安装", "Install")
                                            })
                                            .clicked()
                                        {
                                            actions.push(StudioAction::ImportBrushPackageJson(
                                                item.package_json.clone(),
                                            ));
                                            state
                                                .brush_marketplace_installed
                                                .insert(item.slug.clone());
                                        }
                                        if ui
                                            .button(loc.pick("画布试画", "Try on Canvas"))
                                            .clicked()
                                        {
                                            actions.push(StudioAction::TryBrushPackageJson(
                                                item.package_json.clone(),
                                            ));
                                            close_requested = true;
                                        }
                                    });
                                });
                            });
                        });
                        ui.add_space(4.0);
                    }
                });
        });
    state.brush_marketplace_open = open && !close_requested;
}

fn render_animation_timeline_bar(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    offset_y: f32,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    Area::new(Id::unique("saier_animation_timeline"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, offset_y - 4.0))
        .show(ctx, |ui| {
            floating_pill_frame(p, (12, 8), 12).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(loc.pick("逐帧动画", "Animation"))
                            .strong()
                            .size(11.5)
                            .color(p.accent),
                    );
                    let play_txt = if vm.animation.playing {
                        loc.pick("暂停", "Pause")
                    } else {
                        loc.pick("播放", "Play")
                    };
                    if ui.compact_button(p, play_txt).clicked() {
                        actions.push(StudioAction::ToggleAnimationPlayback);
                    }
                    let mut fps = vm.animation.fps;
                    if ui
                        .add(
                            egui::DragValue::new(&mut fps)
                                .range(1.0..=60.0)
                                .speed(0.5)
                                .suffix(" fps"),
                        )
                        .changed()
                    {
                        actions.push(StudioAction::SetAnimationFps(fps));
                    }
                    if ui
                        .selectable_label(
                            vm.animation.onion_skin_enabled,
                            loc.pick("洋葱皮", "Onion Skin"),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::ToggleOnionSkin);
                    }
                    if ui.compact_button(p, loc.pick("+ 帧", "+ Frame")).clicked() {
                        actions.push(StudioAction::AddAnimationFrame);
                    }
                    if ui.compact_button(p, loc.pick("复制帧", "Dup")).clicked() {
                        actions.push(StudioAction::DuplicateAnimationFrame);
                    }
                    if vm.animation.frame_count > 1
                        && studio_icon_button(
                            ui,
                            p,
                            ButtonVariant::Ghost,
                            ButtonSize::Compact,
                            GlyphKind::Icon(IconKind::Trash),
                            loc.pick("删除当前帧", "Delete Frame"),
                        )
                        .clicked()
                    {
                        actions.push(StudioAction::DeleteAnimationFrame);
                    }
                    ui.separator();
                    for idx in 0..vm.animation.frame_count {
                        let active = idx == vm.animation.current_frame;
                        if ui
                            .selectable_label(active, format!("F{}", idx + 1))
                            .clicked()
                        {
                            actions.push(StudioAction::SelectAnimationFrame(idx));
                        }
                    }
                    if ghost_icon_button(ui, p, GlyphKind::Close, 20.0, loc.pick("关闭", "Close"))
                        .clicked()
                    {
                        actions.push(StudioAction::ToggleAnimationTimeline);
                    }
                });
            });
        });
}

fn render_autosave_banner(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
    top_y: f32,
) -> f32 {
    let screen = ctx.content_rect();
    Area::new(Id::unique("saier_autosave_banner"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, top_y))
        .show(ctx, |ui| {
            floating_pill_frame(p, (12, 8), 10)
                .show(ui, |ui| render_recovery_items(ui, p, vm, actions));
        })
        .response
        .rect
        .bottom()
        - screen.top()
        + 8.0
}

pub(crate) fn render_recovery_items(
    ui: &mut egui::Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let many = vm.recovery_items.len() > 1;
    let buttons = |ui: &mut egui::Ui, actions: &mut Vec<StudioAction>, id: Option<&String>| {
        let all = many && id.is_none();
        let primary_right = DialogButtonOrder::current().primary_on_right();
        for restore in [!primary_right, primary_right] {
            let label = match (restore, all) {
                (true, true) => loc.pick("全部恢复", "Restore All"),
                (true, false) => loc.pick("恢复", "Restore"),
                (false, true) => loc.pick("全部丢弃", "Discard All"),
                (false, false) => loc.pick("丢弃", "Discard"),
            };
            // Primary filled restore + borderless ghost discard.
            let clicked = if restore {
                crate::ui_kit::dialog_button_sized(
                    ui,
                    p,
                    DialogButtonKind::Primary,
                    label,
                    0.0,
                    24.0,
                    12.0,
                )
                .clicked()
            } else {
                ghost_scope(ui, p, |ui| {
                    ui.add(
                        egui::Button::new(RichText::new(label).size(12.0).color(p.text_muted))
                            .min_size(Vec2::new(0.0, 24.0)),
                    )
                })
                .inner
                .clicked()
            };
            if clicked {
                actions.push(match (restore, id) {
                    (true, Some(id)) => StudioAction::RestoreRecoveryItem(id.clone()),
                    (false, Some(id)) => StudioAction::DiscardRecoveryItem(id.clone()),
                    (true, None) if many => StudioAction::RestoreAllRecoveryItems,
                    (true, None) => StudioAction::RestoreAutosave,
                    (false, None) => StudioAction::DiscardAutosave,
                });
                if restore && vm.active_popover == ActivePopover::Welcome {
                    actions.push(StudioAction::ClosePopovers);
                }
            }
        }
    };
    if many {
        ui.horizontal(|ui| {
            ui.strong(format!(
                "{} ({})",
                loc.pick("恢复草稿", "Recover drafts"),
                vm.recovery_items.len()
            ));
            buttons(ui, actions, None);
        });
        ui.separator();
    }
    let mut rows = |ui: &mut egui::Ui| {
        for item in &vm.recovery_items {
            ui.push_id(&item.id, |ui| {
                ui.horizontal(|ui| {
                    let size = if item.canvas_width > 0 && item.canvas_height > 0 {
                        format!("{}×{}", item.canvas_width, item.canvas_height)
                    } else {
                        String::new()
                    };
                    let path = item.original_path.as_deref().unwrap_or_default();
                    let tooltip = format!("{} {} {}", item.title, path, size);
                    let shorten = |s: &str, n| {
                        let len = s.chars().count();
                        if len > n {
                            format!("…{}", s.chars().skip(len - n).collect::<String>())
                        } else {
                            s.to_owned()
                        }
                    };
                    ui.strong(shorten(&item.title, 22)).on_hover_text(&tooltip);
                    if many && !size.is_empty() {
                        ui.small(size);
                    }
                    if !path.is_empty() {
                        ui.small(shorten(path, 28)).on_hover_text(tooltip);
                    }
                    buttons(ui, actions, Some(&item.id));
                })
            });
        }
    };
    if vm.recovery_items.is_empty() && vm.autosave_available {
        ui.horizontal(|ui| {
            ui.label(loc.pick("发现未保存的草稿", "Unsaved draft found"));
            buttons(ui, actions, None);
        });
    } else if vm.recovery_items.len() > 5 {
        egui::ScrollArea::vertical()
            .max_height(130.0)
            .show(ui, rows);
    } else {
        rows(ui);
    }
}

fn render_crash_recovery_banner(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
    top_y: f32,
) -> f32 {
    let loc = vm.locale;
    let screen = ctx.content_rect();
    Area::new(Id::unique("saier_crash_recovery_banner"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, top_y))
        .show(ctx, |ui| {
            floating_pill_frame(p, (12, 8), 10).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let msg = ui.label(
                        RichText::new(loc.pick(
                            "检测到上次异常退出，已保存崩溃日志",
                            "Previous crash detected; crash log saved",
                        ))
                        .size(11.5)
                        .color(p.text_primary),
                    );
                    if let Some(summary) = &vm.pending_crash_summary {
                        msg.on_hover_text(summary);
                    }
                    if crate::ui_kit::dialog_button_sized(
                        ui,
                        p,
                        DialogButtonKind::Primary,
                        loc.pick("导出调试包", "Export Diagnostics"),
                        0.0,
                        24.0,
                        12.0,
                    )
                    .clicked()
                    {
                        actions.push(StudioAction::ExportDiagnostics);
                    }
                    ghost_scope(ui, p, |ui| {
                        if ui
                            .button(RichText::new(loc.pick("反馈问题", "Report Issue")).size(12.0))
                            .clicked()
                        {
                            actions.push(StudioAction::OpenGitHubIssue);
                        }
                        if ui
                            .button(RichText::new(loc.pick("打开日志目录", "Open Logs")).size(12.0))
                            .clicked()
                        {
                            actions.push(StudioAction::OpenCrashLogsDir);
                        }
                    });
                    if ghost_icon_button(ui, p, GlyphKind::Close, 22.0, loc.pick("忽略", "Dismiss"))
                        .clicked()
                    {
                        actions.push(StudioAction::DismissCrashNotice);
                    }
                });
            });
        })
        .response
        .rect
        .bottom()
        - screen.top()
        + 8.0
}

fn render_external_conflict_banner(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
    top_y: f32,
) {
    let Some(ref conflict_path) = vm.external_conflict_path else {
        return;
    };
    let loc = vm.locale;
    let screen = ctx.content_rect();
    let file_name = std::path::Path::new(conflict_path)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(conflict_path.as_str());

    Area::new(Id::unique("saier_external_conflict_banner"))
        .order(Order::Foreground)
        .constrain_to(screen)
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, top_y))
        .show(ctx, |ui| {
            floating_pill_frame(p, (12, 8), 10).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (badge, _) =
                        ui.allocate_exact_size(Vec2::splat(22.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(badge, CornerRadius::same(6), p.warning_fill);
                    paint_glyph(
                        ui.painter(),
                        Rect::from_center_size(badge.center(), Vec2::splat(15.0)),
                        GlyphKind::Warning,
                        p.warning,
                    );
                    let msg = ui.label(
                        RichText::new(format!(
                            "{} ({file_name})",
                            loc.pick("磁盘上的工程已被外部修改", "Project changed on disk")
                        ))
                        .size(11.5)
                        .color(p.text_primary),
                    );
                    msg.on_hover_text(conflict_path);
                    if crate::ui_kit::dialog_button_sized(
                        ui,
                        p,
                        DialogButtonKind::Primary,
                        loc.pick("另存冲突副本", "Save Conflict Copy"),
                        0.0,
                        24.0,
                        12.0,
                    )
                    .clicked()
                    {
                        actions.push(StudioAction::ResolveConflictSaveCopy);
                    }
                    ghost_scope(ui, p, |ui| {
                        if ui
                            .button(RichText::new(loc.pick("重新加载", "Reload")).size(12.0))
                            .clicked()
                        {
                            actions.push(StudioAction::ResolveConflictReload);
                        }
                        if ui
                            .button(
                                RichText::new(loc.pick("覆盖磁盘", "Overwrite"))
                                    .size(12.0)
                                    .color(p.danger),
                            )
                            .clicked()
                        {
                            actions.push(StudioAction::ResolveConflictOverwrite);
                        }
                    });
                    if ghost_icon_button(ui, p, GlyphKind::Close, 22.0, loc.pick("忽略", "Dismiss"))
                        .clicked()
                    {
                        actions.push(StudioAction::DismissExternalConflict);
                    }
                });
            });
        });
}

/// Destructive button caption; appends the `Alt+N` accelerator hint on Windows / Linux.
fn dont_save_label(loc: Locale) -> String {
    if DialogButtonOrder::current().primary_on_right() {
        loc.pick("不保存", "Don't Save").to_owned()
    } else {
        // Windows convention: CJK accelerators hug the label, Latin ones keep a space.
        loc.pick("不保存(N)", "Don't Save (N)").to_owned()
    }
}

fn render_quit_confirm_modal(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    // Copy aligned with macOS `UnsavedChangesPrompt.quitSingle`.
    let dirty_count = vm.tabs.iter().filter(|t| t.dirty).count().max(1);
    let doc_title = vm
        .tabs
        .iter()
        .find(|t| t.dirty)
        .or_else(|| vm.tabs.get(vm.active_tab_index))
        .map_or_else(|| loc.app_name().to_owned(), |t| t.title.clone());
    let (title, body, primary) = if dirty_count > 1 {
        (
            loc.pick(
                &format!("退出前是否保存 {dirty_count} 个未保存标签页？"),
                &format!(
                    "Do you want to save changes to {dirty_count} unsaved tabs before quitting?"
                ),
            )
            .to_owned(),
            loc.pick(
                "如果不保存，这些标签页的更改将会丢失。",
                "Your changes in these tabs will be lost if you don't save them.",
            ),
            loc.pick("全部保存", "Save All"),
        )
    } else {
        (
            loc.pick(
                &format!("退出前是否保存「{doc_title}」？"),
                &format!("Do you want to save the changes made to \"{doc_title}\"?"),
            )
            .to_owned(),
            loc.pick(
                "如果不保存，自上次保存以来的更改将会丢失。",
                "Your changes will be lost if you don't save them.",
            ),
            loc.pick("保存", "Save"),
        )
    };
    let dont_save = dont_save_label(loc);
    let resp = confirm_modal(
        ctx,
        p,
        &ConfirmModal {
            id: Id::unique("saier_quit_confirm_modal"),
            icon: ModalIcon::Save,
            title: &title,
            body,
            primary,
            destructive: Some(&dont_save),
            cancel: loc.pick("取消", "Cancel"),
            width: 420.0,
        },
        |_, _| {},
    );
    match resp.choice {
        Some(ModalChoice::Primary) => actions.push(StudioAction::SaveAndQuit),
        Some(ModalChoice::Destructive) => actions.push(StudioAction::ConfirmQuitDiscard),
        Some(ModalChoice::Cancel) => actions.push(StudioAction::CancelQuit),
        None => {}
    }
}

fn render_close_tab_confirm_modal(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    tab_title: &str,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    // Copy aligned with macOS `UnsavedChangesPrompt.closeTab`.
    let title = loc
        .pick(
            &format!("关闭前是否保存「{tab_title}」？"),
            &format!("Do you want to save the changes made to \"{tab_title}\"?"),
        )
        .to_owned();
    let dont_save = dont_save_label(loc);
    let resp = confirm_modal(
        ctx,
        p,
        &ConfirmModal {
            id: Id::unique("saier_close_tab_confirm_modal"),
            icon: ModalIcon::Save,
            title: &title,
            body: loc.pick(
                "如果不保存，此标签页的更改将会丢失。",
                "Your changes in this tab will be lost if you don't save them.",
            ),
            primary: loc.pick("保存", "Save"),
            destructive: Some(&dont_save),
            cancel: loc.pick("取消", "Cancel"),
            width: 420.0,
        },
        |_, _| {},
    );
    match resp.choice {
        Some(ModalChoice::Primary) => actions.push(StudioAction::SaveAndCloseTab),
        Some(ModalChoice::Destructive) => actions.push(StudioAction::ConfirmCloseTabDiscard),
        Some(ModalChoice::Cancel) => actions.push(StudioAction::CancelCloseTab),
        None => {}
    }
}

fn render_psd_export_confirm_modal(
    ctx: &egui::Context,
    p: &ThemePalette,
    vm: &StudioViewModel,
    state: &mut UiRuntimeState,
    actions: &mut Vec<StudioAction>,
) -> Option<egui::Rect> {
    let loc = vm.locale;
    let screen_h = ctx.content_rect().height();
    let resp = confirm_modal(
        ctx,
        p,
        &ConfirmModal {
            id: Id::unique("saier_psd_export_confirm_modal"),
            icon: ModalIcon::Warning,
            title: loc.pick("导出 PSD 兼容性提示", "PSD Export Compatibility Notice"),
            body: loc.pick(
                "以下可编辑图层组将在导出 PSD 时被栅格化合并；其中的隐藏子图层无法恢复，确定继续导出吗？",
                "The following editable groups will be flattened to a single raster layer on PSD export (hidden children cannot be recovered). Continue exporting?",
            ),
            primary: loc.pick("继续导出 PSD", "Export PSD"),
            destructive: None,
            cancel: loc.pick("取消", "Cancel"),
            width: 460.0,
        },
        |ui, budget_h| {
            ui.add_space(10.0);
            let max_scroll_h = (budget_h - 28.0)
                .clamp(64.0, 300.0)
                .min((screen_h - 280.0).max(64.0));
            well_frame(p, 8).show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("psd_export_warnings_scroll")
                    .max_height(max_scroll_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for line in &vm.psd_export_warnings {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let (dot_rect, _) =
                                    ui.allocate_exact_size(Vec2::new(6.0, 15.0), egui::Sense::hover());
                                ui.painter().circle_filled(dot_rect.center(), 3.0, p.warning);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(line).size(11.5).color(p.text_muted),
                                    )
                                    .wrap(),
                                );
                            });
                        }
                    });
            });
        },
    );
    match resp.choice {
        Some(ModalChoice::Cancel) => state.pending_psd_export_confirm = false,
        Some(ModalChoice::Primary) => {
            state.pending_psd_export_confirm = false;
            if let Some(path) = pick_save_file(
                loc.pick("导出 Adobe PSD", "Export Adobe PSD"),
                "artwork.psd",
                &["psd"],
            ) {
                actions.push(StudioAction::ExportPsdTo(path));
            }
        }
        Some(ModalChoice::Destructive) | None => {}
    }
    Some(resp.card_rect)
}

#[cfg(test)]
mod tests {
    use super::compute_dock_slot_heights;

    #[test]
    fn psd_export_confirm_modal_constrains_long_warning_lists() {
        for locale in [
            saier_studio::i18n::Locale::ZhCn,
            saier_studio::i18n::Locale::En,
        ] {
            let ctx = egui::Context::default();
            let ctrl = saier_studio::controller::StudioController::new();
            let mut vm = ctrl.view_model();
            vm.locale = locale;
            vm.psd_export_warnings = (0..40)
                .map(|i| {
                    format!(
                        "Group 'FX {i}' has watercolor fringe / paper texture ({i} hidden child omitted)."
                    )
                })
                .collect();
            let palette = crate::ui_kit::ThemePalette::from_spec(&vm.active_theme);
            let mut state = super::UiRuntimeState {
                pending_psd_export_confirm: true,
                ..Default::default()
            };
            let mut actions = Vec::new();

            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 480.0),
                )),
                ..Default::default()
            };
            let mut modal_rect = None;
            let mut full_output = ctx.run_ui(raw_input, |ui| {
                modal_rect = super::render_psd_export_confirm_modal(
                    ui.ctx(),
                    &palette,
                    &vm,
                    &mut state,
                    &mut actions,
                );
            });
            full_output.textures_delta.clear();
            let rect = modal_rect.expect("PSD export confirmation modal should have laid out");
            assert!(
                rect.height() <= 460.0 && rect.height() <= 680.0,
                "PSD export confirmation modal ({locale:?}) must stay bounded within small viewports (got {})",
                rect.height()
            );
        }
    }

    #[test]
    fn dock_slot_heights_split_and_clamp_properly() {
        // Standard height: 800 - 8 = 792 usable, ratio 0.38 -> ~300.96 / 491.04
        let (top, bottom) = compute_dock_slot_heights(800.0, 0.38, 8.0, 148.0, 160.0);
        assert!((top + bottom - 792.0).abs() < 1e-4);
        assert!((top - 792.0 * 0.38).abs() < 1e-3);
        assert!(top >= 148.0 && bottom >= 160.0);

        // Clamped low: ratio 0.05 -> top clamped to min_top_h (148.0)
        let (top, bottom) = compute_dock_slot_heights(800.0, 0.05, 8.0, 148.0, 160.0);
        assert!((top - 148.0).abs() < 1e-4);
        assert!((bottom - (792.0 - 148.0)).abs() < 1e-4);

        // Clamped high: ratio 0.95 -> bottom clamped to min_bottom_h (160.0)
        let (top, bottom) = compute_dock_slot_heights(800.0, 0.95, 8.0, 148.0, 160.0);
        assert!((bottom - 160.0).abs() < 1e-4);
        assert!((top - (792.0 - 160.0)).abs() < 1e-4);

        // Very small container: usable <= min_top_h + min_bottom_h -> proportional, non-negative
        let (top, bottom) = compute_dock_slot_heights(200.0, 0.4, 8.0, 148.0, 160.0);
        assert!(top >= 0.0 && bottom >= 0.0);
        assert!((top + bottom - 192.0).abs() < 1e-4);
    }

    #[test]
    fn builtin_brush_groups_have_valid_icons_and_clean_structure() {
        use std::collections::HashSet;

        assert_eq!(super::BUILTIN_BRUSH_GROUPS.len(), 5);
        assert_eq!(super::BUILTIN_BRUSH_GROUPS[0].short_en, "Classic");
        assert_eq!(super::BUILTIN_BRUSH_GROUPS[0].presets.len(), 8);

        for group in super::BUILTIN_BRUSH_GROUPS {
            let mut seen = HashSet::new();
            for entry in group.presets {
                assert!(
                    crate::ui_icons::icon_kind_from_id(entry.icon_id).is_some(),
                    "unknown icon_id '{}' for preset '{}'",
                    entry.icon_id,
                    entry.id
                );
                assert!(
                    seen.insert(entry.id),
                    "duplicate preset id '{}' in group '{}'",
                    entry.id,
                    group.short_en
                );
            }
        }
    }

    #[test]
    fn brush_shelf_stays_compact_for_above_the_fold_sliders() {
        let ctx = egui::Context::default();
        let ctrl = saier_studio::controller::StudioController::new();
        let vm = ctrl.view_model();
        let palette = crate::ui_kit::ThemePalette::from_spec(&vm.active_theme);
        let mut state = super::UiRuntimeState::default();
        let mut actions = Vec::new();
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(272.0, 640.0),
            )),
            ..Default::default()
        };

        let mut measured_height = 0.0;
        let mut full_output = ctx.run_ui(raw_input, |ui| {
            let start_y = ui.cursor().top();
            let inner_w = ui.available_width();
            super::render_core_engine_icon_strip(
                ui,
                &palette,
                vm.locale,
                &vm,
                &state,
                &mut actions,
                inner_w,
            );
            ui.add_space(4.0);
            super::render_brush_shelf(
                ui,
                &palette,
                vm.locale,
                &vm,
                &mut state,
                &mut actions,
                inner_w,
            );
            measured_height = ui.cursor().top() - start_y;
        });
        full_output.textures_delta.clear();
        assert!(
            measured_height <= 210.0,
            "classic brush engine strip + shelf must stay compact (got {measured_height}px)"
        );
    }

    #[test]
    fn brush_shelf_columns_adapt_to_width() {
        use saier_studio::prefs::compute_brush_grid_columns;
        assert_eq!(compute_brush_grid_columns(120.0), 2);
        assert_eq!(compute_brush_grid_columns(180.0), 3);
        assert_eq!(compute_brush_grid_columns(216.0), 3);
        assert_eq!(compute_brush_grid_columns(244.0), 4);
        assert_eq!(compute_brush_grid_columns(310.0), 5);
        assert_eq!(compute_brush_grid_columns(420.0), 6);
        assert_eq!(compute_brush_grid_columns(800.0), 6);
    }
}
