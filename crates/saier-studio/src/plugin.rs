use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine as _;
use flate2::read::DeflateDecoder;
use saier_brush::{BrushTextureKind, ColorMixSpace, CustomBrushTexture};
use saier_command::{
    AuthorKind, CommitId, DocumentStore, KernelCommand, NodeKind, NodePropsPatch, TileDelta, TreeOp,
};
use saier_scene::{
    composite_roi, f32_to_u16, linear_to_srgb_u8, srgb_u8_to_linear, u16_to_f32, BlendMode,
    LayerPaperTexture, NodeContent, NodeId, RectU32, SelectionMask, SemanticMeta, TileBuffer,
    TileCoord, TileId, TILE_SIZE,
};
use saier_storage::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::blender_runtime::{
    BlenderMockupFoilFinish, BlenderMockupFoilSide, BlenderMockupOutputMode,
    BlenderMockupPaperStock, BlenderMockupTemplate,
};
use crate::filters::{
    apply_brightness_contrast, apply_chromatic_aberration, apply_drop_shadow, apply_film_grain,
    apply_gaussian_blur, apply_gradient_map, apply_halftone_dots, apply_hue_saturation,
    apply_invert_colors, apply_levels, apply_outline_stroke,
};
use crate::theme::{ThemeRegistry, ThemeSpec};
use crate::watermark::{
    embed_invisible_watermark_rgba, extract_invisible_watermark_rgba,
    render_visible_watermark_tiles, srgb_rgba8_diff_opaque_to_tiles, validate_swm1_key,
    validate_watermark_canvas_budget, InvisibleWatermarkEmbedStats, VisibleWatermarkOptions,
    WatermarkLayout, MAX_WATERMARK_INVISIBLE_PIXELS,
};

pub const SAIER_EXTENSION_FORMAT: &str = "saier.extension-package.v1";
pub const SAIER_EXTENSION_SCHEMA_VERSION: u32 = 1;
pub const MAX_EXT_ARCHIVE_ENTRIES: usize = 64;
pub const MAX_EXT_SINGLE_FILE_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_EXT_TOTAL_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_EXT_TEXTURE_DIM: u32 = 2048;
pub const MAX_EXT_TEXTURE_PIXELS_BYTES: usize = 8 * 1024 * 1024;

pub const BUILTIN_PLUGIN_IDS: [&str; 5] = [
    "sai2_line_extract",
    "saier_studio_pack",
    "saier_workflow_macros",
    "saier_print_mockup",
    "saier_watermark",
];

static INSTALL_NONCE: AtomicU64 = AtomicU64::new(1);

/// Staged brush-pack preset request emitted by a plugin and applied by the controller
/// only *after* saving the outgoing tool profile and switching to the target tool.
#[derive(Clone, Debug, PartialEq)]
pub struct BrushPackPresetRequest {
    pub tool_id: String,
    pub radius: Option<f32>,
    pub opacity: Option<f32>,
    pub hardness: Option<f32>,
    pub roundness: Option<f32>,
    pub rotation: Option<f32>,
    pub scatter: Option<f32>,
    pub texture: Option<BrushTextureKind>,
    pub custom_texture_id: Option<String>,
    pub strength: Option<f32>,
    pub blending: Option<f32>,
    pub keep_opacity: Option<bool>,
    pub color_mix_space: Option<ColorMixSpace>,
    pub pigment_mix: Option<f32>,
    pub dilution: Option<f32>,
    pub persistence: Option<f32>,
    pub wet_edge: Option<f32>,
    pub water_amount: Option<f32>,
    pub water_diffusion: Option<f32>,
    pub granulation: Option<f32>,
    pub backrun_strength: Option<f32>,
    pub impasto_depth: Option<f32>,
}

impl BrushPackPresetRequest {
    #[must_use]
    pub fn simple(
        tool_id: impl Into<String>,
        texture: BrushTextureKind,
        strength: f32,
        dilution: Option<f32>,
        persistence: Option<f32>,
    ) -> Self {
        Self {
            tool_id: tool_id.into(),
            radius: None,
            opacity: None,
            hardness: None,
            roundness: None,
            rotation: None,
            scatter: None,
            texture: Some(texture),
            custom_texture_id: None,
            strength: Some(strength.clamp(0.0, 1.0)),
            blending: None,
            keep_opacity: None,
            color_mix_space: None,
            pigment_mix: None,
            dilution: dilution.map(|d| d.clamp(0.0, 1.0)),
            persistence: persistence.map(|p| p.clamp(0.0, 0.98)),
            wet_edge: None,
            water_amount: None,
            water_diffusion: None,
            granulation: None,
            backrun_strength: None,
            impasto_depth: None,
        }
    }
}

/// Declarative request staged by the built-in 3D print mockup plugin for headless Blender rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct BlenderMockupRenderRequest {
    pub template: BlenderMockupTemplate,
    pub output_mode: BlenderMockupOutputMode,
    pub foil_finish: BlenderMockupFoilFinish,
    pub foil_side: BlenderMockupFoilSide,
    pub paper_stock: BlenderMockupPaperStock,
    pub fold_angle_deg: f32,
    pub resolution_long_edge: u32,
    pub duration_sec: f32,
    pub auto_install_blender: bool,
}

/// Controller-level side effects staged by a plugin and applied only *after* document commits succeed.
#[derive(Clone, Debug, PartialEq)]
pub enum PluginControllerEffect {
    SelectTool(String),
    ApplyBrushPreset(Box<BrushPackPresetRequest>),
    SetColor([f32; 4]),
    SetSecondaryColor([f32; 4]),
    Deselect,
    InvertSelection,
    DryWetMedia,
    SetLayerPaperTexture {
        texture: String,
        scale: f32,
        strength: f32,
    },
    InstallBlenderOnDemand,
    LaunchBlenderBridge,
    RenderBlenderMockup(Box<BlenderMockupRenderRequest>),
    SetStatusMessage {
        zh: String,
        en: String,
    },
}

/// Capability class declared by a [`StudioPlugin`] manifest.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PluginCapability {
    RasterFilter,
    BrushPack,
    ThemePack,
    CommandMacro,
    TexturePack,
}

impl PluginCapability {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RasterFilter => "raster_filter",
            Self::BrushPack => "brush_pack",
            Self::ThemePack => "theme_pack",
            Self::CommandMacro => "command_macro",
            Self::TexturePack => "texture_pack",
        }
    }

    #[must_use]
    pub fn from_wire(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "raster_filter" | "rasterfilter" => Some(Self::RasterFilter),
            "brush_pack" | "brushpack" => Some(Self::BrushPack),
            "theme_pack" | "themepack" => Some(Self::ThemePack),
            "command_macro" | "commandmacro" => Some(Self::CommandMacro),
            "texture_pack" | "texturepack" => Some(Self::TexturePack),
            _ => None,
        }
    }
}

/// Provenance of a registered plugin.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginSource {
    #[default]
    Builtin,
    UserInstalled,
}

impl PluginSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::UserInstalled => "user_installed",
        }
    }
}

/// Option entry for an enum-typed [`PluginParamSpec`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginEnumOption {
    pub value: String,
    pub label: String,
}

/// Bounded native UI control kind emitted by a plugin action form (ADR D20 Red Line #4).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginParamKind {
    Number,
    Int,
    Bool,
    Enum,
    Color,
    Text,
}

impl PluginParamKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Int => "int",
            Self::Bool => "bool",
            Self::Enum => "enum",
            Self::Color => "color",
            Self::Text => "text",
        }
    }
}

/// Declarative parameter definition rendered by SwiftUI / egui / WinUI 3 as native controls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginParamSpec {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    pub kind: PluginParamKind,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub options: Vec<PluginEnumOption>,
    #[serde(rename = "default", alias = "default_value")]
    pub default_value: Value,
}

/// Declarative command exposed by a plugin into the Studio command palette / toolbar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginActionSpec {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub params: Vec<PluginParamSpec>,
}

/// Metadata manifest identifying a Studio extension plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub capabilities: Vec<PluginCapability>,
    #[serde(default)]
    pub actions: Vec<PluginActionSpec>,
}

/// Diagnostic error recorded when a user extension fails validation or loading.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginLoadError {
    pub path: String,
    pub message: String,
}

/// Full runtime metadata describing a registered plugin for native UIs and FFI snapshots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginRecordInfo {
    pub manifest: PluginManifest,
    pub enabled: bool,
    pub source: PluginSource,
    pub install_path: Option<String>,
    pub sha256: Option<String>,
    pub theme_ids: Vec<String>,
    pub brush_count: usize,
    pub texture_count: usize,
}

/// Resolved raster filter step executed sequentially inside [`PluginHost::apply_filter_pipeline`].
#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedFilterStep {
    LuminanceToAlpha {
        threshold: f32,
        ink_darkness: f32,
        preserve_color: bool,
    },
    InkStrengthen {
        alpha_gain: f32,
        darken: f32,
    },
    BrightnessContrast {
        brightness: f32,
        contrast: f32,
    },
    HueSaturation {
        hue_deg: f32,
        saturation: f32,
        lightness: f32,
    },
    Levels {
        black: f32,
        gamma: f32,
        white: f32,
    },
    GaussianBlur {
        radius_px: f32,
    },
    OutlineStroke {
        width_px: f32,
        color_srgb: [f32; 4],
    },
    DropShadow {
        offset_x: f32,
        offset_y: f32,
        blur_radius: f32,
        color_srgb: [f32; 4],
    },
    ChromaticAberration {
        shift_px: f32,
        radial: bool,
    },
    HalftoneDots {
        cell_size: f32,
        contrast: f32,
        angle_deg: f32,
    },
    FilmGrain {
        amount: f32,
        monochrome: bool,
        seed: u32,
    },
    GradientMap {
        stops: Vec<(f32, [f32; 4])>,
    },
    InvertColors,
    Threshold {
        level: f32,
        preserve_alpha: bool,
    },
    Posterize {
        levels: u32,
    },
    ColorTint {
        color_srgb: [f32; 4],
        strength: f32,
    },
    ColorMatrix {
        /// Row-major 4×5 matrix (`[r', g', b', a'] = M * [r, g, b, a, 1]`).
        matrix: [f32; 20],
    },
}

/// Resolved declarative macro step executed atomically inside [`PluginHost::execute_command_macro`].
#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedMacroStep {
    CreateRasterLayer {
        name: String,
        blend_mode: BlendMode,
        opacity: f32,
        clipping_mask: bool,
        lock_alpha: bool,
        visible: bool,
        above_active: bool,
    },
    DuplicateActiveLayer {
        name: Option<String>,
    },
    SetActiveLayerProps {
        name: Option<String>,
        visible: Option<bool>,
        opacity: Option<f32>,
        blend_mode: Option<BlendMode>,
        clipping_mask: Option<bool>,
        lock_alpha: Option<bool>,
        locked: Option<bool>,
    },
    MergeDown,
    ClearActiveLayer,
    FillActiveLayer {
        color_srgb: [f32; 4],
    },
    ApplyFilterPipeline {
        steps: Vec<ResolvedFilterStep>,
    },
    SelectTool(String),
    ApplyBrushPreset(Box<BrushPackPresetRequest>),
    SetColor([f32; 4]),
    SetSecondaryColor([f32; 4]),
    SetLayerPaperTexture {
        texture: String,
        scale: f32,
        strength: f32,
    },
    Deselect,
    InvertSelection,
    DryWetMedia,
}

/// Mediated host interface allowing plugins to inspect/mutate the canvas atomically with full Undo.
pub struct PluginHost<'a> {
    store: &'a mut DocumentStore,
    active_layer: NodeId,
    selection: Option<&'a SelectionMask>,
    pending_brush_pack: Option<BrushPackPresetRequest>,
    pending_effects: Vec<PluginControllerEffect>,
    committed_tiles: bool,
    committed_document: bool,
    active_layer_changed: bool,
}

impl<'a> PluginHost<'a> {
    pub(crate) fn new(
        store: &'a mut DocumentStore,
        active_layer: NodeId,
        selection: Option<&'a SelectionMask>,
    ) -> Self {
        Self {
            store,
            active_layer,
            selection,
            pending_brush_pack: None,
            pending_effects: Vec::new(),
            committed_tiles: false,
            committed_document: false,
            active_layer_changed: false,
        }
    }

    #[must_use]
    pub fn pending_brush_pack(&self) -> Option<BrushPackPresetRequest> {
        self.pending_brush_pack.clone()
    }

    #[must_use]
    pub fn pending_effects(&self) -> &[PluginControllerEffect] {
        &self.pending_effects
    }

    pub fn take_effects(&mut self) -> Vec<PluginControllerEffect> {
        std::mem::take(&mut self.pending_effects)
    }

    #[must_use]
    pub const fn did_commit_tiles(&self) -> bool {
        self.committed_tiles
    }

    #[must_use]
    pub const fn did_commit_document(&self) -> bool {
        self.committed_document
    }

    #[must_use]
    pub const fn final_active_layer(&self) -> Option<NodeId> {
        if self.active_layer_changed {
            Some(self.active_layer)
        } else {
            None
        }
    }

    /// Stages a brush-pack preset so the controller can save the outgoing tool profile first,
    /// switch tools cleanly, and then apply texture/watercolor parameters to the target tool.
    pub fn apply_brush_pack_preset(
        &mut self,
        tool_id: &'static str,
        texture: BrushTextureKind,
        strength: f32,
        dilution: Option<f32>,
        persistence: Option<f32>,
    ) {
        self.pending_brush_pack = Some(BrushPackPresetRequest::simple(
            tool_id,
            texture,
            strength,
            dilution,
            persistence,
        ));
    }

    /// Stages a full declarative brush preset request.
    pub fn apply_brush_preset_request(&mut self, request: BrushPackPresetRequest) {
        self.pending_brush_pack = Some(request);
    }

    /// Stages a controller-side effect to be applied only after document changes succeed.
    pub fn stage_effect(&mut self, effect: PluginControllerEffect) {
        if let PluginControllerEffect::ApplyBrushPreset(ref req) = effect {
            self.pending_brush_pack = Some((**req).clone());
        } else {
            self.pending_effects.push(effect);
        }
    }

    /// Applies a per-pixel linear premultiplied filter to the active raster layer (respecting active selection),
    /// committed as one atomic [`KernelCommand::PatchRasterTiles`] (`Cmd/Ctrl+Z` undoable).
    pub fn transform_active_raster_pixels<F>(
        &mut self,
        commit_label: &str,
        mut f: F,
    ) -> Result<usize, String>
    where
        F: FnMut(i32, i32, [f32; 4]) -> [f32; 4],
    {
        let snap = self
            .store
            .snapshot("main")
            .map_err(|e| format!("无法读取文档快照: {e}"))?;
        let Some(node) = snap.node(self.active_layer) else {
            return Err("找不到当前活动图层".to_owned());
        };
        if node.locked {
            return Err("图层已锁定，无法应用滤镜".to_owned());
        }
        let NodeContent::Raster { tiles } = &node.content else {
            return Err("当前图层不是栅格图层，请先切换到栅格图层".to_owned());
        };
        if tiles.is_empty() {
            return Err("当前图层为空，没有可处理的像素".to_owned());
        }

        let mut new_bufs: Vec<(TileCoord, Option<TileId>, TileBuffer)> = Vec::new();
        let mut modified_pixels = 0usize;

        for (&coord, &tid) in tiles.iter() {
            let Some(buf) = self.store.pool().get(tid) else {
                continue;
            };
            let (ox, oy) = coord.pixel_origin();
            let mut next = (*buf).clone();
            let mut tile_changed = false;

            for ly in 0..TILE_SIZE {
                let doc_y = oy + ly as i32;
                for lx in 0..TILE_SIZE {
                    let doc_x = ox + lx as i32;
                    let sel = self.selection.map_or(1.0, |m| m.alpha_at(doc_x, doc_y));
                    if sel <= 0.0 {
                        continue;
                    }
                    let raw = buf.get_pixel(lx, ly);
                    if raw[3] == 0 {
                        continue;
                    }
                    let src = [
                        u16_to_f32(raw[0]),
                        u16_to_f32(raw[1]),
                        u16_to_f32(raw[2]),
                        u16_to_f32(raw[3]),
                    ];
                    let out = f(doc_x, doc_y, src);
                    let blended = if (sel - 1.0).abs() > 1e-4 {
                        [
                            src[0] * (1.0 - sel) + out[0] * sel,
                            src[1] * (1.0 - sel) + out[1] * sel,
                            src[2] * (1.0 - sel) + out[2] * sel,
                            src[3] * (1.0 - sel) + out[3] * sel,
                        ]
                    } else {
                        out
                    };
                    let encoded = [
                        f32_to_u16(blended[0].clamp(0.0, 1.0)),
                        f32_to_u16(blended[1].clamp(0.0, 1.0)),
                        f32_to_u16(blended[2].clamp(0.0, 1.0)),
                        f32_to_u16(blended[3].clamp(0.0, 1.0)),
                    ];
                    if encoded != raw {
                        next.set_pixel(lx, ly, encoded);
                        tile_changed = true;
                        modified_pixels += 1;
                    }
                }
            }

            if tile_changed {
                new_bufs.push((coord, Some(tid), next));
            }
        }

        if new_bufs.is_empty() {
            return Ok(0);
        }

        let mut deltas = Vec::with_capacity(new_bufs.len());
        for (coord, before, buf) in new_bufs {
            let after = self.store.pool_mut().insert(buf);
            if before != after {
                deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }

        if !deltas.is_empty() {
            self.store
                .commit(
                    "main",
                    commit_label,
                    AuthorKind::Human,
                    KernelCommand::PatchRasterTiles {
                        layer_id: self.active_layer,
                        deltas,
                        source_meta: None,
                    },
                )
                .map_err(|e| format!("提交滤镜失败: {e}"))?;
            self.committed_tiles = true;
            self.committed_document = true;
        }

        Ok(modified_pixels)
    }

    /// Runs a sequence of [`ResolvedFilterStep`] operations on the active raster layer
    /// (enforcing layer-lock, raster-only check, and selection mask) and commits ONE atomic
    /// [`KernelCommand::PatchRasterTiles`] delta against the initial layer baseline.
    pub fn apply_filter_pipeline(
        &mut self,
        commit_label: &str,
        steps: &[ResolvedFilterStep],
    ) -> Result<usize, String> {
        let deltas = self.compute_filter_pipeline_deltas(self.active_layer, steps)?;
        if deltas.is_empty() {
            return Ok(0);
        }
        let changed_tiles = deltas.len();
        self.store
            .commit(
                "main",
                commit_label,
                AuthorKind::Human,
                KernelCommand::PatchRasterTiles {
                    layer_id: self.active_layer,
                    deltas,
                    source_meta: None,
                },
            )
            .map_err(|e| format!("提交滤镜管线失败: {e}"))?;
        self.committed_tiles = true;
        self.committed_document = true;
        Ok(changed_tiles)
    }

    fn compute_filter_pipeline_deltas(
        &mut self,
        layer_id: NodeId,
        steps: &[ResolvedFilterStep],
    ) -> Result<Vec<TileDelta>, String> {
        let snap = self
            .store
            .snapshot("main")
            .map_err(|e| format!("无法读取文档快照: {e}"))?;
        let Some(node) = snap.node(layer_id) else {
            return Err("找不到当前活动图层".to_owned());
        };
        if node.locked {
            return Err("图层已锁定，无法应用滤镜".to_owned());
        }
        let NodeContent::Raster { tiles } = &node.content else {
            return Err("当前图层不是栅格图层，请先切换到栅格图层".to_owned());
        };
        if tiles.is_empty() {
            return Err("当前图层为空，没有可处理的像素".to_owned());
        }
        let canvas_size = snap.canvas_size;
        let original_tiles: std::collections::BTreeMap<TileCoord, TileId> = (**tiles).clone();
        let mut working_tiles = original_tiles.clone();
        let selection = self.selection;

        for step in steps {
            let step_deltas = {
                let pool = self.store.pool_mut();
                apply_single_filter_step(&working_tiles, pool, canvas_size, selection, step)
            };
            for d in step_deltas {
                if let Some(tid) = d.after {
                    working_tiles.insert(d.coord, tid);
                } else {
                    working_tiles.remove(&d.coord);
                }
            }
        }

        let mut all_coords: std::collections::BTreeSet<TileCoord> =
            original_tiles.keys().copied().collect();
        all_coords.extend(working_tiles.keys().copied());

        let mut final_deltas = Vec::new();
        for coord in all_coords {
            let before = original_tiles.get(&coord).copied();
            let after = working_tiles.get(&coord).copied();
            if before != after {
                final_deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }
        Ok(final_deltas)
    }

    /// Returns the active document's canvas size `(width, height)`.
    pub fn canvas_size(&self) -> Result<(u32, u32), String> {
        let snap = self
            .store
            .snapshot("main")
            .map_err(|e| format!("无法读取文档快照: {e}"))?;
        Ok(snap.canvas_size)
    }

    /// Composites the entire document into straight sRGB RGBA8 bytes `(width, height, rgba)`,
    /// enforcing the watermark pixel budget before allocating.
    pub fn composite_canvas_rgba(&self) -> Result<(u32, u32, Vec<u8>), String> {
        let snap = self
            .store
            .snapshot("main")
            .map_err(|e| format!("无法读取文档快照: {e}"))?;
        let (w, h) = snap.canvas_size;
        validate_watermark_canvas_budget(w, h, MAX_WATERMARK_INVISIBLE_PIXELS)?;
        let rgba = composite_roi(&snap, self.store.pool(), RectU32::new(0, 0, w, h));
        Ok((w, h, rgba))
    }

    /// Embeds an `SWM1` blind watermark directly into the active raster layer while preserving
    /// exact linear `u16` values on untouched pixels, original alpha values, selection bounds,
    /// and off-canvas tiles. Rejects locked layers, non-raster layers, and missing tiles.
    pub fn embed_invisible_watermark_on_active_layer(
        &mut self,
        commit_label: &str,
        payload: &str,
        key: &str,
        strength: f64,
    ) -> Result<InvisibleWatermarkEmbedStats, String> {
        let snap = self
            .store
            .snapshot("main")
            .map_err(|e| format!("无法读取文档快照: {e}"))?;
        let Some(node) = snap.node(self.active_layer) else {
            return Err("找不到当前活动图层".to_owned());
        };
        if node.locked {
            return Err("图层已锁定，无法修改".to_owned());
        }
        let NodeContent::Raster { tiles } = &node.content else {
            return Err("当前图层不是栅格图层，请先切换到栅格图层".to_owned());
        };
        let (w, h) = snap.canvas_size;
        validate_watermark_canvas_budget(w, h, MAX_WATERMARK_INVISIBLE_PIXELS)?;
        let total_bytes = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| "画布尺寸溢出".to_owned())?;

        // Verify every referenced tile is resident before mutating anything.
        for (&coord, &tid) in tiles.iter() {
            if self.store.pool().get(tid).is_none() {
                return Err(format!(
                    "图层瓦片缺失 ({}, {})，已中止写入",
                    coord.x, coord.y
                ));
            }
        }

        let existing_tiles: std::collections::BTreeMap<TileCoord, TileId> = (**tiles).clone();
        let mut orig_rgba = vec![0u8; total_bytes];
        let mut work_rgba = vec![0u8; total_bytes];

        for (&coord, &tid) in &existing_tiles {
            let buf =
                self.store.pool().get(tid).ok_or_else(|| {
                    format!("图层瓦片缺失 ({}, {})，已中止写入", coord.x, coord.y)
                })?;
            let (ox, oy) = coord.pixel_origin();
            for ly in 0..TILE_SIZE {
                let py = oy + ly as i32;
                if py < 0 || py >= h as i32 {
                    continue;
                }
                for lx in 0..TILE_SIZE {
                    let px = ox + lx as i32;
                    if px < 0 || px >= w as i32 {
                        continue;
                    }
                    let raw = buf.get_pixel(lx, ly);
                    let a = u16_to_f32(raw[3]).clamp(0.0, 1.0);
                    if a <= 1e-6 {
                        continue;
                    }
                    let a_u8 = (a * 255.0).round().clamp(0.0, 255.0) as u8;
                    let inv_a = 1.0 / a;
                    let r = linear_to_srgb_u8((u16_to_f32(raw[0]) * inv_a).clamp(0.0, 1.0));
                    let g = linear_to_srgb_u8((u16_to_f32(raw[1]) * inv_a).clamp(0.0, 1.0));
                    let b = linear_to_srgb_u8((u16_to_f32(raw[2]) * inv_a).clamp(0.0, 1.0));
                    let i = ((py as usize) * (w as usize) + (px as usize)) * 4;
                    orig_rgba[i] = r;
                    orig_rgba[i + 1] = g;
                    orig_rgba[i + 2] = b;
                    orig_rgba[i + 3] = a_u8;
                    let selected = self
                        .selection
                        .is_none_or(|mask| mask.alpha_at(px, py) >= 0.999);
                    if selected {
                        work_rgba[i] = r;
                        work_rgba[i + 1] = g;
                        work_rgba[i + 2] = b;
                        work_rgba[i + 3] = a_u8;
                    }
                }
            }
        }

        let stats = embed_invisible_watermark_rgba(&mut work_rgba, w, h, payload, key, strength)?;

        // Reconstruct the full resulting layer (restoring excluded/unselected pixels)
        // and verify blind extraction matches before mutating any tile.
        let mut final_rgba = orig_rgba.clone();
        for i in (0..total_bytes).step_by(4) {
            if work_rgba[i + 3] >= 240 {
                final_rgba[i] = work_rgba[i];
                final_rgba[i + 1] = work_rgba[i + 1];
                final_rgba[i + 2] = work_rgba[i + 2];
            }
        }
        match extract_invisible_watermark_rgba(&final_rgba, w, h, key) {
            Some(det) if det.payload == payload => {}
            _ => {
                return Err(
                    "选区或半透明区域外的像素导致合成后隐式水印校验未通过，请扩大选区或提高强度"
                        .to_owned(),
                );
            }
        }

        // Patch ONLY modified selected pixels inside existing tiles; keep exact linear u16 elsewhere.
        let mut modified_bufs: Vec<(TileCoord, TileId, TileBuffer)> = Vec::new();
        for (&coord, &tid) in &existing_tiles {
            let (ox, oy) = coord.pixel_origin();
            if ox >= w as i32
                || oy >= h as i32
                || ox + TILE_SIZE as i32 <= 0
                || oy + TILE_SIZE as i32 <= 0
            {
                continue;
            }
            let buf =
                self.store.pool().get(tid).ok_or_else(|| {
                    format!("图层瓦片缺失 ({}, {})，已中止写入", coord.x, coord.y)
                })?;
            let mut next_opt: Option<TileBuffer> = None;
            for ly in 0..TILE_SIZE {
                let py = oy + ly as i32;
                if py < 0 || py >= h as i32 {
                    continue;
                }
                for lx in 0..TILE_SIZE {
                    let px = ox + lx as i32;
                    if px < 0 || px >= w as i32 {
                        continue;
                    }
                    let i = ((py as usize) * (w as usize) + (px as usize)) * 4;
                    if work_rgba[i + 3] < 240 {
                        continue;
                    }
                    if work_rgba[i] == orig_rgba[i]
                        && work_rgba[i + 1] == orig_rgba[i + 1]
                        && work_rgba[i + 2] == orig_rgba[i + 2]
                    {
                        continue;
                    }
                    let raw = buf.get_pixel(lx, ly);
                    let a = u16_to_f32(raw[3]).clamp(0.0, 1.0);
                    let nr = f32_to_u16(srgb_u8_to_linear(work_rgba[i]) * a);
                    let ng = f32_to_u16(srgb_u8_to_linear(work_rgba[i + 1]) * a);
                    let nb = f32_to_u16(srgb_u8_to_linear(work_rgba[i + 2]) * a);
                    let updated = [nr, ng, nb, raw[3]];
                    if updated != raw {
                        let target = next_opt.get_or_insert_with(|| (*buf).clone());
                        target.set_pixel(lx, ly, updated);
                    }
                }
            }
            if let Some(next_buf) = next_opt {
                modified_bufs.push((coord, tid, next_buf));
            }
        }

        let mut deltas = Vec::with_capacity(modified_bufs.len());
        for (coord, before_tid, next_buf) in modified_bufs {
            let after = self.store.pool_mut().insert(next_buf);
            if after != Some(before_tid) {
                deltas.push(TileDelta {
                    coord,
                    before: Some(before_tid),
                    after,
                });
            }
        }
        if !deltas.is_empty() {
            self.store
                .commit(
                    "main",
                    commit_label,
                    AuthorKind::Human,
                    KernelCommand::PatchRasterTiles {
                        layer_id: self.active_layer,
                        deltas,
                        source_meta: None,
                    },
                )
                .map_err(|e| format!("写入图层像素失败: {e}"))?;
            self.committed_tiles = true;
            self.committed_document = true;
        }
        Ok(stats)
    }

    /// Creates a new raster layer populated with `tiles` as ONE atomic undoable transaction.
    pub fn create_populated_raster_layer(
        &mut self,
        commit_label: &str,
        name: String,
        blend_mode: BlendMode,
        opacity: f32,
        tiles: HashMap<TileCoord, TileBuffer>,
        at_top: bool,
    ) -> Result<usize, String> {
        let base_commit: CommitId = self
            .store
            .head_commit_id("main")
            .map_err(|e| format!("无法读取当前提交: {e}"))?;
        let saved_redo = self.store.snapshot_redo_stack("main");
        let saved_active = self.active_layer;
        let saved_active_changed = self.active_layer_changed;
        let tile_count = tiles.len();

        self.store.set_observers_paused(true);
        let result = (|| -> Result<(), String> {
            let snap = self
                .store
                .snapshot("main")
                .map_err(|e| format!("无法读取文档快照: {e}"))?;
            let (parent, insert_index) = if at_top {
                (snap.root_id, None)
            } else {
                find_parent_and_insert_after(&snap, self.active_layer)
                    .unwrap_or((snap.root_id, None))
            };
            let new_id = self.store.alloc_node_id();
            self.store
                .commit(
                    "main",
                    commit_label,
                    AuthorKind::Human,
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: new_id,
                        parent,
                        index: insert_index,
                        name,
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                )
                .map_err(|e| format!("创建图层失败: {e}"))?;
            self.store
                .commit(
                    "main",
                    commit_label,
                    AuthorKind::Human,
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: new_id,
                        patch: NodePropsPatch {
                            visible: Some(true),
                            opacity: Some(opacity.clamp(0.0, 1.0)),
                            blend_mode: Some(blend_mode),
                            ..Default::default()
                        },
                    }),
                )
                .map_err(|e| format!("设置图层属性失败: {e}"))?;

            let mut deltas = Vec::with_capacity(tiles.len());
            for (coord, buf) in tiles {
                let after = self.store.pool_mut().insert(buf);
                if after.is_some() {
                    deltas.push(TileDelta {
                        coord,
                        before: None,
                        after,
                    });
                }
            }
            if !deltas.is_empty() {
                self.store
                    .commit(
                        "main",
                        commit_label,
                        AuthorKind::Human,
                        KernelCommand::PatchRasterTiles {
                            layer_id: new_id,
                            deltas,
                            source_meta: None,
                        },
                    )
                    .map_err(|e| format!("写入图层像素失败: {e}"))?;
            }
            self.active_layer = new_id;
            self.active_layer_changed = true;
            Ok(())
        })();
        self.store.set_observers_paused(false);

        if let Err(err) = result {
            let _ = self.store.rollback_branch_to("main", base_commit);
            self.store.restore_redo_stack("main", saved_redo);
            self.active_layer = saved_active;
            self.active_layer_changed = saved_active_changed;
            return Err(err);
        }

        match self.store.squash_branch_commits_since(
            "main",
            base_commit,
            commit_label,
            AuthorKind::Human,
        ) {
            Ok(Some(_)) => {
                self.committed_document = true;
                self.committed_tiles = true;
                Ok(tile_count)
            }
            Ok(None) => {
                self.store.restore_redo_stack("main", saved_redo);
                Ok(0)
            }
            Err(err) => {
                let _ = self.store.rollback_branch_to("main", base_commit);
                self.store.restore_redo_stack("main", saved_redo);
                self.active_layer = saved_active;
                self.active_layer_changed = saved_active_changed;
                Err(format!("提交图层事务失败: {err}"))
            }
        }
    }

    /// Executes a sequence of declarative macro steps as ONE atomic undoable
    /// [`KernelCommand::Transaction`]. On any error, rolls back the document branch and clears all
    /// staged side effects so zero partial mutations ever leak.
    pub fn execute_command_macro(
        &mut self,
        commit_label: &str,
        steps: &[ResolvedMacroStep],
    ) -> Result<String, String> {
        let base_commit: CommitId = self
            .store
            .head_commit_id("main")
            .map_err(|e| format!("无法读取当前提交: {e}"))?;
        let saved_redo = self.store.snapshot_redo_stack("main");
        let saved_active = self.active_layer;
        let saved_active_changed = self.active_layer_changed;
        let saved_brush = self.pending_brush_pack.clone();
        let saved_effects = self.pending_effects.clone();

        let mut staged_effects: Vec<PluginControllerEffect> = Vec::new();
        let mut staged_brush: Option<BrushPackPresetRequest> = None;
        let mut macro_touched_tiles = false;

        self.store.set_observers_paused(true);
        let result = (|| -> Result<(), String> {
            for step in steps {
                match step {
                    ResolvedMacroStep::CreateRasterLayer {
                        name,
                        blend_mode,
                        opacity,
                        clipping_mask,
                        lock_alpha,
                        visible,
                        above_active,
                    } => {
                        let snap = self
                            .store
                            .snapshot("main")
                            .map_err(|e| format!("无法读取文档快照: {e}"))?;
                        let (parent, insert_index) = if *above_active {
                            find_parent_and_insert_after(&snap, self.active_layer)
                                .unwrap_or((snap.root_id, None))
                        } else {
                            (snap.root_id, None)
                        };
                        let new_id = self.store.alloc_node_id();
                        let create_cmd = KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                            id: new_id,
                            parent,
                            index: insert_index,
                            name: name.clone(),
                            kind: NodeKind::Raster,
                            semantic: SemanticMeta::default(),
                        });
                        let patch_cmd = KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                            node_id: new_id,
                            patch: NodePropsPatch {
                                visible: Some(*visible),
                                opacity: Some(opacity.clamp(0.0, 1.0)),
                                blend_mode: Some(*blend_mode),
                                clipping_mask: Some(*clipping_mask),
                                lock_alpha: Some(*lock_alpha),
                                ..Default::default()
                            },
                        });
                        self.store
                            .commit("main", commit_label, AuthorKind::Human, create_cmd)
                            .map_err(|e| format!("创建图层失败: {e}"))?;
                        self.store
                            .commit("main", commit_label, AuthorKind::Human, patch_cmd)
                            .map_err(|e| format!("设置图层属性失败: {e}"))?;
                        self.active_layer = new_id;
                        self.active_layer_changed = true;
                        macro_touched_tiles = true;
                    }
                    ResolvedMacroStep::DuplicateActiveLayer { name } => {
                        let snap = self
                            .store
                            .snapshot("main")
                            .map_err(|e| format!("无法读取文档快照: {e}"))?;
                        let Some(src) = snap.node(self.active_layer) else {
                            return Err("找不到当前活动图层".to_owned());
                        };
                        let NodeContent::Raster { tiles } = &src.content else {
                            return Err("仅支持复制栅格图层".to_owned());
                        };
                        let (parent, insert_index) =
                            find_parent_and_insert_after(&snap, self.active_layer)
                                .unwrap_or((snap.root_id, None));
                        let new_id = self.store.alloc_node_id();
                        let dup_name = name
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| format!("{} 副本", src.name));
                        let mut commands = vec![
                            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                                id: new_id,
                                parent,
                                index: insert_index,
                                name: dup_name,
                                kind: NodeKind::Raster,
                                semantic: src.semantic.clone(),
                            }),
                            KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                                node_id: new_id,
                                patch: NodePropsPatch {
                                    visible: Some(src.visible),
                                    opacity: Some(src.opacity),
                                    blend_mode: Some(src.blend_mode),
                                    clipping_mask: Some(src.clipping_mask),
                                    lock_alpha: Some(src.lock_alpha),
                                    watercolor_fringe: Some(src.watercolor_fringe),
                                    watercolor_fringe_radius: Some(src.watercolor_fringe_radius),
                                    paper_texture: src.paper_texture.clone().map(Some),
                                    ..Default::default()
                                },
                            }),
                        ];
                        if !tiles.is_empty() {
                            let deltas = tiles
                                .iter()
                                .map(|(&coord, &tid)| TileDelta {
                                    coord,
                                    before: None,
                                    after: Some(tid),
                                })
                                .collect();
                            commands.push(KernelCommand::PatchRasterTiles {
                                layer_id: new_id,
                                deltas,
                                source_meta: None,
                            });
                        }
                        for cmd in commands {
                            self.store
                                .commit("main", commit_label, AuthorKind::Human, cmd)
                                .map_err(|e| format!("复制图层失败: {e}"))?;
                        }
                        self.active_layer = new_id;
                        self.active_layer_changed = true;
                        macro_touched_tiles = true;
                    }
                    ResolvedMacroStep::SetActiveLayerProps {
                        name,
                        visible,
                        opacity,
                        blend_mode,
                        clipping_mask,
                        lock_alpha,
                        locked,
                    } => {
                        let snap = self
                            .store
                            .snapshot("main")
                            .map_err(|e| format!("无法读取文档快照: {e}"))?;
                        let Some(node) = snap.node(self.active_layer) else {
                            return Err("找不到当前活动图层".to_owned());
                        };
                        if node.locked && locked != &Some(false) {
                            return Err("图层已锁定，无法修改属性".to_owned());
                        }
                        let patch = NodePropsPatch {
                            name: name.clone(),
                            visible: *visible,
                            opacity: opacity.map(|v| v.clamp(0.0, 1.0)),
                            blend_mode: *blend_mode,
                            clipping_mask: *clipping_mask,
                            lock_alpha: *lock_alpha,
                            locked: *locked,
                            ..Default::default()
                        };
                        self.store
                            .commit(
                                "main",
                                commit_label,
                                AuthorKind::Human,
                                KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                                    node_id: self.active_layer,
                                    patch,
                                }),
                            )
                            .map_err(|e| format!("更新图层属性失败: {e}"))?;
                        macro_touched_tiles = true;
                    }
                    ResolvedMacroStep::MergeDown => {
                        let snap = self
                            .store
                            .snapshot("main")
                            .map_err(|e| format!("无法读取文档快照: {e}"))?;
                        let (upper_id, lower_id) = find_merge_down_pair(&snap, self.active_layer)?;
                        let upper = snap.node(upper_id).ok_or("找不到上层图层")?;
                        let lower = snap.node(lower_id).ok_or("找不到下层目标图层")?;
                        if upper.locked || lower.locked {
                            return Err("图层已锁定，无法向下合并".to_owned());
                        }
                        let NodeContent::Raster { tiles: upper_tiles } = &upper.content else {
                            return Err("仅支持合并栅格图层".to_owned());
                        };
                        let NodeContent::Raster { tiles: lower_tiles } = &lower.content else {
                            return Err("仅支持向下合并到栅格图层".to_owned());
                        };
                        let upper_opacity = upper.opacity.clamp(0.0, 1.0);
                        let mut deltas = Vec::new();
                        for (&coord, &utid) in upper_tiles.iter() {
                            let Some(ubuf) = self.store.pool().get(utid) else {
                                continue;
                            };
                            let ltid_opt = lower_tiles.get(&coord).copied();
                            let mut out = if let Some(ltid) = ltid_opt {
                                self.store
                                    .pool()
                                    .get(ltid)
                                    .map(|b| (*b).clone())
                                    .unwrap_or_else(TileBuffer::new_empty)
                            } else {
                                TileBuffer::new_empty()
                            };
                            for ly in 0..TILE_SIZE {
                                for lx in 0..TILE_SIZE {
                                    let sraw = ubuf.get_pixel(lx, ly);
                                    if sraw[3] == 0 {
                                        continue;
                                    }
                                    let sr = u16_to_f32(sraw[0]) * upper_opacity;
                                    let sg = u16_to_f32(sraw[1]) * upper_opacity;
                                    let sb = u16_to_f32(sraw[2]) * upper_opacity;
                                    let sa = u16_to_f32(sraw[3]) * upper_opacity;
                                    let draw = out.get_pixel(lx, ly);
                                    let inv = 1.0 - sa;
                                    let dr = u16_to_f32(draw[0]);
                                    let dg = u16_to_f32(draw[1]);
                                    let db = u16_to_f32(draw[2]);
                                    let da = u16_to_f32(draw[3]);
                                    out.set_pixel(
                                        lx,
                                        ly,
                                        [
                                            f32_to_u16((sr + dr * inv).clamp(0.0, 1.0)),
                                            f32_to_u16((sg + dg * inv).clamp(0.0, 1.0)),
                                            f32_to_u16((sb + db * inv).clamp(0.0, 1.0)),
                                            f32_to_u16((sa + da * inv).clamp(0.0, 1.0)),
                                        ],
                                    );
                                }
                            }
                            let after = self.store.pool_mut().insert(out);
                            if after != ltid_opt {
                                deltas.push(TileDelta {
                                    coord,
                                    before: ltid_opt,
                                    after,
                                });
                            }
                        }
                        if !deltas.is_empty() {
                            self.store
                                .commit(
                                    "main",
                                    commit_label,
                                    AuthorKind::Human,
                                    KernelCommand::PatchRasterTiles {
                                        layer_id: lower_id,
                                        deltas,
                                        source_meta: None,
                                    },
                                )
                                .map_err(|e| format!("合并像素失败: {e}"))?;
                        }
                        self.store
                            .commit(
                                "main",
                                commit_label,
                                AuthorKind::Human,
                                KernelCommand::MutateSceneTree(TreeOp::DeleteNode {
                                    node_id: upper_id,
                                }),
                            )
                            .map_err(|e| format!("删除已合并图层失败: {e}"))?;
                        self.active_layer = lower_id;
                        self.active_layer_changed = true;
                        macro_touched_tiles = true;
                    }
                    ResolvedMacroStep::ClearActiveLayer => {
                        let snap = self
                            .store
                            .snapshot("main")
                            .map_err(|e| format!("无法读取文档快照: {e}"))?;
                        let Some(node) = snap.node(self.active_layer) else {
                            return Err("找不到当前活动图层".to_owned());
                        };
                        if node.locked {
                            return Err("图层已锁定，无法清空".to_owned());
                        }
                        let NodeContent::Raster { tiles } = &node.content else {
                            return Err("当前图层不是栅格图层".to_owned());
                        };
                        let deltas: Vec<TileDelta> = tiles
                            .iter()
                            .map(|(&coord, &tid)| TileDelta {
                                coord,
                                before: Some(tid),
                                after: None,
                            })
                            .collect();
                        if !deltas.is_empty() {
                            self.store
                                .commit(
                                    "main",
                                    commit_label,
                                    AuthorKind::Human,
                                    KernelCommand::PatchRasterTiles {
                                        layer_id: self.active_layer,
                                        deltas,
                                        source_meta: None,
                                    },
                                )
                                .map_err(|e| format!("清空图层失败: {e}"))?;
                            macro_touched_tiles = true;
                        }
                    }
                    ResolvedMacroStep::FillActiveLayer { color_srgb } => {
                        let snap = self
                            .store
                            .snapshot("main")
                            .map_err(|e| format!("无法读取文档快照: {e}"))?;
                        let Some(node) = snap.node(self.active_layer) else {
                            return Err("找不到当前活动图层".to_owned());
                        };
                        if node.locked {
                            return Err("图层已锁定，无法填充".to_owned());
                        }
                        let NodeContent::Raster { tiles } = &node.content else {
                            return Err("当前图层不是栅格图层".to_owned());
                        };
                        let a = color_srgb[3].clamp(0.0, 1.0);
                        let lr = srgb_to_linear_f32(color_srgb[0]) * a;
                        let lg = srgb_to_linear_f32(color_srgb[1]) * a;
                        let lb = srgb_to_linear_f32(color_srgb[2]) * a;
                        let encoded = [
                            f32_to_u16(lr),
                            f32_to_u16(lg),
                            f32_to_u16(lb),
                            f32_to_u16(a),
                        ];
                        let tiles_x = snap.canvas_size.0.div_ceil(TILE_SIZE);
                        let tiles_y = snap.canvas_size.1.div_ceil(TILE_SIZE);
                        let existing_tiles = tiles.clone();
                        let mut deltas = Vec::new();
                        for ty in 0..tiles_y {
                            for tx in 0..tiles_x {
                                let coord = TileCoord {
                                    x: tx as i32,
                                    y: ty as i32,
                                };
                                let (ox, oy) = coord.pixel_origin();
                                let before = existing_tiles.get(&coord).copied();
                                let mut buf = if let Some(tid) = before {
                                    self.store
                                        .pool()
                                        .get(tid)
                                        .map(|b| (*b).clone())
                                        .unwrap_or_else(TileBuffer::new_empty)
                                } else {
                                    TileBuffer::new_empty()
                                };
                                let mut changed = false;
                                for ly in 0..TILE_SIZE {
                                    let doc_y = oy + ly as i32;
                                    if doc_y < 0 || doc_y >= snap.canvas_size.1 as i32 {
                                        continue;
                                    }
                                    for lx in 0..TILE_SIZE {
                                        let doc_x = ox + lx as i32;
                                        if doc_x < 0 || doc_x >= snap.canvas_size.0 as i32 {
                                            continue;
                                        }
                                        let sel = self
                                            .selection
                                            .map_or(1.0, |m| m.alpha_at(doc_x, doc_y));
                                        if sel <= 0.0 {
                                            continue;
                                        }
                                        let prev = buf.get_pixel(lx, ly);
                                        let px = if (sel - 1.0).abs() > 1e-4 {
                                            let inv = 1.0 - sel;
                                            [
                                                f32_to_u16(
                                                    (lr * sel + u16_to_f32(prev[0]) * inv)
                                                        .clamp(0.0, 1.0),
                                                ),
                                                f32_to_u16(
                                                    (lg * sel + u16_to_f32(prev[1]) * inv)
                                                        .clamp(0.0, 1.0),
                                                ),
                                                f32_to_u16(
                                                    (lb * sel + u16_to_f32(prev[2]) * inv)
                                                        .clamp(0.0, 1.0),
                                                ),
                                                f32_to_u16(
                                                    (a * sel + u16_to_f32(prev[3]) * inv)
                                                        .clamp(0.0, 1.0),
                                                ),
                                            ]
                                        } else {
                                            encoded
                                        };
                                        if px != prev {
                                            buf.set_pixel(lx, ly, px);
                                            changed = true;
                                        }
                                    }
                                }
                                if changed {
                                    let after = self.store.pool_mut().insert(buf);
                                    if after != before {
                                        deltas.push(TileDelta {
                                            coord,
                                            before,
                                            after,
                                        });
                                    }
                                }
                            }
                        }
                        if !deltas.is_empty() {
                            self.store
                                .commit(
                                    "main",
                                    commit_label,
                                    AuthorKind::Human,
                                    KernelCommand::PatchRasterTiles {
                                        layer_id: self.active_layer,
                                        deltas,
                                        source_meta: None,
                                    },
                                )
                                .map_err(|e| format!("填充图层失败: {e}"))?;
                            macro_touched_tiles = true;
                        }
                    }
                    ResolvedMacroStep::ApplyFilterPipeline {
                        steps: filter_steps,
                    } => {
                        let deltas =
                            self.compute_filter_pipeline_deltas(self.active_layer, filter_steps)?;
                        if !deltas.is_empty() {
                            self.store
                                .commit(
                                    "main",
                                    commit_label,
                                    AuthorKind::Human,
                                    KernelCommand::PatchRasterTiles {
                                        layer_id: self.active_layer,
                                        deltas,
                                        source_meta: None,
                                    },
                                )
                                .map_err(|e| format!("提交滤镜步骤失败: {e}"))?;
                            macro_touched_tiles = true;
                        }
                    }
                    ResolvedMacroStep::SelectTool(tool) => {
                        staged_effects.push(PluginControllerEffect::SelectTool(tool.clone()));
                    }
                    ResolvedMacroStep::ApplyBrushPreset(req) => {
                        staged_brush = Some((**req).clone());
                    }
                    ResolvedMacroStep::SetColor(c) => {
                        staged_effects.push(PluginControllerEffect::SetColor(*c));
                    }
                    ResolvedMacroStep::SetSecondaryColor(c) => {
                        staged_effects.push(PluginControllerEffect::SetSecondaryColor(*c));
                    }
                    ResolvedMacroStep::SetLayerPaperTexture {
                        texture,
                        scale,
                        strength,
                    } => {
                        staged_effects.push(PluginControllerEffect::SetLayerPaperTexture {
                            texture: texture.clone(),
                            scale: scale.clamp(0.25, 4.0),
                            strength: strength.clamp(0.0, 1.0),
                        });
                    }
                    ResolvedMacroStep::Deselect => {
                        staged_effects.push(PluginControllerEffect::Deselect);
                    }
                    ResolvedMacroStep::InvertSelection => {
                        staged_effects.push(PluginControllerEffect::InvertSelection);
                    }
                    ResolvedMacroStep::DryWetMedia => {
                        staged_effects.push(PluginControllerEffect::DryWetMedia);
                    }
                }
            }
            Ok(())
        })();
        self.store.set_observers_paused(false);

        if let Err(err) = result {
            let _ = self.store.rollback_branch_to("main", base_commit);
            self.store.restore_redo_stack("main", saved_redo);
            self.active_layer = saved_active;
            self.active_layer_changed = saved_active_changed;
            self.pending_brush_pack = saved_brush;
            self.pending_effects = saved_effects;
            return Err(err);
        }

        match self.store.squash_branch_commits_since(
            "main",
            base_commit,
            commit_label,
            AuthorKind::Human,
        ) {
            Ok(Some(_)) => {
                self.committed_document = true;
                if macro_touched_tiles {
                    self.committed_tiles = true;
                }
            }
            Ok(None) => {
                self.store.restore_redo_stack("main", saved_redo);
            }
            Err(err) => {
                let _ = self.store.rollback_branch_to("main", base_commit);
                self.store.restore_redo_stack("main", saved_redo);
                self.active_layer = saved_active;
                self.active_layer_changed = saved_active_changed;
                self.pending_brush_pack = saved_brush;
                self.pending_effects = saved_effects;
                return Err(format!("提交宏事务失败: {err}"));
            }
        }

        if let Some(brush) = staged_brush {
            self.pending_brush_pack = Some(brush);
        }
        self.pending_effects.extend(staged_effects);
        Ok(format!("已执行「{commit_label}」"))
    }
}

fn find_parent_and_insert_after(
    snap: &saier_scene::DocumentSnapshot,
    target_id: NodeId,
) -> Option<(NodeId, Option<usize>)> {
    for node in snap.nodes.values() {
        if let Some(idx) = node.children.iter().position(|&cid| cid == target_id) {
            return Some((node.id, Some(idx + 1)));
        }
    }
    None
}

fn find_merge_down_pair(
    snap: &saier_scene::DocumentSnapshot,
    active_id: NodeId,
) -> Result<(NodeId, NodeId), String> {
    for node in snap.nodes.values() {
        if let Some(idx) = node.children.iter().position(|&cid| cid == active_id) {
            if idx == 0 {
                return Err("当前已是该组最底层，无法向下合并".to_owned());
            }
            return Ok((active_id, node.children[idx - 1]));
        }
    }
    Err("找不到可合并的相邻图层".to_owned())
}

fn srgb_to_linear_f32(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_f32(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn map_filter_pixels_linear<F>(
    tiles: &std::collections::BTreeMap<TileCoord, TileId>,
    pool: &mut saier_scene::TilePool,
    selection: Option<&SelectionMask>,
    mut f: F,
) -> Vec<TileDelta>
where
    F: FnMut(i32, i32, [f32; 4]) -> [f32; 4],
{
    let mut new_bufs = Vec::new();
    for (&coord, &tid) in tiles {
        let Some(buf) = pool.get(tid) else {
            continue;
        };
        let (ox, oy) = coord.pixel_origin();
        let mut next = (*buf).clone();
        let mut changed = false;
        for ly in 0..TILE_SIZE {
            let doc_y = oy + ly as i32;
            for lx in 0..TILE_SIZE {
                let doc_x = ox + lx as i32;
                let sel = selection.map_or(1.0, |m| m.alpha_at(doc_x, doc_y));
                if sel <= 0.0 {
                    continue;
                }
                let raw = buf.get_pixel(lx, ly);
                if raw[3] == 0 {
                    continue;
                }
                let src = [
                    u16_to_f32(raw[0]),
                    u16_to_f32(raw[1]),
                    u16_to_f32(raw[2]),
                    u16_to_f32(raw[3]),
                ];
                let out = f(doc_x, doc_y, src);
                let blended = if (sel - 1.0).abs() > 1e-4 {
                    [
                        src[0] * (1.0 - sel) + out[0] * sel,
                        src[1] * (1.0 - sel) + out[1] * sel,
                        src[2] * (1.0 - sel) + out[2] * sel,
                        src[3] * (1.0 - sel) + out[3] * sel,
                    ]
                } else {
                    out
                };
                let encoded = [
                    f32_to_u16(blended[0].clamp(0.0, 1.0)),
                    f32_to_u16(blended[1].clamp(0.0, 1.0)),
                    f32_to_u16(blended[2].clamp(0.0, 1.0)),
                    f32_to_u16(blended[3].clamp(0.0, 1.0)),
                ];
                if encoded != raw {
                    next.set_pixel(lx, ly, encoded);
                    changed = true;
                }
            }
        }
        if changed {
            new_bufs.push((coord, Some(tid), next));
        }
    }
    let mut deltas = Vec::with_capacity(new_bufs.len());
    for (coord, before, buf) in new_bufs {
        let after = pool.insert(buf);
        if before != after {
            deltas.push(TileDelta {
                coord,
                before,
                after,
            });
        }
    }
    deltas
}

fn apply_single_filter_step(
    tiles: &std::collections::BTreeMap<TileCoord, TileId>,
    pool: &mut saier_scene::TilePool,
    canvas_size: (u32, u32),
    selection: Option<&SelectionMask>,
    step: &ResolvedFilterStep,
) -> Vec<TileDelta> {
    match step {
        ResolvedFilterStep::LuminanceToAlpha {
            threshold,
            ink_darkness,
            preserve_color,
        } => {
            let thresh = threshold.clamp(0.0, 1.0);
            let dark = ink_darkness.clamp(0.05, 1.5);
            let keep = *preserve_color;
            map_filter_pixels_linear(tiles, pool, selection, |_x, _y, px| {
                let a = px[3].clamp(0.0, 1.0);
                if a <= 1e-5 {
                    return [0.0; 4];
                }
                let r = (px[0] / a).clamp(0.0, 1.0);
                let g = (px[1] / a).clamp(0.0, 1.0);
                let b = (px[2] / a).clamp(0.0, 1.0);
                let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
                if lum >= thresh && thresh < 0.9999 {
                    return [0.0; 4];
                }
                let denom = thresh.max(1e-4);
                let ink_alpha = (((thresh - lum) / denom) * a).clamp(0.0, 1.0);
                if ink_alpha <= 1e-4 {
                    [0.0; 4]
                } else if keep {
                    [r * ink_alpha, g * ink_alpha, b * ink_alpha, ink_alpha]
                } else {
                    [
                        r * dark * ink_alpha,
                        g * dark * ink_alpha,
                        b * dark * ink_alpha,
                        ink_alpha,
                    ]
                }
            })
        }
        ResolvedFilterStep::InkStrengthen { alpha_gain, darken } => {
            let gain = alpha_gain.clamp(0.2, 4.0);
            let d = darken.clamp(0.1, 1.5);
            map_filter_pixels_linear(tiles, pool, selection, |_x, _y, px| {
                let a = px[3].clamp(0.0, 1.0);
                if a <= 1e-5 {
                    return [0.0; 4];
                }
                let next_a = (a * gain).clamp(0.0, 1.0);
                let r = (px[0] / a * d).clamp(0.0, 1.0);
                let g = (px[1] / a * d).clamp(0.0, 1.0);
                let b = (px[2] / a * d).clamp(0.0, 1.0);
                [r * next_a, g * next_a, b * next_a, next_a]
            })
        }
        ResolvedFilterStep::BrightnessContrast {
            brightness,
            contrast,
        } => apply_brightness_contrast(tiles, pool, canvas_size, selection, *brightness, *contrast),
        ResolvedFilterStep::HueSaturation {
            hue_deg,
            saturation,
            lightness,
        } => apply_hue_saturation(
            tiles,
            pool,
            canvas_size,
            selection,
            *hue_deg,
            *saturation,
            *lightness,
        ),
        ResolvedFilterStep::Levels {
            black,
            gamma,
            white,
        } => apply_levels(tiles, pool, canvas_size, selection, *black, *gamma, *white),
        ResolvedFilterStep::GaussianBlur { radius_px } => {
            apply_gaussian_blur(tiles, pool, canvas_size, selection, *radius_px)
        }
        ResolvedFilterStep::OutlineStroke {
            width_px,
            color_srgb,
        } => apply_outline_stroke(tiles, pool, canvas_size, selection, *width_px, *color_srgb),
        ResolvedFilterStep::DropShadow {
            offset_x,
            offset_y,
            blur_radius,
            color_srgb,
        } => apply_drop_shadow(
            tiles,
            pool,
            canvas_size,
            selection,
            *offset_x,
            *offset_y,
            *blur_radius,
            *color_srgb,
        ),
        ResolvedFilterStep::ChromaticAberration { shift_px, radial } => {
            apply_chromatic_aberration(tiles, pool, canvas_size, selection, *shift_px, *radial)
        }
        ResolvedFilterStep::HalftoneDots {
            cell_size,
            contrast,
            angle_deg,
        } => apply_halftone_dots(
            tiles,
            pool,
            canvas_size,
            selection,
            *cell_size,
            *contrast,
            *angle_deg,
        ),
        ResolvedFilterStep::FilmGrain {
            amount,
            monochrome,
            seed,
        } => apply_film_grain(
            tiles,
            pool,
            canvas_size,
            selection,
            *amount,
            *monochrome,
            *seed,
        ),
        ResolvedFilterStep::GradientMap { stops } => {
            apply_gradient_map(tiles, pool, canvas_size, selection, stops)
        }
        ResolvedFilterStep::InvertColors => {
            apply_invert_colors(tiles, pool, canvas_size, selection)
        }
        ResolvedFilterStep::Threshold {
            level,
            preserve_alpha,
        } => {
            let lv = level.clamp(0.0, 1.0);
            let keep_a = *preserve_alpha;
            map_filter_pixels_linear(tiles, pool, selection, |_x, _y, px| {
                let a = px[3].clamp(0.0, 1.0);
                if a <= 1e-5 {
                    return [0.0; 4];
                }
                let r = linear_to_srgb_f32((px[0] / a).clamp(0.0, 1.0));
                let g = linear_to_srgb_f32((px[1] / a).clamp(0.0, 1.0));
                let b = linear_to_srgb_f32((px[2] / a).clamp(0.0, 1.0));
                let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                if lum >= lv {
                    if keep_a {
                        [a, a, a, a]
                    } else {
                        [0.0; 4]
                    }
                } else {
                    [0.0, 0.0, 0.0, a]
                }
            })
        }
        ResolvedFilterStep::Posterize { levels } => {
            let n = (*levels).clamp(2, 64) as f32;
            let step_denom = n - 1.0;
            map_filter_pixels_linear(tiles, pool, selection, |_x, _y, px| {
                let a = px[3].clamp(0.0, 1.0);
                if a <= 1e-5 {
                    return [0.0; 4];
                }
                let quant = |ch: f32| {
                    let s = linear_to_srgb_f32((ch / a).clamp(0.0, 1.0));
                    let q = (s * step_denom).round() / step_denom;
                    srgb_to_linear_f32(q) * a
                };
                [quant(px[0]), quant(px[1]), quant(px[2]), a]
            })
        }
        ResolvedFilterStep::ColorTint {
            color_srgb,
            strength,
        } => {
            let k = strength.clamp(0.0, 1.0);
            let tr = srgb_to_linear_f32(color_srgb[0]);
            let tg = srgb_to_linear_f32(color_srgb[1]);
            let tb = srgb_to_linear_f32(color_srgb[2]);
            map_filter_pixels_linear(tiles, pool, selection, |_x, _y, px| {
                let a = px[3].clamp(0.0, 1.0);
                if a <= 1e-5 {
                    return [0.0; 4];
                }
                let r = (px[0] / a).clamp(0.0, 1.0);
                let g = (px[1] / a).clamp(0.0, 1.0);
                let b = (px[2] / a).clamp(0.0, 1.0);
                [
                    (r * (1.0 - k) + tr * k) * a,
                    (g * (1.0 - k) + tg * k) * a,
                    (b * (1.0 - k) + tb * k) * a,
                    a,
                ]
            })
        }
        ResolvedFilterStep::ColorMatrix { matrix } => {
            let m = *matrix;
            map_filter_pixels_linear(tiles, pool, selection, |_x, _y, px| {
                let a = px[3].clamp(0.0, 1.0);
                if a <= 1e-5 {
                    return [0.0; 4];
                }
                let r = (px[0] / a).clamp(0.0, 1.0);
                let g = (px[1] / a).clamp(0.0, 1.0);
                let b = (px[2] / a).clamp(0.0, 1.0);
                let nr = (m[0] * r + m[1] * g + m[2] * b + m[3] * a + m[4]).clamp(0.0, 1.0);
                let ng = (m[5] * r + m[6] * g + m[7] * b + m[8] * a + m[9]).clamp(0.0, 1.0);
                let nb = (m[10] * r + m[11] * g + m[12] * b + m[13] * a + m[14]).clamp(0.0, 1.0);
                let na = (m[15] * r + m[16] * g + m[17] * b + m[18] * a + m[19]).clamp(0.0, 1.0);
                [nr * na, ng * na, nb * na, na]
            })
        }
    }
}

/// Extension interface for Studio filters, brush packs, custom skins, and automated workflows.
pub trait StudioPlugin: Send + Sync {
    fn manifest(&self) -> PluginManifest;

    /// Called once when the plugin is registered or re-enabled so it can register custom themes.
    fn on_register(&self, _themes: &mut ThemeRegistry) {}

    /// Theme IDs contributed by this plugin (removed when disabled or uninstalled).
    fn theme_ids(&self) -> Vec<String> {
        Vec::new()
    }

    /// Custom bitmap paper textures contributed by this plugin as `(stable_key, texture)` pairs.
    fn textures(&self) -> Vec<(String, CustomBrushTexture)> {
        Vec::new()
    }

    /// Number of brush presets contributed by this plugin.
    fn brush_count(&self) -> usize {
        0
    }

    /// Runs a parameterized plugin action through the sandboxed [`PluginHost`].
    fn execute_with_params(
        &self,
        action_id: &str,
        _params: &Value,
        host: &mut PluginHost<'_>,
    ) -> Result<String, String> {
        self.execute(action_id, host)
    }

    /// Runs a plugin action with default parameters through the sandboxed [`PluginHost`].
    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String>;
}

struct RegisteredPlugin {
    plugin: Box<dyn StudioPlugin>,
    source: PluginSource,
    install_path: Option<String>,
    sha256: Option<String>,
    enabled: bool,
}

/// Registry managing built-in and user-installed `.saierext` plugins loaded into `Saier Studio`.
#[derive(Default)]
pub struct PluginRegistry {
    plugins: Vec<RegisteredPlugin>,
    load_errors: Vec<PluginLoadError>,
}

impl PluginRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, plugin: Box<dyn StudioPlugin>, themes: &mut ThemeRegistry) {
        self.register_with_meta(plugin, PluginSource::Builtin, None, None, true, themes);
    }

    fn register_with_meta(
        &mut self,
        plugin: Box<dyn StudioPlugin>,
        source: PluginSource,
        install_path: Option<String>,
        sha256: Option<String>,
        enabled: bool,
        themes: &mut ThemeRegistry,
    ) {
        let id = plugin.manifest().id;
        if let Some(pos) = self
            .plugins
            .iter()
            .position(|p| p.plugin.manifest().id == id)
        {
            let old_themes = self.plugins[pos].plugin.theme_ids();
            themes.remove_by_ids(&old_themes);
            self.plugins.remove(pos);
        }
        if enabled {
            plugin.on_register(themes);
        }
        self.plugins.push(RegisteredPlugin {
            plugin,
            source,
            install_path,
            sha256,
            enabled,
        });
    }

    /// Loads all valid user extension packages inside `dir` (subdirectories containing `manifest.json`
    /// or standalone `.saierext` files). Load failures are captured in [`Self::load_errors`].
    pub fn load_user_plugins_dir(
        &mut self,
        dir: &Path,
        disabled_ids: &[String],
        themes: &mut ThemeRegistry,
    ) -> usize {
        self.load_errors.clear();
        let Ok(entries) = fs::read_dir(dir) else {
            return 0;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        let mut loaded = 0usize;
        for path in paths {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            let is_saierext = path
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("saierext"));
            let is_manifest_dir = path.is_dir() && path.join("manifest.json").is_file();
            if !is_saierext && !is_manifest_dir {
                continue;
            }
            match load_declarative_plugin_from_path(&path) {
                Ok(loaded_pkg) => {
                    let id = loaded_pkg.plugin.manifest().id;
                    if is_builtin_plugin_id(&id) {
                        self.load_errors.push(PluginLoadError {
                            path: path.to_string_lossy().into_owned(),
                            message: format!("插件 ID「{id}」与内置扩展冲突，已拒绝加载"),
                        });
                        continue;
                    }
                    let enabled = !disabled_ids.iter().any(|d| d == &id);
                    self.register_with_meta(
                        Box::new(loaded_pkg.plugin),
                        PluginSource::UserInstalled,
                        Some(path.to_string_lossy().into_owned()),
                        Some(loaded_pkg.sha256),
                        enabled,
                        themes,
                    );
                    loaded += 1;
                }
                Err(err) => {
                    self.load_errors.push(PluginLoadError {
                        path: path.to_string_lossy().into_owned(),
                        message: err,
                    });
                }
            }
        }
        loaded
    }

    /// Rebuilds the registry with all built-in plugins plus user packages from `dir`,
    /// cleanly removing themes from uninstalled or disabled plugins.
    pub fn reload_all(
        &mut self,
        dir: &Path,
        disabled_ids: &[String],
        themes: &mut ThemeRegistry,
    ) -> usize {
        for entry in &self.plugins {
            themes.remove_by_ids(&entry.plugin.theme_ids());
        }
        self.plugins.clear();
        self.load_errors.clear();
        register_builtin_plugins_with_disabled(self, disabled_ids, themes);
        self.load_user_plugins_dir(dir, disabled_ids, themes)
    }

    #[must_use]
    pub fn load_errors(&self) -> &[PluginLoadError] {
        &self.load_errors
    }

    #[must_use]
    pub fn list_manifests(&self) -> Vec<(PluginManifest, bool)> {
        self.plugins
            .iter()
            .map(|p| (p.plugin.manifest(), p.enabled))
            .collect()
    }

    #[must_use]
    pub fn list_records(&self) -> Vec<PluginRecordInfo> {
        self.plugins
            .iter()
            .map(|p| PluginRecordInfo {
                manifest: p.plugin.manifest(),
                enabled: p.enabled,
                source: p.source,
                install_path: p.install_path.clone(),
                sha256: p.sha256.clone(),
                theme_ids: p.plugin.theme_ids(),
                brush_count: p.plugin.brush_count(),
                texture_count: p.plugin.textures().len(),
            })
            .collect()
    }

    #[must_use]
    pub fn disabled_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .plugins
            .iter()
            .filter(|p| !p.enabled)
            .map(|p| p.plugin.manifest().id)
            .collect();
        ids.sort();
        ids
    }

    #[must_use]
    pub fn user_textures(&self) -> Vec<(String, CustomBrushTexture)> {
        let mut out = Vec::new();
        for p in &self.plugins {
            if p.enabled && p.source == PluginSource::UserInstalled {
                out.extend(p.plugin.textures());
            }
        }
        out
    }

    #[must_use]
    pub fn is_user_installed(&self, plugin_id: &str) -> bool {
        self.plugins
            .iter()
            .any(|p| p.plugin.manifest().id == plugin_id && p.source == PluginSource::UserInstalled)
    }

    /// Explicitly sets whether `plugin_id` is enabled and updates its registered themes.
    pub fn set_enabled(
        &mut self,
        plugin_id: &str,
        enabled: bool,
        themes: &mut ThemeRegistry,
    ) -> bool {
        let Some(entry) = self
            .plugins
            .iter_mut()
            .find(|p| p.plugin.manifest().id == plugin_id)
        else {
            return false;
        };
        if entry.enabled == enabled {
            return true;
        }
        entry.enabled = enabled;
        if enabled {
            entry.plugin.on_register(themes);
        } else {
            themes.remove_by_ids(&entry.plugin.theme_ids());
        }
        true
    }

    /// Toggles `plugin_id`'s enabled state and updates its registered themes.
    pub fn toggle_enabled(&mut self, plugin_id: &str, themes: &mut ThemeRegistry) -> Option<bool> {
        let current = self
            .plugins
            .iter()
            .find(|p| p.plugin.manifest().id == plugin_id)?
            .enabled;
        let next = !current;
        self.set_enabled(plugin_id, next, themes);
        Some(next)
    }

    pub fn execute(
        &self,
        plugin_id: &str,
        action_id: &str,
        host: &mut PluginHost<'_>,
    ) -> Result<String, String> {
        self.execute_with_params(
            plugin_id,
            action_id,
            &Value::Object(Default::default()),
            host,
        )
    }

    pub fn execute_with_params(
        &self,
        plugin_id: &str,
        action_id: &str,
        params: &Value,
        host: &mut PluginHost<'_>,
    ) -> Result<String, String> {
        let Some(entry) = self
            .plugins
            .iter()
            .find(|p| p.plugin.manifest().id == plugin_id)
        else {
            return Err(format!("未找到插件: {plugin_id}"));
        };
        if !entry.enabled {
            return Err("该插件已禁用".to_owned());
        }
        entry.plugin.execute_with_params(action_id, params, host)
    }
}

/// Returns `true` when `id` is reserved for a built-in Saier Studio plugin.
#[must_use]
pub fn is_builtin_plugin_id(id: &str) -> bool {
    BUILTIN_PLUGIN_IDS.contains(&id)
}

/// Validates a plugin or asset identifier against `^[a-z0-9][a-z0-9._-]{1,63}$` without `..`.
pub fn validate_extension_id(id: &str) -> Result<(), String> {
    let len = id.len();
    if !(2..=64).contains(&len) {
        return Err(format!("扩展 ID「{id}」长度必须在 2–64 字符之间"));
    }
    if id.contains("..") {
        return Err(format!("扩展 ID「{id}」禁止包含 '..'"));
    }
    let bytes = id.as_bytes();
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return Err(format!("扩展 ID「{id}」必须以小写字母或数字开头"));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(format!(
            "扩展 ID「{id}」仅允许小写字母、数字及 '.', '_', '-'"
        ));
    }
    Ok(())
}

/// Registers default built-in plugins showcasing SAI2 raster filters, brush packs, themes, and macros.
pub fn register_builtin_plugins(registry: &mut PluginRegistry, themes: &mut ThemeRegistry) {
    register_builtin_plugins_with_disabled(registry, &[], themes);
}

fn register_builtin_plugins_with_disabled(
    registry: &mut PluginRegistry,
    disabled_ids: &[String],
    themes: &mut ThemeRegistry,
) {
    let builtins: Vec<Box<dyn StudioPlugin>> = vec![
        Box::new(Sai2LineExtractPlugin),
        Box::new(SaierStudioPackPlugin),
        Box::new(SaierWorkflowMacrosPlugin),
        Box::new(SaierPrintMockupPlugin),
        Box::new(SaierWatermarkPlugin),
    ];
    for plugin in builtins {
        let id = plugin.manifest().id;
        let enabled = !disabled_ids.iter().any(|d| d == &id);
        registry.register_with_meta(plugin, PluginSource::Builtin, None, None, enabled, themes);
    }
}

// ============================================================================
// Declarative .saierext v1 Package Format, Security Validation & ZIP Reader
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionPackageV1 {
    pub format: String,
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub min_studio_version: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub themes: Vec<ThemeSpec>,
    #[serde(default)]
    pub textures: Vec<ExtensionTextureAssetV1>,
    #[serde(default)]
    pub brushes: Vec<ExtensionBrushPresetV1>,
    #[serde(default)]
    pub actions: Vec<ExtensionActionDefV1>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionTextureAssetV1 {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub png_base64: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionBrushPresetV1 {
    pub id: String,
    pub name: String,
    pub tool_id: String,
    #[serde(default)]
    pub radius: Option<f32>,
    #[serde(default)]
    pub opacity: Option<f32>,
    #[serde(default)]
    pub hardness: Option<f32>,
    #[serde(default)]
    pub roundness: Option<f32>,
    #[serde(default)]
    pub rotation: Option<f32>,
    #[serde(default)]
    pub scatter: Option<f32>,
    #[serde(default)]
    pub texture: Option<String>,
    #[serde(default)]
    pub custom_texture_id: Option<String>,
    #[serde(default)]
    pub strength: Option<f32>,
    #[serde(default)]
    pub blending: Option<f32>,
    #[serde(default)]
    pub keep_opacity: Option<bool>,
    #[serde(default)]
    pub color_mix_space: Option<String>,
    #[serde(default)]
    pub pigment_mix: Option<f32>,
    #[serde(default)]
    pub dilution: Option<f32>,
    #[serde(default)]
    pub persistence: Option<f32>,
    #[serde(default)]
    pub wet_edge: Option<f32>,
    #[serde(default)]
    pub water_amount: Option<f32>,
    #[serde(default)]
    pub water_diffusion: Option<f32>,
    #[serde(default)]
    pub granulation: Option<f32>,
    #[serde(default)]
    pub backrun_strength: Option<f32>,
    #[serde(default)]
    pub impasto_depth: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionActionDefV1 {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub params: Vec<PluginParamSpec>,
    pub kind: String,
    #[serde(default)]
    pub brush_id: Option<String>,
    #[serde(default)]
    pub brush: Option<ExtensionBrushPresetV1>,
    #[serde(default)]
    pub filters: Vec<Value>,
    #[serde(default)]
    pub steps: Vec<Value>,
}

pub struct LoadedDeclarativePlugin {
    pub plugin: DeclarativeExtensionPlugin,
    pub sha256: String,
}

pub struct DeclarativeExtensionPlugin {
    pkg: ExtensionPackageV1,
    manifest: PluginManifest,
    textures: Vec<(String, CustomBrushTexture)>,
}

impl DeclarativeExtensionPlugin {
    fn from_package_with_assets(
        pkg: ExtensionPackageV1,
        assets: &HashMap<String, Vec<u8>>,
    ) -> Result<Self, String> {
        if pkg.format != SAIER_EXTENSION_FORMAT
            || pkg.schema_version != SAIER_EXTENSION_SCHEMA_VERSION
        {
            return Err(format!(
                "不支持的扩展格式或版本: {} (v{})",
                pkg.format, pkg.schema_version
            ));
        }
        validate_extension_id(&pkg.id)?;
        if pkg.name.trim().is_empty() {
            return Err("扩展名称不能为空".to_owned());
        }
        if pkg.version.trim().is_empty() {
            return Err("扩展版本不能为空".to_owned());
        }
        if pkg.author.trim().is_empty() {
            return Err("扩展作者不能为空".to_owned());
        }
        if pkg.themes.is_empty()
            && pkg.textures.is_empty()
            && pkg.brushes.is_empty()
            && pkg.actions.is_empty()
        {
            return Err("扩展包至少需要包含主题、纹理、笔刷或动作之一".to_owned());
        }

        // Validate theme IDs do not collide with core built-in skins.
        for t in &pkg.themes {
            if t.id.trim().is_empty() || t.id == "saier_dark" || t.id == "saier_light" {
                return Err(format!("非法或保留的主题 ID: {}", t.id));
            }
        }

        // Decode embedded / referenced PNG textures strictly within safety limits.
        let mut decoded_textures = Vec::new();
        for tex in &pkg.textures {
            validate_extension_id(&tex.id)?;
            let raw_png = if let Some(b64) = tex.png_base64.as_deref() {
                BASE64_STANDARD
                    .decode(b64.trim())
                    .map_err(|e| format!("纹理「{}」Base64 解码失败: {e}", tex.id))?
            } else if let Some(rel) = tex.path.as_deref() {
                let norm = normalize_safe_relative_path(rel)?;
                assets
                    .get(&norm)
                    .cloned()
                    .ok_or_else(|| format!("纹理「{}」引用的文件不存在: {norm}", tex.id))?
            } else {
                return Err(format!("纹理「{}」必须提供 pngBase64 或 path", tex.id));
            };
            let key = format!("ext:{}:{}", pkg.id, tex.id);
            decoded_textures.push((key, decode_grayscale_png_texture(&tex.name, &raw_png)?));
        }

        // Derive capabilities from manifest + actual declarations.
        let mut caps: Vec<PluginCapability> = Vec::new();
        for c in &pkg.capabilities {
            let cap = PluginCapability::from_wire(c)
                .ok_or_else(|| format!("不支持的扩展能力声明: {c}"))?;
            if !caps.contains(&cap) {
                caps.push(cap);
            }
        }
        if !pkg.themes.is_empty() && !caps.contains(&PluginCapability::ThemePack) {
            caps.push(PluginCapability::ThemePack);
        }
        if !decoded_textures.is_empty() && !caps.contains(&PluginCapability::TexturePack) {
            caps.push(PluginCapability::TexturePack);
        }
        if !pkg.brushes.is_empty() && !caps.contains(&PluginCapability::BrushPack) {
            caps.push(PluginCapability::BrushPack);
        }
        for act in &pkg.actions {
            if act.id.trim().is_empty() || act.label.trim().is_empty() {
                return Err("扩展动作必须包含非空 id 与 label".to_owned());
            }
            match act.kind.as_str() {
                "apply_brush_preset" => {
                    if !caps.contains(&PluginCapability::BrushPack) {
                        caps.push(PluginCapability::BrushPack);
                    }
                    if act.brush.is_none()
                        && act
                            .brush_id
                            .as_deref()
                            .is_none_or(|bid| !pkg.brushes.iter().any(|b| b.id == bid))
                    {
                        return Err(format!("动作「{}」引用的笔刷预设不存在", act.id));
                    }
                }
                "filter_pipeline" => {
                    if act.filters.is_empty() {
                        return Err(format!("滤镜动作「{}」缺少 filters 步骤", act.id));
                    }
                    let defaults = default_param_map(&act.params);
                    let _ = resolve_filter_steps(&act.filters, &defaults)?;
                    if !caps.contains(&PluginCapability::RasterFilter) {
                        caps.push(PluginCapability::RasterFilter);
                    }
                }
                "command_macro" => {
                    if act.steps.is_empty() {
                        return Err(format!("宏动作「{}」缺少 steps 步骤", act.id));
                    }
                    let defaults = default_param_map(&act.params);
                    let _ = resolve_macro_steps(
                        &act.steps,
                        &pkg.id,
                        &pkg.textures,
                        &pkg.brushes,
                        &defaults,
                    )?;
                    if !caps.contains(&PluginCapability::CommandMacro) {
                        caps.push(PluginCapability::CommandMacro);
                    }
                }
                other => return Err(format!("动作「{}」使用了未知 kind: {other}", act.id)),
            }
        }

        let actions = pkg
            .actions
            .iter()
            .map(|a| PluginActionSpec {
                id: a.id.clone(),
                label: a.label.clone(),
                description: a.description.clone(),
                category: a.category.clone(),
                params: a.params.clone(),
            })
            .collect();

        let manifest = PluginManifest {
            id: pkg.id.clone(),
            name: pkg.name.clone(),
            version: pkg.version.clone(),
            author: pkg.author.clone(),
            description: pkg.description.clone(),
            capabilities: caps,
            actions,
        };

        Ok(Self {
            pkg,
            manifest,
            textures: decoded_textures,
        })
    }
}

impl StudioPlugin for DeclarativeExtensionPlugin {
    fn manifest(&self) -> PluginManifest {
        self.manifest.clone()
    }

    fn on_register(&self, themes: &mut ThemeRegistry) {
        for theme in &self.pkg.themes {
            themes.register(theme.clone());
        }
    }

    fn theme_ids(&self) -> Vec<String> {
        self.pkg.themes.iter().map(|t| t.id.clone()).collect()
    }

    fn textures(&self) -> Vec<(String, CustomBrushTexture)> {
        self.textures.clone()
    }

    fn brush_count(&self) -> usize {
        self.pkg.brushes.len()
    }

    fn execute_with_params(
        &self,
        action_id: &str,
        params: &Value,
        host: &mut PluginHost<'_>,
    ) -> Result<String, String> {
        let Some(action) = self.pkg.actions.iter().find(|a| a.id == action_id) else {
            return Err(format!("未知扩展动作: {action_id}"));
        };
        let resolved_params = merge_and_clamp_params(&action.params, params);
        match action.kind.as_str() {
            "apply_brush_preset" => {
                let preset = action
                    .brush
                    .as_ref()
                    .or_else(|| {
                        action
                            .brush_id
                            .as_deref()
                            .and_then(|bid| self.pkg.brushes.iter().find(|b| b.id == bid))
                    })
                    .ok_or_else(|| format!("找不到笔刷预设: {}", action.id))?;
                let req = brush_preset_to_request(preset, &self.pkg.id, &self.pkg.textures)?;
                host.apply_brush_preset_request(req);
                Ok(format!("已激活扩展笔刷预设「{}」", action.label))
            }
            "filter_pipeline" => {
                let steps = resolve_filter_steps(&action.filters, &resolved_params)?;
                let changed_tiles =
                    host.apply_filter_pipeline(&format!("扩展: {}", action.label), &steps)?;
                Ok(format!(
                    "已执行「{}」（更新 {changed_tiles} 个瓦片，可撤回）",
                    action.label
                ))
            }
            "command_macro" => {
                let steps = resolve_macro_steps(
                    &action.steps,
                    &self.pkg.id,
                    &self.pkg.textures,
                    &self.pkg.brushes,
                    &resolved_params,
                )?;
                host.execute_command_macro(&format!("宏: {}", action.label), &steps)
            }
            other => Err(format!("不支持的扩展动作类型: {other}")),
        }
    }

    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String> {
        self.execute_with_params(action_id, &Value::Object(Default::default()), host)
    }
}

fn brush_preset_to_request(
    preset: &ExtensionBrushPresetV1,
    plugin_id: &str,
    declared_textures: &[ExtensionTextureAssetV1],
) -> Result<BrushPackPresetRequest, String> {
    let tool_id = match preset.tool_id.trim().to_ascii_lowercase().as_str() {
        "pen" | "binary_pen" | "pencil" | "marker" | "watercolor" | "airbrush" | "smudge"
        | "blur" | "eraser" => preset.tool_id.trim().to_ascii_lowercase(),
        other => return Err(format!("不支持的笔刷工具 ID: {other}")),
    };
    let texture = preset.texture.as_deref().and_then(parse_brush_texture_kind);
    let custom_texture_id = preset.custom_texture_id.as_ref().map(|raw_id| {
        if declared_textures.iter().any(|t| &t.id == raw_id) {
            format!("ext:{plugin_id}:{raw_id}")
        } else {
            raw_id.clone()
        }
    });
    let color_mix_space = preset.color_mix_space.as_deref().and_then(|s| {
        match s.trim().to_ascii_lowercase().as_str() {
            "srgb" => Some(ColorMixSpace::Srgb),
            "linear" => Some(ColorMixSpace::Linear),
            _ => None,
        }
    });
    Ok(BrushPackPresetRequest {
        tool_id,
        radius: preset.radius.map(|v| v.clamp(0.5, 500.0)),
        opacity: preset.opacity.map(|v| v.clamp(0.01, 1.0)),
        hardness: preset.hardness.map(|v| v.clamp(0.0, 1.0)),
        roundness: preset.roundness.map(|v| v.clamp(0.05, 1.0)),
        rotation: preset.rotation,
        scatter: preset.scatter.map(|v| v.clamp(0.0, 1.0)),
        texture,
        custom_texture_id,
        strength: preset.strength.map(|v| v.clamp(0.0, 1.0)),
        blending: preset.blending.map(|v| v.clamp(0.0, 1.0)),
        keep_opacity: preset.keep_opacity,
        color_mix_space,
        pigment_mix: preset.pigment_mix.map(|v| v.clamp(0.0, 1.0)),
        dilution: preset.dilution.map(|v| v.clamp(0.0, 1.0)),
        persistence: preset.persistence.map(|v| v.clamp(0.0, 0.98)),
        wet_edge: preset.wet_edge.map(|v| v.clamp(0.0, 1.0)),
        water_amount: preset.water_amount.map(|v| v.clamp(0.0, 1.0)),
        water_diffusion: preset.water_diffusion.map(|v| v.clamp(0.0, 1.0)),
        granulation: preset.granulation.map(|v| v.clamp(0.0, 1.0)),
        backrun_strength: preset.backrun_strength.map(|v| v.clamp(0.0, 1.0)),
        impasto_depth: preset.impasto_depth.map(|v| v.clamp(0.0, 1.0)),
    })
}

fn parse_brush_texture_kind(s: &str) -> Option<BrushTextureKind> {
    match s.trim().to_ascii_lowercase().as_str() {
        "none" => Some(BrushTextureKind::None),
        "paper_grain" | "papergrain" => Some(BrushTextureKind::PaperGrain),
        "watercolor_cold_press" | "cold_press" | "watercoldpress" => {
            Some(BrushTextureKind::WatercolorColdPress)
        }
        "canvas_weave" | "canvasweave" => Some(BrushTextureKind::CanvasWeave),
        "charcoal_grain" | "charcoalgrain" => Some(BrushTextureKind::CharcoalGrain),
        _ => None,
    }
}

fn parse_blend_mode(s: &str) -> Result<BlendMode, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "normal" => Ok(BlendMode::Normal),
        "multiply" => Ok(BlendMode::Multiply),
        "screen" => Ok(BlendMode::Screen),
        "overlay" => Ok(BlendMode::Overlay),
        "add_glow" | "addglow" | "add" => Ok(BlendMode::AddGlow),
        "darken" => Ok(BlendMode::Darken),
        "lighten" => Ok(BlendMode::Lighten),
        "color_dodge" | "colordodge" => Ok(BlendMode::ColorDodge),
        "color_burn" | "colorburn" => Ok(BlendMode::ColorBurn),
        "linear_burn" | "linearburn" => Ok(BlendMode::LinearBurn),
        "soft_light" | "softlight" => Ok(BlendMode::SoftLight),
        "hard_light" | "hardlight" => Ok(BlendMode::HardLight),
        "shade" => Ok(BlendMode::Shade),
        "shine" => Ok(BlendMode::Shine),
        "shade_shine" | "shadeshine" => Ok(BlendMode::ShadeShine),
        "hue" => Ok(BlendMode::Hue),
        "saturation" => Ok(BlendMode::Saturation),
        "color" => Ok(BlendMode::Color),
        "luminosity" => Ok(BlendMode::Luminosity),
        other => Err(format!("未知图层混合模式: {other}")),
    }
}

fn default_param_map(specs: &[PluginParamSpec]) -> HashMap<String, Value> {
    specs
        .iter()
        .map(|s| (s.id.clone(), s.default_value.clone()))
        .collect()
}

fn merge_and_clamp_params(specs: &[PluginParamSpec], supplied: &Value) -> HashMap<String, Value> {
    let mut map = default_param_map(specs);
    let Some(obj) = supplied.as_object() else {
        return map;
    };
    for spec in specs {
        let Some(raw) = obj.get(&spec.id) else {
            continue;
        };
        let normalized = match spec.kind {
            PluginParamKind::Number => raw.as_f64().map(|mut v| {
                if !v.is_finite() {
                    v = spec.default_value.as_f64().unwrap_or(0.0);
                }
                if let Some(lo) = spec.min {
                    v = v.max(lo);
                }
                if let Some(hi) = spec.max {
                    v = v.min(hi);
                }
                json!(v)
            }),
            PluginParamKind::Int => raw
                .as_i64()
                .or_else(|| raw.as_f64().map(|f| f.round() as i64))
                .map(|mut v| {
                    if let Some(lo) = spec.min {
                        v = v.max(lo.round() as i64);
                    }
                    if let Some(hi) = spec.max {
                        v = v.min(hi.round() as i64);
                    }
                    json!(v)
                }),
            PluginParamKind::Bool => raw.as_bool().map(Value::Bool),
            PluginParamKind::Enum => raw.as_str().and_then(|s| {
                if spec.options.is_empty() || spec.options.iter().any(|o| o.value == s) {
                    Some(Value::String(s.to_owned()))
                } else {
                    None
                }
            }),
            PluginParamKind::Color => raw.as_array().and_then(|arr| {
                if arr.len() < 3 {
                    return None;
                }
                let r = arr[0].as_f64()?.clamp(0.0, 1.0);
                let g = arr[1].as_f64()?.clamp(0.0, 1.0);
                let b = arr[2].as_f64()?.clamp(0.0, 1.0);
                let a = arr
                    .get(3)
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0)
                    .clamp(0.0, 1.0);
                Some(json!([r, g, b, a]))
            }),
            PluginParamKind::Text => raw.as_str().map(|s| {
                let max_chars = spec
                    .max
                    .map(|m| m.round() as usize)
                    .unwrap_or(128)
                    .clamp(1, 256);
                let cleaned: String = s
                    .chars()
                    .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
                    .take(max_chars)
                    .collect();
                Value::String(cleaned)
            }),
        };
        if let Some(val) = normalized {
            map.insert(spec.id.clone(), val);
        }
    }
    map
}

fn eval_param_value<'a>(raw: &'a Value, params: &'a HashMap<String, Value>) -> &'a Value {
    if let Some(obj) = raw.as_object() {
        if obj.len() == 1 {
            if let Some(name) = obj.get("param").and_then(Value::as_str) {
                if let Some(bound) = params.get(name) {
                    return bound;
                }
            }
        }
    }
    raw
}

fn get_f32(
    step: &serde_json::Map<String, Value>,
    key: &str,
    params: &HashMap<String, Value>,
    default: f32,
) -> f32 {
    step.get(key)
        .map(|v| eval_param_value(v, params))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .map_or(default, |v| v as f32)
}

fn get_u32(
    step: &serde_json::Map<String, Value>,
    key: &str,
    params: &HashMap<String, Value>,
    default: u32,
) -> u32 {
    step.get(key)
        .map(|v| eval_param_value(v, params))
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_f64().map(|f| f.max(0.0).round() as u64))
        })
        .map_or(default, |v| v.min(u64::from(u32::MAX)) as u32)
}

fn get_bool(
    step: &serde_json::Map<String, Value>,
    key: &str,
    params: &HashMap<String, Value>,
    default: bool,
) -> bool {
    step.get(key)
        .map(|v| eval_param_value(v, params))
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

fn get_str<'a>(
    step: &'a serde_json::Map<String, Value>,
    key: &str,
    params: &'a HashMap<String, Value>,
) -> Option<&'a str> {
    step.get(key)
        .map(|v| eval_param_value(v, params))
        .and_then(Value::as_str)
}

fn get_color(
    step: &serde_json::Map<String, Value>,
    key: &str,
    params: &HashMap<String, Value>,
    default: [f32; 4],
) -> [f32; 4] {
    let Some(arr) = step
        .get(key)
        .map(|v| eval_param_value(v, params))
        .and_then(Value::as_array)
    else {
        return default;
    };
    if arr.len() < 3 {
        return default;
    }
    let r = arr[0]
        .as_f64()
        .unwrap_or(f64::from(default[0]))
        .clamp(0.0, 1.0) as f32;
    let g = arr[1]
        .as_f64()
        .unwrap_or(f64::from(default[1]))
        .clamp(0.0, 1.0) as f32;
    let b = arr[2]
        .as_f64()
        .unwrap_or(f64::from(default[2]))
        .clamp(0.0, 1.0) as f32;
    let a = arr
        .get(3)
        .and_then(Value::as_f64)
        .unwrap_or(f64::from(default[3]))
        .clamp(0.0, 1.0) as f32;
    [r, g, b, a]
}

fn resolve_filter_steps(
    raw_steps: &[Value],
    params: &HashMap<String, Value>,
) -> Result<Vec<ResolvedFilterStep>, String> {
    let mut out = Vec::with_capacity(raw_steps.len());
    for raw in raw_steps {
        let obj = raw
            .as_object()
            .ok_or_else(|| "滤镜步骤必须是 JSON 对象".to_owned())?;
        let op = obj
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| "滤镜步骤缺少 op 字段".to_owned())?;
        let step = match op {
            "luminance_to_alpha" => ResolvedFilterStep::LuminanceToAlpha {
                threshold: get_f32(obj, "threshold", params, 1.0),
                ink_darkness: get_f32(
                    obj,
                    "inkDarkness",
                    params,
                    get_f32(obj, "ink_darkness", params, 0.25),
                ),
                preserve_color: get_bool(
                    obj,
                    "preserveColor",
                    params,
                    get_bool(obj, "preserve_color", params, false),
                ),
            },
            "ink_strengthen" => ResolvedFilterStep::InkStrengthen {
                alpha_gain: get_f32(
                    obj,
                    "alphaGain",
                    params,
                    get_f32(obj, "alpha_gain", params, 1.35),
                ),
                darken: get_f32(obj, "darken", params, 0.75),
            },
            "brightness_contrast" => ResolvedFilterStep::BrightnessContrast {
                brightness: get_f32(obj, "brightness", params, 0.0),
                contrast: get_f32(obj, "contrast", params, 0.0),
            },
            "hue_saturation" => ResolvedFilterStep::HueSaturation {
                hue_deg: get_f32(obj, "hueDeg", params, get_f32(obj, "hue_deg", params, 0.0)),
                saturation: get_f32(obj, "saturation", params, 0.0),
                lightness: get_f32(obj, "lightness", params, 0.0),
            },
            "levels" => ResolvedFilterStep::Levels {
                black: get_f32(obj, "black", params, 0.0),
                gamma: get_f32(obj, "gamma", params, 1.0),
                white: get_f32(obj, "white", params, 1.0),
            },
            "gaussian_blur" => ResolvedFilterStep::GaussianBlur {
                radius_px: get_f32(
                    obj,
                    "radiusPx",
                    params,
                    get_f32(obj, "radius_px", params, 2.0),
                ),
            },
            "outline_stroke" => ResolvedFilterStep::OutlineStroke {
                width_px: get_f32(
                    obj,
                    "widthPx",
                    params,
                    get_f32(obj, "width_px", params, 2.0),
                ),
                color_srgb: get_color(obj, "color", params, [0.0, 0.0, 0.0, 1.0]),
            },
            "drop_shadow" => ResolvedFilterStep::DropShadow {
                offset_x: get_f32(
                    obj,
                    "offsetX",
                    params,
                    get_f32(obj, "offset_x", params, 4.0),
                ),
                offset_y: get_f32(
                    obj,
                    "offsetY",
                    params,
                    get_f32(obj, "offset_y", params, 4.0),
                ),
                blur_radius: get_f32(
                    obj,
                    "blurRadius",
                    params,
                    get_f32(obj, "blur_radius", params, 6.0),
                ),
                color_srgb: get_color(obj, "color", params, [0.0, 0.0, 0.0, 0.45]),
            },
            "chromatic_aberration" => ResolvedFilterStep::ChromaticAberration {
                shift_px: get_f32(
                    obj,
                    "shiftPx",
                    params,
                    get_f32(obj, "shift_px", params, 2.0),
                ),
                radial: get_bool(obj, "radial", params, true),
            },
            "halftone_dots" => ResolvedFilterStep::HalftoneDots {
                cell_size: get_f32(
                    obj,
                    "cellSize",
                    params,
                    get_f32(obj, "cell_size", params, 8.0),
                ),
                contrast: get_f32(obj, "contrast", params, 1.0),
                angle_deg: get_f32(
                    obj,
                    "angleDeg",
                    params,
                    get_f32(obj, "angle_deg", params, 45.0),
                ),
            },
            "film_grain" => ResolvedFilterStep::FilmGrain {
                amount: get_f32(obj, "amount", params, 0.12),
                monochrome: get_bool(obj, "monochrome", params, true),
                seed: get_u32(obj, "seed", params, 42),
            },
            "gradient_map" => {
                let stops_val = obj
                    .get("stops")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "gradient_map 缺少 stops 数组".to_owned())?;
                let mut stops = Vec::with_capacity(stops_val.len());
                for item in stops_val {
                    let s_obj = item
                        .as_object()
                        .ok_or_else(|| "gradient_map 色标必须是对象".to_owned())?;
                    let pos = get_f32(s_obj, "pos", params, 0.0).clamp(0.0, 1.0);
                    let col = get_color(s_obj, "color", params, [0.0, 0.0, 0.0, 1.0]);
                    stops.push((pos, col));
                }
                if stops.len() < 2 {
                    return Err("gradient_map 至少需要 2 个色标".to_owned());
                }
                ResolvedFilterStep::GradientMap { stops }
            }
            "invert_colors" => ResolvedFilterStep::InvertColors,
            "threshold" => ResolvedFilterStep::Threshold {
                level: get_f32(obj, "level", params, 0.5),
                preserve_alpha: get_bool(
                    obj,
                    "preserveAlpha",
                    params,
                    get_bool(obj, "preserve_alpha", params, true),
                ),
            },
            "posterize" => ResolvedFilterStep::Posterize {
                levels: get_u32(obj, "levels", params, 4),
            },
            "color_tint" => ResolvedFilterStep::ColorTint {
                color_srgb: get_color(obj, "color", params, [0.95, 0.72, 0.52, 1.0]),
                strength: get_f32(obj, "strength", params, 0.25),
            },
            "color_matrix" => {
                let arr = obj
                    .get("matrix")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "color_matrix 缺少 20 元素 matrix 数组".to_owned())?;
                if arr.len() != 20 {
                    return Err(format!(
                        "color_matrix matrix 长度必须为 20，实际为 {}",
                        arr.len()
                    ));
                }
                let mut m = [0.0f32; 20];
                for (i, v) in arr.iter().enumerate() {
                    m[i] = v
                        .as_f64()
                        .filter(|x| x.is_finite())
                        .ok_or_else(|| "color_matrix 包含非法数值".to_owned())?
                        as f32;
                }
                ResolvedFilterStep::ColorMatrix { matrix: m }
            }
            other => return Err(format!("不支持的滤镜步骤 op: {other}")),
        };
        out.push(step);
    }
    Ok(out)
}

fn resolve_macro_steps(
    raw_steps: &[Value],
    plugin_id: &str,
    declared_textures: &[ExtensionTextureAssetV1],
    brushes: &[ExtensionBrushPresetV1],
    params: &HashMap<String, Value>,
) -> Result<Vec<ResolvedMacroStep>, String> {
    let mut out = Vec::with_capacity(raw_steps.len());
    for raw in raw_steps {
        let obj = raw
            .as_object()
            .ok_or_else(|| "宏步骤必须是 JSON 对象".to_owned())?;
        let op = obj
            .get("op")
            .and_then(Value::as_str)
            .ok_or_else(|| "宏步骤缺少 op 字段".to_owned())?;
        let step = match op {
            "create_raster_layer" => {
                let blend_mode = match get_str(obj, "blendMode", params)
                    .or_else(|| get_str(obj, "blend_mode", params))
                {
                    Some(s) => parse_blend_mode(s)?,
                    None => BlendMode::Normal,
                };
                ResolvedMacroStep::CreateRasterLayer {
                    name: get_str(obj, "name", params)
                        .unwrap_or("New Layer")
                        .to_owned(),
                    blend_mode,
                    opacity: get_f32(obj, "opacity", params, 1.0),
                    clipping_mask: get_bool(
                        obj,
                        "clippingMask",
                        params,
                        get_bool(obj, "clipping_mask", params, false),
                    ),
                    lock_alpha: get_bool(
                        obj,
                        "lockAlpha",
                        params,
                        get_bool(obj, "lock_alpha", params, false),
                    ),
                    visible: get_bool(obj, "visible", params, true),
                    above_active: get_bool(
                        obj,
                        "aboveActive",
                        params,
                        get_bool(obj, "above_active", params, true),
                    ),
                }
            }
            "duplicate_active_layer" => ResolvedMacroStep::DuplicateActiveLayer {
                name: get_str(obj, "name", params).map(ToOwned::to_owned),
            },
            "set_active_layer_props" => {
                let blend_mode = match get_str(obj, "blendMode", params)
                    .or_else(|| get_str(obj, "blend_mode", params))
                {
                    Some(s) => Some(parse_blend_mode(s)?),
                    None => None,
                };
                ResolvedMacroStep::SetActiveLayerProps {
                    name: get_str(obj, "name", params).map(ToOwned::to_owned),
                    visible: obj
                        .get("visible")
                        .map(|v| eval_param_value(v, params))
                        .and_then(Value::as_bool),
                    opacity: obj
                        .get("opacity")
                        .map(|v| eval_param_value(v, params))
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    blend_mode,
                    clipping_mask: obj
                        .get("clippingMask")
                        .or_else(|| obj.get("clipping_mask"))
                        .map(|v| eval_param_value(v, params))
                        .and_then(Value::as_bool),
                    lock_alpha: obj
                        .get("lockAlpha")
                        .or_else(|| obj.get("lock_alpha"))
                        .map(|v| eval_param_value(v, params))
                        .and_then(Value::as_bool),
                    locked: obj
                        .get("locked")
                        .map(|v| eval_param_value(v, params))
                        .and_then(Value::as_bool),
                }
            }
            "merge_down" => ResolvedMacroStep::MergeDown,
            "clear_active_layer" => ResolvedMacroStep::ClearActiveLayer,
            "fill_active_layer" => ResolvedMacroStep::FillActiveLayer {
                color_srgb: get_color(obj, "color", params, [1.0, 1.0, 1.0, 1.0]),
            },
            "apply_filter_pipeline" => {
                let raw_filters = obj
                    .get("filters")
                    .and_then(Value::as_array)
                    .ok_or_else(|| "apply_filter_pipeline 缺少 filters 数组".to_owned())?;
                ResolvedMacroStep::ApplyFilterPipeline {
                    steps: resolve_filter_steps(raw_filters, params)?,
                }
            }
            "select_tool" => {
                let tool = get_str(obj, "tool", params)
                    .ok_or_else(|| "select_tool 缺少 tool 字段".to_owned())?;
                ResolvedMacroStep::SelectTool(tool.to_owned())
            }
            "apply_brush_preset" => {
                let preset = if let Some(inline) = obj.get("brush") {
                    serde_json::from_value::<ExtensionBrushPresetV1>(inline.clone())
                        .map_err(|e| format!("笔刷预设解析失败: {e}"))?
                } else if let Some(bid) =
                    get_str(obj, "brushId", params).or_else(|| get_str(obj, "brush_id", params))
                {
                    brushes
                        .iter()
                        .find(|b| b.id == bid)
                        .cloned()
                        .ok_or_else(|| format!("宏引用了不存在的笔刷预设: {bid}"))?
                } else {
                    return Err("apply_brush_preset 必须提供 brushId 或 brush".to_owned());
                };
                ResolvedMacroStep::ApplyBrushPreset(Box::new(brush_preset_to_request(
                    &preset,
                    plugin_id,
                    declared_textures,
                )?))
            }
            "set_color" => {
                ResolvedMacroStep::SetColor(get_color(obj, "color", params, [0.0, 0.0, 0.0, 1.0]))
            }
            "set_secondary_color" => ResolvedMacroStep::SetSecondaryColor(get_color(
                obj,
                "color",
                params,
                [1.0, 1.0, 1.0, 1.0],
            )),
            "set_layer_paper_texture" => ResolvedMacroStep::SetLayerPaperTexture {
                texture: get_str(obj, "texture", params).unwrap_or("none").to_owned(),
                scale: get_f32(obj, "scale", params, 1.0),
                strength: get_f32(obj, "strength", params, 0.45),
            },
            "deselect" => ResolvedMacroStep::Deselect,
            "invert_selection" => ResolvedMacroStep::InvertSelection,
            "dry_wet_media" => ResolvedMacroStep::DryWetMedia,
            other => return Err(format!("不支持的宏步骤 op: {other}")),
        };
        out.push(step);
    }
    Ok(out)
}

fn decode_grayscale_png_texture(name: &str, bytes: &[u8]) -> Result<CustomBrushTexture, String> {
    if bytes.len() > MAX_EXT_SINGLE_FILE_BYTES {
        return Err(format!("纹理「{name}」超出 16 MiB 大小限制"));
    }
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("纹理「{name}」PNG 头无效: {e}"))?;
    let (w, h) = reader.info().size();
    if w == 0 || h == 0 || w > MAX_EXT_TEXTURE_DIM || h > MAX_EXT_TEXTURE_DIM {
        return Err(format!(
            "纹理「{name}」尺寸 {w}×{h} 超出允许范围 (1–{MAX_EXT_TEXTURE_DIM}px)"
        ));
    }
    let info_size = reader
        .output_buffer_size()
        .ok_or_else(|| format!("纹理「{name}」PNG 缓冲区大小溢出"))?;
    if info_size > MAX_EXT_TEXTURE_PIXELS_BYTES {
        return Err(format!("纹理「{name}」解码后像素超出 8 MiB 上限"));
    }
    let mut buf = vec![0u8; info_size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("纹理「{name}」PNG 解码失败: {e}"))?;
    let pixels = &buf[..info.buffer_size()];
    let pixel_count = (info.width as usize).saturating_mul(info.height as usize);
    let alpha: Vec<u8> = match info.color_type {
        png::ColorType::Grayscale => pixels.iter().take(pixel_count).copied().collect(),
        png::ColorType::GrayscaleAlpha => pixels
            .as_chunks::<2>()
            .0
            .iter()
            .take(pixel_count)
            .map(|px| px[0])
            .collect(),
        png::ColorType::Rgb => pixels
            .as_chunks::<3>()
            .0
            .iter()
            .take(pixel_count)
            .map(|px| {
                ((u16::from(px[0]) * 54 + u16::from(px[1]) * 183 + u16::from(px[2]) * 19) >> 8)
                    as u8
            })
            .collect(),
        png::ColorType::Rgba => pixels
            .as_chunks::<4>()
            .0
            .iter()
            .take(pixel_count)
            .map(|px| {
                let lum =
                    (u16::from(px[0]) * 54 + u16::from(px[1]) * 183 + u16::from(px[2]) * 19) >> 8;
                ((lum * u16::from(px[3]) + 127) / 255) as u8
            })
            .collect(),
        png::ColorType::Indexed => {
            return Err(format!("纹理「{name}」不支持未展开的索引色 PNG"));
        }
    };
    CustomBrushTexture::new(name, info.width, info.height, alpha)
        .ok_or_else(|| format!("纹理「{name}」像素尺寸不匹配"))
}

fn normalize_safe_relative_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.contains('\0') {
        return Err(format!("非法相对路径: {raw}"));
    }
    let path = Path::new(&trimmed);
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| format!("路径包含非 UTF-8 字符: {raw}"))?;
                parts.push(s.to_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("路径越界被拒绝: {raw}"));
            }
        }
    }
    if parts.is_empty() {
        return Err(format!("非法空路径: {raw}"));
    }
    Ok(parts.join("/"))
}

fn is_zip_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && matches!(&bytes[..4], b"PK\x03\x04" | b"PK\x05\x06")
}

/// Minimal, bounds-checked pure-Rust ZIP reader supporting Stored (0) and DEFLATE (8).
fn read_zip_entries_bounded(bytes: &[u8]) -> Result<HashMap<String, Vec<u8>>, String> {
    let mut eocd_pos: Option<usize> = None;
    let search_start = bytes.len().saturating_sub(65_557);
    for i in (search_start..=bytes.len().saturating_sub(22)).rev() {
        if &bytes[i..i + 4] == b"PK\x05\x06" {
            eocd_pos = Some(i);
            break;
        }
    }
    let eocd = eocd_pos.ok_or_else(|| "ZIP 文件缺少中央目录结束标记 (EOCD)".to_owned())?;
    let entry_count = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
    if entry_count > MAX_EXT_ARCHIVE_ENTRIES {
        return Err(format!(
            "扩展压缩包文件数量 ({entry_count}) 超过上限 ({MAX_EXT_ARCHIVE_ENTRIES})"
        ));
    }
    let cd_size = u32::from_le_bytes([
        bytes[eocd + 12],
        bytes[eocd + 13],
        bytes[eocd + 14],
        bytes[eocd + 15],
    ]) as usize;
    let cd_offset = u32::from_le_bytes([
        bytes[eocd + 16],
        bytes[eocd + 17],
        bytes[eocd + 18],
        bytes[eocd + 19],
    ]) as usize;
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&end| end <= bytes.len())
        .ok_or_else(|| "ZIP 中央目录偏移越界".to_owned())?;

    let mut out = HashMap::new();
    let mut total_uncompressed = 0usize;
    let mut cursor = cd_offset;
    for _ in 0..entry_count {
        if cursor + 46 > cd_end || &bytes[cursor..cursor + 4] != b"PK\x01\x02" {
            return Err("ZIP 中央目录记录损坏".to_owned());
        }
        let method = u16::from_le_bytes([bytes[cursor + 10], bytes[cursor + 11]]);
        let comp_size = u32::from_le_bytes([
            bytes[cursor + 20],
            bytes[cursor + 21],
            bytes[cursor + 22],
            bytes[cursor + 23],
        ]) as usize;
        let uncomp_size = u32::from_le_bytes([
            bytes[cursor + 24],
            bytes[cursor + 25],
            bytes[cursor + 26],
            bytes[cursor + 27],
        ]) as usize;
        let name_len = u16::from_le_bytes([bytes[cursor + 28], bytes[cursor + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[cursor + 30], bytes[cursor + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[cursor + 32], bytes[cursor + 33]]) as usize;
        let ext_attr = u32::from_le_bytes([
            bytes[cursor + 38],
            bytes[cursor + 39],
            bytes[cursor + 40],
            bytes[cursor + 41],
        ]);
        let local_offset = u32::from_le_bytes([
            bytes[cursor + 42],
            bytes[cursor + 43],
            bytes[cursor + 44],
            bytes[cursor + 45],
        ]) as usize;

        let name_end = cursor + 46 + name_len;
        let rec_end = name_end + extra_len + comment_len;
        if rec_end > cd_end {
            return Err("ZIP 条目元数据越界".to_owned());
        }
        let raw_name = std::str::from_utf8(&bytes[cursor + 46..name_end])
            .map_err(|_| "ZIP 条目文件名非 UTF-8".to_owned())?;
        cursor = rec_end;

        // Reject Unix symlinks inside ZIP archives.
        let unix_mode = (ext_attr >> 16) & 0o170000;
        if unix_mode == 0o120000 {
            return Err(format!("扩展压缩包禁止包含符号链接: {raw_name}"));
        }
        if raw_name.ends_with('/') {
            continue;
        }
        let norm_name = normalize_safe_relative_path(raw_name)?;
        if uncomp_size > MAX_EXT_SINGLE_FILE_BYTES {
            return Err(format!("压缩包文件「{norm_name}」超过 16 MiB 单文件上限"));
        }
        total_uncompressed = total_uncompressed
            .checked_add(uncomp_size)
            .filter(|&t| t <= MAX_EXT_TOTAL_BYTES)
            .ok_or_else(|| "扩展压缩包解压总大小超过 32 MiB 上限".to_owned())?;

        if local_offset + 30 > bytes.len()
            || &bytes[local_offset..local_offset + 4] != b"PK\x03\x04"
        {
            return Err(format!("ZIP 本地文件头损坏: {norm_name}"));
        }
        let l_name_len =
            u16::from_le_bytes([bytes[local_offset + 26], bytes[local_offset + 27]]) as usize;
        let l_extra_len =
            u16::from_le_bytes([bytes[local_offset + 28], bytes[local_offset + 29]]) as usize;
        let data_start = local_offset + 30 + l_name_len + l_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| format!("ZIP 数据段越界: {norm_name}"))?;
        let slice = &bytes[data_start..data_end];
        let decoded = match method {
            0 => slice.to_vec(),
            8 => {
                let mut decoder = DeflateDecoder::new(slice);
                let mut buf = Vec::with_capacity(uncomp_size.min(64 * 1024));
                decoder
                    .by_ref()
                    .take((MAX_EXT_SINGLE_FILE_BYTES + 1) as u64)
                    .read_to_end(&mut buf)
                    .map_err(|e| format!("ZIP DEFLATE 解压失败 ({norm_name}): {e}"))?;
                if buf.len() > MAX_EXT_SINGLE_FILE_BYTES {
                    return Err(format!("压缩包文件「{norm_name}」解压后超过 16 MiB 上限"));
                }
                buf
            }
            other => return Err(format!("不支持的 ZIP 压缩算法 {other} ({norm_name})")),
        };
        out.insert(norm_name, decoded);
    }
    Ok(out)
}

type RawPackageContents = (Vec<u8>, HashMap<String, Vec<u8>>, String);

fn load_assets_from_dir(dir: &Path) -> Result<RawPackageContents, String> {
    let manifest_path = dir.join("manifest.json");
    let manifest_meta =
        fs::symlink_metadata(&manifest_path).map_err(|e| format!("无法读取 manifest.json: {e}"))?;
    if manifest_meta.file_type().is_symlink() {
        return Err("拒绝加载符号链接 manifest.json".to_owned());
    }
    if manifest_meta.len() as usize > MAX_EXT_SINGLE_FILE_BYTES {
        return Err("manifest.json 超过 16 MiB 限制".to_owned());
    }
    let manifest_bytes =
        fs::read(&manifest_path).map_err(|e| format!("读取 manifest.json 失败: {e}"))?;
    let mut assets = HashMap::new();
    let mut total = manifest_bytes.len();
    let canonical_root = fs::canonicalize(dir).map_err(|e| format!("无法解析扩展目录路径: {e}"))?;

    fn walk_dir(
        root: &Path,
        cur: &Path,
        assets: &mut HashMap<String, Vec<u8>>,
        total: &mut usize,
    ) -> Result<(), String> {
        let entries = fs::read_dir(cur).map_err(|e| format!("读取扩展目录失败: {e}"))?;
        for entry in entries.flatten() {
            let p = entry.path();
            let meta = fs::symlink_metadata(&p).map_err(|e| format!("读取文件元数据失败: {e}"))?;
            if meta.file_type().is_symlink() {
                return Err(format!("扩展目录禁止包含符号链接: {}", p.display()));
            }
            let canon = fs::canonicalize(&p).map_err(|e| format!("解析文件路径失败: {e}"))?;
            if !canon.starts_with(root) {
                return Err(format!("扩展文件路径越界: {}", p.display()));
            }
            if meta.is_dir() {
                walk_dir(root, &p, assets, total)?;
            } else if meta.is_file() {
                let rel = canon
                    .strip_prefix(root)
                    .map_err(|_| "计算相对路径失败".to_owned())?
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel == "manifest.json" {
                    continue;
                }
                if assets.len() >= MAX_EXT_ARCHIVE_ENTRIES {
                    return Err(format!(
                        "扩展目录文件数超过上限 ({MAX_EXT_ARCHIVE_ENTRIES})"
                    ));
                }
                let size = meta.len() as usize;
                if size > MAX_EXT_SINGLE_FILE_BYTES {
                    return Err(format!("扩展文件「{rel}」超过 16 MiB 限制"));
                }
                *total = total
                    .checked_add(size)
                    .filter(|&t| t <= MAX_EXT_TOTAL_BYTES)
                    .ok_or_else(|| "扩展目录总大小超过 32 MiB 限制".to_owned())?;
                let bytes = fs::read(&p).map_err(|e| format!("读取「{rel}」失败: {e}"))?;
                assets.insert(rel, bytes);
            }
        }
        Ok(())
    }
    walk_dir(&canonical_root, &canonical_root, &mut assets, &mut total)?;

    // Deterministic package digest over sorted manifest + asset bytes.
    let mut keys: Vec<&String> = assets.keys().collect();
    keys.sort();
    let mut digest_input = Vec::with_capacity(total + keys.len() * 8);
    digest_input.extend_from_slice(b"manifest.json\0");
    digest_input.extend_from_slice(&manifest_bytes);
    for k in keys {
        digest_input.extend_from_slice(k.as_bytes());
        digest_input.push(0);
        digest_input.extend_from_slice(&assets[k]);
    }
    let sha = sha256_hex(&digest_input);
    Ok((manifest_bytes, assets, sha))
}

/// Loads and validates a declarative `.saierext` plugin from a JSON file, ZIP archive, or directory.
pub fn load_declarative_plugin_from_path(path: &Path) -> Result<LoadedDeclarativePlugin, String> {
    let (manifest_bytes, assets, sha256) = if path.is_dir() {
        load_assets_from_dir(path)?
    } else {
        let meta = fs::symlink_metadata(path).map_err(|e| format!("无法访问扩展包: {e}"))?;
        if meta.len() as usize > MAX_EXT_TOTAL_BYTES {
            return Err("扩展包文件超过 32 MiB 上限".to_owned());
        }
        let bytes = fs::read(path).map_err(|e| format!("读取扩展包失败: {e}"))?;
        let sha = sha256_hex(&bytes);
        if is_zip_bytes(&bytes) {
            let mut entries = read_zip_entries_bounded(&bytes)?;
            let manifest = entries
                .remove("manifest.json")
                .ok_or_else(|| "扩展压缩包缺少根目录 manifest.json".to_owned())?;
            (manifest, entries, sha)
        } else {
            (bytes, HashMap::new(), sha)
        }
    };
    let text = std::str::from_utf8(&manifest_bytes)
        .map_err(|_| "扩展 manifest.json 必须为 UTF-8 编码".to_owned())?;
    let pkg: ExtensionPackageV1 =
        serde_json::from_str(text).map_err(|e| format!("扩展 manifest.json 解析失败: {e}"))?;
    let plugin = DeclarativeExtensionPlugin::from_package_with_assets(pkg, &assets)?;
    Ok(LoadedDeclarativePlugin { plugin, sha256 })
}

/// Validates and atomically installs a `.saierext` file (JSON or ZIP) or extension folder into `plugins_dir`.
/// Returns `(plugin_id, installed_path, sha256)`.
pub fn install_package_from_path(
    plugins_dir: &Path,
    source_path: &Path,
) -> Result<(String, PathBuf, String), String> {
    let (manifest_bytes, assets, sha256) = if source_path.is_dir() {
        load_assets_from_dir(source_path)?
    } else {
        let meta = fs::symlink_metadata(source_path).map_err(|e| format!("无法访问扩展包: {e}"))?;
        if meta.len() as usize > MAX_EXT_TOTAL_BYTES {
            return Err("扩展包文件超过 32 MiB 上限".to_owned());
        }
        let bytes = fs::read(source_path).map_err(|e| format!("读取扩展包失败: {e}"))?;
        let sha = sha256_hex(&bytes);
        if is_zip_bytes(&bytes) {
            let mut entries = read_zip_entries_bounded(&bytes)?;
            let manifest = entries
                .remove("manifest.json")
                .ok_or_else(|| "扩展压缩包缺少根目录 manifest.json".to_owned())?;
            (manifest, entries, sha)
        } else {
            (bytes, HashMap::new(), sha)
        }
    };
    let text = std::str::from_utf8(&manifest_bytes)
        .map_err(|_| "扩展 manifest.json 必须为 UTF-8 编码".to_owned())?;
    let pkg: ExtensionPackageV1 =
        serde_json::from_str(text).map_err(|e| format!("扩展 manifest.json 解析失败: {e}"))?;
    let id = pkg.id.clone();
    validate_extension_id(&id)?;
    if is_builtin_plugin_id(&id) {
        return Err(format!("扩展 ID「{id}」为系统保留内置 ID，无法覆盖安装"));
    }
    // Validate full package before creating directories on disk.
    let _validated = DeclarativeExtensionPlugin::from_package_with_assets(pkg, &assets)?;

    fs::create_dir_all(plugins_dir).map_err(|e| format!("创建插件目录失败: {e}"))?;
    let nonce = format!(
        "{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
        INSTALL_NONCE.fetch_add(1, Ordering::Relaxed)
    );
    let staging = plugins_dir.join(format!(".staging-{id}-{nonce}"));
    let backup = plugins_dir.join(format!(".backup-{id}-{nonce}"));
    let dest = plugins_dir.join(&id);

    let write_res = (|| -> Result<(), String> {
        fs::create_dir_all(&staging).map_err(|e| format!("创建暂存目录失败: {e}"))?;
        fs::write(staging.join("manifest.json"), &manifest_bytes)
            .map_err(|e| format!("写入 manifest.json 失败: {e}"))?;
        for (rel, data) in &assets {
            let safe_rel = normalize_safe_relative_path(rel)?;
            let target = staging.join(&safe_rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("创建资源目录失败: {e}"))?;
            }
            fs::write(&target, data).map_err(|e| format!("写入资源文件失败: {e}"))?;
        }
        // Re-verify staged folder before swapping into active slot.
        let _ = load_declarative_plugin_from_path(&staging)?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_dir_all(&staging);
        return Err(err);
    }

    let had_existing = dest.exists();
    if had_existing {
        if let Err(err) = fs::rename(&dest, &backup) {
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("备份旧版本扩展失败: {err}"));
        }
    }
    if let Err(err) = fs::rename(&staging, &dest) {
        if had_existing {
            let _ = fs::rename(&backup, &dest);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("激活新版本扩展失败: {err}"));
    }
    if had_existing {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok((id, dest, sha256))
}

/// Removes a user-installed extension folder from `plugins_dir`. Built-in IDs are rejected.
pub fn uninstall_plugin(plugins_dir: &Path, plugin_id: &str) -> Result<(), String> {
    validate_extension_id(plugin_id)?;
    if is_builtin_plugin_id(plugin_id) {
        return Err("内置扩展不可卸载，可在开关中禁用".to_owned());
    }
    let target = plugins_dir.join(plugin_id);
    if target.is_dir() {
        fs::remove_dir_all(&target).map_err(|e| format!("卸载扩展目录失败: {e}"))?;
    } else if target.is_file() {
        fs::remove_file(&target).map_err(|e| format!("卸载扩展文件失败: {e}"))?;
    }
    let file_ext = plugins_dir.join(format!("{plugin_id}.saierext"));
    if file_ext.is_file() {
        fs::remove_file(&file_ext).map_err(|e| format!("卸载扩展包失败: {e}"))?;
    }
    Ok(())
}

/// Writes a valid, documented starter `.saierext` template demonstrating parameterized filters,
/// an atomic command macro, a brush preset, and a custom theme skin.
pub fn write_starter_extension_template(dest_path: &Path) -> Result<(), String> {
    let pkg = ExtensionPackageV1 {
        format: SAIER_EXTENSION_FORMAT.to_owned(),
        schema_version: SAIER_EXTENSION_SCHEMA_VERSION,
        id: "community.starter-pack".to_owned(),
        name: "示例扩展包 (Starter Pack)".to_owned(),
        version: "1.0.0".to_owned(),
        author: "Saier Artist".to_owned(),
        description:
            "包含参数化暖色电影滤镜、一键起稿宏、钢笔预设与「青岚」主题皮肤的 .saierext 模板"
                .to_owned(),
        homepage: None,
        license: Some("MIT".to_owned()),
        min_studio_version: Some("0.5.0".to_owned()),
        capabilities: vec![
            "raster_filter".to_owned(),
            "command_macro".to_owned(),
            "brush_pack".to_owned(),
            "theme_pack".to_owned(),
        ],
        themes: vec![ThemeSpec {
            id: "community_mist_slate".to_owned(),
            name: "青岚雾灰 (示例皮肤)".to_owned(),
            is_dark: true,
            panel_bg: [0x1b, 0x20, 0x26, 255],
            toolbar_bg: [0x21, 0x27, 0x2e, 255],
            control_bg: [0x29, 0x31, 0x3a, 255],
            control_hover: [0x33, 0x3d, 0x48, 255],
            border: [215, 232, 245, 24],
            text_primary: [0xed, 0xf2, 0xf7, 255],
            text_muted: [0x94, 0xa3, 0xb8, 255],
            accent: [0x4f, 0xb3, 0xd9, 255],
            accent_fill: [0x4f, 0xb3, 0xd9, 54],
            canvas_backdrop: [0x12, 0x16, 0x1a, 255],
            shadow_color: [0, 0, 0, 145],
            panel_radius: 12,
            control_radius: 7,
            shadow_blur: 22,
        }],
        textures: Vec::new(),
        brushes: vec![ExtensionBrushPresetV1 {
            id: "crisp_sketch_pen".to_owned(),
            name: "清脆草稿钢笔".to_owned(),
            tool_id: "pen".to_owned(),
            radius: Some(4.0),
            opacity: Some(0.95),
            hardness: Some(0.92),
            roundness: Some(1.0),
            rotation: None,
            scatter: Some(0.0),
            texture: Some("paper_grain".to_owned()),
            custom_texture_id: None,
            strength: Some(0.28),
            blending: Some(0.0),
            keep_opacity: Some(false),
            color_mix_space: Some("srgb".to_owned()),
            pigment_mix: Some(0.0),
            dilution: None,
            persistence: None,
            wet_edge: None,
            water_amount: None,
            water_diffusion: None,
            granulation: None,
            backrun_strength: None,
            impasto_depth: None,
        }],
        actions: vec![
            ExtensionActionDefV1 {
                id: "warm_duotone_tint".to_owned(),
                label: "暖阳色调染印".to_owned(),
                description: "按可调强度为当前栅格图层叠印柔和暖阳色并微调对比度".to_owned(),
                category: Some("filter".to_owned()),
                params: vec![
                    PluginParamSpec {
                        id: "strength".to_owned(),
                        label: "染印强度".to_owned(),
                        description: "控制暖色调与原图的混合比例".to_owned(),
                        kind: PluginParamKind::Number,
                        min: Some(0.0),
                        max: Some(1.0),
                        step: Some(0.05),
                        unit: None,
                        options: Vec::new(),
                        default_value: json!(0.25),
                    },
                    PluginParamSpec {
                        id: "contrast".to_owned(),
                        label: "对比度".to_owned(),
                        description: "增强画面明暗反差".to_owned(),
                        kind: PluginParamKind::Number,
                        min: Some(-0.5),
                        max: Some(0.8),
                        step: Some(0.05),
                        unit: None,
                        options: Vec::new(),
                        default_value: json!(0.1),
                    },
                    PluginParamSpec {
                        id: "tint".to_owned(),
                        label: "色调颜色".to_owned(),
                        description: "选择叠加的目标颜色".to_owned(),
                        kind: PluginParamKind::Color,
                        min: None,
                        max: None,
                        step: None,
                        unit: None,
                        options: Vec::new(),
                        default_value: json!([0.98, 0.72, 0.45, 1.0]),
                    },
                ],
                kind: "filter_pipeline".to_owned(),
                brush_id: None,
                brush: None,
                filters: vec![
                    json!({ "op": "color_tint", "color": { "param": "tint" }, "strength": { "param": "strength" } }),
                    json!({ "op": "brightness_contrast", "brightness": 0.02, "contrast": { "param": "contrast" } }),
                ],
                steps: Vec::new(),
            },
            ExtensionActionDefV1 {
                id: "starter_sketch_setup".to_owned(),
                label: "一键建立草稿层并切钢笔".to_owned(),
                description: "新建草稿层（可单步撤回）并切换至示例草稿钢笔".to_owned(),
                category: Some("macro".to_owned()),
                params: vec![PluginParamSpec {
                    id: "opacity".to_owned(),
                    label: "草稿不透明度".to_owned(),
                    description: "新建草稿图层的初始不透明度".to_owned(),
                    kind: PluginParamKind::Number,
                    min: Some(0.1),
                    max: Some(1.0),
                    step: Some(0.05),
                    unit: None,
                    options: Vec::new(),
                    default_value: json!(0.75),
                }],
                kind: "command_macro".to_owned(),
                brush_id: None,
                brush: None,
                filters: Vec::new(),
                steps: vec![
                    json!({
                        "op": "create_raster_layer",
                        "name": "草稿 (Starter Sketch)",
                        "blendMode": "multiply",
                        "opacity": { "param": "opacity" },
                        "aboveActive": true
                    }),
                    json!({ "op": "apply_brush_preset", "brushId": "crisp_sketch_pen" }),
                ],
            },
            ExtensionActionDefV1 {
                id: "activate_starter_pen".to_owned(),
                label: "启用清脆草稿钢笔".to_owned(),
                description: "切换到扩展内置的纸纹草稿钢笔预设".to_owned(),
                category: Some("brush".to_owned()),
                params: Vec::new(),
                kind: "apply_brush_preset".to_owned(),
                brush_id: Some("crisp_sketch_pen".to_owned()),
                brush: None,
                filters: Vec::new(),
                steps: Vec::new(),
            },
        ],
    };
    let json_text =
        serde_json::to_string_pretty(&pkg).map_err(|e| format!("序列化示例扩展失败: {e}"))?;
    if let Some(parent) = dest_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("创建目标目录失败: {e}"))?;
    }
    fs::write(dest_path, json_text).map_err(|e| format!("写入示例扩展失败: {e}"))
}

// ============================================================================
// Built-in Plugins (100% Backward Compatible + Parameterized + Macro Showcase)
// ============================================================================

struct Sai2LineExtractPlugin;

impl StudioPlugin for Sai2LineExtractPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "sai2_line_extract".to_owned(),
            name: "SAI2 线稿提取滤镜".to_owned(),
            version: "1.1.0".to_owned(),
            author: "Saier Built-in".to_owned(),
            description: "将扫描纸稿的白色背景转为透明 Alpha，保留干净可上色的线稿".to_owned(),
            capabilities: vec![PluginCapability::RasterFilter],
            actions: vec![
                PluginActionSpec {
                    id: "luminance_to_alpha".to_owned(),
                    label: "亮度转化为透明度".to_owned(),
                    description: "经典 SAI 功能：白底透明化，黑线保持不透明".to_owned(),
                    category: Some("lineart".to_owned()),
                    params: vec![
                        PluginParamSpec {
                            id: "threshold".to_owned(),
                            label: "白场阈值".to_owned(),
                            description: "高于该亮度的纸张背景将被完全移除".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.2),
                            max: Some(1.0),
                            step: Some(0.02),
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(1.0),
                        },
                        PluginParamSpec {
                            id: "ink_darkness".to_owned(),
                            label: "墨色压暗系数".to_owned(),
                            description: "数值越小线条越深黑（默认 0.25）".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.05),
                            max: Some(1.0),
                            step: Some(0.05),
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(0.25),
                        },
                        PluginParamSpec {
                            id: "preserve_color".to_owned(),
                            label: "保留原始线色".to_owned(),
                            description: "开启后不压暗色线，保留彩铅/水彩线稿颜色".to_owned(),
                            kind: PluginParamKind::Bool,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(false),
                        },
                    ],
                },
                PluginActionSpec {
                    id: "auto_contrast_ink".to_owned(),
                    label: "线稿加深强化".to_owned(),
                    description: "增强灰阶线条对比度与墨色深度".to_owned(),
                    category: Some("lineart".to_owned()),
                    params: vec![
                        PluginParamSpec {
                            id: "alpha_gain".to_owned(),
                            label: "不透明度倍率".to_owned(),
                            description: "放大半透明铅笔线稿的 Alpha".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.5),
                            max: Some(3.0),
                            step: Some(0.05),
                            unit: Some("x".to_owned()),
                            options: Vec::new(),
                            default_value: json!(1.35),
                        },
                        PluginParamSpec {
                            id: "darken".to_owned(),
                            label: "墨色系数".to_owned(),
                            description: "数值越低墨色越厚重".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.2),
                            max: Some(1.0),
                            step: Some(0.05),
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(0.75),
                        },
                    ],
                },
            ],
        }
    }

    fn execute_with_params(
        &self,
        action_id: &str,
        params: &Value,
        host: &mut PluginHost<'_>,
    ) -> Result<String, String> {
        let specs = self
            .manifest()
            .actions
            .into_iter()
            .find(|a| a.id == action_id)
            .map(|a| a.params)
            .unwrap_or_default();
        let resolved = merge_and_clamp_params(&specs, params);

        match action_id {
            "luminance_to_alpha" => {
                let threshold = resolved
                    .get("threshold")
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0) as f32;
                let ink_darkness = resolved
                    .get("ink_darkness")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.25) as f32;
                let preserve_color = resolved
                    .get("preserve_color")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let count = host.transform_active_raster_pixels(
                    "插件: 亮度转化为透明度",
                    |_x, _y, px| {
                        let a = px[3].clamp(0.0, 1.0);
                        if a <= 1e-5 {
                            return [0.0; 4];
                        }
                        let r = (px[0] / a).clamp(0.0, 1.0);
                        let g = (px[1] / a).clamp(0.0, 1.0);
                        let b = (px[2] / a).clamp(0.0, 1.0);
                        let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
                        if threshold < 0.9999 && lum >= threshold {
                            return [0.0; 4];
                        }
                        let denom = threshold.max(1e-4);
                        let ink_alpha = (((threshold - lum) / denom) * a).clamp(0.0, 1.0);
                        if ink_alpha <= 1e-4 {
                            [0.0; 4]
                        } else if preserve_color {
                            [r * ink_alpha, g * ink_alpha, b * ink_alpha, ink_alpha]
                        } else {
                            [
                                r * ink_darkness * ink_alpha,
                                g * ink_darkness * ink_alpha,
                                b * ink_darkness * ink_alpha,
                                ink_alpha,
                            ]
                        }
                    },
                )?;
                Ok(format!("已执行「亮度转化为透明度」({count} px，可撤回)"))
            }
            "auto_contrast_ink" => {
                let alpha_gain = resolved
                    .get("alpha_gain")
                    .and_then(Value::as_f64)
                    .unwrap_or(1.35) as f32;
                let darken = resolved
                    .get("darken")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.75) as f32;
                let count = host.transform_active_raster_pixels(
                    "插件: 线稿加深强化",
                    |_x, _y, px| {
                        let a = px[3].clamp(0.0, 1.0);
                        if a <= 1e-5 {
                            return [0.0; 4];
                        }
                        let next_a = (a * alpha_gain).clamp(0.0, 1.0);
                        let r = (px[0] / a * darken).clamp(0.0, 1.0);
                        let g = (px[1] / a * darken).clamp(0.0, 1.0);
                        let b = (px[2] / a * darken).clamp(0.0, 1.0);
                        [r * next_a, g * next_a, b * next_a, next_a]
                    },
                )?;
                Ok(format!("已执行「线稿加深强化」({count} px)"))
            }
            other => Err(format!("未知插件动作: {other}")),
        }
    }

    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String> {
        self.execute_with_params(action_id, &Value::Object(Default::default()), host)
    }
}

struct SaierStudioPackPlugin;

impl StudioPlugin for SaierStudioPackPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "saier_studio_pack".to_owned(),
            name: "水彩纸纹与画室皮肤包".to_owned(),
            version: "1.1.0".to_owned(),
            author: "Saier Built-in".to_owned(),
            description: "扩展冷压水彩纸/木炭笔刷纹理预设与「暖色画室」主题皮肤".to_owned(),
            capabilities: vec![PluginCapability::BrushPack, PluginCapability::ThemePack],
            actions: vec![
                PluginActionSpec {
                    id: "preset_cold_press_watercolor".to_owned(),
                    label: "冷压水彩纸预设".to_owned(),
                    description: "切换水彩笔 + 冷压水彩纸纹 (55%)".to_owned(),
                    category: Some("brush".to_owned()),
                    params: Vec::new(),
                },
                PluginActionSpec {
                    id: "preset_charcoal_sketch".to_owned(),
                    label: "木炭粗粒素描预设".to_owned(),
                    description: "切换铅笔 + 木炭粗粒纸纹 (72%)".to_owned(),
                    category: Some("brush".to_owned()),
                    params: Vec::new(),
                },
            ],
        }
    }

    fn on_register(&self, themes: &mut ThemeRegistry) {
        themes.register(ThemeSpec {
            id: "saier_atelier_warm".to_owned(),
            name: "暖色画室 (扩展皮肤)".to_owned(),
            is_dark: false,
            panel_bg: [0xf4, 0xee, 0xe3, 255],
            toolbar_bg: [0xeb, 0xe3, 0xd5, 255],
            control_bg: [0xff, 0xfd, 0xf9, 255],
            control_hover: [0xf3, 0xec, 0xe0, 255],
            border: [72, 54, 34, 38],
            text_primary: [0x2d, 0x24, 0x1c, 255],
            text_muted: [0x75, 0x67, 0x58, 255],
            accent: [0xd9, 0x6b, 0x38, 255],
            accent_fill: [0xd9, 0x6b, 0x38, 42],
            canvas_backdrop: [0xd5, 0xcc, 0xbd, 255],
            shadow_color: [45, 32, 18, 42],
            panel_radius: 10,
            control_radius: 6,
            shadow_blur: 16,
        });
    }

    fn theme_ids(&self) -> Vec<String> {
        vec!["saier_atelier_warm".to_owned()]
    }

    fn brush_count(&self) -> usize {
        2
    }

    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String> {
        match action_id {
            "preset_cold_press_watercolor" => {
                host.apply_brush_pack_preset(
                    "watercolor",
                    BrushTextureKind::WatercolorColdPress,
                    0.55,
                    Some(0.42),
                    Some(0.82),
                );
                Ok("已激活「冷压水彩纸」笔刷预设".to_owned())
            }
            "preset_charcoal_sketch" => {
                host.apply_brush_pack_preset(
                    "pencil",
                    BrushTextureKind::CharcoalGrain,
                    0.72,
                    None,
                    None,
                );
                Ok("已激活「木炭粗粒素描」笔刷预设".to_owned())
            }
            other => Err(format!("未知插件动作: {other}")),
        }
    }
}

struct SaierWorkflowMacrosPlugin;

impl StudioPlugin for SaierWorkflowMacrosPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "saier_workflow_macros".to_owned(),
            name: "插画工作流宏与后处理".to_owned(),
            version: "1.0.0".to_owned(),
            author: "Saier Built-in".to_owned(),
            description: "提供一键线稿/底色/阴影三层起稿宏、电影质感后处理与漫画网点滤镜".to_owned(),
            capabilities: vec![PluginCapability::CommandMacro, PluginCapability::RasterFilter],
            actions: vec![
                PluginActionSpec {
                    id: "setup_lineart_color_stack".to_owned(),
                    label: "一键线稿+底色+阴影层组".to_owned(),
                    description: "在单步撤销内创建「底色」「剪贴阴影(正片叠底)」「线稿(正片叠底)」三层并切至底色层".to_owned(),
                    category: Some("macro".to_owned()),
                    params: vec![PluginParamSpec {
                        id: "shadow_opacity".to_owned(),
                        label: "阴影层不透明度".to_owned(),
                        description: "默认剪贴阴影层初始不透明度".to_owned(),
                        kind: PluginParamKind::Number,
                        min: Some(0.1),
                        max: Some(1.0),
                        step: Some(0.05),
                        unit: None,
                        options: Vec::new(),
                        default_value: json!(0.55),
                    }],
                },
                PluginActionSpec {
                    id: "cinematic_finishing".to_owned(),
                    label: "电影感色差与胶片颗粒".to_owned(),
                    description: "组合色散、细颗粒与轻对比度收尾（单步撤销）".to_owned(),
                    category: Some("filter".to_owned()),
                    params: vec![
                        PluginParamSpec {
                            id: "shift_px".to_owned(),
                            label: "色散偏移".to_owned(),
                            description: "边缘 RGB 通道径向偏移像素".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.0),
                            max: Some(10.0),
                            step: Some(0.5),
                            unit: Some("px".to_owned()),
                            options: Vec::new(),
                            default_value: json!(1.5),
                        },
                        PluginParamSpec {
                            id: "grain_amount".to_owned(),
                            label: "颗粒强度".to_owned(),
                            description: "胶片噪点强度".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.0),
                            max: Some(0.6),
                            step: Some(0.02),
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(0.08),
                        },
                        PluginParamSpec {
                            id: "contrast".to_owned(),
                            label: "对比度".to_owned(),
                            description: "成稿反差微调".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(-0.4),
                            max: Some(0.6),
                            step: Some(0.02),
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(0.06),
                        },
                    ],
                },
                PluginActionSpec {
                    id: "manga_screentone".to_owned(),
                    label: "漫画网点化".to_owned(),
                    description: "将当前栅格图层转换为经典斜角半调网点".to_owned(),
                    category: Some("filter".to_owned()),
                    params: vec![
                        PluginParamSpec {
                            id: "cell_size".to_owned(),
                            label: "网点间距".to_owned(),
                            description: "网点单元格直径（像素）".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(3.0),
                            max: Some(32.0),
                            step: Some(1.0),
                            unit: Some("px".to_owned()),
                            options: Vec::new(),
                            default_value: json!(8.0),
                        },
                        PluginParamSpec {
                            id: "angle_deg".to_owned(),
                            label: "网角".to_owned(),
                            description: "网点阵列旋转角度".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.0),
                            max: Some(90.0),
                            step: Some(5.0),
                            unit: Some("°".to_owned()),
                            options: Vec::new(),
                            default_value: json!(45.0),
                        },
                        PluginParamSpec {
                            id: "contrast".to_owned(),
                            label: "网点对比度".to_owned(),
                            description: "调整黑点大小反差".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.4),
                            max: Some(2.5),
                            step: Some(0.1),
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(1.15),
                        },
                    ],
                },
            ],
        }
    }

    fn execute_with_params(
        &self,
        action_id: &str,
        params: &Value,
        host: &mut PluginHost<'_>,
    ) -> Result<String, String> {
        let specs = self
            .manifest()
            .actions
            .into_iter()
            .find(|a| a.id == action_id)
            .map(|a| a.params)
            .unwrap_or_default();
        let resolved = merge_and_clamp_params(&specs, params);

        match action_id {
            "setup_lineart_color_stack" => {
                let shadow_opacity = resolved
                    .get("shadow_opacity")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.55) as f32;
                host.execute_command_macro(
                    "宏: 建立线稿/底色/阴影层组",
                    &[
                        ResolvedMacroStep::CreateRasterLayer {
                            name: "底色 (Base Color)".to_owned(),
                            blend_mode: BlendMode::Normal,
                            opacity: 1.0,
                            clipping_mask: false,
                            lock_alpha: false,
                            visible: true,
                            above_active: true,
                        },
                        ResolvedMacroStep::CreateRasterLayer {
                            name: "阴影 (Shadow)".to_owned(),
                            blend_mode: BlendMode::Multiply,
                            opacity: shadow_opacity,
                            clipping_mask: true,
                            lock_alpha: false,
                            visible: true,
                            above_active: true,
                        },
                        ResolvedMacroStep::CreateRasterLayer {
                            name: "线稿 (Lineart)".to_owned(),
                            blend_mode: BlendMode::Multiply,
                            opacity: 1.0,
                            clipping_mask: false,
                            lock_alpha: false,
                            visible: true,
                            above_active: true,
                        },
                        ResolvedMacroStep::SelectTool("pen".to_owned()),
                    ],
                )
            }
            "cinematic_finishing" => {
                let shift_px = resolved
                    .get("shift_px")
                    .and_then(Value::as_f64)
                    .unwrap_or(1.5) as f32;
                let grain_amount = resolved
                    .get("grain_amount")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.08) as f32;
                let contrast = resolved
                    .get("contrast")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.06) as f32;
                let mut steps = Vec::new();
                if shift_px.abs() > 0.01 {
                    steps.push(ResolvedFilterStep::ChromaticAberration {
                        shift_px,
                        radial: true,
                    });
                }
                if grain_amount > 0.001 {
                    steps.push(ResolvedFilterStep::FilmGrain {
                        amount: grain_amount,
                        monochrome: true,
                        seed: 2026,
                    });
                }
                if contrast.abs() > 0.001 {
                    steps.push(ResolvedFilterStep::BrightnessContrast {
                        brightness: 0.0,
                        contrast,
                    });
                }
                let tiles = host.apply_filter_pipeline("插件: 电影感色差与胶片颗粒", &steps)?;
                Ok(format!(
                    "已执行「电影感色差与胶片颗粒」（{tiles} 个瓦片，可撤回）"
                ))
            }
            "manga_screentone" => {
                let cell_size = resolved
                    .get("cell_size")
                    .and_then(Value::as_f64)
                    .unwrap_or(8.0) as f32;
                let angle_deg = resolved
                    .get("angle_deg")
                    .and_then(Value::as_f64)
                    .unwrap_or(45.0) as f32;
                let contrast = resolved
                    .get("contrast")
                    .and_then(Value::as_f64)
                    .unwrap_or(1.15) as f32;
                let tiles = host.apply_filter_pipeline(
                    "插件: 漫画网点化",
                    &[ResolvedFilterStep::HalftoneDots {
                        cell_size,
                        contrast,
                        angle_deg,
                    }],
                )?;
                Ok(format!("已执行「漫画网点化」（{tiles} 个瓦片，可撤回）"))
            }
            other => Err(format!("未知插件动作: {other}")),
        }
    }

    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String> {
        self.execute_with_params(action_id, &Value::Object(Default::default()), host)
    }
}

struct SaierPrintMockupPlugin;

impl StudioPlugin for SaierPrintMockupPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "saier_print_mockup".to_owned(),
            name: "3D 印刷样机与烫金预览 (Blender)".to_owned(),
            version: "1.0.0".to_owned(),
            author: "Saier Built-in".to_owned(),
            description: "通过本地 Blender 后台渲染对折纸页、双面小卡与亚克力立牌 3D 样机（支持烫金/烫银/镭射与局部 UV，零主包体积膨胀）".to_owned(),
            capabilities: vec![PluginCapability::CommandMacro],
            actions: vec![
                PluginActionSpec {
                    id: "setup_print_mockup_stack".to_owned(),
                    label: "一键建立正反面+烫金层组".to_owned(),
                    description: "在单步撤销内创建「正面画面」「背面画面(默认隐藏)」「烫金工艺」「局部UV亮膜」四个标准样机图层".to_owned(),
                    category: Some("macro".to_owned()),
                    params: vec![
                        PluginParamSpec {
                            id: "template".to_owned(),
                            label: "样机模板".to_owned(),
                            description: "目标 3D 实物样机类型".to_owned(),
                            kind: PluginParamKind::Enum,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: vec![
                                PluginEnumOption {
                                    value: "folded_card".to_owned(),
                                    label: "双面对折折页".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "double_sided_card".to_owned(),
                                    label: "双面明信片/小卡".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "acrylic_stand".to_owned(),
                                    label: "亚克力立牌".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "round_badge".to_owned(),
                                    label: "圆形吧唧（马口铁）".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "heart_badge".to_owned(),
                                    label: "心形吧唧".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "book_cover".to_owned(),
                                    label: "同人本 / 书脊封面".to_owned(),
                                },
                            ],
                            default_value: json!("folded_card"),
                        },
                        PluginParamSpec {
                            id: "foil_finish".to_owned(),
                            label: "默认烫金工艺".to_owned(),
                            description: "预期的金属箔工艺参考".to_owned(),
                            kind: PluginParamKind::Enum,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: vec![
                                PluginEnumOption {
                                    value: "gold".to_owned(),
                                    label: "烫金 (Gold)".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "silver".to_owned(),
                                    label: "烫银 (Silver)".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "rose_gold".to_owned(),
                                    label: "玫瑰金 (Rose Gold)".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "holographic".to_owned(),
                                    label: "镭射幻彩 (Holographic)".to_owned(),
                                },
                            ],
                            default_value: json!("gold"),
                        },
                    ],
                },
                PluginActionSpec {
                    id: "render_blender_mockup".to_owned(),
                    label: "Blender 渲染 3D 样机".to_owned(),
                    description: "导出当前画布正反面与烫金/UV 遮罩，调用本地 Blender 后台渲染静帧、旋转 MP4、USDZ 3D 或打开 .blend".to_owned(),
                    category: Some("render".to_owned()),
                    params: vec![
                        PluginParamSpec {
                            id: "template".to_owned(),
                            label: "样机模板".to_owned(),
                            description: "选择 3D 实物样机几何体".to_owned(),
                            kind: PluginParamKind::Enum,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: vec![
                                PluginEnumOption {
                                    value: "folded_card".to_owned(),
                                    label: "双面对折折页".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "double_sided_card".to_owned(),
                                    label: "双面明信片/小卡".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "acrylic_stand".to_owned(),
                                    label: "亚克力立牌".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "round_badge".to_owned(),
                                    label: "圆形吧唧（马口铁）".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "heart_badge".to_owned(),
                                    label: "心形吧唧".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "book_cover".to_owned(),
                                    label: "同人本 / 书脊封面".to_owned(),
                                },
                            ],
                            default_value: json!("folded_card"),
                        },
                        PluginParamSpec {
                            id: "output_mode".to_owned(),
                            label: "输出形式".to_owned(),
                            description: "旋转展示视频、高清静帧预览、Quick Look USDZ 或在 Blender 中编辑".to_owned(),
                            kind: PluginParamKind::Enum,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: vec![
                                PluginEnumOption {
                                    value: "turntable_mp4".to_owned(),
                                    label: "翻面旋转展示视频 (.mp4)".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "preview_png".to_owned(),
                                    label: "高清静帧预览 (.png)".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "usdz_3d".to_owned(),
                                    label: "交互 3D 模型 (.usdz)".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "open_blender".to_owned(),
                                    label: "生成并在 Blender 中打开 (.blend)".to_owned(),
                                },
                            ],
                            default_value: json!("turntable_mp4"),
                        },
                        PluginParamSpec {
                            id: "foil_finish".to_owned(),
                            label: "金属烫印工艺".to_owned(),
                            description: "驱动烫金工艺层 Alpha 区域的 PBR 金属材质".to_owned(),
                            kind: PluginParamKind::Enum,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: vec![
                                PluginEnumOption {
                                    value: "gold".to_owned(),
                                    label: "烫金 (Gold)".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "silver".to_owned(),
                                    label: "烫银 (Silver)".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "rose_gold".to_owned(),
                                    label: "玫瑰金 (Rose Gold)".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "holographic".to_owned(),
                                    label: "镭射幻彩 (Holographic)".to_owned(),
                                },
                            ],
                            default_value: json!("gold"),
                        },
                        PluginParamSpec {
                            id: "foil_side".to_owned(),
                            label: "通用烫金层归属面".to_owned(),
                            description: "当烫金层未显式命名为正面/背面时应用的表面".to_owned(),
                            kind: PluginParamKind::Enum,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: vec![
                                PluginEnumOption {
                                    value: "auto".to_owned(),
                                    label: "自动识别".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "front".to_owned(),
                                    label: "仅正面".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "back".to_owned(),
                                    label: "仅背面".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "both".to_owned(),
                                    label: "正反双面".to_owned(),
                                },
                            ],
                            default_value: json!("auto"),
                        },
                        PluginParamSpec {
                            id: "paper_stock".to_owned(),
                            label: "纸张材质".to_owned(),
                            description: "影响底纸粗糙度、颗粒凹凸与清漆反光".to_owned(),
                            kind: PluginParamKind::Enum,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: vec![
                                PluginEnumOption {
                                    value: "matte_art".to_owned(),
                                    label: "哑粉艺术纸".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "textured_cotton".to_owned(),
                                    label: "棉纹特种纸".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "glossy_coated".to_owned(),
                                    label: "光面铜版纸".to_owned(),
                                },
                            ],
                            default_value: json!("matte_art"),
                        },
                        PluginParamSpec {
                            id: "fold_angle_deg".to_owned(),
                            label: "折页角度".to_owned(),
                            description: "仅对双面对折折页生效（0° 为平铺）".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.0),
                            max: Some(120.0),
                            step: Some(2.0),
                            unit: Some("°".to_owned()),
                            options: Vec::new(),
                            default_value: json!(24.0),
                        },
                        PluginParamSpec {
                            id: "resolution".to_owned(),
                            label: "输出长边分辨率".to_owned(),
                            description: "渲染图像/视频长边像素（越高耗时越长）".to_owned(),
                            kind: PluginParamKind::Int,
                            min: Some(480.0),
                            max: Some(1920.0),
                            step: Some(120.0),
                            unit: Some("px".to_owned()),
                            options: Vec::new(),
                            default_value: json!(960),
                        },
                        PluginParamSpec {
                            id: "duration_sec".to_owned(),
                            label: "视频时长".to_owned(),
                            description: "旋转展示 MP4 时长（秒）".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(2.0),
                            max: Some(12.0),
                            step: Some(0.5),
                            unit: Some("s".to_owned()),
                            options: Vec::new(),
                            default_value: json!(7.0),
                        },
                        PluginParamSpec {
                            id: "auto_install_blender".to_owned(),
                            label: "缺少 Blender 时自动下载安装 LTS".to_owned(),
                            description: "开启后若本地未检测到 Blender，将自动按需下载独立版 LTS 并继续渲染".to_owned(),
                            kind: PluginParamKind::Bool,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(true),
                        },
                    ],
                },
                PluginActionSpec {
                    id: "install_blender_lts".to_owned(),
                    label: "一键下载安装 Blender LTS".to_owned(),
                    description: "按需下载独立版 Blender LTS 到应用目录（无需管理员权限），并自动安装 Saier 桥接扩展".to_owned(),
                    category: Some("setup".to_owned()),
                    params: Vec::new(),
                },
                PluginActionSpec {
                    id: "open_blender_bridge".to_owned(),
                    label: "启动 Blender 实时联动".to_owned(),
                    description: "拉起本地 Blender 并自动连接当前 Saier 画布桥接服务".to_owned(),
                    category: Some("bridge".to_owned()),
                    params: Vec::new(),
                },
            ],
        }
    }

    fn execute_with_params(
        &self,
        action_id: &str,
        params: &Value,
        host: &mut PluginHost<'_>,
    ) -> Result<String, String> {
        let specs = self
            .manifest()
            .actions
            .into_iter()
            .find(|a| a.id == action_id)
            .map(|a| a.params)
            .unwrap_or_default();
        let resolved = merge_and_clamp_params(&specs, params);

        match action_id {
            "setup_print_mockup_stack" => host.execute_command_macro(
                "宏: 建立印刷样机正反面与工艺层组",
                &[
                    ResolvedMacroStep::CreateRasterLayer {
                        name: "正面画面 (Mockup Front)".to_owned(),
                        blend_mode: BlendMode::Normal,
                        opacity: 1.0,
                        clipping_mask: false,
                        lock_alpha: false,
                        visible: true,
                        above_active: true,
                    },
                    ResolvedMacroStep::CreateRasterLayer {
                        name: "背面画面 (Mockup Back)".to_owned(),
                        blend_mode: BlendMode::Normal,
                        opacity: 1.0,
                        clipping_mask: false,
                        lock_alpha: false,
                        visible: false,
                        above_active: true,
                    },
                    ResolvedMacroStep::CreateRasterLayer {
                        name: "烫金工艺 (Foil Mask)".to_owned(),
                        blend_mode: BlendMode::Normal,
                        opacity: 1.0,
                        clipping_mask: false,
                        lock_alpha: false,
                        visible: true,
                        above_active: true,
                    },
                    ResolvedMacroStep::CreateRasterLayer {
                        name: "局部UV亮膜 (Spot UV Mask)".to_owned(),
                        blend_mode: BlendMode::Normal,
                        opacity: 1.0,
                        clipping_mask: false,
                        lock_alpha: false,
                        visible: true,
                        above_active: true,
                    },
                    ResolvedMacroStep::SelectTool("pen".to_owned()),
                ],
            ),
            "render_blender_mockup" => {
                let template = BlenderMockupTemplate::from_wire(
                    resolved
                        .get("template")
                        .and_then(Value::as_str)
                        .unwrap_or("folded_card"),
                );
                let output_mode = BlenderMockupOutputMode::from_wire(
                    resolved
                        .get("output_mode")
                        .and_then(Value::as_str)
                        .unwrap_or("turntable_mp4"),
                );
                let foil_finish = BlenderMockupFoilFinish::from_wire(
                    resolved
                        .get("foil_finish")
                        .and_then(Value::as_str)
                        .unwrap_or("gold"),
                );
                let foil_side = BlenderMockupFoilSide::from_wire(
                    resolved
                        .get("foil_side")
                        .and_then(Value::as_str)
                        .unwrap_or("auto"),
                );
                let paper_stock = BlenderMockupPaperStock::from_wire(
                    resolved
                        .get("paper_stock")
                        .and_then(Value::as_str)
                        .unwrap_or("matte_art"),
                );
                let fold_angle_deg = resolved
                    .get("fold_angle_deg")
                    .and_then(Value::as_f64)
                    .unwrap_or(24.0)
                    .clamp(0.0, 120.0) as f32;
                let resolution_long_edge = resolved
                    .get("resolution")
                    .and_then(Value::as_i64)
                    .unwrap_or(960)
                    .clamp(480, 1920) as u32;
                let duration_sec = resolved
                    .get("duration_sec")
                    .and_then(Value::as_f64)
                    .unwrap_or(7.0)
                    .clamp(2.0, 12.0) as f32;
                let auto_install_blender = resolved
                    .get("auto_install_blender")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);

                host.stage_effect(PluginControllerEffect::RenderBlenderMockup(Box::new(
                    BlenderMockupRenderRequest {
                        template,
                        output_mode,
                        foil_finish,
                        foil_side,
                        paper_stock,
                        fold_angle_deg,
                        resolution_long_edge,
                        duration_sec,
                        auto_install_blender,
                    },
                )));
                Ok("已提交 Blender 3D 样机渲染任务…".to_owned())
            }
            "install_blender_lts" => {
                host.stage_effect(PluginControllerEffect::InstallBlenderOnDemand);
                Ok("正在检查并按需安装 Blender LTS…".to_owned())
            }
            "open_blender_bridge" => {
                host.stage_effect(PluginControllerEffect::LaunchBlenderBridge);
                Ok("正在启动 Blender 实时联动…".to_owned())
            }
            other => Err(format!("未知插件动作: {other}")),
        }
    }

    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String> {
        self.execute_with_params(action_id, &Value::Object(Default::default()), host)
    }
}

struct SaierWatermarkPlugin;

impl StudioPlugin for SaierWatermarkPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "saier_watermark".to_owned(),
            name: "一键水印与隐式盲水印".to_owned(),
            version: "1.0.0".to_owned(),
            author: "Saier Built-in".to_owned(),
            description: "一键生成可撤销的可见文字水印图层（支持四角、居中、斜向平铺），以及跨平台互通的 SWM1 隐式盲水印写入与检测".to_owned(),
            capabilities: vec![PluginCapability::CommandMacro, PluginCapability::RasterFilter],
            actions: vec![
                PluginActionSpec {
                    id: "quick_visible_watermark".to_owned(),
                    label: "一键添加可见水印".to_owned(),
                    description: "在画布顶层新建独立可撤销水印图层（不破坏原画）".to_owned(),
                    category: Some("watermark".to_owned()),
                    params: vec![
                        PluginParamSpec {
                            id: "text".to_owned(),
                            label: "水印文字".to_owned(),
                            description: "显示在作品上的署名或版权文字".to_owned(),
                            kind: PluginParamKind::Text,
                            min: Some(1.0),
                            max: Some(80.0),
                            step: None,
                            unit: None,
                            options: Vec::new(),
                            default_value: json!("© Saier"),
                        },
                        PluginParamSpec {
                            id: "layout".to_owned(),
                            label: "排布方式".to_owned(),
                            description: "选择角落、居中或满幅斜向平铺".to_owned(),
                            kind: PluginParamKind::Enum,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: vec![
                                PluginEnumOption {
                                    value: "bottom_right".to_owned(),
                                    label: "右下角".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "bottom_left".to_owned(),
                                    label: "左下角".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "top_right".to_owned(),
                                    label: "右上角".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "top_left".to_owned(),
                                    label: "左上角".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "center".to_owned(),
                                    label: "居中".to_owned(),
                                },
                                PluginEnumOption {
                                    value: "diagonal_tile".to_owned(),
                                    label: "斜向平铺".to_owned(),
                                },
                            ],
                            default_value: json!("bottom_right"),
                        },
                        PluginParamSpec {
                            id: "font_size".to_owned(),
                            label: "字号".to_owned(),
                            description: "水印文字像素大小".to_owned(),
                            kind: PluginParamKind::Int,
                            min: Some(12.0),
                            max: Some(180.0),
                            step: Some(2.0),
                            unit: Some("px".to_owned()),
                            options: Vec::new(),
                            default_value: json!(36),
                        },
                        PluginParamSpec {
                            id: "opacity".to_owned(),
                            label: "不透明度".to_owned(),
                            description: "水印图层整体透明度".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.05),
                            max: Some(1.0),
                            step: Some(0.05),
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(0.45),
                        },
                        PluginParamSpec {
                            id: "color".to_owned(),
                            label: "文字颜色".to_owned(),
                            description: "水印文字前景色".to_owned(),
                            kind: PluginParamKind::Color,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: Vec::new(),
                            default_value: json!([1.0, 1.0, 1.0, 1.0]),
                        },
                        PluginParamSpec {
                            id: "outline".to_owned(),
                            label: "对比描边".to_owned(),
                            description: "自动添加明暗反差描边，提高复杂背景可读性".to_owned(),
                            kind: PluginParamKind::Bool,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(true),
                        },
                        PluginParamSpec {
                            id: "angle_deg".to_owned(),
                            label: "平铺角度".to_owned(),
                            description: "仅对斜向平铺模式生效".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(-60.0),
                            max: Some(60.0),
                            step: Some(5.0),
                            unit: Some("°".to_owned()),
                            options: Vec::new(),
                            default_value: json!(-25.0),
                        },
                    ],
                },
                PluginActionSpec {
                    id: "embed_invisible_watermark".to_owned(),
                    label: "嵌入隐式水印 (SWM1)".to_owned(),
                    description: "将不可见版权标识写入 8×8 中频 DCT 系数（与 Web 端互通检测，导出 PNG 可保留）".to_owned(),
                    category: Some("watermark".to_owned()),
                    params: vec![
                        PluginParamSpec {
                            id: "payload".to_owned(),
                            label: "隐式内容".to_owned(),
                            description: "最多 55 字节 UTF-8（中文约 18 字）".to_owned(),
                            kind: PluginParamKind::Text,
                            min: Some(1.0),
                            max: Some(120.0),
                            step: None,
                            unit: None,
                            options: Vec::new(),
                            default_value: json!("@saier"),
                        },
                        PluginParamSpec {
                            id: "secret_key".to_owned(),
                            label: "可选密钥".to_owned(),
                            description: "留空使用公共掩码；填写后检测时须输入相同密钥（最多 64 字节）".to_owned(),
                            kind: PluginParamKind::Text,
                            min: Some(0.0),
                            max: Some(128.0),
                            step: None,
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(""),
                        },
                        PluginParamSpec {
                            id: "strength".to_owned(),
                            label: "嵌入强度".to_owned(),
                            description: "越高越抗噪/抗裁切，建议 0.4–0.6".to_owned(),
                            kind: PluginParamKind::Number,
                            min: Some(0.15),
                            max: Some(1.0),
                            step: Some(0.05),
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(0.50),
                        },
                        PluginParamSpec {
                            id: "create_stamped_layer".to_owned(),
                            label: "新建盖印图层".to_owned(),
                            description: "开启后不修改原图层，而是在顶层创建含隐式水印的合成图层".to_owned(),
                            kind: PluginParamKind::Bool,
                            min: None,
                            max: None,
                            step: None,
                            unit: None,
                            options: Vec::new(),
                            default_value: json!(true),
                        },
                    ],
                },
                PluginActionSpec {
                    id: "extract_invisible_watermark".to_owned(),
                    label: "检测 / 提取隐式水印".to_owned(),
                    description: "对当前合成画布执行 SWM1 盲检测（支持 8px 对齐裁切）".to_owned(),
                    category: Some("watermark".to_owned()),
                    params: vec![PluginParamSpec {
                        id: "secret_key".to_owned(),
                        label: "密钥".to_owned(),
                        description: "与写入时保持一致；未加密请留空（最多 64 字节）".to_owned(),
                        kind: PluginParamKind::Text,
                        min: Some(0.0),
                        max: Some(128.0),
                        step: None,
                        unit: None,
                        options: Vec::new(),
                        default_value: json!(""),
                    }],
                },
            ],
        }
    }

    fn execute_with_params(
        &self,
        action_id: &str,
        params: &Value,
        host: &mut PluginHost<'_>,
    ) -> Result<String, String> {
        let specs = self
            .manifest()
            .actions
            .into_iter()
            .find(|a| a.id == action_id)
            .map(|a| a.params)
            .unwrap_or_default();
        let resolved = merge_and_clamp_params(&specs, params);

        match action_id {
            "quick_visible_watermark" => {
                let text = resolved
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("© Saier")
                    .to_owned();
                let layout = WatermarkLayout::from_wire(
                    resolved
                        .get("layout")
                        .and_then(Value::as_str)
                        .unwrap_or("bottom_right"),
                );
                let font_size = resolved
                    .get("font_size")
                    .and_then(Value::as_i64)
                    .unwrap_or(36) as f32;
                let opacity = resolved
                    .get("opacity")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.45)
                    .clamp(0.05, 1.0) as f32;
                let color_srgb = resolved
                    .get("color")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        [
                            arr.first().and_then(Value::as_f64).unwrap_or(1.0) as f32,
                            arr.get(1).and_then(Value::as_f64).unwrap_or(1.0) as f32,
                            arr.get(2).and_then(Value::as_f64).unwrap_or(1.0) as f32,
                            arr.get(3).and_then(Value::as_f64).unwrap_or(1.0) as f32,
                        ]
                    })
                    .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                let outline = resolved
                    .get("outline")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let angle_deg = resolved
                    .get("angle_deg")
                    .and_then(Value::as_f64)
                    .unwrap_or(-25.0) as f32;

                let (w, h) = host.canvas_size()?;
                let opts = VisibleWatermarkOptions {
                    text: text.clone(),
                    layout,
                    font_size,
                    opacity,
                    color_srgb,
                    outline,
                    angle_deg,
                };
                let tiles = render_visible_watermark_tiles(w, h, &opts)?;
                let label: String = text.trim().chars().take(24).collect();
                let count = host.create_populated_raster_layer(
                    "插件: 一键添加可见水印",
                    format!("水印 · {label}"),
                    BlendMode::Normal,
                    opacity,
                    tiles,
                    true,
                )?;
                let msg_zh =
                    format!("已添加可见水印图层「水印 · {label}」（{count} 个瓦片，可撤销）");
                let msg_en = format!(
                    "Added visible watermark layer \"Watermark · {label}\" ({count} tile(s), undoable)"
                );
                host.stage_effect(PluginControllerEffect::SetStatusMessage {
                    zh: msg_zh.clone(),
                    en: msg_en,
                });
                Ok(msg_zh)
            }
            "embed_invisible_watermark" => {
                let payload = resolved
                    .get("payload")
                    .and_then(Value::as_str)
                    .unwrap_or("@saier")
                    .to_owned();
                let key = resolved
                    .get("secret_key")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let strength = resolved
                    .get("strength")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.50);
                let create_stamped = resolved
                    .get("create_stamped_layer")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);

                if create_stamped {
                    let (w, h, orig_rgba) = host.composite_canvas_rgba()?;
                    let mut working = orig_rgba.clone();
                    // Force SWM1 to skip any pixel that is not fully opaque so SrcOver preserves original alpha.
                    for px in working.as_chunks_mut::<4>().0 {
                        if px[3] < 255 {
                            px[3] = 0;
                        }
                    }
                    let stats = embed_invisible_watermark_rgba(
                        &mut working,
                        w,
                        h,
                        &payload,
                        &key,
                        strength,
                    )?;
                    // Verify blind extraction on the true intended composite (including untouched alpha>=240 pixels).
                    let mut final_rgba = orig_rgba.clone();
                    for i in (0..orig_rgba.len()).step_by(4) {
                        if orig_rgba[i + 3] == 255 {
                            final_rgba[i] = working[i];
                            final_rgba[i + 1] = working[i + 1];
                            final_rgba[i + 2] = working[i + 2];
                        }
                    }
                    match extract_invisible_watermark_rgba(&final_rgba, w, h, &key) {
                        Some(det) if det.payload == payload => {}
                        _ => {
                            return Err(
                                "半透明区域导致合成后隐式水印校验未通过，请提高强度或减少高对比半透明区域"
                                    .to_owned(),
                            );
                        }
                    }
                    let tiles = srgb_rgba8_diff_opaque_to_tiles(&orig_rgba, &working, w, h);
                    if tiles.is_empty() {
                        let msg_zh = format!(
                            "当前画布已包含相同隐式水印 (SWM1)：{payload}，无需重复创建图层"
                        );
                        let msg_en = format!(
                            "Canvas already contains matching SWM1 watermark: {payload} (no duplicate layer created)"
                        );
                        host.stage_effect(PluginControllerEffect::SetStatusMessage {
                            zh: msg_zh.clone(),
                            en: msg_en,
                        });
                        return Ok(msg_zh);
                    }
                    host.create_populated_raster_layer(
                        "插件: 嵌入隐式水印 (SWM1)",
                        "隐式水印 (SWM1)".to_owned(),
                        BlendMode::Normal,
                        1.0,
                        tiles,
                        true,
                    )?;
                    let msg_zh = format!(
                        "已创建「隐式水印 (SWM1)」盖印层：{payload}（{} 份冗余，强度 {:.2}，可导出 PNG）",
                        stats.redundant_copies, stats.strength
                    );
                    let msg_en = format!(
                        "Created \"SWM1 Watermark\" layer: {payload} ({} copies, strength {:.2})",
                        stats.redundant_copies, stats.strength
                    );
                    host.stage_effect(PluginControllerEffect::SetStatusMessage {
                        zh: msg_zh.clone(),
                        en: msg_en,
                    });
                    Ok(msg_zh)
                } else {
                    let stats = host.embed_invisible_watermark_on_active_layer(
                        "插件: 嵌入隐式水印 (SWM1)",
                        &payload,
                        &key,
                        strength,
                    )?;
                    let msg_zh = format!(
                        "已将隐式水印写入当前图层：{payload}（{} 份冗余，强度 {:.2}，可撤销）",
                        stats.redundant_copies, stats.strength
                    );
                    let msg_en = format!(
                        "Embedded SWM1 watermark into active layer: {payload} ({} copies, strength {:.2})",
                        stats.redundant_copies, stats.strength
                    );
                    host.stage_effect(PluginControllerEffect::SetStatusMessage {
                        zh: msg_zh.clone(),
                        en: msg_en,
                    });
                    Ok(msg_zh)
                }
            }
            "extract_invisible_watermark" => {
                let key = resolved
                    .get("secret_key")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                validate_swm1_key(key)?;
                let (w, h, rgba) = host.composite_canvas_rgba()?;
                let (msg_zh, msg_en) = match extract_invisible_watermark_rgba(&rgba, w, h, key) {
                    Some(det) => (
                        format!(
                            "检测到隐式水印 (SWM1)：「{}」（置信度 {:.0}%，{} 份冗余）",
                            det.payload,
                            det.confidence * 100.0,
                            det.redundant_copies
                        ),
                        format!(
                            "Detected SWM1 watermark: \"{}\" ({:.0}% confidence, {} copies)",
                            det.payload,
                            det.confidence * 100.0,
                            det.redundant_copies
                        ),
                    ),
                    None => (
                        "未检测到匹配的 SWM1 隐式水印（请确认图片已写入且密钥一致）".to_owned(),
                        "No matching SWM1 watermark detected (check artwork and secret key)"
                            .to_owned(),
                    ),
                };
                host.stage_effect(PluginControllerEffect::SetStatusMessage {
                    zh: msg_zh.clone(),
                    en: msg_en,
                });
                Ok(msg_zh)
            }
            other => Err(format!("未知插件动作: {other}")),
        }
    }

    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String> {
        self.execute_with_params(action_id, &Value::Object(Default::default()), host)
    }
}

/// Converts a [`LayerPaperTexture`] spec helper for tests/controllers.
#[must_use]
pub fn make_layer_paper_texture(
    texture: &str,
    scale: f32,
    strength: f32,
) -> Option<LayerPaperTexture> {
    let kind = texture.trim().to_ascii_lowercase();
    if kind.is_empty() || kind == "none" {
        return None;
    }
    Some(LayerPaperTexture {
        kind,
        scale: scale.clamp(0.25, 4.0),
        strength: strength.clamp(0.0, 1.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn make_store_with_white_and_black_pixels() -> (DocumentStore, NodeId) {
        let mut store = DocumentStore::new(256, 256, saier_scene::ColorProfile::default());
        let root_id = store.snapshot("main").unwrap().root_id;
        let layer_id = store.alloc_node_id();
        store
            .commit(
                "main",
                "create layer",
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: layer_id,
                    parent: root_id,
                    index: None,
                    name: "Layer 1".to_owned(),
                    kind: NodeKind::Raster,
                    semantic: SemanticMeta::default(),
                }),
            )
            .unwrap();
        let mut buf = TileBuffer::new_empty();
        // White paper background pixel at (0, 0)
        buf.set_pixel(0, 0, [f32_to_u16(1.0); 4]);
        // Black ink pixel at (1, 0)
        buf.set_pixel(1, 0, [0, 0, 0, f32_to_u16(1.0)]);
        let tid = store.pool_mut().insert(buf);
        store
            .commit(
                "main",
                "seed pixels",
                AuthorKind::Human,
                KernelCommand::PatchRasterTiles {
                    layer_id,
                    deltas: vec![TileDelta {
                        coord: TileCoord::from_pixel(0, 0),
                        before: None,
                        after: tid,
                    }],
                    source_meta: None,
                },
            )
            .unwrap();
        (store, layer_id)
    }

    fn build_test_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut buf = Vec::new();
        let mut cd = Vec::new();
        for (name, data, deflate) in entries {
            let local_offset = buf.len() as u32;
            let name_bytes = name.as_bytes();
            let (method, comp): (u16, Vec<u8>) = if *deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).unwrap();
                (8, enc.finish().unwrap())
            } else {
                (0, data.to_vec())
            };
            buf.extend_from_slice(b"PK\x03\x04");
            buf.extend_from_slice(&20u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&method.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes());
            buf.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
            buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            buf.extend_from_slice(&0u16.to_le_bytes());
            buf.extend_from_slice(name_bytes);
            buf.extend_from_slice(&comp);

            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&local_offset.to_le_bytes());
            cd.extend_from_slice(name_bytes);
        }
        let cd_offset = buf.len() as u32;
        let cd_size = cd.len() as u32;
        buf.extend_from_slice(&cd);
        buf.extend_from_slice(b"PK\x05\x06");
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        buf.extend_from_slice(&cd_size.to_le_bytes());
        buf.extend_from_slice(&cd_offset.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf
    }

    fn make_1x1_png() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 2, 2);
            enc.set_color(png::ColorType::Grayscale);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&[64, 192, 128, 255]).unwrap();
        }
        out
    }

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "saier-plugin-test-{tag}-{}-{}",
            std::process::id(),
            INSTALL_NONCE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn plugin_raster_transform_rejects_locked_layer() {
        let (mut store, layer_id) = make_store_with_white_and_black_pixels();
        store
            .commit(
                "main",
                "lock layer",
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                    node_id: layer_id,
                    patch: NodePropsPatch {
                        locked: Some(true),
                        ..Default::default()
                    },
                }),
            )
            .unwrap();
        let head_before = store.head_commit_id("main").unwrap();

        let mut registry = PluginRegistry::new();
        let mut themes = ThemeRegistry::default();
        register_builtin_plugins(&mut registry, &mut themes);

        let mut host = PluginHost::new(&mut store, layer_id, None);
        let res = registry.execute("sai2_line_extract", "luminance_to_alpha", &mut host);
        assert!(res.is_err(), "locked layer must reject plugin pixel writes");
        assert!(!host.did_commit_tiles());
        assert_eq!(store.head_commit_id("main").unwrap(), head_before);
    }

    #[test]
    fn plugin_raster_transform_rejects_vector_layer_with_cached_tiles() {
        let mut store = DocumentStore::new(256, 256, saier_scene::ColorProfile::default());
        let root_id = store.snapshot("main").unwrap().root_id;
        let vec_id = store.alloc_node_id();
        store
            .commit(
                "main",
                "create vector layer",
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: vec_id,
                    parent: root_id,
                    index: None,
                    name: "Vector 1".to_owned(),
                    kind: NodeKind::Vector,
                    semantic: SemanticMeta::default(),
                }),
            )
            .unwrap();
        let mut cached = TileBuffer::new_empty();
        cached.set_pixel(0, 0, [f32_to_u16(1.0); 4]);
        let cached_tid = store.pool_mut().insert(cached);
        store
            .commit(
                "main",
                "seed vector cached tile",
                AuthorKind::Human,
                KernelCommand::MutateVectorStrokes {
                    layer_id: vec_id,
                    ops: Vec::new(),
                    tile_deltas: vec![TileDelta {
                        coord: TileCoord::from_pixel(0, 0),
                        before: None,
                        after: cached_tid,
                    }],
                },
            )
            .unwrap();
        let head_before = store.head_commit_id("main").unwrap();

        let mut registry = PluginRegistry::new();
        let mut themes = ThemeRegistry::default();
        register_builtin_plugins(&mut registry, &mut themes);

        let mut host = PluginHost::new(&mut store, vec_id, None);
        let res = registry.execute("sai2_line_extract", "luminance_to_alpha", &mut host);
        assert!(res.is_err(), "vector layer must be rejected upfront");
        assert!(!host.did_commit_tiles());
        assert_eq!(store.head_commit_id("main").unwrap(), head_before);
    }

    #[test]
    fn brush_pack_plugin_stages_preset_request_without_mutating_outgoing_tool() {
        let (mut store, layer_id) = make_store_with_white_and_black_pixels();
        let mut registry = PluginRegistry::new();
        let mut themes = ThemeRegistry::default();
        register_builtin_plugins(&mut registry, &mut themes);

        let mut host = PluginHost::new(&mut store, layer_id, None);
        let res = registry.execute(
            "saier_studio_pack",
            "preset_cold_press_watercolor",
            &mut host,
        );
        assert!(res.is_ok());
        let staged = host.pending_brush_pack().expect("staged preset");
        assert_eq!(staged.tool_id, "watercolor");
        assert_eq!(staged.texture, Some(BrushTextureKind::WatercolorColdPress));
        assert_eq!(staged.strength, Some(0.55));
        assert_eq!(staged.dilution, Some(0.42));
        assert_eq!(staged.persistence, Some(0.82));
    }

    #[test]
    fn luminance_to_alpha_extracts_ink_and_is_undoable() {
        let (mut store, layer_id) = make_store_with_white_and_black_pixels();
        let mut registry = PluginRegistry::new();
        let mut themes = ThemeRegistry::default();
        register_builtin_plugins(&mut registry, &mut themes);

        let mut host = PluginHost::new(&mut store, layer_id, None);
        let res = registry.execute("sai2_line_extract", "luminance_to_alpha", &mut host);
        assert!(res.is_ok(), "expected ok, got {res:?}");
        assert!(host.did_commit_tiles());

        let snap = store.snapshot("main").unwrap();
        let NodeContent::Raster { tiles } = &snap.node(layer_id).unwrap().content else {
            panic!("expected raster layer");
        };
        let tid = tiles.get(&TileCoord::from_pixel(0, 0)).copied().unwrap();
        let buf = store.pool().get(tid).unwrap();
        assert_eq!(buf.get_pixel(0, 0)[3], 0);
        assert_eq!(buf.get_pixel(1, 0)[3], f32_to_u16(1.0));

        let _ = store.undo("main").unwrap();
        let snap_after_undo = store.snapshot("main").unwrap();
        let NodeContent::Raster { tiles } = &snap_after_undo.node(layer_id).unwrap().content else {
            panic!("expected raster layer");
        };
        let tid = tiles.get(&TileCoord::from_pixel(0, 0)).copied().unwrap();
        let buf = store.pool().get(tid).unwrap();
        assert_eq!(buf.get_pixel(0, 0)[3], f32_to_u16(1.0));
    }

    #[test]
    fn saierext_starter_template_installs_runs_filter_and_macro_and_uninstalls() {
        let root = temp_test_dir("lifecycle");
        let plugins_dir = root.join("plugins");
        let starter_path = root.join("starter.saierext");
        write_starter_extension_template(&starter_path).unwrap();

        let (id, installed_dir, sha) =
            install_package_from_path(&plugins_dir, &starter_path).unwrap();
        assert_eq!(id, "community.starter-pack");
        assert!(installed_dir.join("manifest.json").is_file());
        assert_eq!(sha.len(), 64);

        let mut themes = ThemeRegistry::new();
        let mut reg = PluginRegistry::new();
        reg.reload_all(&plugins_dir, &[], &mut themes);
        assert!(themes.select("community_mist_slate"));
        assert!(reg.is_user_installed("community.starter-pack"));

        let (mut store, layer_id) = make_store_with_white_and_black_pixels();
        let head_before = store.head_commit_id("main").unwrap();

        // Parameterized filter pipeline executes cleanly and is undoable in one step.
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            let res = reg.execute_with_params(
                "community.starter-pack",
                "warm_duotone_tint",
                &json!({ "strength": 0.4, "contrast": 0.2 }),
                &mut host,
            );
            assert!(res.is_ok(), "{res:?}");
            assert!(host.did_commit_tiles());
        }
        assert_ne!(store.head_commit_id("main").unwrap(), head_before);
        let _ = store.undo("main").unwrap();
        assert_eq!(store.head_commit_id("main").unwrap(), head_before);

        // Toggle disabled removes theme and falls back cleanly.
        assert_eq!(
            reg.toggle_enabled("community.starter-pack", &mut themes),
            Some(false)
        );
        assert_eq!(themes.active().id, "saier_dark");
        assert_eq!(
            reg.disabled_ids(),
            vec!["community.starter-pack".to_owned()]
        );

        // Re-enable and uninstall cleans directory & themes.
        assert_eq!(
            reg.toggle_enabled("community.starter-pack", &mut themes),
            Some(true)
        );
        assert!(themes.select("community_mist_slate"));
        uninstall_plugin(&plugins_dir, "community.starter-pack").unwrap();
        reg.reload_all(&plugins_dir, &[], &mut themes);
        assert_eq!(themes.active().id, "saier_dark");
        assert!(!reg.is_user_installed("community.starter-pack"));
        assert!(uninstall_plugin(&plugins_dir, "sai2_line_extract").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn saierext_zip_package_with_deflate_and_png_texture_loads_and_rejects_traversal() {
        let root = temp_test_dir("zip");
        let plugins_dir = root.join("plugins");
        let png_bytes = make_1x1_png();
        let manifest = json!({
            "format": SAIER_EXTENSION_FORMAT,
            "schemaVersion": 1,
            "id": "artist.zip-tex",
            "name": "ZIP Texture Pack",
            "version": "1.0.0",
            "author": "Tester",
            "textures": [
                { "id": "grain_a", "name": "Grain A", "path": "textures/grain.png" }
            ]
        });
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let zip_bytes = build_test_zip(&[
            ("manifest.json", &manifest_bytes, true),
            ("textures/grain.png", &png_bytes, false),
        ]);
        let zip_path = root.join("pack.saierext");
        fs::write(&zip_path, &zip_bytes).unwrap();

        let (id, _, _) = install_package_from_path(&plugins_dir, &zip_path).unwrap();
        assert_eq!(id, "artist.zip-tex");
        let mut themes = ThemeRegistry::new();
        let mut reg = PluginRegistry::new();
        reg.reload_all(&plugins_dir, &[], &mut themes);
        assert_eq!(reg.user_textures().len(), 1);
        assert_eq!(reg.user_textures()[0].0, "ext:artist.zip-tex:grain_a");
        assert_eq!(reg.user_textures()[0].1.width, 2);

        // Path traversal must be rejected.
        let bad_zip = build_test_zip(&[
            ("manifest.json", &manifest_bytes, false),
            ("../escape.png", &png_bytes, false),
        ]);
        let bad_path = root.join("evil.saierext");
        fs::write(&bad_path, &bad_zip).unwrap();
        assert!(install_package_from_path(&plugins_dir, &bad_path).is_err());

        // Built-in ID collision must be rejected.
        let collision = json!({
            "format": SAIER_EXTENSION_FORMAT,
            "schemaVersion": 1,
            "id": "sai2_line_extract",
            "name": "Collision",
            "version": "1.0.0",
            "author": "Tester",
            "textures": [{ "id": "g", "name": "G", "pngBase64": BASE64_STANDARD.encode(&png_bytes) }]
        });
        let col_path = root.join("collision.saierext");
        fs::write(&col_path, serde_json::to_vec(&collision).unwrap()).unwrap();
        assert!(install_package_from_path(&plugins_dir, &col_path).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn command_macro_is_single_undo_and_rolls_back_atomically_on_mid_failure() {
        let (mut store, layer_id) = make_store_with_white_and_black_pixels();
        let head_before = store.head_commit_id("main").unwrap();
        let count_before = store.snapshot("main").unwrap().nodes.len();

        // 1. Mid-macro failure rolls back ALL earlier steps and leaks zero staged effects.
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            let res = host.execute_command_macro(
                "failing macro",
                &[
                    ResolvedMacroStep::CreateRasterLayer {
                        name: "Temp".to_owned(),
                        blend_mode: BlendMode::Normal,
                        opacity: 1.0,
                        clipping_mask: false,
                        lock_alpha: false,
                        visible: true,
                        above_active: true,
                    },
                    ResolvedMacroStep::SelectTool("airbrush".to_owned()),
                    // Newly created layer is empty -> filter pipeline fails!
                    ResolvedMacroStep::ApplyFilterPipeline {
                        steps: vec![ResolvedFilterStep::InvertColors],
                    },
                ],
            );
            assert!(res.is_err());
            assert!(host.pending_effects().is_empty());
            assert!(host.final_active_layer().is_none());
            assert!(!host.did_commit_document());
        }
        assert_eq!(store.head_commit_id("main").unwrap(), head_before);
        assert_eq!(store.snapshot("main").unwrap().nodes.len(), count_before);

        // 2. Built-in 3-layer stack macro commits as ONE undo step.
        let mut reg = PluginRegistry::new();
        let mut themes = ThemeRegistry::new();
        register_builtin_plugins(&mut reg, &mut themes);
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            let res = reg.execute(
                "saier_workflow_macros",
                "setup_lineart_color_stack",
                &mut host,
            );
            assert!(res.is_ok(), "{res:?}");
            assert!(host.did_commit_document());
            assert_eq!(host.pending_effects().len(), 1);
            assert!(host.final_active_layer().is_some());
        }
        assert_eq!(
            store.snapshot("main").unwrap().nodes.len(),
            count_before + 3
        );
        let _ = store.undo("main").unwrap();
        assert_eq!(store.head_commit_id("main").unwrap(), head_before);
        assert_eq!(store.snapshot("main").unwrap().nodes.len(), count_before);
    }

    #[test]
    fn print_mockup_plugin_stack_macro_and_effects() {
        let (mut store, layer_id) = make_store_with_white_and_black_pixels();
        let head_before = store.head_commit_id("main").unwrap();
        let count_before = store.snapshot("main").unwrap().nodes.len();

        let mut reg = PluginRegistry::new();
        let mut themes = ThemeRegistry::new();
        register_builtin_plugins(&mut reg, &mut themes);

        assert!(reg
            .plugins
            .iter()
            .any(|p| p.plugin.manifest().id == "saier_print_mockup"));

        // 1. Setup macro creates 4 standard layers in ONE undo step.
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            let res = reg.execute("saier_print_mockup", "setup_print_mockup_stack", &mut host);
            assert!(res.is_ok(), "{res:?}");
            assert!(host.did_commit_document());
        }
        let snap = store.snapshot("main").unwrap();
        assert_eq!(snap.nodes.len(), count_before + 4);
        let names: Vec<String> = snap.nodes.values().map(|n| n.name.clone()).collect();
        assert!(names.iter().any(|n| n.contains("Mockup Front")));
        assert!(names.iter().any(|n| n.contains("Mockup Back")));
        assert!(names.iter().any(|n| n.contains("Foil Mask")));
        assert!(names.iter().any(|n| n.contains("Spot UV Mask")));
        let _ = store.undo("main").unwrap();
        assert_eq!(store.head_commit_id("main").unwrap(), head_before);

        // 2. One-click install & launch actions stage controller effects.
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            reg.execute("saier_print_mockup", "install_blender_lts", &mut host)
                .unwrap();
            assert_eq!(
                host.pending_effects(),
                &[PluginControllerEffect::InstallBlenderOnDemand]
            );
        }
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            reg.execute("saier_print_mockup", "open_blender_bridge", &mut host)
                .unwrap();
            assert_eq!(
                host.pending_effects(),
                &[PluginControllerEffect::LaunchBlenderBridge]
            );
        }

        // 3. Render mockup clamps parameters and stages RenderBlenderMockup.
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            reg.execute_with_params(
                "saier_print_mockup",
                "render_blender_mockup",
                &json!({
                    "template": "acrylic_stand",
                    "output_mode": "usdz_3d",
                    "foil_finish": "holographic",
                    "foil_side": "both",
                    "paper_stock": "textured_cotton",
                    "fold_angle_deg": 999.0,
                    "resolution": 9999,
                    "duration_sec": 0.5,
                    "auto_install_blender": false,
                }),
                &mut host,
            )
            .unwrap();
            let effects = host.take_effects();
            assert_eq!(effects.len(), 1);
            match &effects[0] {
                PluginControllerEffect::RenderBlenderMockup(req) => {
                    assert_eq!(req.template, BlenderMockupTemplate::AcrylicStand);
                    assert_eq!(req.output_mode, BlenderMockupOutputMode::Usdz3d);
                    assert_eq!(req.foil_finish, BlenderMockupFoilFinish::Holographic);
                    assert_eq!(req.foil_side, BlenderMockupFoilSide::Both);
                    assert_eq!(req.paper_stock, BlenderMockupPaperStock::TexturedCotton);
                    assert_eq!(req.fold_angle_deg, 120.0);
                    assert_eq!(req.resolution_long_edge, 1920);
                    assert_eq!(req.duration_sec, 2.0);
                    assert!(!req.auto_install_blender);
                }
                other => panic!("unexpected effect: {other:?}"),
            }
        }
    }

    #[test]
    fn builtin_saier_watermark_visible_and_invisible_roundtrip() {
        let mut reg = PluginRegistry::new();
        let mut themes = ThemeRegistry::new();
        register_builtin_plugins(&mut reg, &mut themes);
        assert!(reg
            .plugins
            .iter()
            .any(|p| p.plugin.manifest().id == "saier_watermark" && p.enabled));

        let (mut store, layer_id) = make_store_with_white_and_black_pixels();

        // Seed base layer with opaque gradient plus an off-canvas tile to verify preservation.
        let mut base_tile = TileBuffer::new_empty();
        for ly in 0..TILE_SIZE {
            for lx in 0..TILE_SIZE {
                base_tile.set_pixel(
                    lx,
                    ly,
                    [
                        f32_to_u16(srgb_u8_to_linear(lx as u8)),
                        f32_to_u16(srgb_u8_to_linear(ly as u8)),
                        f32_to_u16(srgb_u8_to_linear(((lx + ly) / 2) as u8)),
                        65535,
                    ],
                );
            }
        }
        let off_coord = TileCoord::from_pixel(512, 512);
        let mut off_tile = TileBuffer::new_empty();
        let off_px = [10_000, 20_000, 30_000, 65_535];
        off_tile.set_pixel(0, 0, off_px);
        let base_tid = store.pool_mut().insert(base_tile).unwrap();
        let off_tid = store.pool_mut().insert(off_tile).unwrap();
        let old_tid = store
            .snapshot("main")
            .unwrap()
            .node(layer_id)
            .and_then(|n| match &n.content {
                NodeContent::Raster { tiles } => tiles.get(&TileCoord::from_pixel(0, 0)).copied(),
                _ => None,
            });
        store
            .commit(
                "main",
                "seed-bg",
                AuthorKind::Human,
                KernelCommand::PatchRasterTiles {
                    layer_id,
                    deltas: vec![
                        TileDelta {
                            coord: TileCoord::from_pixel(0, 0),
                            before: old_tid,
                            after: Some(base_tid),
                        },
                        TileDelta {
                            coord: off_coord,
                            before: None,
                            after: Some(off_tid),
                        },
                    ],
                    source_meta: None,
                },
            )
            .unwrap();
        let head_before_vis = store.head_commit_id("main").unwrap();
        let nodes_before_vis = store.snapshot("main").unwrap().nodes.len();

        // 1. Quick visible watermark creates one undoable top raster layer.
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            let msg = reg
                .execute_with_params(
                    "saier_watermark",
                    "quick_visible_watermark",
                    &json!({
                        "text": "© Saier 云绘",
                        "layout": "diagonal_tile",
                        "font_size": 24,
                        "opacity": 0.4,
                        "outline": true,
                        "angle_deg": -25.0,
                    }),
                    &mut host,
                )
                .unwrap();
            assert!(msg.contains("水印"));
            assert!(host.did_commit_tiles());
            assert!(host.did_commit_document());
            assert!(matches!(
                host.pending_effects().first(),
                Some(PluginControllerEffect::SetStatusMessage { .. })
            ));
        }
        assert_eq!(
            store.snapshot("main").unwrap().nodes.len(),
            nodes_before_vis + 1
        );
        store.undo("main").unwrap();
        assert_eq!(store.head_commit_id("main").unwrap(), head_before_vis);
        assert_eq!(
            store.snapshot("main").unwrap().nodes.len(),
            nodes_before_vis
        );
        store.redo("main").unwrap();
        assert_eq!(
            store.snapshot("main").unwrap().nodes.len(),
            nodes_before_vis + 1
        );

        // 2. Embed invisible SWM1 watermark as sparse stamped layer & extract with matching key.
        let stamped_active;
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            let msg = reg
                .execute_with_params(
                    "saier_watermark",
                    "embed_invisible_watermark",
                    &json!({
                        "payload": "© Saier 云绘",
                        "secret_key": "studio-key",
                        "strength": 0.55,
                        "create_stamped_layer": true,
                    }),
                    &mut host,
                )
                .unwrap();
            assert!(msg.contains("SWM1"));
            stamped_active = host.final_active_layer().unwrap();
        }
        assert_eq!(
            store.snapshot("main").unwrap().nodes.len(),
            nodes_before_vis + 2
        );

        // Extract with right key succeeds.
        {
            let mut host = PluginHost::new(&mut store, stamped_active, None);
            let msg = reg
                .execute_with_params(
                    "saier_watermark",
                    "extract_invisible_watermark",
                    &json!({ "secret_key": "studio-key" }),
                    &mut host,
                )
                .unwrap();
            assert!(msg.contains("© Saier 云绘"), "expected payload, got: {msg}");
        }

        // Extract with wrong key reports not found.
        {
            let mut host = PluginHost::new(&mut store, stamped_active, None);
            let msg = reg
                .execute_with_params(
                    "saier_watermark",
                    "extract_invisible_watermark",
                    &json!({ "secret_key": "wrong-key" }),
                    &mut host,
                )
                .unwrap();
            assert!(msg.contains("未检测到"), "expected miss, got: {msg}");
        }

        // 3. In-place embed preserves off-canvas tiles and rejects oversize payload (>55 UTF-8 bytes).
        {
            let mut host = PluginHost::new(&mut store, layer_id, None);
            assert!(reg
                .execute_with_params(
                    "saier_watermark",
                    "embed_invisible_watermark",
                    &json!({
                        "payload": "a".repeat(56),
                        "create_stamped_layer": false,
                    }),
                    &mut host,
                )
                .is_err());
            reg.execute_with_params(
                "saier_watermark",
                "embed_invisible_watermark",
                &json!({
                    "payload": "inplace-ok",
                    "create_stamped_layer": false,
                }),
                &mut host,
            )
            .unwrap();
        }
        let after_snap = store.snapshot("main").unwrap();
        let after_layer = after_snap.node(layer_id).unwrap();
        match &after_layer.content {
            NodeContent::Raster { tiles } => {
                let retained = tiles
                    .get(&off_coord)
                    .expect("off-canvas tile must be preserved");
                assert_eq!(store.pool().get(*retained).unwrap().get_pixel(0, 0), off_px);
            }
            _ => panic!("expected raster layer"),
        }

        // 4. Sparse stamped layer preserves translucent pixel alpha on mixed canvas.
        let mut mixed_store = DocumentStore::new(256, 256, saier_scene::ColorProfile::default());
        let root_id = mixed_store.snapshot("main").unwrap().root_id;
        let mix_layer = mixed_store.alloc_node_id();
        mixed_store
            .commit(
                "main",
                "create mixed layer",
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: mix_layer,
                    parent: root_id,
                    index: None,
                    name: "Mixed".to_owned(),
                    kind: NodeKind::Raster,
                    semantic: SemanticMeta::default(),
                }),
            )
            .unwrap();
        let mut mix_tile = TileBuffer::new_empty();
        for ly in 0..TILE_SIZE {
            for lx in 0..TILE_SIZE {
                // Keep a 128x128+ opaque region and a 50%-translucent region outside (y >= 200).
                let a = if ly >= 200 { 0.5f32 } else { 1.0f32 };
                mix_tile.set_pixel(
                    lx,
                    ly,
                    [
                        f32_to_u16(0.4 * a),
                        f32_to_u16(0.6 * a),
                        f32_to_u16(0.8 * a),
                        f32_to_u16(a),
                    ],
                );
            }
        }
        let mix_tid = mixed_store.pool_mut().insert(mix_tile).unwrap();
        mixed_store
            .commit(
                "main",
                "seed mixed",
                AuthorKind::Human,
                KernelCommand::PatchRasterTiles {
                    layer_id: mix_layer,
                    deltas: vec![TileDelta {
                        coord: TileCoord::from_pixel(0, 0),
                        before: None,
                        after: Some(mix_tid),
                    }],
                    source_meta: None,
                },
            )
            .unwrap();
        let mixed_stamp_id;
        {
            let mut host = PluginHost::new(&mut mixed_store, mix_layer, None);
            reg.execute_with_params(
                "saier_watermark",
                "embed_invisible_watermark",
                &json!({
                    "payload": "alpha-safe",
                    "strength": 0.55,
                    "create_stamped_layer": true,
                }),
                &mut host,
            )
            .unwrap();
            mixed_stamp_id = host.final_active_layer().unwrap();
        }
        let mix_snap = mixed_store.snapshot("main").unwrap();
        let comp = composite_roi(&mix_snap, mixed_store.pool(), RectU32::new(0, 0, 256, 256));
        let semi_alpha = comp[((220 * 256 + 40) * 4) + 3];
        assert!(
            (126..=130).contains(&semi_alpha),
            "expected translucent alpha ~128 preserved, got {semi_alpha}"
        );
        {
            let mut host = PluginHost::new(&mut mixed_store, mixed_stamp_id, None);
            let msg = reg
                .execute_with_params(
                    "saier_watermark",
                    "extract_invisible_watermark",
                    &json!({}),
                    &mut host,
                )
                .unwrap();
            assert!(msg.contains("alpha-safe"), "got: {msg}");
        }
    }
}
