use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use saier_brush::{
    rasterize_vector_strokes_to_tiles_bounded, VectorRasterBudgetError, VectorRasterLimits,
};
use saier_command::{
    AuthorKind, DocumentStore, KernelCommand, NodeKind, TileDelta, TreeOp, VectorOp,
};
use saier_scene::{
    clamp_watercolor_fringe_radius, f32_to_u16, srgb_to_linear_f32, srgb_u8_to_linear, BlendMode,
    ColorGamut, ColorProfile, LayerBlendSpace, LayerPaperTexture, NodeId, RulerLayerKind,
    RulerLayerSpec, SelectionMask, SemanticMeta, SemanticRole, TileBuffer, TileCoord, TileId,
    VectorPoint, VectorStroke, DEFAULT_WATERCOLOR_FRINGE_RADIUS, LEGACY_WATERCOLOR_FRINGE_RADIUS,
    MAX_LAYER_PAPER_SCALE, MIN_LAYER_PAPER_SCALE, TILE_SIZE,
};

use crate::error::StorageError;

const SAI2_MAGIC: &[u8; 16] = b"SAI-CANVAS-TYPE0";
const SAI2_HEADER_LEN: usize = 64;
const SAI2_CHUNK_ENTRY_LEN: usize = 16;
const SAI2_LAYR_HEADER_LEN: usize = 56;
const SAI2_SUBTILE_SIZE: usize = 32;
const SAI2_SUBTILE_PIXELS: usize = SAI2_SUBTILE_SIZE * SAI2_SUBTILE_SIZE;
const SAI2_INTG_TILE_SIZE: usize = 256;
const SAI2_VALUE_MAX: i32 = 0x4000;
const MAX_CANVAS_DIM: u32 = 32_768;
const MAX_DEFAULT_DECODED_TILES: usize = 8_192;
const MAX_DEFAULT_MASK_TILE_ENTRIES: usize = 65_536;
const MAX_DEFAULT_FILE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_DEFAULT_VECTOR_WORK_PIXELS: u64 = 64_000_000;
const MAX_TABLE_COUNT: u32 = 65_536;
const MAX_SUBTILE_GRID_DIM: u32 = 4_096;
const MAX_OFFCANVAS_PIXEL_COORD: i64 = 262_144;
const MAX_FOLDER_DEPTH: usize = 64;
const MAX_LIWK_STROKES_PER_LAYER: usize = 16_384;
const MAX_LIWK_POINTS_PER_STROKE: usize = 65_536;

/// Resource limits enforced while decoding a `.sai2` project.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Sai2DecodeLimits {
    pub max_canvas_dim: u32,
    pub max_decoded_tiles: usize,
    pub max_mask_tile_entries: usize,
    pub max_file_bytes: u64,
    pub max_vector_work_pixels: u64,
}

impl Default for Sai2DecodeLimits {
    fn default() -> Self {
        Self {
            max_canvas_dim: MAX_CANVAS_DIM,
            max_decoded_tiles: MAX_DEFAULT_DECODED_TILES,
            max_mask_tile_entries: MAX_DEFAULT_MASK_TILE_ENTRIES,
            max_file_bytes: MAX_DEFAULT_FILE_BYTES,
            max_vector_work_pixels: MAX_DEFAULT_VECTOR_WORK_PIXELS,
        }
    }
}

/// Severity level for compatibility diagnostics emitted when importing `.sai2` files.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sai2ImportDiagnosticSeverity {
    Info,
    Warning,
    Unsupported,
}

/// Structured compatibility diagnostic describing mapped, rasterized, or unsupported `.sai2` items.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sai2ImportDiagnostic {
    pub severity: Sai2ImportDiagnosticSeverity,
    pub code: String,
    pub layer_id: Option<u32>,
    pub layer_name: Option<String>,
    pub message: String,
}

/// Summary and diagnostic report produced by importing a `.sai2` file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sai2ImportReport {
    pub width: u32,
    pub height: u32,
    pub dpi: Option<f32>,
    pub imported_layer_count: usize,
    pub imported_vector_layer_count: usize,
    pub imported_group_count: usize,
    pub imported_mask_count: usize,
    pub imported_ruler_count: usize,
    #[serde(default)]
    pub imported_selection_layer_count: usize,
    pub used_integrated_fallback: bool,
    pub diagnostics: Vec<Sai2ImportDiagnostic>,
}

impl Sai2ImportReport {
    /// Returns `true` when any `Warning` or `Unsupported` diagnostic was recorded.
    #[must_use]
    pub fn has_warnings(&self) -> bool {
        self.diagnostics.iter().any(|d| {
            matches!(
                d.severity,
                Sai2ImportDiagnosticSeverity::Warning | Sai2ImportDiagnosticSeverity::Unsupported
            )
        })
    }

    /// Returns human-readable per-diagnostic lines for UI inspection.
    #[must_use]
    pub fn detail_lines(&self) -> Vec<String> {
        self.diagnostics
            .iter()
            .map(|d| {
                let tag = match d.severity {
                    Sai2ImportDiagnosticSeverity::Info => "INFO",
                    Sai2ImportDiagnosticSeverity::Warning => "WARN",
                    Sai2ImportDiagnosticSeverity::Unsupported => "UNSUPPORTED",
                };
                match &d.layer_name {
                    Some(name) if !name.is_empty() => format!("[{tag}] ({name}) {}", d.message),
                    _ => format!("[{tag}] {}", d.message),
                }
            })
            .collect()
    }

    /// Formats a concise localized summary of import counts and compatibility diagnostics.
    #[must_use]
    pub fn summary_text(&self, is_zh: bool) -> String {
        let warn_diags: Vec<&Sai2ImportDiagnostic> = self
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d.severity,
                    Sai2ImportDiagnosticSeverity::Warning
                        | Sai2ImportDiagnosticSeverity::Unsupported
                )
            })
            .collect();

        let base = if is_zh {
            let mut s = format!(
                "{}×{} · {} 图层 / {} 组 / {} 蒙版",
                self.width,
                self.height,
                self.imported_layer_count,
                self.imported_group_count,
                self.imported_mask_count
            );
            if self.imported_vector_layer_count > 0 {
                s.push_str(&format!(" / {} 矢量", self.imported_vector_layer_count));
            }
            if self.imported_ruler_count > 0 {
                s.push_str(&format!(" / {} 尺规", self.imported_ruler_count));
            }
            if self.imported_selection_layer_count > 0 {
                s.push_str(&format!(
                    " / {} 选区层",
                    self.imported_selection_layer_count
                ));
            }
            s
        } else {
            let mut s = format!(
                "{}×{} · {} layers / {} groups / {} masks",
                self.width,
                self.height,
                self.imported_layer_count,
                self.imported_group_count,
                self.imported_mask_count
            );
            if self.imported_vector_layer_count > 0 {
                s.push_str(&format!(" / {} vector", self.imported_vector_layer_count));
            }
            if self.imported_ruler_count > 0 {
                s.push_str(&format!(" / {} rulers", self.imported_ruler_count));
            }
            if self.imported_selection_layer_count > 0 {
                s.push_str(&format!(
                    " / {} selection layers",
                    self.imported_selection_layer_count
                ));
            }
            s
        };

        if warn_diags.is_empty() {
            base
        } else {
            let previews: Vec<&str> = warn_diags
                .iter()
                .take(2)
                .map(|d| d.message.as_str())
                .collect();
            let extra = warn_diags.len().saturating_sub(previews.len());
            let detail = if extra > 0 {
                format!("{} (+{extra})", previews.join("; "))
            } else {
                previews.join("; ")
            };
            if is_zh {
                format!("{base}（{} 项兼容性提示：{detail}）", warn_diags.len())
            } else {
                format!(
                    "{base} ({} compatibility notices: {detail})",
                    warn_diags.len()
                )
            }
        }
    }
}

/// Complete output of a read-only `.sai2` import.
#[derive(Debug)]
pub struct Sai2ImportOutcome {
    pub store: DocumentStore,
    pub report: Sai2ImportReport,
    pub selection_mask: Option<SelectionMask>,
}

/// Imports a PaintTool SAI 2 (`.sai2`) file from disk into a fresh [`DocumentStore`].
pub fn import_sai2_from_path(path: impl AsRef<Path>) -> Result<Sai2ImportOutcome, StorageError> {
    import_sai2_from_path_with_limits(path, Sai2DecodeLimits::default())
}

/// Imports a PaintTool SAI 2 (`.sai2`) file from disk enforcing custom [`Sai2DecodeLimits`].
pub fn import_sai2_from_path_with_limits(
    path: impl AsRef<Path>,
    limits: Sai2DecodeLimits,
) -> Result<Sai2ImportOutcome, StorageError> {
    let mut file = std::fs::File::open(path).map_err(StorageError::Io)?;
    let meta_len = file.metadata().map_err(StorageError::Io)?.len();
    if meta_len > limits.max_file_bytes {
        return Err(StorageError::InvalidFormat(format!(
            "SAI2 file size ({meta_len} bytes) exceeds safety limit ({} bytes)",
            limits.max_file_bytes
        )));
    }
    if meta_len < SAI2_HEADER_LEN as u64 {
        return Err(StorageError::InvalidFormat(
            "not a PaintTool SAI 2 file (header shorter than 64 bytes)".to_owned(),
        ));
    }

    let mut hdr = [0u8; SAI2_HEADER_LEN];
    file.read_exact(&mut hdr).map_err(StorageError::Io)?;
    let _ = parse_header(&hdr, limits.max_canvas_dim)?;

    let cap = usize::try_from(meta_len).unwrap_or(SAI2_HEADER_LEN);
    let mut bytes = Vec::with_capacity(cap);
    bytes.extend_from_slice(&hdr);
    let remaining_cap = limits.max_file_bytes.saturating_sub(SAI2_HEADER_LEN as u64);
    file.take(remaining_cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(StorageError::Io)?;
    if (bytes.len() as u64) > limits.max_file_bytes {
        return Err(StorageError::InvalidFormat(format!(
            "SAI2 file size exceeds safety limit ({} bytes)",
            limits.max_file_bytes
        )));
    }

    decode_sai2_bytes_with_limits(&bytes, limits)
}

/// Decodes PaintTool SAI 2 (`.sai2`) bytes into a fresh [`DocumentStore`] and compatibility report.
pub fn decode_sai2_bytes(bytes: &[u8]) -> Result<Sai2ImportOutcome, StorageError> {
    decode_sai2_bytes_with_limits(bytes, Sai2DecodeLimits::default())
}

/// Decodes PaintTool SAI 2 (`.sai2`) bytes enforcing custom [`Sai2DecodeLimits`].
pub fn decode_sai2_bytes_with_limits(
    bytes: &[u8],
    limits: Sai2DecodeLimits,
) -> Result<Sai2ImportOutcome, StorageError> {
    if (bytes.len() as u64) > limits.max_file_bytes {
        return Err(StorageError::InvalidFormat(format!(
            "SAI2 file size ({} bytes) exceeds limit ({} bytes)",
            bytes.len(),
            limits.max_file_bytes
        )));
    }
    let header = parse_header(bytes, limits.max_canvas_dim)?;
    let chunks = parse_chunk_table(bytes, &header)?;

    let mut lpix_by_id: HashMap<u32, &[u8]> = HashMap::new();
    let mut mpix_by_id: HashMap<u32, &[u8]> = HashMap::new();
    let mut liwk_by_id: HashMap<u32, &[u8]> = HashMap::new();
    let mut pers_by_id: HashMap<u32, &[u8]> = HashMap::new();
    let mut sel_by_id: HashMap<u32, &[u8]> = HashMap::new();
    let mut top_pers_chunks: Vec<(u32, &[u8])> = Vec::new();
    let mut top_sel_chunks: Vec<(u32, &[u8])> = Vec::new();
    let mut selection_chunks: Vec<&[u8]> = Vec::new();
    let mut intg_blob: Option<&[u8]> = None;
    let mut raw_layers: Vec<&[u8]> = Vec::new();

    for chunk in &chunks {
        let payload = &bytes[chunk.start..chunk.end];
        match &chunk.tag {
            b"layr" => raw_layers.push(payload),
            b"lpix" => {
                if lpix_by_id.insert(chunk.object_id, payload).is_some() {
                    return Err(StorageError::InvalidFormat(format!(
                        "Duplicate SAI2 lpix chunk for object id {:#x}",
                        chunk.object_id
                    )));
                }
            }
            b"mpix" => {
                if mpix_by_id.insert(chunk.object_id, payload).is_some() {
                    return Err(StorageError::InvalidFormat(format!(
                        "Duplicate SAI2 mpix chunk for object id {:#x}",
                        chunk.object_id
                    )));
                }
            }
            b"liwk" => {
                if liwk_by_id.insert(chunk.object_id, payload).is_some() {
                    return Err(StorageError::InvalidFormat(format!(
                        "Duplicate SAI2 liwk chunk for object id {:#x}",
                        chunk.object_id
                    )));
                }
            }
            b"pers" | b"pgrd" | b"rulr" => {
                if pers_by_id.insert(chunk.object_id, payload).is_some() {
                    return Err(StorageError::InvalidFormat(format!(
                        "Duplicate SAI2 '{}' chunk for object id {:#x}",
                        fourcc_display(chunk.tag),
                        chunk.object_id
                    )));
                }
                top_pers_chunks.push((chunk.object_id, payload));
            }
            b"sel " => {
                if chunk.object_id != 0 {
                    if sel_by_id.insert(chunk.object_id, payload).is_some() {
                        return Err(StorageError::InvalidFormat(format!(
                            "Duplicate SAI2 sel chunk for object id {:#x}",
                            chunk.object_id
                        )));
                    }
                    top_sel_chunks.push((chunk.object_id, payload));
                } else {
                    selection_chunks.push(payload);
                }
            }
            b"mask" => selection_chunks.push(payload),
            b"intg" => {
                if intg_blob.is_some() {
                    return Err(StorageError::InvalidFormat(
                        "Duplicate SAI2 intg chunk".to_owned(),
                    ));
                }
                intg_blob = Some(payload);
            }
            _ => {}
        }
    }

    let mut parsed_layers = Vec::with_capacity(raw_layers.len());
    for blob in raw_layers {
        parsed_layers.push(parse_layr_chunk(blob)?);
    }

    let mut diagnostics: Vec<Sai2ImportDiagnostic> = Vec::new();

    let mut mask_overrides: HashMap<u32, (u32, MaskBounds, bool, &[u8])> = HashMap::new();
    let mut consumed_sel_ids: HashSet<u32> = HashSet::new();
    let mut resolved_attached_sel_ids: HashSet<u32> = HashSet::new();
    let layer_types_by_id: HashMap<u32, [u8; 4]> = parsed_layers
        .iter()
        .map(|l| (l.layer_id, l.layer_type))
        .collect();
    for layer in &parsed_layers {
        if &layer.layer_type == b"sel " {
            let target_id = layer
                .parent_layer_id
                .filter(|id| *id != 0 && layer_types_by_id.contains_key(id))
                .or_else(|| {
                    layer.explicit_parent_id.filter(|id| {
                        *id != 0
                            && layer_types_by_id
                                .get(id)
                                .is_some_and(|t| !matches!(t, b"fold" | b"lset"))
                    })
                });
            if let Some(target_id) = target_id {
                if let Some(mask_blob) = mpix_by_id
                    .get(&layer.layer_id)
                    .or_else(|| sel_by_id.get(&layer.layer_id))
                    .or_else(|| lpix_by_id.get(&layer.layer_id))
                    .copied()
                {
                    let (bounds, dpcm_blob) = if let Some((tx, ty, tw, th, dpcm_slice)) =
                        parse_selection_dpcm_header(
                            mask_blob,
                            (layer.tile_x, layer.tile_y, layer.tile_w, layer.tile_h),
                        )? {
                        (
                            MaskBounds {
                                tile_x: tx,
                                tile_y: ty,
                                tile_w: tw,
                                tile_h: th,
                            },
                            dpcm_slice,
                        )
                    } else {
                        (
                            MaskBounds {
                                tile_x: layer.tile_x,
                                tile_y: layer.tile_y,
                                tile_w: layer.tile_w,
                                tile_h: layer.tile_h,
                            },
                            mask_blob,
                        )
                    };
                    mask_overrides.insert(
                        target_id,
                        (layer.layer_id, bounds, layer.visible, dpcm_blob),
                    );
                }
            }
            continue;
        }
        if &layer.layer_type == b"mask" {
            let target_id = layer
                .parent_layer_id
                .or(layer.explicit_parent_id)
                .unwrap_or(0);
            if target_id != 0 && layer_types_by_id.contains_key(&target_id) {
                if let Some(mask_blob) = mpix_by_id
                    .get(&layer.layer_id)
                    .or_else(|| sel_by_id.get(&layer.layer_id))
                    .or_else(|| lpix_by_id.get(&layer.layer_id))
                    .copied()
                {
                    let (bounds, dpcm_blob) = if let Some((tx, ty, tw, th, dpcm_slice)) =
                        parse_selection_dpcm_header(
                            mask_blob,
                            (layer.tile_x, layer.tile_y, layer.tile_w, layer.tile_h),
                        )? {
                        (
                            MaskBounds {
                                tile_x: tx,
                                tile_y: ty,
                                tile_w: tw,
                                tile_h: th,
                            },
                            dpcm_slice,
                        )
                    } else {
                        (
                            MaskBounds {
                                tile_x: layer.tile_x,
                                tile_y: layer.tile_y,
                                tile_w: layer.tile_w,
                                tile_h: layer.tile_h,
                            },
                            mask_blob,
                        )
                    };
                    mask_overrides.insert(
                        target_id,
                        (layer.layer_id, bounds, layer.visible, dpcm_blob),
                    );
                    continue;
                }
            }
            diagnostics.push(Sai2ImportDiagnostic {
                severity: Sai2ImportDiagnosticSeverity::Info,
                code: "standalone_mask_skipped".to_owned(),
                layer_id: Some(layer.layer_id),
                layer_name: Some(layer.name.clone()),
                message: format!(
                    "Standalone SAI2 '{}' layer '{}' could not be attached to a parent layer.",
                    fourcc_display(layer.layer_type),
                    layer.name
                ),
            });
        }
    }

    let mut store = DocumentStore::new_with_layer_blend_space(
        header.width,
        header.height,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::Srgb,
        },
        LayerBlendSpace::EncodedRgb,
    );

    let mut tx_cmds: Vec<KernelCommand> = Vec::new();
    if let Some(dpi) = header.dpi {
        tx_cmds.push(KernelCommand::SetCanvasDpi { dpi });
    }

    let mut decoded_tile_count: usize = 0;
    let mut total_mask_entries: usize = 0;
    let mut opaque_reveal_tile_id: Option<TileId> = None;
    let mut indexed_candidates: Vec<(usize, PreparedLayer)> = Vec::new();
    let mut folder_stack: Vec<(u8, u32)> = Vec::new();
    let mut consumed_pers_ids: HashSet<u32> = HashSet::new();
    let mut selection_layer_fallback_mask: Option<SelectionMask> = None;

    let mut has_omitted_paint_layer = false;

    // Pass 1: decode non-selection layers so attached mask resolution records every genuinely
    // consumed `sel ` / `mask` object id before Pass 2 emits remaining `sel ` layers.
    for (orig_idx, layer) in parsed_layers.iter().enumerate() {
        if &layer.layer_type == b"mask" || &layer.layer_type == b"sel " {
            continue;
        }

        while folder_stack
            .last()
            .is_some_and(|&(d, _)| d >= layer.nesting_depth)
        {
            folder_stack.pop();
        }
        let parent_sai_id = layer
            .explicit_parent_id
            .unwrap_or_else(|| folder_stack.last().map_or(0, |&(_, folder_id)| folder_id));
        if matches!(&layer.layer_type, b"fold" | b"lset") {
            folder_stack.push((layer.nesting_depth, layer.layer_id));
        }

        let (blend_mode, blend_mapped) = sai2_to_blend_mode(layer.blend_mode);
        if !blend_mapped {
            diagnostics.push(Sai2ImportDiagnostic {
                severity: Sai2ImportDiagnosticSeverity::Warning,
                code: "blend_mode_fallback".to_owned(),
                layer_id: Some(layer.layer_id),
                layer_name: Some(layer.name.clone()),
                message: format!(
                    "Blend mode '{}' on layer '{}' is not directly supported; approximated as {:?}.",
                    fourcc_display(layer.blend_mode),
                    layer.name,
                    blend_mode
                ),
            });
        }

        let paper_texture = if matches!(&layer.layer_type, b"pers" | b"pgrd" | b"rulr" | b"sel ") {
            None
        } else {
            resolve_sai2_layer_paper_texture(layer, &mut diagnostics)
        };

        match &layer.layer_type {
            b"norm" => {
                let (deltas, layer_coords) = match lpix_by_id.get(&layer.layer_id) {
                    Some(blob) => decode_and_store_lpix_tiles(
                        blob,
                        layer.tile_x,
                        layer.tile_y,
                        layer.tile_w,
                        layer.tile_h,
                        &mut store,
                        &mut decoded_tile_count,
                        limits.max_decoded_tiles,
                    )?,
                    None => {
                        if layer.tile_w > 0 && layer.tile_h > 0 {
                            has_omitted_paint_layer = true;
                            diagnostics.push(Sai2ImportDiagnostic {
                                severity: Sai2ImportDiagnosticSeverity::Warning,
                                code: "missing_layer_pixels".to_owned(),
                                layer_id: Some(layer.layer_id),
                                layer_name: Some(layer.name.clone()),
                                message: format!(
                                    "SAI2 raster layer '{}' had non-empty bounds ({}x{} tiles) without decodable 'lpix' pixels.",
                                    layer.name, layer.tile_w, layer.tile_h
                                ),
                            });
                        }
                        (Vec::new(), Vec::new())
                    }
                };
                let mask_tiles = decode_and_store_attached_mask(
                    layer,
                    &mpix_by_id,
                    &sel_by_id,
                    mask_overrides.get(&layer.layer_id).copied(),
                    header.width,
                    header.height,
                    &layer_coords,
                    &mut store,
                    &mut decoded_tile_count,
                    &mut total_mask_entries,
                    &limits,
                    &mut opaque_reveal_tile_id,
                    &mut consumed_sel_ids,
                    &mut resolved_attached_sel_ids,
                    &mut diagnostics,
                )?;
                let nid = store.alloc_node_id();
                indexed_candidates.push((
                    orig_idx,
                    PreparedLayer {
                        sai_id: layer.layer_id,
                        parent_sai_id,
                        node_id: nid,
                        kind: PreparedKind::Raster(deltas),
                        name: fallback_layer_name(&layer.name, "SAI2 图层", layer.layer_id),
                        visible: layer.visible,
                        opacity: layer.opacity,
                        blend_mode,
                        clipping_mask: layer.clipping_mask,
                        lock_alpha: layer.lock_alpha,
                        watercolor_fringe: layer.watercolor_fringe,
                        watercolor_fringe_radius: layer.watercolor_fringe_radius,
                        locked: layer.locked,
                        selection_source: layer.selection_source,
                        paper_texture,
                        mask_tiles,
                    },
                ));
            }
            b"fold" | b"lset" => {
                let mask_tiles = decode_and_store_attached_mask(
                    layer,
                    &mpix_by_id,
                    &sel_by_id,
                    mask_overrides.get(&layer.layer_id).copied(),
                    header.width,
                    header.height,
                    &[],
                    &mut store,
                    &mut decoded_tile_count,
                    &mut total_mask_entries,
                    &limits,
                    &mut opaque_reveal_tile_id,
                    &mut consumed_sel_ids,
                    &mut resolved_attached_sel_ids,
                    &mut diagnostics,
                )?;
                let nid = store.alloc_node_id();
                indexed_candidates.push((
                    orig_idx,
                    PreparedLayer {
                        sai_id: layer.layer_id,
                        parent_sai_id,
                        node_id: nid,
                        kind: PreparedKind::Group,
                        name: fallback_layer_name(&layer.name, "SAI2 图层组", layer.layer_id),
                        visible: layer.visible,
                        opacity: layer.opacity,
                        blend_mode,
                        clipping_mask: layer.clipping_mask,
                        lock_alpha: layer.lock_alpha,
                        watercolor_fringe: layer.watercolor_fringe,
                        watercolor_fringe_radius: layer.watercolor_fringe_radius,
                        locked: layer.locked,
                        selection_source: layer.selection_source,
                        paper_texture,
                        mask_tiles,
                    },
                ));
            }
            b"liwk" => {
                let decoded_liwk = liwk_by_id
                    .get(&layer.layer_id)
                    .copied()
                    .map(|blob| convert_liwk_to_vector_strokes(blob, &mut store))
                    .transpose()?;
                match decoded_liwk {
                    Some(conv) => {
                        let strokes = conv.strokes;
                        if conv.width_clamped {
                            diagnostics.push(Sai2ImportDiagnostic {
                                severity: Sai2ImportDiagnosticSeverity::Warning,
                                code: "vector_stroke_width_clamped".to_owned(),
                                layer_id: Some(layer.layer_id),
                                layer_name: Some(fallback_layer_name(
                                    &layer.name,
                                    "SAI2 矢量线稿",
                                    layer.layer_id,
                                )),
                                message: "One or more SAI2 vector stroke widths exceeded 2048px after pressure scaling and were clamped.".to_owned(),
                            });
                        }
                        if conv.tip_approximated {
                            diagnostics.push(Sai2ImportDiagnostic {
                                severity: Sai2ImportDiagnosticSeverity::Warning,
                                code: "vector_pen_tip_approximated".to_owned(),
                                layer_id: Some(layer.layer_id),
                                layer_name: Some(fallback_layer_name(
                                    &layer.name,
                                    "SAI2 矢量线稿",
                                    layer.layer_id,
                                )),
                                message: "SAI2 linework layer used an extended pen tip profile; approximated with standard pen.".to_owned(),
                            });
                        }
                        let (layer_coords, tile_deltas) = if strokes.is_empty() {
                            (Vec::new(), Vec::new())
                        } else {
                            let remaining_tiles =
                                limits.max_decoded_tiles.saturating_sub(decoded_tile_count);
                            let allowed_tile_bounds = Some((
                                -2,
                                -2,
                                (header.width.div_ceil(TILE_SIZE) as i32).saturating_add(1),
                                (header.height.div_ceil(TILE_SIZE) as i32).saturating_add(1),
                            ));
                            let cached = rasterize_vector_strokes_to_tiles_bounded(
                                &strokes,
                                false,
                                VectorRasterLimits {
                                    max_tiles: remaining_tiles,
                                    max_work_pixels: limits.max_vector_work_pixels,
                                    allowed_tile_bounds,
                                    emit_tile_bounds: None,
                                },
                            )
                            .map_err(|err| match err {
                                VectorRasterBudgetError::TileLimitExceeded(attempted) => {
                                    StorageError::InvalidFormat(format!(
                                        "SAI2 vector rasterization tile count ({}) exceeds limit ({})",
                                        decoded_tile_count.saturating_add(attempted),
                                        limits.max_decoded_tiles
                                    ))
                                }
                                VectorRasterBudgetError::WorkLimitExceeded(pixels) => {
                                    StorageError::InvalidFormat(format!(
                                        "SAI2 vector rasterization pixel work ({pixels}) exceeds limit ({})",
                                        limits.max_vector_work_pixels
                                    ))
                                }
                            })?;
                            let mut layer_coords = Vec::with_capacity(cached.len());
                            let mut tile_deltas = Vec::with_capacity(cached.len());
                            for (coord, buf) in cached {
                                bump_tile_budget(
                                    &mut decoded_tile_count,
                                    limits.max_decoded_tiles,
                                )?;
                                if let Some(tid) = store.pool_mut().insert(buf) {
                                    layer_coords.push(coord);
                                    tile_deltas.push(TileDelta {
                                        coord,
                                        before: None,
                                        after: Some(tid),
                                    });
                                }
                            }
                            (layer_coords, tile_deltas)
                        };
                        let mask_tiles = decode_and_store_attached_mask(
                            layer,
                            &mpix_by_id,
                            &sel_by_id,
                            mask_overrides.get(&layer.layer_id).copied(),
                            header.width,
                            header.height,
                            &layer_coords,
                            &mut store,
                            &mut decoded_tile_count,
                            &mut total_mask_entries,
                            &limits,
                            &mut opaque_reveal_tile_id,
                            &mut consumed_sel_ids,
                            &mut resolved_attached_sel_ids,
                            &mut diagnostics,
                        )?;
                        let nid = store.alloc_node_id();
                        indexed_candidates.push((
                            orig_idx,
                            PreparedLayer {
                                sai_id: layer.layer_id,
                                parent_sai_id,
                                node_id: nid,
                                kind: PreparedKind::Vector {
                                    strokes,
                                    tile_deltas,
                                },
                                name: fallback_layer_name(
                                    &layer.name,
                                    "SAI2 矢量线稿",
                                    layer.layer_id,
                                ),
                                visible: layer.visible,
                                opacity: layer.opacity,
                                blend_mode,
                                clipping_mask: layer.clipping_mask,
                                lock_alpha: layer.lock_alpha,
                                watercolor_fringe: layer.watercolor_fringe,
                                watercolor_fringe_radius: layer.watercolor_fringe_radius,
                                locked: layer.locked,
                                selection_source: layer.selection_source,
                                paper_texture,
                                mask_tiles,
                            },
                        ));
                    }
                    _ => {
                        if let Some(blob) = lpix_by_id.get(&layer.layer_id) {
                            let (deltas, layer_coords) = decode_and_store_lpix_tiles(
                                blob,
                                layer.tile_x,
                                layer.tile_y,
                                layer.tile_w,
                                layer.tile_h,
                                &mut store,
                                &mut decoded_tile_count,
                                limits.max_decoded_tiles,
                            )?;
                            let mask_tiles = decode_and_store_attached_mask(
                                layer,
                                &mpix_by_id,
                                &sel_by_id,
                                mask_overrides.get(&layer.layer_id).copied(),
                                header.width,
                                header.height,
                                &layer_coords,
                                &mut store,
                                &mut decoded_tile_count,
                                &mut total_mask_entries,
                                &limits,
                                &mut opaque_reveal_tile_id,
                                &mut consumed_sel_ids,
                                &mut resolved_attached_sel_ids,
                                &mut diagnostics,
                            )?;
                            diagnostics.push(Sai2ImportDiagnostic {
                                severity: Sai2ImportDiagnosticSeverity::Warning,
                                code: "rasterized_non_raster_layer".to_owned(),
                                layer_id: Some(layer.layer_id),
                                layer_name: Some(layer.name.clone()),
                                message: format!(
                                    "SAI2 'liwk' layer '{}' fell back to cached raster pixels.",
                                    layer.name
                                ),
                            });
                            let nid = store.alloc_node_id();
                            indexed_candidates.push((
                                orig_idx,
                                PreparedLayer {
                                    sai_id: layer.layer_id,
                                    parent_sai_id,
                                    node_id: nid,
                                    kind: PreparedKind::Raster(deltas),
                                    name: fallback_layer_name(
                                        &layer.name,
                                        "SAI2 图层",
                                        layer.layer_id,
                                    ),
                                    visible: layer.visible,
                                    opacity: layer.opacity,
                                    blend_mode,
                                    clipping_mask: layer.clipping_mask,
                                    lock_alpha: layer.lock_alpha,
                                    watercolor_fringe: layer.watercolor_fringe,
                                    watercolor_fringe_radius: layer.watercolor_fringe_radius,
                                    locked: layer.locked,
                                    selection_source: layer.selection_source,
                                    paper_texture,
                                    mask_tiles,
                                },
                            ));
                        } else {
                            has_omitted_paint_layer = true;
                            diagnostics.push(Sai2ImportDiagnostic {
                                severity: Sai2ImportDiagnosticSeverity::Unsupported,
                                code: "unsupported_layer_type".to_owned(),
                                layer_id: Some(layer.layer_id),
                                layer_name: Some(layer.name.clone()),
                                message: format!(
                                    "SAI2 'liwk' layer '{}' has no decodable vector strokes or raster cache.",
                                    layer.name
                                ),
                            });
                        }
                    }
                }
            }
            b"pers" | b"pgrd" | b"rulr" => {
                consumed_pers_ids.insert(layer.layer_id);
                if let Some(blob) = pers_by_id.get(&layer.layer_id).copied() {
                    if let Some(spec) = decode_pers_chunk(blob, header.width, header.height) {
                        let nid = store.alloc_node_id();
                        indexed_candidates.push((
                            orig_idx,
                            PreparedLayer {
                                sai_id: layer.layer_id,
                                parent_sai_id,
                                node_id: nid,
                                kind: PreparedKind::Ruler(spec),
                                name: fallback_layer_name(
                                    &layer.name,
                                    "SAI2 透视尺",
                                    layer.layer_id,
                                ),
                                visible: layer.visible,
                                opacity: layer.opacity,
                                blend_mode,
                                clipping_mask: layer.clipping_mask,
                                lock_alpha: layer.lock_alpha,
                                watercolor_fringe: layer.watercolor_fringe,
                                watercolor_fringe_radius: layer.watercolor_fringe_radius,
                                locked: layer.locked,
                                selection_source: layer.selection_source,
                                paper_texture: None,
                                mask_tiles: None,
                            },
                        ));
                    } else {
                        diagnostics.push(Sai2ImportDiagnostic {
                            severity: Sai2ImportDiagnosticSeverity::Warning,
                            code: "perspective_ruler_unsupported_variant".to_owned(),
                            layer_id: Some(layer.layer_id),
                            layer_name: Some(layer.name.clone()),
                            message: format!(
                                "SAI2 perspective ruler '{}' uses an undocumented binary layout and was omitted.",
                                layer.name
                            ),
                        });
                    }
                } else {
                    diagnostics.push(Sai2ImportDiagnostic {
                        severity: Sai2ImportDiagnosticSeverity::Warning,
                        code: "perspective_ruler_unsupported_variant".to_owned(),
                        layer_id: Some(layer.layer_id),
                        layer_name: Some(layer.name.clone()),
                        message: format!(
                            "SAI2 perspective ruler '{}' has no matching 'pers' chunk.",
                            layer.name
                        ),
                    });
                }
            }
            b"text" | b"shap" => {
                let kind_label = fourcc_display(layer.layer_type);
                if let Some(blob) = lpix_by_id.get(&layer.layer_id) {
                    let (deltas, layer_coords) = decode_and_store_lpix_tiles(
                        blob,
                        layer.tile_x,
                        layer.tile_y,
                        layer.tile_w,
                        layer.tile_h,
                        &mut store,
                        &mut decoded_tile_count,
                        limits.max_decoded_tiles,
                    )?;
                    let mask_tiles = decode_and_store_attached_mask(
                        layer,
                        &mpix_by_id,
                        &sel_by_id,
                        mask_overrides.get(&layer.layer_id).copied(),
                        header.width,
                        header.height,
                        &layer_coords,
                        &mut store,
                        &mut decoded_tile_count,
                        &mut total_mask_entries,
                        &limits,
                        &mut opaque_reveal_tile_id,
                        &mut consumed_sel_ids,
                        &mut resolved_attached_sel_ids,
                        &mut diagnostics,
                    )?;
                    diagnostics.push(Sai2ImportDiagnostic {
                        severity: Sai2ImportDiagnosticSeverity::Warning,
                        code: "rasterized_non_raster_layer".to_owned(),
                        layer_id: Some(layer.layer_id),
                        layer_name: Some(layer.name.clone()),
                        message: format!(
                            "SAI2 '{kind_label}' layer '{}' was imported using its cached raster pixels.",
                            layer.name
                        ),
                    });
                    let nid = store.alloc_node_id();
                    indexed_candidates.push((
                        orig_idx,
                        PreparedLayer {
                            sai_id: layer.layer_id,
                            parent_sai_id,
                            node_id: nid,
                            kind: PreparedKind::Raster(deltas),
                            name: fallback_layer_name(&layer.name, "SAI2 图层", layer.layer_id),
                            visible: layer.visible,
                            opacity: layer.opacity,
                            blend_mode,
                            clipping_mask: layer.clipping_mask,
                            lock_alpha: layer.lock_alpha,
                            watercolor_fringe: layer.watercolor_fringe,
                            watercolor_fringe_radius: layer.watercolor_fringe_radius,
                            locked: layer.locked,
                            selection_source: layer.selection_source,
                            paper_texture,
                            mask_tiles,
                        },
                    ));
                } else {
                    has_omitted_paint_layer = true;
                    diagnostics.push(Sai2ImportDiagnostic {
                        severity: Sai2ImportDiagnosticSeverity::Unsupported,
                        code: "unsupported_layer_type".to_owned(),
                        layer_id: Some(layer.layer_id),
                        layer_name: Some(layer.name.clone()),
                        message: format!(
                            "SAI2 '{kind_label}' layer '{}' has no raster cache and is skipped.",
                            layer.name
                        ),
                    });
                }
            }
            other => {
                has_omitted_paint_layer = true;
                diagnostics.push(Sai2ImportDiagnostic {
                    severity: Sai2ImportDiagnosticSeverity::Unsupported,
                    code: "unsupported_layer_type".to_owned(),
                    layer_id: Some(layer.layer_id),
                    layer_name: Some(layer.name.clone()),
                    message: format!(
                        "Unsupported SAI2 layer type '{}' on layer '{}'.",
                        fourcc_display(*other),
                        layer.name
                    ),
                });
            }
        }
    }

    fn is_effectively_visible(
        own_visible: bool,
        parent_sai_id: u32,
        parent_by_id: &HashMap<u32, u32>,
        visible_by_id: &HashMap<u32, bool>,
    ) -> bool {
        if !own_visible {
            return false;
        }
        let mut cur = parent_sai_id;
        for _ in 0..64 {
            if cur == 0 {
                break;
            }
            if visible_by_id.get(&cur) == Some(&false) {
                return false;
            }
            let Some(&next) = parent_by_id.get(&cur) else {
                break;
            };
            cur = next;
        }
        true
    }

    let layer_visible_by_id: HashMap<u32, bool> = parsed_layers
        .iter()
        .map(|l| (l.layer_id, l.visible))
        .collect();
    let mut sel_parent_by_id: HashMap<u32, u32> = HashMap::new();
    {
        let mut pre_stack: Vec<(u8, u32)> = Vec::new();
        for layer in &parsed_layers {
            if &layer.layer_type == b"mask"
                || (&layer.layer_type == b"sel "
                    && resolved_attached_sel_ids.contains(&layer.layer_id))
            {
                continue;
            }
            while pre_stack
                .last()
                .is_some_and(|&(d, _)| d >= layer.nesting_depth)
            {
                pre_stack.pop();
            }
            let pid = layer
                .explicit_parent_id
                .filter(|id| {
                    layer_types_by_id
                        .get(id)
                        .is_some_and(|t| matches!(t, b"fold" | b"lset"))
                })
                .unwrap_or_else(|| pre_stack.last().map_or(0, |&(_, folder_id)| folder_id));
            sel_parent_by_id.insert(layer.layer_id, pid);
            if matches!(&layer.layer_type, b"fold" | b"lset") {
                pre_stack.push((layer.nesting_depth, layer.layer_id));
            }
        }
    }

    // Pass 2: emit every `b"sel "` layer whose pixels were NOT consumed as an attached layer mask.
    let mut sel_folder_stack: Vec<(u8, u32)> = Vec::new();
    for (orig_idx, layer) in parsed_layers.iter().enumerate() {
        if &layer.layer_type == b"mask"
            || (&layer.layer_type == b"sel " && resolved_attached_sel_ids.contains(&layer.layer_id))
        {
            continue;
        }
        while sel_folder_stack
            .last()
            .is_some_and(|&(d, _)| d >= layer.nesting_depth)
        {
            sel_folder_stack.pop();
        }
        let parent_sai_id = layer
            .explicit_parent_id
            .filter(|id| {
                layer_types_by_id
                    .get(id)
                    .is_some_and(|t| matches!(t, b"fold" | b"lset"))
            })
            .unwrap_or_else(|| {
                sel_folder_stack
                    .last()
                    .map_or(0, |&(_, folder_id)| folder_id)
            });
        if matches!(&layer.layer_type, b"fold" | b"lset") {
            sel_folder_stack.push((layer.nesting_depth, layer.layer_id));
        }
        if &layer.layer_type != b"sel " {
            continue;
        }

        consumed_sel_ids.insert(layer.layer_id);
        let sel_name = fallback_layer_name(&layer.name, "SAI2 选区层", layer.layer_id);
        let (blend_mode, _) = sai2_to_blend_mode(layer.blend_mode);
        let push_unsupported_sel = |diags: &mut Vec<Sai2ImportDiagnostic>| {
            diags.push(Sai2ImportDiagnostic {
                severity: Sai2ImportDiagnosticSeverity::Warning,
                code: "selection_layer_unsupported_encoding".to_owned(),
                layer_id: Some(layer.layer_id),
                layer_name: Some(sel_name.clone()),
                message: format!(
                    "Skipped SAI2 standalone selection layer '{sel_name}' with unsupported pixel encoding."
                ),
            });
        };
        let (deltas, tile_bt) = if let Some(blob) = mpix_by_id
            .get(&layer.layer_id)
            .or_else(|| sel_by_id.get(&layer.layer_id))
            .copied()
        {
            match decode_and_store_sel_layer_tiles(
                blob,
                layer.tile_x,
                layer.tile_y,
                layer.tile_w,
                layer.tile_h,
                &mut store,
                &mut decoded_tile_count,
                limits.max_decoded_tiles,
            )? {
                Some(res) => res,
                None => {
                    push_unsupported_sel(&mut diagnostics);
                    continue;
                }
            }
        } else if let Some(blob) = lpix_by_id.get(&layer.layer_id).copied() {
            let has_sel_header = (blob.len() >= 4
                && (blob.starts_with(b"sel ") || blob.starts_with(b"mask")))
                || (blob.len() >= 20 && &blob[16..20] == b"dpcm");
            if has_sel_header {
                match decode_and_store_sel_layer_tiles(
                    blob,
                    layer.tile_x,
                    layer.tile_y,
                    layer.tile_w,
                    layer.tile_h,
                    &mut store,
                    &mut decoded_tile_count,
                    limits.max_decoded_tiles,
                )? {
                    Some(res) => res,
                    None => {
                        push_unsupported_sel(&mut diagnostics);
                        continue;
                    }
                }
            } else if blob.is_empty() && layer.tile_w == 0 && layer.tile_h == 0 {
                (Vec::new(), BTreeMap::new())
            } else if blob.len() >= 4 && &blob[0..4] == b"dpcm" {
                let mut probe_count = decoded_tile_count;
                match decode_and_store_lpix_tiles(
                    blob,
                    layer.tile_x,
                    layer.tile_y,
                    layer.tile_w,
                    layer.tile_h,
                    &mut store,
                    &mut probe_count,
                    limits.max_decoded_tiles,
                ) {
                    Ok((deltas, _)) => {
                        decoded_tile_count = probe_count;
                        let mut bt = BTreeMap::new();
                        for d in &deltas {
                            if let Some(tid) = d.after {
                                bt.insert(d.coord, tid);
                            }
                        }
                        (deltas, bt)
                    }
                    Err(StorageError::CorruptData(_)) => {
                        match decode_and_store_sel_layer_tiles(
                            blob,
                            layer.tile_x,
                            layer.tile_y,
                            layer.tile_w,
                            layer.tile_h,
                            &mut store,
                            &mut decoded_tile_count,
                            limits.max_decoded_tiles,
                        )? {
                            Some(res) => res,
                            None => {
                                push_unsupported_sel(&mut diagnostics);
                                continue;
                            }
                        }
                    }
                    Err(err) => return Err(err),
                }
            } else {
                match decode_and_store_sel_layer_tiles(
                    blob,
                    layer.tile_x,
                    layer.tile_y,
                    layer.tile_w,
                    layer.tile_h,
                    &mut store,
                    &mut decoded_tile_count,
                    limits.max_decoded_tiles,
                )? {
                    Some(res) => res,
                    None => {
                        push_unsupported_sel(&mut diagnostics);
                        continue;
                    }
                }
            }
        } else {
            (Vec::new(), BTreeMap::new())
        };

        if is_effectively_visible(
            layer.visible,
            parent_sai_id,
            &sel_parent_by_id,
            &layer_visible_by_id,
        ) && selection_layer_fallback_mask.is_none()
            && !tile_bt.is_empty()
        {
            let candidate = SelectionMask::from_layer_alpha(
                &tile_bt,
                store.pool(),
                header.width,
                header.height,
            );
            if !candidate.is_empty() {
                selection_layer_fallback_mask = Some(candidate);
            }
        }

        diagnostics.push(Sai2ImportDiagnostic {
            severity: Sai2ImportDiagnosticSeverity::Info,
            code: "selection_layer_imported".to_owned(),
            layer_id: Some(layer.layer_id),
            layer_name: Some(sel_name.clone()),
            message: format!(
                "Imported SAI2 standalone selection layer '{sel_name}' as hidden selection source."
            ),
        });

        let nid = store.alloc_node_id();
        indexed_candidates.push((
            orig_idx,
            PreparedLayer {
                sai_id: layer.layer_id,
                parent_sai_id,
                node_id: nid,
                kind: PreparedKind::SelectionLayer {
                    deltas,
                    _originally_visible: layer.visible,
                },
                name: sel_name,
                visible: false,
                opacity: layer.opacity,
                blend_mode,
                clipping_mask: false,
                lock_alpha: layer.lock_alpha,
                watercolor_fringe: 0.0,
                watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
                locked: layer.locked,
                selection_source: true,
                paper_texture: None,
                mask_tiles: None,
            },
        ));
    }

    indexed_candidates.sort_by_key(|(idx, _)| *idx);
    let mut import_candidates: Vec<PreparedLayer> = indexed_candidates
        .into_iter()
        .map(|(_, layer)| layer)
        .collect();

    // Handle standalone document-level `pers`/`pgrd`/`rulr` chunks not already attached to a `layr` entry.
    for (oid, blob) in top_pers_chunks {
        if consumed_pers_ids.contains(&oid) {
            continue;
        }
        if let Some(spec) = decode_pers_chunk(blob, header.width, header.height) {
            let nid = store.alloc_node_id();
            import_candidates.push(PreparedLayer {
                sai_id: 0x8000_0000u32.wrapping_add(oid),
                parent_sai_id: 0,
                node_id: nid,
                kind: PreparedKind::Ruler(spec),
                name: format!("SAI2 透视尺 {oid}"),
                visible: true,
                opacity: 1.0,
                blend_mode: BlendMode::Normal,
                clipping_mask: false,
                lock_alpha: false,
                watercolor_fringe: 0.0,
                watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
                locked: false,
                selection_source: false,
                paper_texture: None,
                mask_tiles: None,
            });
        } else {
            diagnostics.push(Sai2ImportDiagnostic {
                severity: Sai2ImportDiagnosticSeverity::Warning,
                code: "perspective_ruler_unsupported_variant".to_owned(),
                layer_id: Some(oid),
                layer_name: None,
                message: format!(
                    "SAI2 perspective ruler chunk (id={oid}) uses an undocumented layout and was omitted."
                ),
            });
        }
    }

    for (oid, blob) in top_sel_chunks {
        if !consumed_sel_ids.contains(&oid) {
            selection_chunks.push(blob);
        }
    }

    // Resolve and validate parent hierarchy in O(N) with a bounded nesting depth limit.
    let mut resolved_parent_sai =
        resolve_and_validate_hierarchy(&import_candidates, &mut diagnostics)?;

    let has_decodable_paint = import_candidates.iter().any(|l| match &l.kind {
        PreparedKind::Raster(deltas) => !deltas.is_empty(),
        PreparedKind::Vector { strokes, .. } => !strokes.is_empty(),
        PreparedKind::Group | PreparedKind::Ruler(_) | PreparedKind::SelectionLayer { .. } => false,
    });
    let has_any_editable_structure = import_candidates.iter().any(|l| {
        matches!(
            l.kind,
            PreparedKind::Raster(_) | PreparedKind::Vector { .. } | PreparedKind::Group
        )
    });

    let mut imported_layer_count = 0usize;
    let mut imported_vector_layer_count = 0usize;
    let mut imported_group_count = 0usize;
    let mut imported_mask_count = 0usize;
    let mut imported_ruler_count = 0usize;
    let mut imported_selection_layer_count = 0usize;
    let mut used_integrated_fallback = false;

    if !has_decodable_paint && (!has_any_editable_structure || has_omitted_paint_layer) {
        if let Some(blob) = intg_blob {
            let deltas = decode_and_store_intg_tiles(
                blob,
                &header,
                &mut store,
                &mut decoded_tile_count,
                limits.max_decoded_tiles,
            )?;
            let nid = store.alloc_node_id();
            tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: nid,
                parent: NodeId(0),
                index: None,
                name: "SAI2 合并画布".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta {
                    role: SemanticRole::Background,
                    ..Default::default()
                },
            }));
            if !deltas.is_empty() {
                tx_cmds.push(KernelCommand::PatchRasterTiles {
                    layer_id: nid,
                    deltas,
                    source_meta: None,
                });
            }
            imported_layer_count = 1;
            used_integrated_fallback = true;
            diagnostics.push(Sai2ImportDiagnostic {
                severity: Sai2ImportDiagnosticSeverity::Warning,
                code: "integrated_composite_fallback".to_owned(),
                layer_id: None,
                layer_name: None,
                message: "No decodable painted layers were found; imported flattened SAI2 integrated canvas ('intg').".to_owned(),
            });
        }
    }

    if used_integrated_fallback {
        for layer in import_candidates.into_iter().rev() {
            match layer.kind {
                PreparedKind::Ruler(spec) => {
                    let nid = layer.node_id;
                    imported_ruler_count += 1;
                    tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: nid,
                        parent: NodeId(0),
                        index: None,
                        name: layer.name,
                        kind: NodeKind::Ruler(spec),
                        semantic: SemanticMeta::default(),
                    }));
                    tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: nid,
                        patch: saier_command::NodePropsPatch {
                            visible: Some(layer.visible),
                            opacity: Some(layer.opacity),
                            blend_mode: Some(layer.blend_mode),
                            locked: Some(layer.locked),
                            ..Default::default()
                        },
                    }));
                }
                PreparedKind::SelectionLayer { deltas, .. } => {
                    let nid = layer.node_id;
                    imported_selection_layer_count += 1;
                    tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: nid,
                        parent: NodeId(0),
                        index: None,
                        name: layer.name,
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta {
                            tags: vec!["sai2_selection".to_owned()],
                            ..Default::default()
                        },
                    }));
                    tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: nid,
                        patch: saier_command::NodePropsPatch {
                            visible: Some(false),
                            opacity: Some(layer.opacity),
                            blend_mode: Some(layer.blend_mode),
                            locked: Some(layer.locked),
                            selection_source: Some(true),
                            ..Default::default()
                        },
                    }));
                    if !deltas.is_empty() {
                        tx_cmds.push(KernelCommand::PatchRasterTiles {
                            layer_id: nid,
                            deltas,
                            source_meta: None,
                        });
                    }
                }
                _ => {}
            }
        }
    } else {
        if let Some(bg_rgb) = canvas_background_srgb(&header) {
            emit_canvas_background_layer(
                &header,
                bg_rgb,
                &mut store,
                &mut decoded_tile_count,
                limits.max_decoded_tiles,
                &mut tx_cmds,
            )?;
        }

        let mut children_by_parent: HashMap<u32, Vec<PreparedLayer>> = HashMap::new();
        for layer in import_candidates {
            let pid = resolved_parent_sai.remove(&layer.sai_id).unwrap_or(0);
            children_by_parent.entry(pid).or_default().push(layer);
        }
        for siblings in children_by_parent.values_mut() {
            siblings.reverse();
            let ordered =
                preserve_clipping_chains_around_selection_layers(std::mem::take(siblings));
            *siblings = ordered;
            siblings.reverse();
        }

        emit_children_reversed_iterative(
            &mut children_by_parent,
            &mut tx_cmds,
            &mut imported_layer_count,
            &mut imported_vector_layer_count,
            &mut imported_group_count,
            &mut imported_mask_count,
            &mut imported_ruler_count,
            &mut imported_selection_layer_count,
        );
    }

    let selection_mask = match decode_selection_mask_chunks(
        &selection_chunks,
        header.width,
        header.height,
        &mut store,
        &mut decoded_tile_count,
        limits.max_decoded_tiles,
        &mut diagnostics,
    )? {
        DecodedSelectionChunks::Mask(mask) => Some(mask),
        DecodedSelectionChunks::ExplicitEmpty => None,
        DecodedSelectionChunks::Absent => selection_layer_fallback_mask,
    };

    if !tx_cmds.is_empty() {
        store
            .commit(
                "main",
                "导入 PaintTool SAI 2 工程",
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: "导入 SAI2".to_owned(),
                    author: AuthorKind::Human,
                    commands: tx_cmds,
                },
            )
            .map_err(|e| StorageError::InvalidFormat(format!("failed to build SAI2 scene: {e}")))?;
    }

    Ok(Sai2ImportOutcome {
        store,
        report: Sai2ImportReport {
            width: header.width,
            height: header.height,
            dpi: header.dpi,
            imported_layer_count,
            imported_vector_layer_count,
            imported_group_count,
            imported_mask_count,
            imported_ruler_count,
            imported_selection_layer_count,
            used_integrated_fallback,
            diagnostics,
        },
        selection_mask,
    })
}

fn resolve_and_validate_hierarchy(
    candidates: &[PreparedLayer],
    diagnostics: &mut Vec<Sai2ImportDiagnostic>,
) -> Result<HashMap<u32, u32>, StorageError> {
    let mut parent_map: HashMap<u32, u32> = HashMap::with_capacity(candidates.len());
    let mut name_map: HashMap<u32, &str> = HashMap::with_capacity(candidates.len());
    let mut group_ids: HashSet<u32> = HashSet::new();

    for l in candidates {
        parent_map.insert(l.sai_id, l.parent_sai_id);
        name_map.insert(l.sai_id, l.name.as_str());
        if matches!(l.kind, PreparedKind::Group) {
            group_ids.insert(l.sai_id);
        }
    }

    let mut depth_cache: HashMap<u32, usize> = HashMap::with_capacity(candidates.len());
    let mut resolved = HashMap::with_capacity(candidates.len());

    for l in candidates {
        let mut chain: Vec<u32> = Vec::new();
        let mut in_chain: HashSet<u32> = HashSet::new();
        let mut cur = l.sai_id;
        let mut base_depth = 0usize;

        loop {
            if let Some(&cached_d) = depth_cache.get(&cur) {
                base_depth = cached_d;
                break;
            }
            in_chain.insert(cur);
            chain.push(cur);

            let p = parent_map.get(&cur).copied().unwrap_or(0);
            if p == 0 {
                break;
            }
            if !group_ids.contains(&p) || in_chain.contains(&p) {
                // Missing parent or cycle back-edge: break cleanly at `cur` -> root (0).
                parent_map.insert(cur, 0);
                diagnostics.push(Sai2ImportDiagnostic {
                    severity: Sai2ImportDiagnosticSeverity::Warning,
                    code: "orphaned_layer_parent".to_owned(),
                    layer_id: Some(cur),
                    layer_name: name_map.get(&cur).map(|s| (*s).to_owned()),
                    message: format!(
                        "Layer '{}' referenced missing or cyclic parent folder ({p}); placed at document root.",
                        name_map.get(&cur).copied().unwrap_or("")
                    ),
                });
                break;
            }
            if chain.len() > MAX_FOLDER_DEPTH + 1 {
                return Err(StorageError::InvalidFormat(format!(
                    "SAI2 folder nesting depth exceeds safety limit ({MAX_FOLDER_DEPTH})"
                )));
            }
            cur = p;
        }

        let total_depth = base_depth + chain.len();
        if total_depth > MAX_FOLDER_DEPTH + 1 {
            return Err(StorageError::InvalidFormat(format!(
                "SAI2 folder nesting depth exceeds safety limit ({MAX_FOLDER_DEPTH})"
            )));
        }

        for (offset, &node_id) in chain.iter().rev().enumerate() {
            depth_cache.insert(node_id, base_depth + offset + 1);
        }
        resolved.insert(l.sai_id, parent_map.get(&l.sai_id).copied().unwrap_or(0));
    }

    Ok(resolved)
}

fn preserve_clipping_chains_around_selection_layers(
    bottom_to_top: Vec<PreparedLayer>,
) -> Vec<PreparedLayer> {
    let len = bottom_to_top.len();
    let mut is_clipped_after: Vec<bool> = vec![false; len];
    let mut next_real_clipped = false;
    for (i, layer) in bottom_to_top.iter().enumerate().rev() {
        if !matches!(
            layer.kind,
            PreparedKind::Ruler(_) | PreparedKind::SelectionLayer { .. }
        ) {
            next_real_clipped = layer.clipping_mask;
        }
        is_clipped_after[i] = next_real_clipped;
    }

    let mut out = Vec::with_capacity(len);
    let mut deferred_selections: Vec<PreparedLayer> = Vec::new();
    for (i, layer) in bottom_to_top.into_iter().enumerate() {
        if matches!(layer.kind, PreparedKind::SelectionLayer { .. }) {
            if is_clipped_after[i] {
                deferred_selections.push(layer);
            } else {
                out.push(layer);
            }
        } else if matches!(layer.kind, PreparedKind::Ruler(_)) || layer.clipping_mask {
            out.push(layer);
        } else {
            out.append(&mut deferred_selections);
            out.push(layer);
        }
    }
    out.append(&mut deferred_selections);
    out
}

#[allow(clippy::too_many_arguments)]
fn emit_children_reversed_iterative(
    children_by_parent: &mut HashMap<u32, Vec<PreparedLayer>>,
    tx_cmds: &mut Vec<KernelCommand>,
    imported_layer_count: &mut usize,
    imported_vector_layer_count: &mut usize,
    imported_group_count: &mut usize,
    imported_mask_count: &mut usize,
    imported_ruler_count: &mut usize,
    imported_selection_layer_count: &mut usize,
) {
    let mut stack: Vec<(NodeId, PreparedLayer)> = Vec::new();
    if let Some(root_children) = children_by_parent.remove(&0) {
        // Push in top-to-bottom order so `pop()` emits bottom-to-top.
        for child in root_children {
            stack.push((NodeId(0), child));
        }
    }

    while let Some((parent_nid, layer)) = stack.pop() {
        let sai_id = layer.sai_id;
        let nid = layer.node_id;
        let is_group = matches!(layer.kind, PreparedKind::Group);
        let is_selection_layer = matches!(layer.kind, PreparedKind::SelectionLayer { .. });

        let node_kind = match &layer.kind {
            PreparedKind::Group => {
                *imported_group_count += 1;
                NodeKind::Group
            }
            PreparedKind::Raster(_) => {
                *imported_layer_count += 1;
                NodeKind::Raster
            }
            PreparedKind::SelectionLayer { .. } => {
                *imported_selection_layer_count += 1;
                NodeKind::Raster
            }
            PreparedKind::Vector { .. } => {
                *imported_vector_layer_count += 1;
                NodeKind::Vector
            }
            PreparedKind::Ruler(spec) => {
                *imported_ruler_count += 1;
                NodeKind::Ruler(spec.clone())
            }
        };

        let semantic = if is_selection_layer {
            SemanticMeta {
                tags: vec!["sai2_selection".to_owned()],
                ..Default::default()
            }
        } else {
            SemanticMeta::default()
        };

        tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: nid,
            parent: parent_nid,
            index: None,
            name: layer.name,
            kind: node_kind,
            semantic,
        }));
        tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
            node_id: nid,
            patch: saier_command::NodePropsPatch {
                visible: Some(layer.visible),
                opacity: Some(layer.opacity),
                blend_mode: Some(layer.blend_mode),
                clipping_mask: Some(layer.clipping_mask),
                lock_alpha: Some(layer.lock_alpha),
                watercolor_fringe: Some(layer.watercolor_fringe),
                watercolor_fringe_radius: Some(layer.watercolor_fringe_radius),
                locked: Some(layer.locked),
                selection_source: Some(layer.selection_source),
                paper_texture: layer.paper_texture.map(Some),
                ..Default::default()
            },
        }));

        match layer.kind {
            PreparedKind::Raster(deltas) | PreparedKind::SelectionLayer { deltas, .. } => {
                if !deltas.is_empty() {
                    tx_cmds.push(KernelCommand::PatchRasterTiles {
                        layer_id: nid,
                        deltas,
                        source_meta: None,
                    });
                }
            }
            PreparedKind::Vector {
                strokes,
                tile_deltas,
            } => {
                let ops = strokes.into_iter().map(VectorOp::AddStroke).collect();
                tx_cmds.push(KernelCommand::MutateVectorStrokes {
                    layer_id: nid,
                    ops,
                    tile_deltas,
                });
            }
            PreparedKind::Group | PreparedKind::Ruler(_) => {}
        }

        if let Some((mask_enabled, init_fill)) = layer.mask_tiles {
            *imported_mask_count += 1;
            tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                node_id: nid,
                enabled: mask_enabled,
                clear_mask: false,
                init_fill_tiles: Some(init_fill),
            }));
        }

        if is_group {
            if let Some(sub_children) = children_by_parent.remove(&sai_id) {
                for sub in sub_children {
                    stack.push((nid, sub));
                }
            }
        }
    }
}

fn canvas_background_srgb(header: &Sai2Header) -> Option<[u8; 3]> {
    match header.canvas_bg_flags & 7 {
        0 => None,
        1 => Some([255, 255, 255]),
        _ => {
            let c = header.canvas_bg_color;
            Some([
                ((c >> 16) & 0xff) as u8,
                ((c >> 8) & 0xff) as u8,
                (c & 0xff) as u8,
            ])
        }
    }
}

fn emit_canvas_background_layer(
    header: &Sai2Header,
    rgb: [u8; 3],
    store: &mut DocumentStore,
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
    tx_cmds: &mut Vec<KernelCommand>,
) -> Result<(), StorageError> {
    let px_val = [
        f32_to_u16(srgb_u8_to_linear(rgb[0])),
        f32_to_u16(srgb_u8_to_linear(rgb[1])),
        f32_to_u16(srgb_u8_to_linear(rgb[2])),
        65_535u16,
    ];
    let tiles_x = header.width.div_ceil(TILE_SIZE);
    let tiles_y = header.height.div_ceil(TILE_SIZE);

    let mut full_tile_id: Option<TileId> = None;
    let mut right_edge_id: Option<TileId> = None;
    let mut bottom_edge_id: Option<TileId> = None;
    let mut corner_id: Option<TileId> = None;
    let mut deltas = Vec::new();

    for ty in 0..tiles_y {
        let bh = (header.height - ty * TILE_SIZE).min(TILE_SIZE);
        for tx in 0..tiles_x {
            let bw = (header.width - tx * TILE_SIZE).min(TILE_SIZE);
            let coord = TileCoord {
                x: tx as i32,
                y: ty as i32,
            };
            let tid_opt = match (bw == TILE_SIZE, bh == TILE_SIZE) {
                (true, true) => {
                    if full_tile_id.is_none() {
                        bump_tile_budget(decoded_tile_count, max_decoded_tiles)?;
                        let buf = TileBuffer::from_raw_pixels(vec![
                            px_val;
                            (TILE_SIZE as usize)
                                * (TILE_SIZE as usize)
                        ])
                        .expect("tile pixel count matches TILE_SIZE^2");
                        full_tile_id = store.pool_mut().insert(buf);
                    }
                    full_tile_id
                }
                (false, true) => {
                    if right_edge_id.is_none() {
                        right_edge_id = Some(insert_partial_solid_tile(
                            store,
                            bw,
                            bh,
                            px_val,
                            decoded_tile_count,
                            max_decoded_tiles,
                        )?);
                    }
                    right_edge_id
                }
                (true, false) => {
                    if bottom_edge_id.is_none() {
                        bottom_edge_id = Some(insert_partial_solid_tile(
                            store,
                            bw,
                            bh,
                            px_val,
                            decoded_tile_count,
                            max_decoded_tiles,
                        )?);
                    }
                    bottom_edge_id
                }
                (false, false) => {
                    if corner_id.is_none() {
                        corner_id = Some(insert_partial_solid_tile(
                            store,
                            bw,
                            bh,
                            px_val,
                            decoded_tile_count,
                            max_decoded_tiles,
                        )?);
                    }
                    corner_id
                }
            };
            if let Some(tid) = tid_opt {
                deltas.push(TileDelta {
                    coord,
                    before: None,
                    after: Some(tid),
                });
            }
        }
    }

    let bg_id = store.alloc_node_id();
    tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
        id: bg_id,
        parent: NodeId(0),
        index: None,
        name: "SAI2 画布背景".to_owned(),
        kind: NodeKind::Raster,
        semantic: SemanticMeta {
            role: SemanticRole::Background,
            ..Default::default()
        },
    }));
    tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
        node_id: bg_id,
        patch: saier_command::NodePropsPatch {
            locked: Some(true),
            ..Default::default()
        },
    }));
    if !deltas.is_empty() {
        tx_cmds.push(KernelCommand::PatchRasterTiles {
            layer_id: bg_id,
            deltas,
            source_meta: None,
        });
    }
    Ok(())
}

fn insert_partial_solid_tile(
    store: &mut DocumentStore,
    bw: u32,
    bh: u32,
    px_val: [u16; 4],
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<TileId, StorageError> {
    bump_tile_budget(decoded_tile_count, max_decoded_tiles)?;
    let mut buf = TileBuffer::new_empty();
    for y in 0..bh {
        for x in 0..bw {
            buf.set_pixel(x, y, px_val);
        }
    }
    store.pool_mut().insert(buf).ok_or_else(|| {
        StorageError::CorruptData("unexpected empty solid background tile".to_owned())
    })
}

fn bump_tile_budget(
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<(), StorageError> {
    let next = decoded_tile_count.saturating_add(1);
    if next > max_decoded_tiles {
        return Err(StorageError::InvalidFormat(format!(
            "SAI2 decoded tile count ({next}) exceeds memory budget ({max_decoded_tiles})"
        )));
    }
    *decoded_tile_count = next;
    Ok(())
}

fn fallback_layer_name(raw: &str, prefix: &str, id: u32) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        format!("{prefix} {id}")
    } else {
        trimmed.to_owned()
    }
}

fn fourcc_display(tag: [u8; 4]) -> String {
    tag.iter()
        .map(|&b| {
            if b.is_ascii_graphic() || b == b' ' {
                char::from(b)
            } else {
                '.'
            }
        })
        .collect()
}

struct Sai2Header {
    canvas_bg_flags: u8,
    width: u32,
    height: u32,
    dpi: Option<f32>,
    table_count: u32,
    canvas_bg_color: u32,
}

#[derive(Copy, Clone)]
struct ChunkSpan {
    tag: [u8; 4],
    object_id: u32,
    start: usize,
    end: usize,
}

#[derive(Copy, Clone)]
struct MaskBounds {
    tile_x: i32,
    tile_y: i32,
    tile_w: u32,
    tile_h: u32,
}

#[derive(Copy, Clone)]
struct LmskDescriptor {
    mask_object_id: u32,
    bounds: MaskBounds,
    enabled: bool,
}

struct ParsedSai2Layer {
    layer_id: u32,
    _link_group_id: u32,
    explicit_parent_id: Option<u32>,
    parent_layer_id: Option<u32>,
    layer_type: [u8; 4],
    tile_x: i32,
    tile_y: i32,
    tile_w: u32,
    tile_h: u32,
    blend_mode: [u8; 4],
    opacity: f32,
    nesting_depth: u8,
    visible: bool,
    clipping_mask: bool,
    lock_alpha: bool,
    locked: bool,
    selection_source: bool,
    mask_enabled: bool,
    mask_bounds: Option<MaskBounds>,
    lmsk: Option<LmskDescriptor>,
    watercolor_fringe: f32,
    watercolor_fringe_radius: f32,
    has_layer_texture: bool,
    texture_name: Option<String>,
    texture_enabled: Option<bool>,
    texture_scale: Option<f32>,
    texture_strength: Option<f32>,
    name: String,
}

enum PreparedKind {
    Group,
    Raster(Vec<TileDelta>),
    SelectionLayer {
        deltas: Vec<TileDelta>,
        _originally_visible: bool,
    },
    Vector {
        strokes: Vec<VectorStroke>,
        tile_deltas: Vec<TileDelta>,
    },
    Ruler(RulerLayerSpec),
}

type StoredMaskTiles = (bool, Vec<(TileCoord, TileId)>);

struct PreparedLayer {
    sai_id: u32,
    parent_sai_id: u32,
    node_id: NodeId,
    kind: PreparedKind,
    name: String,
    visible: bool,
    opacity: f32,
    blend_mode: BlendMode,
    clipping_mask: bool,
    lock_alpha: bool,
    watercolor_fringe: f32,
    watercolor_fringe_radius: f32,
    locked: bool,
    selection_source: bool,
    paper_texture: Option<LayerPaperTexture>,
    mask_tiles: Option<StoredMaskTiles>,
}

fn parse_header(bytes: &[u8], max_canvas_dim: u32) -> Result<Sai2Header, StorageError> {
    if bytes.len() < SAI2_HEADER_LEN || &bytes[0..16] != SAI2_MAGIC {
        return Err(StorageError::InvalidFormat(
            "not a PaintTool SAI 2 file (missing SAI-CANVAS-TYPE0 header)".to_owned(),
        ));
    }

    let canvas_bg_flags = bytes[17];
    let width = read_u32_le(bytes, 20)?;
    let height = read_u32_le(bytes, 24)?;
    let dim_cap = max_canvas_dim.clamp(1, MAX_CANVAS_DIM);
    if width == 0 || height == 0 || width > dim_cap || height > dim_cap {
        return Err(StorageError::InvalidFormat(format!(
            "invalid SAI2 canvas dimensions {width}x{height} (limit {dim_cap})"
        )));
    }

    let printing_resolution_raw = read_u32_le(bytes, 28)?;
    let dpi = if printing_resolution_raw > 0 {
        let px_per_cm = f64::from(printing_resolution_raw) / 65_536.0;
        let d = (px_per_cm * 2.54) as f32;
        if d.is_finite() && d >= 1.0 {
            Some(d.clamp(1.0, 2400.0))
        } else {
            None
        }
    } else {
        None
    };

    let table_count = read_u32_le(bytes, 32)?;
    if table_count > MAX_TABLE_COUNT {
        return Err(StorageError::InvalidFormat(format!(
            "SAI2 chunk table count {table_count} exceeds safety limit"
        )));
    }
    let canvas_bg_color = read_u32_le(bytes, 56)?;

    Ok(Sai2Header {
        canvas_bg_flags,
        width,
        height,
        dpi,
        table_count,
        canvas_bg_color,
    })
}

fn parse_chunk_table(bytes: &[u8], header: &Sai2Header) -> Result<Vec<ChunkSpan>, StorageError> {
    let table_bytes = (header.table_count as usize)
        .checked_mul(SAI2_CHUNK_ENTRY_LEN)
        .ok_or_else(|| StorageError::InvalidFormat("SAI2 chunk table overflow".to_owned()))?;
    let table_end = SAI2_HEADER_LEN.checked_add(table_bytes).ok_or_else(|| {
        StorageError::InvalidFormat("SAI2 chunk table offset overflow".to_owned())
    })?;
    if table_end > bytes.len() {
        return Err(StorageError::InvalidFormat(
            "truncated SAI2 chunk table".to_owned(),
        ));
    }

    struct RawEntry {
        index: usize,
        tag: [u8; 4],
        object_id: u32,
        offset: usize,
    }

    let mut entries = Vec::with_capacity(header.table_count as usize);
    for i in 0..(header.table_count as usize) {
        let base = SAI2_HEADER_LEN + i * SAI2_CHUNK_ENTRY_LEN;
        let tag = [
            bytes[base],
            bytes[base + 1],
            bytes[base + 2],
            bytes[base + 3],
        ];
        let object_id = read_u32_le(bytes, base + 4)?;
        let offset_u64 = read_u64_le(bytes, base + 8)?;
        let offset = usize::try_from(offset_u64).map_err(|_| {
            StorageError::InvalidFormat("SAI2 chunk offset exceeds address space".to_owned())
        })?;
        if offset < table_end || offset > bytes.len() {
            return Err(StorageError::InvalidFormat(format!(
                "invalid SAI2 chunk offset {offset} for '{}'",
                fourcc_display(tag)
            )));
        }
        entries.push(RawEntry {
            index: i,
            tag,
            object_id,
            offset,
        });
    }

    let mut sorted_indices: Vec<usize> = (0..entries.len()).collect();
    sorted_indices.sort_by_key(|&idx| (entries[idx].offset, entries[idx].index));

    let mut spans = vec![None; entries.len()];
    for pos in 0..sorted_indices.len() {
        let cur_idx = sorted_indices[pos];
        let start = entries[cur_idx].offset;
        let end = if pos + 1 < sorted_indices.len() {
            entries[sorted_indices[pos + 1]].offset
        } else {
            bytes.len()
        };
        if end < start || end > bytes.len() {
            return Err(StorageError::CorruptData(
                "corrupted SAI2 chunk span bounds".to_owned(),
            ));
        }
        spans[cur_idx] = Some(ChunkSpan {
            tag: entries[cur_idx].tag,
            object_id: entries[cur_idx].object_id,
            start,
            end,
        });
    }

    Ok(spans.into_iter().flatten().collect())
}

fn parse_layr_chunk(blob: &[u8]) -> Result<ParsedSai2Layer, StorageError> {
    if blob.len() < SAI2_LAYR_HEADER_LEN || &blob[0..4] != b"layr" {
        return Err(StorageError::InvalidFormat(
            "invalid or truncated SAI2 'layr' chunk".to_owned(),
        ));
    }

    let layer_id = read_u32_le(blob, 4)?;
    // Linked layers can belong to different folders. Folder nesting comes from flags or pfid.
    let link_group_id = read_u32_le(blob, 8)?;
    let name_number = read_u32_le(blob, 12)?;
    let layer_type = [blob[16], blob[17], blob[18], blob[19]];
    let _origin_x = read_i32_le(blob, 20)?;
    let _origin_y = read_i32_le(blob, 24)?;
    let tile_x = read_i32_le(blob, 28)?;
    let tile_y = read_i32_le(blob, 32)?;
    let tile_w = read_u32_le(blob, 36)?;
    let tile_h = read_u32_le(blob, 40)?;
    let blend_mode = [blob[44], blob[45], blob[46], blob[47]];
    let opacity_raw = read_u32_le(blob, 48)?;
    let flags = read_u32_le(blob, 52)?;

    if tile_w > MAX_SUBTILE_GRID_DIM || tile_h > MAX_SUBTILE_GRID_DIM {
        return Err(StorageError::InvalidFormat(format!(
            "SAI2 layer {layer_id} subtile grid {tile_w}x{tile_h} exceeds safety limit"
        )));
    }

    let opacity = (f32::from(opacity_raw.min(100) as u8) / 100.0).clamp(0.0, 1.0);
    let nesting_depth = flags.to_le_bytes()[0];
    let mut lock_alpha = (flags & 0x0000_0100) != 0;
    let mut visible = (flags & 0x0001_0000) != 0;
    let mut clipping_mask = (flags & 0x0100_0000) != 0;
    let locked = (flags & 0x0008_0000) != 0;
    let selection_source = (flags & 0x0010_0000) != 0;
    let mut mask_enabled = (flags & 0x0020_0000) == 0;

    let mut explicit_parent_id = None;
    let mut parent_layer_id = None;
    let mut mask_bounds = None;
    let mut lmsk = None;
    let mut watercolor_fringe = 0.0_f32;
    let mut watercolor_fringe_radius = DEFAULT_WATERCOLOR_FRINGE_RADIUS;
    let mut has_layer_texture = false;
    let mut texture_name = None;
    let mut texture_enabled = None;
    let mut texture_scale = None;
    let mut texture_strength = None;
    let mut name = String::new();

    let mut pos = SAI2_LAYR_HEADER_LEN;
    while pos + 4 <= blob.len() {
        let param_tag = [blob[pos], blob[pos + 1], blob[pos + 2], blob[pos + 3]];
        pos += 4;
        if param_tag == [0, 0, 0, 0] {
            break;
        }
        if pos + 4 > blob.len() {
            return Err(StorageError::CorruptData(format!(
                "truncated SAI2 layer parameter '{}' length",
                fourcc_display(param_tag)
            )));
        }
        let plen = read_u32_le(blob, pos)? as usize;
        pos += 4;
        let end = pos.checked_add(plen).ok_or_else(|| {
            StorageError::CorruptData("SAI2 layer parameter length overflow".to_owned())
        })?;
        if end > blob.len() {
            return Err(StorageError::CorruptData(format!(
                "truncated SAI2 layer parameter '{}' payload",
                fourcc_display(param_tag)
            )));
        }
        let val = &blob[pos..end];
        pos = end;

        match &param_tag {
            b"name" => name = decode_sai2_name(val),
            b"pfid" => {
                if val.len() >= 4 {
                    let pid = read_u32_le(val, 0)?;
                    if pid != 0 {
                        explicit_parent_id = Some(pid);
                    }
                }
            }
            b"plid" => {
                if val.len() >= 4 {
                    let pid = read_u32_le(val, 0)?;
                    if pid != 0 {
                        parent_layer_id = Some(pid);
                    }
                }
            }
            b"lmsk" => {
                if val.len() == 24 {
                    let mask_object_id = read_u32_le(val, 0)?;
                    let mtx = read_i32_le(val, 4)?;
                    let mty = read_i32_le(val, 8)?;
                    let mtw = read_u32_le(val, 12)?;
                    let mth = read_u32_le(val, 16)?;
                    if mtw > MAX_SUBTILE_GRID_DIM || mth > MAX_SUBTILE_GRID_DIM {
                        return Err(StorageError::InvalidFormat(format!(
                            "SAI2 layer {layer_id} mask grid {mtw}x{mth} exceeds safety limit"
                        )));
                    }
                    let enabled = val[20] != 0 && val[21] != 0;
                    lmsk = Some(LmskDescriptor {
                        mask_object_id,
                        bounds: MaskBounds {
                            tile_x: mtx,
                            tile_y: mty,
                            tile_w: mtw,
                            tile_h: mth,
                        },
                        enabled,
                    });
                }
            }
            b"frng" | b"peff" => {
                if val.len() >= 12 {
                    let w0 = read_u32_le(val, 0)?;
                    let w1 = read_u32_le(val, 4)?;
                    let w2 = read_u32_le(val, 8)?;
                    if w0 <= 1 && w1 <= 100 && w2 <= 64 {
                        let enabled = w0 != 0;
                        let strength = (w1 as f32 / 100.0).clamp(0.0, 1.0);
                        watercolor_fringe = if enabled { strength } else { 0.0 };
                        watercolor_fringe_radius = if w2 > 0 {
                            clamp_watercolor_fringe_radius(w2 as f32)
                        } else {
                            DEFAULT_WATERCOLOR_FRINGE_RADIUS
                        };
                        continue;
                    }
                }
                if val.len() >= 3 {
                    let enabled = val[0] != 0;
                    let strength = f32::from(val[1].min(100)) / 100.0;
                    watercolor_fringe = if enabled { strength } else { 0.0 };
                    watercolor_fringe_radius = if val[2] > 0 {
                        clamp_watercolor_fringe_radius(f32::from(val[2]))
                    } else {
                        DEFAULT_WATERCOLOR_FRINGE_RADIUS
                    };
                } else if val.len() == 2 {
                    let enabled = val[0] != 0;
                    let strength = f32::from(val[1].min(100)) / 100.0;
                    watercolor_fringe = if enabled { strength } else { 0.0 };
                    watercolor_fringe_radius = LEGACY_WATERCOLOR_FRINGE_RADIUS;
                }
            }
            b"mpar" | b"mask" => {
                if val.len() >= 16 {
                    let mtx = read_i32_le(val, 0)?;
                    let mty = read_i32_le(val, 4)?;
                    let mtw = read_u32_le(val, 8)?;
                    let mth = read_u32_le(val, 12)?;
                    if mtw <= MAX_SUBTILE_GRID_DIM && mth <= MAX_SUBTILE_GRID_DIM {
                        mask_bounds = Some(MaskBounds {
                            tile_x: mtx,
                            tile_y: mty,
                            tile_w: mtw,
                            tile_h: mth,
                        });
                    }
                    if val.len() >= 17 {
                        mask_enabled = val[16] != 0;
                    }
                }
            }
            b"lclp" | b"clip" => {
                if !val.is_empty() {
                    clipping_mask = val[0] != 0;
                }
            }
            b"lopa" => {
                if !val.is_empty() {
                    lock_alpha = val[0] != 0;
                }
            }
            b"lhid" => {
                if !val.is_empty() {
                    visible = val[0] == 0;
                }
            }
            b"vis " => {
                if !val.is_empty() {
                    visible = val[0] != 0;
                }
            }
            b"texn" => {
                if let Some(decoded) = decode_sai2_texture_name(val) {
                    has_layer_texture = true;
                    texture_name = Some(decoded);
                }
            }
            b"texp" => {
                let (en, sc, st) = decode_sai2_texp(val);
                if en.is_some() || sc.is_some() || st.is_some() {
                    has_layer_texture = true;
                }
                if let Some(v) = en {
                    texture_enabled = Some(v);
                }
                if let Some(v) = sc {
                    texture_scale = Some(v);
                }
                if let Some(v) = st {
                    texture_strength = Some(v);
                }
            }
            _ => {}
        }
    }

    Ok(ParsedSai2Layer {
        layer_id,
        _link_group_id: link_group_id,
        explicit_parent_id,
        parent_layer_id,
        layer_type,
        tile_x,
        tile_y,
        tile_w,
        tile_h,
        blend_mode,
        opacity,
        nesting_depth,
        visible,
        clipping_mask,
        lock_alpha,
        locked,
        selection_source,
        mask_enabled,
        mask_bounds,
        lmsk,
        watercolor_fringe,
        watercolor_fringe_radius,
        has_layer_texture,
        texture_name,
        texture_enabled,
        texture_scale,
        texture_strength,
        name: format_sai2_layer_name(&name, name_number),
    })
}

fn decode_sai2_texture_name(val: &[u8]) -> Option<String> {
    if val.len() >= 2 {
        let char_count = u16::from_le_bytes([val[0], val[1]]) as usize;
        if char_count > 0 && 2 + char_count.saturating_mul(2) == val.len() {
            let units: Vec<u16> = val[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&u| u != 0)
                .collect();
            let decoded = String::from_utf16_lossy(&units).trim().to_owned();
            if !decoded.is_empty() {
                return Some(decoded);
            }
        }
    }

    if val.len() >= 4
        && val.len().is_multiple_of(2)
        && val
            .as_chunks::<2>()
            .0
            .iter()
            .all(|c| c[1] == 0 && (c[0] == 0 || (0x20..=0x7e).contains(&c[0])))
        && val.as_chunks::<2>().0.iter().any(|c| c[0] != 0)
    {
        let units: Vec<u16> = val
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        let decoded = String::from_utf16_lossy(&units).trim().to_owned();
        if !decoded.is_empty() {
            return Some(decoded);
        }
    }

    let start = val.iter().position(|&b| b != 0).unwrap_or(val.len());
    let end = val
        .iter()
        .rposition(|&b| b != 0)
        .map_or(start, |idx| idx + 1);
    if start < end {
        if let Ok(utf8) = std::str::from_utf8(&val[start..end]) {
            let trimmed = utf8.trim();
            if !trimmed.is_empty() && !trimmed.chars().any(char::is_control) {
                return Some(trimmed.to_owned());
            }
        }
    }

    if val.len() >= 2 && val.len().is_multiple_of(2) {
        let units: Vec<u16> = val
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        let decoded = String::from_utf16_lossy(&units).trim().to_owned();
        if !decoded.is_empty() {
            return Some(decoded);
        }
    }

    None
}

fn decode_sai2_texp(val: &[u8]) -> (Option<bool>, Option<f32>, Option<f32>) {
    if val.len() >= 12 {
        if let (Ok(w0), Ok(w1), Ok(w2)) = (
            read_u32_le(val, 0),
            read_u32_le(val, 4),
            read_u32_le(val, 8),
        ) {
            if w0 <= 1 && w1 <= 1000 && w2 <= 100 {
                return (
                    Some(w0 != 0),
                    (w1 > 0).then(|| (w1 as f32 / 100.0).clamp(0.1, 10.0)),
                    Some((w2 as f32 / 100.0).clamp(0.0, 1.0)),
                );
            }
        }
    }
    if val.len() >= 8 {
        if let (Ok(w0), Ok(w1)) = (read_u32_le(val, 0), read_u32_le(val, 4)) {
            if w0 <= 1000 && w1 <= 100 {
                return (
                    None,
                    (w0 > 0).then(|| (w0 as f32 / 100.0).clamp(0.1, 10.0)),
                    Some((w1 as f32 / 100.0).clamp(0.0, 1.0)),
                );
            }
        }
        if let (Ok(f0), Ok(f1)) = (read_f32_le(val, 0), read_f32_le(val, 4)) {
            if f0.is_finite()
                && f1.is_finite()
                && (0.05..=20.0).contains(&f0)
                && (0.0..=1.0).contains(&f1)
            {
                return (None, Some(f0.clamp(0.1, 10.0)), Some(f1.clamp(0.0, 1.0)));
            }
        }
    }
    if val.len() >= 4 {
        let u0 = u16::from_le_bytes([val[0], val[1]]);
        let u1 = u16::from_le_bytes([val[2], val[3]]);
        if u0 > 0 && u0 <= 1000 && u1 <= 100 {
            return (
                None,
                Some((f32::from(u0) / 100.0).clamp(0.1, 10.0)),
                Some((f32::from(u1) / 100.0).clamp(0.0, 1.0)),
            );
        }
    }
    if val.len() == 2 {
        return (
            None,
            (val[1] > 0).then(|| (f32::from(val[1]) / 100.0).clamp(0.1, 10.0)),
            Some(f32::from(val[0].min(100)) / 100.0),
        );
    }
    if val.len() == 1 {
        return (None, None, Some(f32::from(val[0].min(100)) / 100.0));
    }
    (None, None, None)
}

fn map_sai2_texture_name_to_kind(name: &str) -> (&'static str, bool) {
    let lower = name.trim().to_ascii_lowercase();
    if lower.contains("canvas")
        || lower.contains("cnvs")
        || lower.contains("linen")
        || name.contains("画布")
        || name.contains("キャンバス")
    {
        ("canvas", true)
    } else if lower.contains("water")
        || lower.contains("wcol")
        || lower.contains("cold")
        || name.contains("水彩")
        || name.contains("荒目")
    {
        ("watercolor", true)
    } else if lower.contains("noise")
        || lower.contains("nois")
        || lower.contains("grain")
        || name.contains("噪点")
        || name.contains("ノイズ")
    {
        ("noise", true)
    } else if lower.contains("paper")
        || lower.contains("papr")
        || lower.contains("rough")
        || lower.contains("sketch")
        || name.contains("纸")
        || name.contains("紙")
    {
        ("paper", true)
    } else {
        ("paper", false)
    }
}

fn resolve_sai2_layer_paper_texture(
    layer: &ParsedSai2Layer,
    diagnostics: &mut Vec<Sai2ImportDiagnostic>,
) -> Option<LayerPaperTexture> {
    if !layer.has_layer_texture {
        return None;
    }
    if layer.texture_name.is_none()
        && layer.texture_strength.is_none()
        && layer.texture_scale.is_none()
        && layer.texture_enabled != Some(true)
    {
        return None;
    }
    if layer.texture_enabled == Some(false) || layer.texture_strength.is_some_and(|s| s <= 0.001) {
        return None;
    }
    let (kind, exact) = match layer.texture_name.as_deref() {
        Some(raw_name) => {
            let lower = raw_name.trim().to_ascii_lowercase();
            if matches!(lower.as_str(), "" | "none" | "无" | "なし") {
                return None;
            }
            map_sai2_texture_name_to_kind(raw_name)
        }
        None => ("paper", true),
    };
    if !exact {
        diagnostics.push(Sai2ImportDiagnostic {
            severity: Sai2ImportDiagnosticSeverity::Info,
            code: "layer_texture_approximated".to_owned(),
            layer_id: Some(layer.layer_id),
            layer_name: Some(layer.name.clone()),
            message: format!(
                "Layer paper texture '{}' on '{}' was approximated using '{kind}' preset.",
                layer.texture_name.as_deref().unwrap_or(""),
                layer.name
            ),
        });
    }
    Some(LayerPaperTexture {
        kind: kind.to_owned(),
        scale: layer
            .texture_scale
            .unwrap_or(1.0)
            .clamp(MIN_LAYER_PAPER_SCALE, MAX_LAYER_PAPER_SCALE),
        strength: layer.texture_strength.unwrap_or(0.35).clamp(0.0, 1.0),
    })
}

fn format_sai2_layer_name(raw: &str, name_number: u32) -> String {
    const COPY_FLAG: u32 = 1 << 31;
    let name = raw.trim();
    let number = name_number & !COPY_FLAG;
    if name.is_empty() || number == 0 {
        name.to_owned()
    } else if name_number & COPY_FLAG != 0 {
        format!("{name} ({number})")
    } else {
        format!("{name}{number}")
    }
}

fn decode_sai2_name(val: &[u8]) -> String {
    if val.len() >= 2 {
        let char_count = u16::from_le_bytes([val[0], val[1]]) as usize;
        let needed = char_count.saturating_mul(2);
        if char_count > 0 && 2 + needed <= val.len() {
            let units: Vec<u16> = val[2..2 + needed]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&u| u != 0)
                .collect();
            return String::from_utf16_lossy(&units);
        }
    }
    if val.len().is_multiple_of(2) && val.len() >= 2 {
        let units: Vec<u16> = val
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        let decoded = String::from_utf16_lossy(&units);
        if !decoded.is_empty() {
            return decoded;
        }
    }
    let nul_pos = val.iter().position(|&b| b == 0).unwrap_or(val.len());
    String::from_utf8_lossy(&val[..nul_pos]).into_owned()
}

fn sai2_to_blend_mode(tag: [u8; 4]) -> (BlendMode, bool) {
    match &tag {
        b"norm" => (BlendMode::Normal, true),
        b"pass" => (BlendMode::PassThrough, true),
        b"mul " | b"mul\0" | b"mult" => (BlendMode::Multiply, true),
        b"scrn" => (BlendMode::Screen, true),
        b"over" => (BlendMode::Overlay, true),
        b"add " | b"add\0" => (BlendMode::AddGlow, true),
        b"sub " | b"sub\0" => (BlendMode::LinearBurn, true),
        b"lumi" | b"shin" => (BlendMode::Shine, true),
        b"shad" => (BlendMode::Shade, true),
        b"lush" | b"adsb" => (BlendMode::ShadeShine, true),
        b"sbad" => (BlendMode::ShadeShine, false),
        b"bin " | b"cbin" => (BlendMode::BinaryColor, true),
        b"ddge" | b"cdge" => (BlendMode::ColorDodge, true),
        b"burn" | b"cbrn" => (BlendMode::ColorBurn, true),
        b"lbrn" => (BlendMode::LinearBurn, true),
        b"dark" => (BlendMode::Darken, true),
        b"lite" | b"ligh" | b"litn" => (BlendMode::Lighten, true),
        b"sflt" | b"slit" => (BlendMode::SoftLight, true),
        b"hdlt" | b"hlit" => (BlendMode::HardLight, true),
        b"glow" | b"lddg" => (BlendMode::AddGlow, true),
        b"hue " | b"hue\0" => (BlendMode::Hue, true),
        b"sat " | b"sat\0" => (BlendMode::Saturation, true),
        b"colr" | b"col " | b"col\0" => (BlendMode::Color, true),
        b"lum " | b"lum\0" => (BlendMode::Luminosity, true),
        _ => (BlendMode::Normal, false),
    }
}

// ---------------------------------------------------------------------------
// M8-02: SAI2 Vector Linework (`liwk`) & Perspective Ruler (`pers`) Decoders
// ---------------------------------------------------------------------------

struct Sai2StrokePoint {
    id: u32,
    position: [f64; 2],
    control_before: [f64; 2],
    control_after: [f64; 2],
    pressure: f32,
    width_scale: f32,
    flags: u32,
}

struct Sai2PressurePoint {
    segment_start_point_id: u32,
    curve_parameter: f64,
    pressure: f32,
    width_scale: f32,
}

struct Sai2DecodedStroke {
    color_rgba: [f32; 4],
    brush_size: f32,
    brush_density: Option<f32>,
    pen_tip_type: Option<u32>,
    origin: [f64; 2],
    points: Vec<Sai2StrokePoint>,
    pressure_points: Vec<Sai2PressurePoint>,
}

fn decode_liwk_chunk(blob: &[u8]) -> Result<Vec<Sai2DecodedStroke>, StorageError> {
    let mut strokes = Vec::new();
    let mut offset = 0usize;
    while offset + 4 <= blob.len() {
        let tag = [
            blob[offset],
            blob[offset + 1],
            blob[offset + 2],
            blob[offset + 3],
        ];
        if tag == [0, 0, 0, 0] {
            if blob[offset..].iter().any(|&b| b != 0) {
                return Err(StorageError::CorruptData(
                    "invalid SAI2 'liwk' trailing padding".to_owned(),
                ));
            }
            return Ok(strokes);
        }
        let len = read_u32_le(blob, offset + 4)? as usize;
        let start = offset + 8;
        let end = start
            .checked_add(len)
            .ok_or_else(|| StorageError::CorruptData("SAI2 'liwk' record overflow".to_owned()))?;
        let payload = blob
            .get(start..end)
            .ok_or_else(|| StorageError::CorruptData("truncated SAI2 'liwk' record".to_owned()))?;
        if &tag == b"strk" {
            if strokes.len() >= MAX_LIWK_STROKES_PER_LAYER {
                return Err(StorageError::InvalidFormat(
                    "SAI2 'liwk' stroke count exceeds safety limit".to_owned(),
                ));
            }
            strokes.push(decode_liwk_stroke_container(payload)?);
        }
        offset = end;
    }
    Err(StorageError::CorruptData(
        "SAI2 'liwk' chunk missing zero terminator".to_owned(),
    ))
}

fn decode_liwk_stroke_container(value: &[u8]) -> Result<Sai2DecodedStroke, StorageError> {
    if value.len() < 16 {
        return Err(StorageError::CorruptData(
            "truncated SAI2 'strk' container".to_owned(),
        ));
    }

    let mut offset = 8usize;
    let mut color_rgba = [0.0, 0.0, 0.0, 1.0];
    let mut brush_size = 4.0_f32;
    let mut brush_density = None;
    let mut pen_tip_type = None;

    loop {
        let tag = [
            *value.get(offset).ok_or_else(|| {
                StorageError::CorruptData("truncated 'strk' param tag".to_owned())
            })?,
            *value.get(offset + 1).ok_or_else(|| {
                StorageError::CorruptData("truncated 'strk' param tag".to_owned())
            })?,
            *value.get(offset + 2).ok_or_else(|| {
                StorageError::CorruptData("truncated 'strk' param tag".to_owned())
            })?,
            *value.get(offset + 3).ok_or_else(|| {
                StorageError::CorruptData("truncated 'strk' param tag".to_owned())
            })?,
        ];
        if tag == [0, 0, 0, 0] {
            offset += 4;
            break;
        }
        let plen = read_u32_le(value, offset + 4)? as usize;
        let start = offset + 8;
        let end = start
            .checked_add(plen)
            .ok_or_else(|| StorageError::CorruptData("SAI2 'strk' param overflow".to_owned()))?;
        let param = value
            .get(start..end)
            .ok_or_else(|| StorageError::CorruptData("truncated 'strk' param".to_owned()))?;
        match &tag {
            b"scol" => {
                if param.len() < 8 {
                    return Err(StorageError::CorruptData(
                        "truncated 'scol' color parameter".to_owned(),
                    ));
                }
                let b14 = u16::from_le_bytes([param[0], param[1]]);
                let g14 = u16::from_le_bytes([param[2], param[3]]);
                let r14 = u16::from_le_bytes([param[4], param[5]]);
                let a14 = u16::from_le_bytes([param[6], param[7]]);
                if i32::from(b14) > SAI2_VALUE_MAX
                    || i32::from(g14) > SAI2_VALUE_MAX
                    || i32::from(r14) > SAI2_VALUE_MAX
                    || i32::from(a14) > SAI2_VALUE_MAX
                {
                    return Err(StorageError::CorruptData(
                        "'scol' channel exceeds 14-bit range".to_owned(),
                    ));
                }
                color_rgba = [
                    srgb_to_linear_f32((f32::from(r14) / 16_384.0).clamp(0.0, 1.0)),
                    srgb_to_linear_f32((f32::from(g14) / 16_384.0).clamp(0.0, 1.0)),
                    srgb_to_linear_f32((f32::from(b14) / 16_384.0).clamp(0.0, 1.0)),
                    (f32::from(a14) / 16_384.0).clamp(0.0, 1.0),
                ];
            }
            b"inkd" => {
                if param.len() >= 4 {
                    let sz = read_f32_le(param, 0)?;
                    if !sz.is_finite() || sz < 0.0 {
                        return Err(StorageError::CorruptData(
                            "invalid 'inkd' brush size".to_owned(),
                        ));
                    }
                    brush_size = sz;
                }
                if param.len() >= 8 {
                    let dens = read_f32_le(param, 4)?;
                    if !dens.is_finite() {
                        return Err(StorageError::CorruptData(
                            "non-finite 'inkd' density".to_owned(),
                        ));
                    }
                    brush_density = Some(dens.clamp(0.0, 1.0));
                }
                if param.len() >= 24 {
                    pen_tip_type = Some(read_u32_le(param, 20)?);
                }
            }
            _ => {}
        }
        offset = end;
    }

    let container_id = read_u32_le(value, offset)?;
    offset += 4;
    let header_end = offset
        .checked_add(32)
        .ok_or_else(|| StorageError::CorruptData("'strk' header overflow".to_owned()))?;
    if header_end > value.len() {
        return Err(StorageError::CorruptData(
            "truncated 'strk' stroke header".to_owned(),
        ));
    }
    let stroke_id = read_u32_le(value, offset)?;
    if stroke_id != container_id {
        return Err(StorageError::CorruptData(
            "SAI2 'strk' stroke identifier mismatch".to_owned(),
        ));
    }
    let origin = [
        read_f64_le(value, offset + 12)?,
        read_f64_le(value, offset + 20)?,
    ];
    if !origin[0].is_finite() || !origin[1].is_finite() {
        return Err(StorageError::CorruptData(
            "non-finite SAI2 stroke origin".to_owned(),
        ));
    }
    offset = header_end;

    let mut points = Vec::new();
    let mut point_ids = HashSet::new();
    loop {
        let point_id = read_u32_le(value, offset)?;
        if point_id == 0 {
            offset += 4;
            break;
        }
        if points.len() >= MAX_LIWK_POINTS_PER_STROKE {
            return Err(StorageError::InvalidFormat(
                "SAI2 stroke point count exceeds safety limit".to_owned(),
            ));
        }
        let end = offset
            .checked_add(64)
            .ok_or_else(|| StorageError::CorruptData("'strk' point overflow".to_owned()))?;
        if end > value.len() {
            return Err(StorageError::CorruptData(
                "truncated SAI2 stroke point".to_owned(),
            ));
        }
        let pos = [
            read_f64_le(value, offset + 4)?,
            read_f64_le(value, offset + 12)?,
        ];
        let cb = [
            read_f64_le(value, offset + 20)?,
            read_f64_le(value, offset + 28)?,
        ];
        let ca = [
            read_f64_le(value, offset + 36)?,
            read_f64_le(value, offset + 44)?,
        ];
        let pressure = read_f32_le(value, offset + 52)?;
        let width_scale = read_f32_le(value, offset + 56)?;
        let flags = read_u32_le(value, offset + 60)?;
        if !pos[0].is_finite()
            || !pos[1].is_finite()
            || !cb[0].is_finite()
            || !cb[1].is_finite()
            || !ca[0].is_finite()
            || !ca[1].is_finite()
            || !pressure.is_finite()
            || !width_scale.is_finite()
        {
            return Err(StorageError::CorruptData(
                "non-finite SAI2 stroke point attribute".to_owned(),
            ));
        }
        if !point_ids.insert(point_id) {
            return Err(StorageError::CorruptData(
                "duplicate SAI2 stroke point identifier".to_owned(),
            ));
        }
        points.push(Sai2StrokePoint {
            id: point_id,
            position: pos,
            control_before: cb,
            control_after: ca,
            pressure,
            width_scale,
            flags,
        });
        offset = end;
    }

    let mut pressure_points = Vec::new();
    while offset + 4 <= value.len() {
        let seg_start_id = read_u32_le(value, offset)?;
        if seg_start_id == 0 || !point_ids.contains(&seg_start_id) {
            break;
        }
        offset += 4;
        loop {
            let pid = read_u32_le(value, offset)?;
            if pid == 0 {
                offset += 4;
                break;
            }
            if pressure_points.len() >= MAX_LIWK_POINTS_PER_STROKE {
                return Err(StorageError::InvalidFormat(
                    "SAI2 pressure point count exceeds safety limit".to_owned(),
                ));
            }
            let end = offset.checked_add(24).ok_or_else(|| {
                StorageError::CorruptData("'strk' pressure point overflow".to_owned())
            })?;
            if end > value.len() {
                return Err(StorageError::CorruptData(
                    "truncated SAI2 pressure point".to_owned(),
                ));
            }
            let curve_parameter = read_f64_le(value, offset + 4)?;
            let pressure = read_f32_le(value, offset + 12)?;
            let width_scale = read_f32_le(value, offset + 16)?;
            if !curve_parameter.is_finite() || !pressure.is_finite() || !width_scale.is_finite() {
                return Err(StorageError::CorruptData(
                    "non-finite SAI2 pressure point".to_owned(),
                ));
            }
            pressure_points.push(Sai2PressurePoint {
                segment_start_point_id: seg_start_id,
                curve_parameter: curve_parameter.clamp(0.0, 1.0),
                pressure,
                width_scale,
            });
            offset = end;
        }
    }

    Ok(Sai2DecodedStroke {
        color_rgba,
        brush_size,
        brush_density,
        pen_tip_type,
        origin,
        points,
        pressure_points,
    })
}

struct ConvertedLiwk {
    strokes: Vec<VectorStroke>,
    width_clamped: bool,
    tip_approximated: bool,
}

fn convert_liwk_to_vector_strokes(
    blob: &[u8],
    store: &mut DocumentStore,
) -> Result<ConvertedLiwk, StorageError> {
    let decoded = decode_liwk_chunk(blob)?;
    let mut out = Vec::with_capacity(decoded.len());
    let mut any_width_clamped = false;
    let mut any_tip_approximated = false;

    for src in decoded {
        if src.points.is_empty() || src.brush_size <= 0.0 {
            continue;
        }
        let hardness_override = match src.pen_tip_type.unwrap_or(0) {
            0 => None,
            1 => Some(0.65),
            2 => Some(0.35),
            3 => Some(0.10),
            _ => {
                any_tip_approximated = true;
                None
            }
        };
        let raw_eff = |p: f32, ws: f32| -> f32 {
            let scale = if ws > 0.0 { ws } else { 1.0 };
            p.max(0.0) * scale
        };

        let mut max_mult = 1.0_f32;
        for p in &src.points {
            max_mult = max_mult.max(raw_eff(p.pressure, p.width_scale));
        }
        for pp in &src.pressure_points {
            max_mult = max_mult.max(raw_eff(pp.pressure, pp.width_scale));
        }
        let norm_pressure =
            |p: f32, ws: f32| -> f32 { (raw_eff(p, ws) / max_mult).clamp(0.0, 1.0) };

        let mut pressures_by_seg: HashMap<u32, Vec<&Sai2PressurePoint>> = HashMap::new();
        for pp in &src.pressure_points {
            pressures_by_seg
                .entry(pp.segment_start_point_id)
                .or_default()
                .push(pp);
        }
        for group in pressures_by_seg.values_mut() {
            group.sort_by(|a, b| a.curve_parameter.total_cmp(&b.curve_parameter));
        }

        let abs_pt = |rel: [f64; 2]| -> Result<[f32; 2], StorageError> {
            let ax = src.origin[0] + rel[0];
            let ay = src.origin[1] + rel[1];
            if !ax.is_finite() || !ay.is_finite() {
                return Err(StorageError::InvalidFormat(format!(
                    "Non-finite SAI2 vector coordinate ({ax}, {ay})"
                )));
            }
            Ok([ax as f32, ay as f32])
        };

        let mut vec_pts = Vec::with_capacity(src.points.len());
        if src.points.len() == 1 {
            let p = &src.points[0];
            let [x, y] = abs_pt(p.position)?;
            let _ = abs_pt(p.control_before)?;
            let _ = abs_pt(p.control_after)?;
            vec_pts.push(VectorPoint {
                x,
                y,
                pressure: norm_pressure(p.pressure, p.width_scale),
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: (p.flags & 1) != 0,
                ..VectorPoint::default()
            });
        } else {
            let mut pending_end_pressure: Option<f32> = None;
            for (idx, p) in src.points.iter().enumerate() {
                let [x, y] = abs_pt(p.position)?;
                let _ = abs_pt(p.control_before)?;
                let _ = abs_pt(p.control_after)?;
                let has_handles = (p.control_after[0] - p.position[0])
                    .hypot(p.control_after[1] - p.position[1])
                    > 1e-3
                    || (p.control_before[0] - p.position[0])
                        .hypot(p.control_before[1] - p.position[1])
                        > 1e-3;
                let corner = (p.flags & 1) != 0 || !has_handles;
                let anchor_idx = vec_pts.len();
                let mut p_start = pending_end_pressure
                    .take()
                    .unwrap_or_else(|| norm_pressure(p.pressure, p.width_scale));
                vec_pts.push(VectorPoint {
                    x,
                    y,
                    pressure: p_start,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    corner,
                    ..VectorPoint::default()
                });

                if idx + 1 < src.points.len() {
                    let next = &src.points[idx + 1];
                    let p0 = [x, y];
                    let c1 = abs_pt(p.control_after)?;
                    let c2 = abs_pt(next.control_before)?;
                    let p3 = abs_pt(next.position)?;

                    let cum_len = cubic_arc_length_lut(p0, c1, c2, p3);
                    let seg_dist = |a: [f32; 2], b: [f32; 2]| -> f64 {
                        f64::from(a[0] - b[0]).hypot(f64::from(a[1] - b[1]))
                    };
                    let poly_len = seg_dist(p0, c1) + seg_dist(c1, c2) + seg_dist(c2, p3);
                    let chord_len = seg_dist(p0, p3);
                    let ctrl_dev = point_line_dist(c1, p0, p3)
                        .max(point_line_dist(c2, p0, p3))
                        .max(((poly_len - chord_len) * 0.5) as f32);
                    let mut p_end = norm_pressure(next.pressure, next.width_scale);
                    let mut sample_arc_fracs: Vec<(f64, Option<f32>)> = Vec::new();
                    let mut knots: Vec<(f64, f32)> = Vec::new();
                    if let Some(seg_pressures) = pressures_by_seg.get(&p.id) {
                        for pp in seg_pressures {
                            let s = pp.curve_parameter.clamp(0.0, 1.0);
                            let val = norm_pressure(pp.pressure, pp.width_scale);
                            if s <= 1e-4 {
                                p_start = val;
                                vec_pts[anchor_idx].pressure = val;
                            } else if s >= 1.0 - 1e-4 {
                                p_end = val;
                                pending_end_pressure = Some(val);
                            } else {
                                sample_arc_fracs.push((s, Some(val)));
                                knots.push((s, val));
                            }
                        }
                    }
                    knots.insert(0, (0.0, p_start));
                    knots.push((1.0, p_end));

                    if ctrl_dev > 1.5 && sample_arc_fracs.len() < 3 {
                        for k in 1..=3 {
                            let s_frac = f64::from(k) / 4.0;
                            if !sample_arc_fracs
                                .iter()
                                .any(|&(es, _)| (es - s_frac).abs() < 0.04)
                            {
                                sample_arc_fracs.push((s_frac, None));
                            }
                        }
                    }
                    sample_arc_fracs.sort_by(|a, b| a.0.total_cmp(&b.0));

                    for (s_frac, explicit_p) in sample_arc_fracs {
                        let t_curve = cubic_t_for_arc_fraction(&cum_len, s_frac);
                        let pt = eval_cubic_bezier(p0, c1, c2, p3, t_curve as f32);
                        let interp_p =
                            explicit_p.unwrap_or_else(|| eval_piecewise_pressure(&knots, s_frac));
                        vec_pts.push(VectorPoint {
                            x: pt[0],
                            y: pt[1],
                            pressure: interp_p.clamp(0.0, 1.0),
                            ..VectorPoint::default()
                        });
                    }
                } else if let Some(seg_pressures) = pressures_by_seg.get(&p.id) {
                    if let Some(pp) = seg_pressures.last() {
                        if pp.curve_parameter >= 1.0 - 1e-4 {
                            vec_pts[anchor_idx].pressure =
                                norm_pressure(pp.pressure, pp.width_scale);
                        }
                    }
                }
            }
        }

        let raw_width = src.brush_size * max_mult;
        if raw_width > 2048.0 {
            any_width_clamped = true;
        }
        let style = Some(saier_scene::VectorStrokeStyle {
            hardness: hardness_override,
            pressure_size_max: Some(1.0),
            ..Default::default()
        });
        let sid = store.alloc_stroke_id();
        out.push(VectorStroke {
            id: sid,
            brush_preset_id: "pen".to_owned(),
            color: src.color_rgba,
            width: raw_width.clamp(0.5, 2048.0),
            opacity: src.brush_density,
            style,
            points: Arc::new(vec_pts),
        });
    }

    Ok(ConvertedLiwk {
        strokes: out,
        width_clamped: any_width_clamped,
        tip_approximated: any_tip_approximated,
    })
}

fn eval_piecewise_pressure(knots: &[(f64, f32)], s: f64) -> f32 {
    if knots.is_empty() {
        return 1.0;
    }
    if s <= knots[0].0 {
        return knots[0].1;
    }
    for win in knots.windows(2) {
        let (s0, p0) = win[0];
        let (s1, p1) = win[1];
        if s <= s1 {
            let span = s1 - s0;
            let u = if span > 1e-9 {
                ((s - s0) / span) as f32
            } else {
                0.0
            };
            return p0 + (p1 - p0) * u.clamp(0.0, 1.0);
        }
    }
    knots.last().map_or(1.0, |k| k.1)
}

const CUBIC_ARC_STEPS: usize = 32;

fn cubic_arc_length_lut(
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    p3: [f32; 2],
) -> [f64; CUBIC_ARC_STEPS + 1] {
    let mut cum = [0.0_f64; CUBIC_ARC_STEPS + 1];
    let mut prev = p0;
    for i in 1..=CUBIC_ARC_STEPS {
        let t = (i as f32) / (CUBIC_ARC_STEPS as f32);
        let cur = eval_cubic_bezier(p0, p1, p2, p3, t);
        let seg_len = f64::from((cur[0] - prev[0]).hypot(cur[1] - prev[1]));
        cum[i] = cum[i - 1] + seg_len;
        prev = cur;
    }
    cum
}

fn cubic_t_for_arc_fraction(cum: &[f64; CUBIC_ARC_STEPS + 1], arc_fraction: f64) -> f64 {
    let f = arc_fraction.clamp(0.0, 1.0);
    let total = cum[CUBIC_ARC_STEPS];
    if !total.is_finite() || total <= 1e-9 {
        return f;
    }
    let target = total * f;
    for i in 1..=CUBIC_ARC_STEPS {
        if cum[i] >= target {
            let span = cum[i] - cum[i - 1];
            let local = if span > 1e-9 {
                (target - cum[i - 1]) / span
            } else {
                0.0
            };
            return (((i - 1) as f64) + local) / (CUBIC_ARC_STEPS as f64);
        }
    }
    1.0
}

fn eval_cubic_bezier(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let u = 1.0 - t;
    let uu = u * u;
    let tt = t * t;
    let uuu = uu * u;
    let ttt = tt * t;
    [
        uuu * p0[0] + 3.0 * uu * t * p1[0] + 3.0 * u * tt * p2[0] + ttt * p3[0],
        uuu * p0[1] + 3.0 * uu * t * p1[1] + 3.0 * u * tt * p2[1] + ttt * p3[1],
    ]
}

fn point_line_dist(pt: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len = dx.hypot(dy);
    if len <= 1e-4 {
        return (pt[0] - a[0]).hypot(pt[1] - a[1]);
    }
    ((pt[0] - a[0]) * dy - (pt[1] - a[1]) * dx).abs() / len
}

fn decode_pers_chunk(blob: &[u8], canvas_w: u32, canvas_h: u32) -> Option<RulerLayerSpec> {
    if blob.len() < 8 {
        return None;
    }
    let mut pos = if matches!(&blob[0..4], b"pers" | b"pgrd" | b"rulr") {
        4usize
    } else {
        0usize
    };
    let mut spec = RulerLayerSpec {
        origin: [(canvas_w as f32) * 0.5, (canvas_h as f32) * 0.5],
        kind: RulerLayerKind::Perspective2P,
        ..RulerLayerSpec::default()
    };
    let mut saw_field = false;
    let mut explicit_kind = false;
    let mut saw_vp1 = false;
    let mut saw_vp2 = false;
    let mut saw_vp3 = false;
    let mut saw_radii = false;
    let mut saw_angle = false;
    let mut saw_horizon = false;

    while pos + 4 <= blob.len() {
        let tag = [blob[pos], blob[pos + 1], blob[pos + 2], blob[pos + 3]];
        pos += 4;
        if tag == [0, 0, 0, 0] {
            break;
        }
        let plen = read_u32_le(blob, pos).ok()? as usize;
        pos += 4;
        let end = pos.checked_add(plen)?;
        let val = blob.get(pos..end)?;
        pos = end;

        match &tag {
            b"kind" | b"mode" | b"type" => {
                if val.len() >= 4 {
                    let ktag = [val[0], val[1], val[2], val[3]];
                    spec.kind = match &ktag {
                        b"prl " | b"para" => RulerLayerKind::Parallel,
                        b"elps" | b"ellp" => RulerLayerKind::Ellipse,
                        b"conc" => RulerLayerKind::Concentric,
                        b"radl" | b"radi" => RulerLayerKind::Radial,
                        b"1pt " | b"vp1 " | b"p1  " => RulerLayerKind::Perspective1P,
                        b"2pt " | b"vp2 " | b"p2  " => RulerLayerKind::Perspective2P,
                        b"3pt " | b"vp3 " | b"p3  " => RulerLayerKind::Perspective3P,
                        _ => match read_u32_le(val, 0).ok()? {
                            0 | 5 => RulerLayerKind::Parallel,
                            1 => RulerLayerKind::Perspective1P,
                            2 => RulerLayerKind::Perspective2P,
                            3 => RulerLayerKind::Perspective3P,
                            4 => RulerLayerKind::Ellipse,
                            6 => RulerLayerKind::Concentric,
                            7 => RulerLayerKind::Radial,
                            _ => return None,
                        },
                    };
                    explicit_kind = true;
                    saw_field = true;
                }
            }
            b"vp1 " => {
                spec.vp_a = decode_pers_vec2(val)?;
                saw_vp1 = true;
                saw_field = true;
            }
            b"vp2 " => {
                spec.vp_b = decode_pers_vec2(val)?;
                saw_vp2 = true;
                saw_field = true;
            }
            b"vp3 " => {
                spec.vp_c = decode_pers_vec2(val)?;
                saw_vp3 = true;
                saw_field = true;
            }
            b"vp  " | b"axis" => {
                let (stride, count) = match val.len() {
                    48 => (16usize, 3usize),
                    32 => (16usize, 2usize),
                    24 => (8usize, 3usize),
                    16 => (8usize, 2usize),
                    _ => return None,
                };
                spec.vp_a = decode_pers_vec2(&val[0..stride])?;
                spec.vp_b = decode_pers_vec2(&val[stride..stride * 2])?;
                saw_vp1 = true;
                saw_vp2 = true;
                if count >= 3 {
                    spec.vp_c = decode_pers_vec2(&val[stride * 2..stride * 3])?;
                    saw_vp3 = true;
                }
                saw_field = true;
            }
            b"orig" | b"cent" | b"cntr" => {
                spec.origin = decode_pers_vec2(val)?;
                saw_field = true;
            }
            b"radi" | b"rad " | b"size" => {
                spec.radii = decode_pers_vec2(val)?;
                saw_radii = true;
                saw_field = true;
            }
            b"angl" => {
                if val.len() >= 4 {
                    let a = read_f32_le(val, 0).ok()?;
                    if a.is_finite() {
                        spec.angle_rad = a;
                        saw_angle = true;
                        saw_field = true;
                    }
                }
            }
            b"deg " => {
                if val.len() >= 4 {
                    let deg = read_f32_le(val, 0).ok()?;
                    if deg.is_finite() {
                        spec.angle_rad = deg.to_radians();
                        saw_angle = true;
                        saw_field = true;
                    }
                }
            }
            b"horz" | b"hriz" => {
                let y = if val.len() >= 8 {
                    read_f64_le(val, 0).ok()? as f32
                } else if val.len() >= 4 {
                    read_f32_le(val, 0).ok()?
                } else {
                    return None;
                };
                if y.is_finite() && y.abs() <= 1_000_000.0 {
                    spec.origin[1] = y;
                    if !saw_vp1 {
                        spec.vp_a[1] = y;
                    }
                    if !saw_vp2 {
                        spec.vp_b[1] = y;
                    }
                    saw_horizon = true;
                    saw_field = true;
                }
            }
            b"opac" => {
                if val.len() >= 4 {
                    let raw_u = read_u32_le(val, 0).ok()?;
                    if raw_u <= 100 {
                        spec.guide_opacity = ((raw_u as f32) / 100.0).clamp(0.05, 1.0);
                    } else {
                        let raw_f = read_f32_le(val, 0).ok()?;
                        if raw_f.is_finite() {
                            spec.guide_opacity = raw_f.clamp(0.05, 1.0);
                        }
                    }
                } else if !val.is_empty() {
                    spec.guide_opacity = (f32::from(val[0].min(100)) / 100.0).clamp(0.05, 1.0);
                }
            }
            b"grid" => {
                if val.len() >= 4 {
                    spec.grid_density = read_u32_le(val, 0).ok()?.clamp(2, 32) as u8;
                } else if !val.is_empty() {
                    spec.grid_density = val[0].clamp(2, 32);
                }
            }
            b"snap" => {
                if !val.is_empty() {
                    spec.snap_enabled = val[0] != 0;
                }
            }
            b"vsn " => {
                if !val.is_empty() {
                    spec.snap_vertical = val[0] != 0;
                }
            }
            b"colr" if val.len() >= 4 => {
                spec.guide_color = [
                    f32::from(val[2]) / 255.0,
                    f32::from(val[1]) / 255.0,
                    f32::from(val[0]) / 255.0,
                    f32::from(val[3]) / 255.0,
                ];
            }
            _ => {}
        }
    }

    if saw_field && !explicit_kind {
        spec.kind = if saw_vp3 {
            RulerLayerKind::Perspective3P
        } else if saw_vp2 || saw_horizon {
            RulerLayerKind::Perspective2P
        } else if saw_vp1 {
            RulerLayerKind::Perspective1P
        } else if saw_radii {
            RulerLayerKind::Ellipse
        } else if saw_angle {
            RulerLayerKind::Parallel
        } else {
            spec.kind
        };
    }

    saw_field.then_some(spec)
}

fn decode_pers_vec2(val: &[u8]) -> Option<[f32; 2]> {
    let (x, y) = if val.len() >= 16 {
        (
            read_f64_le(val, 0).ok()? as f32,
            read_f64_le(val, 8).ok()? as f32,
        )
    } else if val.len() >= 8 {
        (read_f32_le(val, 0).ok()?, read_f32_le(val, 4).ok()?)
    } else {
        return None;
    };
    if !x.is_finite() || !y.is_finite() || x.abs() > 1_000_000.0 || y.abs() > 1_000_000.0 {
        return None;
    }
    Some([x, y])
}

// ---------------------------------------------------------------------------
// Selection Mask (`mask` / `sel ` chunk) Decoder
// ---------------------------------------------------------------------------

#[inline]
fn selection_density14_to_alpha_rgba16(val: u16) -> [u16; 4] {
    let au16 = f32_to_u16((f32::from(val) / 16_384.0).clamp(0.0, 1.0));
    [au16; 4]
}

#[inline]
fn selection_density14_to_tinted_rgba16(val: u16) -> [u16; 4] {
    let alpha = (f32::from(val) / 16_384.0).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return [0; 4];
    }
    [
        f32_to_u16(srgb_to_linear_f32(0.22) * alpha),
        f32_to_u16(srgb_to_linear_f32(0.56) * alpha),
        f32_to_u16(srgb_to_linear_f32(1.0) * alpha),
        f32_to_u16(alpha),
    ]
}

type SelectionDpcmHeader<'a> = (i32, i32, u32, u32, &'a [u8]);

fn parse_selection_dpcm_header(
    blob: &[u8],
    default_bounds: (i32, i32, u32, u32),
) -> Result<Option<SelectionDpcmHeader<'_>>, StorageError> {
    let payload = if blob.len() >= 8 && matches!(&blob[0..4], b"mask" | b"sel ") {
        let rest = &blob[4..];
        if (rest.len() >= 4 && &rest[0..4] == b"dpcm")
            || (rest.len() >= 20 && &rest[16..20] == b"dpcm")
        {
            rest
        } else {
            blob
        }
    } else {
        blob
    };

    if payload.len() >= 4 && &payload[0..4] == b"dpcm" {
        Ok(Some((
            default_bounds.0,
            default_bounds.1,
            default_bounds.2,
            default_bounds.3,
            payload,
        )))
    } else if payload.len() >= 20 && &payload[16..20] == b"dpcm" {
        let tx = read_i32_le(payload, 0)?;
        let ty = read_i32_le(payload, 4)?;
        let tw = read_u32_le(payload, 8)?;
        let th = read_u32_le(payload, 12)?;
        if tw > MAX_SUBTILE_GRID_DIM || th > MAX_SUBTILE_GRID_DIM {
            return Err(StorageError::InvalidFormat(
                "SAI2 selection mask grid exceeds safety limit".to_owned(),
            ));
        }
        Ok(Some((tx, ty, tw, th, &payload[16..])))
    } else {
        Ok(None)
    }
}

type DecodedSelectionLayerTiles = (Vec<TileDelta>, BTreeMap<TileCoord, TileId>);

#[allow(clippy::too_many_arguments)]
fn decode_and_store_sel_layer_tiles(
    blob: &[u8],
    tile_x: i32,
    tile_y: i32,
    tile_w: u32,
    tile_h: u32,
    store: &mut DocumentStore,
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<Option<DecodedSelectionLayerTiles>, StorageError> {
    if blob.is_empty() && tile_w == 0 && tile_h == 0 {
        return Ok(Some((Vec::new(), BTreeMap::new())));
    }
    let Some((eff_tx, eff_ty, eff_tw, eff_th, dpcm_slice)) =
        parse_selection_dpcm_header(blob, (tile_x, tile_y, tile_w, tile_h))?
    else {
        return Ok(None);
    };

    let mut map: HashMap<TileCoord, TileBuffer> = HashMap::new();
    decode_dpcm_block_rows::<1, _>(
        dpcm_slice,
        "sel",
        eff_tx,
        eff_ty,
        eff_tw,
        eff_th,
        |tx, ty, block| match block {
            SparseBlockData::Solid([val]) => {
                if val == 0 {
                    return Ok(());
                }
                let px = selection_density14_to_tinted_rgba16(val);
                write_solid_subtile_rgba16(
                    &mut map,
                    tx,
                    ty,
                    px,
                    decoded_tile_count,
                    max_decoded_tiles,
                )
            }
            SparseBlockData::Planes(deltas) => {
                let plane = reconstruct_14bit_plane(deltas);
                write_selection_subtile_into_map(
                    &mut map,
                    tx,
                    ty,
                    &plane,
                    selection_density14_to_tinted_rgba16,
                    decoded_tile_count,
                    max_decoded_tiles,
                )
            }
        },
    )?;

    let mut deltas = Vec::with_capacity(map.len());
    let mut tile_bt = BTreeMap::new();
    for (coord, buf) in map {
        if let Some(tid) = store.pool_mut().insert(buf) {
            tile_bt.insert(coord, tid);
            deltas.push(TileDelta {
                coord,
                before: None,
                after: Some(tid),
            });
        }
    }
    Ok(Some((deltas, tile_bt)))
}

enum DecodedSelectionChunks {
    Absent,
    ExplicitEmpty,
    Mask(SelectionMask),
}

fn decode_selection_mask_chunks(
    selection_chunks: &[&[u8]],
    canvas_w: u32,
    canvas_h: u32,
    store: &mut DocumentStore,
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
    diagnostics: &mut Vec<Sai2ImportDiagnostic>,
) -> Result<DecodedSelectionChunks, StorageError> {
    if selection_chunks.is_empty() {
        return Ok(DecodedSelectionChunks::Absent);
    }

    let mut decoded_any_chunk = false;
    let default_bounds = (0i32, 0i32, canvas_w.div_ceil(32), canvas_h.div_ceil(32));
    for &blob in selection_chunks {
        let Some((tile_x, tile_y, tile_w, tile_h, dpcm_slice)) =
            parse_selection_dpcm_header(blob, default_bounds)?
        else {
            diagnostics.push(Sai2ImportDiagnostic {
                severity: Sai2ImportDiagnosticSeverity::Warning,
                code: "selection_mask_omitted".to_owned(),
                layer_id: None,
                layer_name: None,
                message: "Standalone SAI2 selection mask chunk ('mask') uses an unrecognized layout and was omitted.".to_owned(),
            });
            continue;
        };

        let mut tile_map: HashMap<TileCoord, TileBuffer> = HashMap::new();
        decode_dpcm_block_rows::<1, _>(
            dpcm_slice,
            "mask",
            tile_x,
            tile_y,
            tile_w,
            tile_h,
            |tx, ty, block| match block {
                SparseBlockData::Solid([val]) => {
                    if val == 0 {
                        return Ok(());
                    }
                    write_solid_subtile_rgba16(
                        &mut tile_map,
                        tx,
                        ty,
                        selection_density14_to_alpha_rgba16(val),
                        decoded_tile_count,
                        max_decoded_tiles,
                    )
                }
                SparseBlockData::Planes(deltas) => {
                    let plane = reconstruct_14bit_plane(deltas);
                    write_selection_subtile_into_map(
                        &mut tile_map,
                        tx,
                        ty,
                        &plane,
                        selection_density14_to_alpha_rgba16,
                        decoded_tile_count,
                        max_decoded_tiles,
                    )
                }
            },
        )?;
        decoded_any_chunk = true;

        if !tile_map.is_empty() {
            let mut bt: BTreeMap<TileCoord, TileId> = BTreeMap::new();
            for (coord, buf) in tile_map {
                if let Some(tid) = store.pool_mut().insert(buf) {
                    bt.insert(coord, tid);
                }
            }
            let sel = SelectionMask::from_layer_alpha(&bt, store.pool(), canvas_w, canvas_h);
            if !sel.is_empty() {
                return Ok(DecodedSelectionChunks::Mask(sel));
            }
        }
    }

    Ok(if decoded_any_chunk {
        DecodedSelectionChunks::ExplicitEmpty
    } else {
        DecodedSelectionChunks::Absent
    })
}

fn write_selection_subtile_into_map(
    map: &mut HashMap<TileCoord, TileBuffer>,
    tx: i32,
    ty: i32,
    plane: &[u16; SAI2_SUBTILE_PIXELS],
    pixel_for_density: fn(u16) -> [u16; 4],
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<(), StorageError> {
    let base_x = i64::from(tx) * (SAI2_SUBTILE_SIZE as i64);
    let base_y = i64::from(ty) * (SAI2_SUBTILE_SIZE as i64);

    for sy in 0..SAI2_SUBTILE_SIZE {
        let doc_y_i64 = base_y + (sy as i64);
        if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_y_i64) {
            continue;
        }
        let doc_y = doc_y_i64 as i32;
        let row_off = sy * SAI2_SUBTILE_SIZE;
        for sx in 0..SAI2_SUBTILE_SIZE {
            let doc_x_i64 = base_x + (sx as i64);
            if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_x_i64) {
                continue;
            }
            let raw = plane[row_off + sx];
            if raw == 0 {
                continue;
            }
            let doc_x = doc_x_i64 as i32;
            let coord = TileCoord::from_pixel(doc_x, doc_y);
            let (ox, oy) = coord.pixel_origin();
            let lx = (doc_x - ox) as u32;
            let ly = (doc_y - oy) as u32;
            let buf = get_or_insert_tile_within_budget(
                map,
                coord,
                decoded_tile_count,
                max_decoded_tiles,
                None,
            )?;
            buf.set_pixel(lx, ly, pixel_for_density(raw));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Layer Mask & Sparse 32x32 DPCM Decoders
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn decode_and_store_attached_mask(
    layer: &ParsedSai2Layer,
    mpix_by_id: &HashMap<u32, &[u8]>,
    sel_by_id: &HashMap<u32, &[u8]>,
    override_entry: Option<(u32, MaskBounds, bool, &[u8])>,
    canvas_w: u32,
    canvas_h: u32,
    layer_coords: &[TileCoord],
    store: &mut DocumentStore,
    decoded_tile_count: &mut usize,
    total_mask_entries: &mut usize,
    limits: &Sai2DecodeLimits,
    opaque_reveal_tile_id: &mut Option<TileId>,
    consumed_sel_ids: &mut HashSet<u32>,
    resolved_attached_sel_ids: &mut HashSet<u32>,
    diagnostics: &mut Vec<Sai2ImportDiagnostic>,
) -> Result<Option<StoredMaskTiles>, StorageError> {
    let (bounds, enabled, blob) = if let Some(lmsk) = layer.lmsk {
        if let Some(blob) = mpix_by_id.get(&lmsk.mask_object_id).copied() {
            consumed_sel_ids.insert(lmsk.mask_object_id);
            resolved_attached_sel_ids.insert(lmsk.mask_object_id);
            (lmsk.bounds, lmsk.enabled && layer.mask_enabled, blob)
        } else if let Some(raw_blob) = sel_by_id.get(&lmsk.mask_object_id).copied() {
            let (resolved_bounds, dpcm_blob) = if let Some((tx, ty, tw, th, dpcm_slice)) =
                parse_selection_dpcm_header(
                    raw_blob,
                    (
                        lmsk.bounds.tile_x,
                        lmsk.bounds.tile_y,
                        lmsk.bounds.tile_w,
                        lmsk.bounds.tile_h,
                    ),
                )? {
                (
                    MaskBounds {
                        tile_x: tx,
                        tile_y: ty,
                        tile_w: tw,
                        tile_h: th,
                    },
                    dpcm_slice,
                )
            } else {
                (lmsk.bounds, raw_blob)
            };
            consumed_sel_ids.insert(lmsk.mask_object_id);
            resolved_attached_sel_ids.insert(lmsk.mask_object_id);
            (
                resolved_bounds,
                lmsk.enabled && layer.mask_enabled,
                dpcm_blob,
            )
        } else if let Some((src_id, bounds, ov_enabled, blob)) = override_entry {
            consumed_sel_ids.insert(src_id);
            resolved_attached_sel_ids.insert(src_id);
            (
                bounds,
                lmsk.enabled && ov_enabled && layer.mask_enabled,
                blob,
            )
        } else {
            diagnostics.push(Sai2ImportDiagnostic {
                severity: Sai2ImportDiagnosticSeverity::Warning,
                code: "missing_mask_pixels".to_owned(),
                layer_id: Some(layer.layer_id),
                layer_name: Some(layer.name.clone()),
                message: format!(
                    "Layer '{}' references mask object {} ('lmsk'), but no matching 'mpix' or 'sel ' chunk was found.",
                    layer.name, lmsk.mask_object_id
                ),
            });
            return Ok(None);
        }
    } else if let Some((src_id, bounds, ov_enabled, blob)) = override_entry {
        consumed_sel_ids.insert(src_id);
        resolved_attached_sel_ids.insert(src_id);
        (bounds, ov_enabled && layer.mask_enabled, blob)
    } else if let Some(blob) = mpix_by_id.get(&layer.layer_id).copied() {
        consumed_sel_ids.insert(layer.layer_id);
        resolved_attached_sel_ids.insert(layer.layer_id);
        let bounds = layer.mask_bounds.unwrap_or(MaskBounds {
            tile_x: layer.tile_x,
            tile_y: layer.tile_y,
            tile_w: layer.tile_w,
            tile_h: layer.tile_h,
        });
        (bounds, layer.mask_enabled, blob)
    } else {
        return Ok(None);
    };

    let init_fill = decode_and_store_mpix_tiles(
        blob,
        canvas_w,
        canvas_h,
        bounds.tile_x,
        bounds.tile_y,
        bounds.tile_w,
        bounds.tile_h,
        layer_coords,
        store,
        decoded_tile_count,
        total_mask_entries,
        limits,
        opaque_reveal_tile_id,
    )?;
    Ok(Some((enabled, init_fill)))
}

enum SparseBlockData<'a, const N: usize> {
    Solid([u16; N]),
    Planes(&'a [i16]),
}

fn validate_block_grid_origin_and_extent(
    chunk_label: &str,
    tile_x: i32,
    tile_y: i32,
    tile_w: u32,
    tile_h: u32,
) -> Result<(), StorageError> {
    let sub = SAI2_SUBTILE_SIZE as i64;
    let min_px_x = i64::from(tile_x) * sub;
    let max_px_x = (i64::from(tile_x) + i64::from(tile_w)) * sub;
    let min_px_y = i64::from(tile_y) * sub;
    let max_px_y = (i64::from(tile_y) + i64::from(tile_h)) * sub;
    if min_px_x < -MAX_OFFCANVAS_PIXEL_COORD
        || max_px_x > MAX_OFFCANVAS_PIXEL_COORD
        || min_px_y < -MAX_OFFCANVAS_PIXEL_COORD
        || max_px_y > MAX_OFFCANVAS_PIXEL_COORD
    {
        return Err(StorageError::InvalidFormat(format!(
            "SAI2 '{chunk_label}' block grid ({tile_x}, {tile_y}, {tile_w}x{tile_h}) exceeds coordinate safety bounds"
        )));
    }
    Ok(())
}

fn decode_dpcm_block_rows<const N: usize, F>(
    blob: &[u8],
    chunk_label: &str,
    tile_x: i32,
    tile_y: i32,
    tile_w: u32,
    tile_h: u32,
    mut on_block: F,
) -> Result<(), StorageError>
where
    F: FnMut(i32, i32, SparseBlockData<'_, N>) -> Result<(), StorageError>,
{
    if tile_w == 0 && tile_h == 0 {
        return Ok(());
    }
    if tile_w == 0 || tile_h == 0 {
        return Err(StorageError::CorruptData(format!(
            "inconsistent SAI2 '{chunk_label}' subtile dimensions {tile_w}x{tile_h}"
        )));
    }
    validate_block_grid_origin_and_extent(chunk_label, tile_x, tile_y, tile_w, tile_h)?;

    if blob.len() < 4 || &blob[0..4] != b"dpcm" {
        return Err(StorageError::InvalidFormat(format!(
            "invalid SAI2 '{chunk_label}' header (expected 'dpcm')"
        )));
    }

    let row_count = tile_h as usize;
    let table_bytes = row_count
        .checked_mul(4)
        .and_then(|v| v.checked_add(4))
        .ok_or_else(|| StorageError::CorruptData(format!("SAI2 '{chunk_label}' table overflow")))?;
    if table_bytes > blob.len() {
        return Err(StorageError::CorruptData(format!(
            "truncated SAI2 '{chunk_label}' row length table"
        )));
    }

    let mut row_lens = Vec::with_capacity(row_count);
    for ry in 0..row_count {
        row_lens.push(read_u32_le(blob, 4 + ry * 4)? as usize);
    }

    let mut pos = table_bytes;
    let blocks_in_row = tile_w as usize;

    for (ry, row_len) in row_lens.into_iter().enumerate() {
        let row_end = pos.checked_add(row_len).ok_or_else(|| {
            StorageError::CorruptData(format!("SAI2 '{chunk_label}' row offset overflow"))
        })?;
        if row_end > blob.len() {
            return Err(StorageError::CorruptData(format!(
                "truncated SAI2 '{chunk_label}' tile row payload"
            )));
        }
        let row_bytes = &blob[pos..row_end];
        pos = row_end;

        let ty = i32::try_from(i64::from(tile_y) + (ry as i64)).map_err(|_| {
            StorageError::InvalidFormat(format!("SAI2 '{chunk_label}' row Y overflow"))
        })?;
        let mut rpos = 0usize;
        let mut bx = 0usize;
        let mut saw_end_marker = false;

        while rpos < row_bytes.len() {
            if rpos + 2 > row_bytes.len() || row_bytes[rpos] != 0xff {
                return Err(StorageError::CorruptData(format!(
                    "invalid SAI2 '{chunk_label}' sub-record marker"
                )));
            }
            let cmd = row_bytes[rpos + 1];
            rpos += 2;

            let abs_tx = i64::from(tile_x) + (bx as i64);
            let expected_x = abs_tx.rem_euclid(16) as u8;
            let marker_x = cmd & 0x0f;
            if marker_x != expected_x {
                return Err(StorageError::CorruptData(format!(
                    "SAI2 '{chunk_label}' sub-record X checksum mismatch (got {marker_x:#x}, expected {expected_x:#x})"
                )));
            }

            let kind = cmd >> 4;
            match kind {
                0x0 => {
                    if rpos + 2 > row_bytes.len() {
                        return Err(StorageError::CorruptData(format!(
                            "truncated SAI2 '{chunk_label}' skip run"
                        )));
                    }
                    let skip =
                        usize::from(u16::from_le_bytes([row_bytes[rpos], row_bytes[rpos + 1]])) + 1;
                    rpos += 2;
                    bx = bx.checked_add(skip).ok_or_else(|| {
                        StorageError::CorruptData(format!("SAI2 '{chunk_label}' skip run overflow"))
                    })?;
                    if bx > blocks_in_row {
                        return Err(StorageError::CorruptData(format!(
                            "SAI2 '{chunk_label}' skip run exceeded row width"
                        )));
                    }
                }
                0x5 => {
                    if bx >= blocks_in_row {
                        return Err(StorageError::CorruptData(format!(
                            "SAI2 '{chunk_label}' solid block exceeded row width"
                        )));
                    }
                    let needed = N * 2;
                    if rpos + needed > row_bytes.len() {
                        return Err(StorageError::CorruptData(format!(
                            "truncated SAI2 '{chunk_label}' solid block"
                        )));
                    }
                    let mut color = [0u16; N];
                    for ch in 0..N {
                        let v = u16::from_le_bytes([
                            row_bytes[rpos + ch * 2],
                            row_bytes[rpos + ch * 2 + 1],
                        ]);
                        if i32::from(v) > SAI2_VALUE_MAX {
                            return Err(StorageError::CorruptData(format!(
                                "SAI2 '{chunk_label}' solid channel exceeds 14-bit range"
                            )));
                        }
                        color[ch] = v;
                    }
                    rpos += needed;
                    let tx_i32 = i32::try_from(abs_tx).map_err(|_| {
                        StorageError::InvalidFormat(format!(
                            "SAI2 '{chunk_label}' block X overflow"
                        ))
                    })?;
                    on_block(tx_i32, ty, SparseBlockData::Solid(color))?;
                    bx += 1;
                }
                0xa => {
                    if bx >= blocks_in_row {
                        return Err(StorageError::CorruptData(format!(
                            "SAI2 '{chunk_label}' DPCM block exceeded row width"
                        )));
                    }
                    if rpos + 2 > row_bytes.len() {
                        return Err(StorageError::CorruptData(format!(
                            "truncated SAI2 '{chunk_label}' DPCM block header"
                        )));
                    }
                    let payload_len =
                        usize::from(u16::from_le_bytes([row_bytes[rpos], row_bytes[rpos + 1]]));
                    rpos += 2;
                    let payload_end = rpos.checked_add(payload_len).ok_or_else(|| {
                        StorageError::CorruptData(format!(
                            "SAI2 '{chunk_label}' subtile payload overflow"
                        ))
                    })?;
                    if payload_end > row_bytes.len() {
                        return Err(StorageError::CorruptData(format!(
                            "truncated SAI2 '{chunk_label}' subtile payload"
                        )));
                    }
                    let payload = &row_bytes[rpos..payload_end];
                    rpos = payload_end;

                    let (deltas, _) = unpack_dpcm_rle16(payload, SAI2_SUBTILE_PIXELS * N)?;
                    let tx_i32 = i32::try_from(abs_tx).map_err(|_| {
                        StorageError::InvalidFormat(format!(
                            "SAI2 '{chunk_label}' block X overflow"
                        ))
                    })?;
                    on_block(tx_i32, ty, SparseBlockData::Planes(&deltas))?;
                    bx += 1;
                }
                0xf => {
                    if bx != blocks_in_row || rpos != row_bytes.len() {
                        return Err(StorageError::CorruptData(format!(
                            "SAI2 '{chunk_label}' row terminator at unexpected cursor/offset"
                        )));
                    }
                    saw_end_marker = true;
                    break;
                }
                _ => {
                    return Err(StorageError::CorruptData(format!(
                        "invalid SAI2 '{chunk_label}' sub-record kind {kind:#x}"
                    )));
                }
            }
        }

        if !saw_end_marker || bx != blocks_in_row {
            return Err(StorageError::CorruptData(format!(
                "SAI2 '{chunk_label}' row ended without valid 0xFN terminator"
            )));
        }
    }

    let trailing = &blob[pos..];
    if trailing.len() > 3 || trailing.iter().any(|&b| b != 0) {
        return Err(StorageError::CorruptData(format!(
            "unexpected trailing bytes in SAI2 '{chunk_label}' chunk"
        )));
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn decode_and_store_lpix_tiles(
    blob: &[u8],
    tile_x: i32,
    tile_y: i32,
    tile_w: u32,
    tile_h: u32,
    store: &mut DocumentStore,
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<(Vec<TileDelta>, Vec<TileCoord>), StorageError> {
    let mut map: HashMap<TileCoord, TileBuffer> = HashMap::new();

    decode_dpcm_block_rows::<4, _>(
        blob,
        "lpix",
        tile_x,
        tile_y,
        tile_w,
        tile_h,
        |tx, ty, block| {
            match block {
                SparseBlockData::Solid([b_raw, g_raw, r_raw, a_raw]) => {
                    if a_raw == 0 {
                        return Ok(());
                    }
                    let px = bgra14_to_linear_rgba16(b_raw, g_raw, r_raw, a_raw);
                    write_solid_subtile_rgba16(
                        &mut map,
                        tx,
                        ty,
                        px,
                        decoded_tile_count,
                        max_decoded_tiles,
                    )?;
                }
                SparseBlockData::Planes(deltas) => {
                    let b_plane = reconstruct_14bit_plane(&deltas[0..SAI2_SUBTILE_PIXELS]);
                    let g_plane = reconstruct_14bit_plane(
                        &deltas[SAI2_SUBTILE_PIXELS..SAI2_SUBTILE_PIXELS * 2],
                    );
                    let r_plane = reconstruct_14bit_plane(
                        &deltas[SAI2_SUBTILE_PIXELS * 2..SAI2_SUBTILE_PIXELS * 3],
                    );
                    let a_plane = reconstruct_14bit_plane(
                        &deltas[SAI2_SUBTILE_PIXELS * 3..SAI2_SUBTILE_PIXELS * 4],
                    );
                    write_subtile_rgba16_into_map(
                        &mut map,
                        tx,
                        ty,
                        &b_plane,
                        &g_plane,
                        &r_plane,
                        &a_plane,
                        decoded_tile_count,
                        max_decoded_tiles,
                    )?;
                }
            }
            Ok(())
        },
    )?;

    let mut coords = Vec::with_capacity(map.len());
    let mut deltas = Vec::with_capacity(map.len());
    for (coord, buf) in map {
        if let Some(tid) = store.pool_mut().insert(buf) {
            coords.push(coord);
            deltas.push(TileDelta {
                coord,
                before: None,
                after: Some(tid),
            });
        }
    }
    Ok((deltas, coords))
}

#[allow(clippy::too_many_arguments)]
fn decode_and_store_mpix_tiles(
    blob: &[u8],
    canvas_w: u32,
    canvas_h: u32,
    tile_x: i32,
    tile_y: i32,
    tile_w: u32,
    tile_h: u32,
    layer_coords: &[TileCoord],
    store: &mut DocumentStore,
    decoded_tile_count: &mut usize,
    total_mask_entries: &mut usize,
    limits: &Sai2DecodeLimits,
    opaque_reveal_tile_id: &mut Option<TileId>,
) -> Result<Vec<(TileCoord, TileId)>, StorageError> {
    let mut touched_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();

    decode_dpcm_block_rows::<1, _>(
        blob,
        "mpix",
        tile_x,
        tile_y,
        tile_w,
        tile_h,
        |tx, ty, block| {
            match block {
                SparseBlockData::Solid([conceal]) => {
                    if conceal == 0 {
                        return Ok(());
                    }
                    let reveal_u16 = concealment14_to_reveal_u16(conceal);
                    write_solid_subtile_mask(
                        &mut touched_tiles,
                        tx,
                        ty,
                        reveal_u16,
                        decoded_tile_count,
                        limits.max_decoded_tiles,
                    )?;
                }
                SparseBlockData::Planes(deltas) => {
                    let plane = reconstruct_14bit_plane(deltas);
                    write_subtile_mask_into_map(
                        &mut touched_tiles,
                        tx,
                        ty,
                        &plane,
                        decoded_tile_count,
                        limits.max_decoded_tiles,
                    )?;
                }
            }
            Ok(())
        },
    )?;

    let mut covered_coords: HashSet<TileCoord> = HashSet::new();
    let canvas_tx = canvas_w.div_ceil(TILE_SIZE) as i32;
    let canvas_ty = canvas_h.div_ceil(TILE_SIZE) as i32;
    let canvas_tile_count = (canvas_tx as usize).saturating_mul(canvas_ty as usize);
    let next_base = total_mask_entries.saturating_add(canvas_tile_count);
    if next_base > limits.max_mask_tile_entries {
        return Err(StorageError::InvalidFormat(format!(
            "SAI2 mask tile entry count ({next_base}) exceeds budget ({})",
            limits.max_mask_tile_entries
        )));
    }

    covered_coords.reserve(canvas_tile_count);
    for cy in 0..canvas_ty {
        for cx in 0..canvas_tx {
            covered_coords.insert(TileCoord { x: cx, y: cy });
        }
    }
    for &coord in layer_coords {
        if covered_coords.insert(coord)
            && total_mask_entries.saturating_add(covered_coords.len())
                > limits.max_mask_tile_entries
        {
            return Err(StorageError::InvalidFormat(format!(
                "SAI2 mask tile entry count ({}) exceeds budget ({})",
                total_mask_entries.saturating_add(covered_coords.len()),
                limits.max_mask_tile_entries
            )));
        }
    }
    for &coord in touched_tiles.keys() {
        if covered_coords.insert(coord)
            && total_mask_entries.saturating_add(covered_coords.len())
                > limits.max_mask_tile_entries
        {
            return Err(StorageError::InvalidFormat(format!(
                "SAI2 mask tile entry count ({}) exceeds budget ({})",
                total_mask_entries.saturating_add(covered_coords.len()),
                limits.max_mask_tile_entries
            )));
        }
    }

    *total_mask_entries = total_mask_entries.saturating_add(covered_coords.len());

    let mut init_fill = Vec::with_capacity(covered_coords.len());
    for coord in covered_coords {
        if let Some(buf) = touched_tiles.remove(&coord) {
            if buf.as_pixels().iter().any(|p| p[3] > 0) {
                if let Some(tid) = store.pool_mut().insert(buf) {
                    init_fill.push((coord, tid));
                }
            }
        } else {
            let opaque_id = match *opaque_reveal_tile_id {
                Some(id) => id,
                None => {
                    bump_tile_budget(decoded_tile_count, limits.max_decoded_tiles)?;
                    let full_buf = TileBuffer::from_raw_pixels(vec![
                        [65_535u16; 4];
                        (TILE_SIZE as usize)
                            * (TILE_SIZE as usize)
                    ])
                    .expect("tile pixel count matches TILE_SIZE^2");
                    let id = store.pool_mut().insert(full_buf).ok_or_else(|| {
                        StorageError::CorruptData("failed to allocate opaque mask tile".to_owned())
                    })?;
                    *opaque_reveal_tile_id = Some(id);
                    id
                }
            };
            init_fill.push((coord, opaque_id));
        }
    }

    Ok(init_fill)
}

fn reconstruct_14bit_plane(deltas: &[i16]) -> [u16; SAI2_SUBTILE_PIXELS] {
    let mut out = [0u16; SAI2_SUBTILE_PIXELS];
    for y in 0..SAI2_SUBTILE_SIZE {
        let row_off = y * SAI2_SUBTILE_SIZE;
        for x in 0..SAI2_SUBTILE_SIZE {
            let left = if x > 0 {
                i32::from(out[row_off + x - 1])
            } else {
                0
            };
            let up = if y > 0 {
                i32::from(out[row_off - SAI2_SUBTILE_SIZE + x])
            } else {
                0
            };
            let ul = if x > 0 && y > 0 {
                i32::from(out[row_off - SAI2_SUBTILE_SIZE + x - 1])
            } else {
                0
            };
            let pred = (left + up - ul).clamp(0, SAI2_VALUE_MAX);
            let v = (pred + i32::from(deltas[row_off + x])).clamp(0, SAI2_VALUE_MAX);
            out[row_off + x] = v as u16;
        }
    }
    out
}

#[inline]
fn bgra14_to_linear_rgba16(b_raw: u16, g_raw: u16, r_raw: u16, a_raw: u16) -> [u16; 4] {
    let a_f = (f32::from(a_raw) / 16_384.0).clamp(0.0, 1.0);
    let inv_a = 1.0 / f32::from(a_raw);
    let r_srgb = (f32::from(r_raw) * inv_a).clamp(0.0, 1.0);
    let g_srgb = (f32::from(g_raw) * inv_a).clamp(0.0, 1.0);
    let b_srgb = (f32::from(b_raw) * inv_a).clamp(0.0, 1.0);

    let r_lin = srgb_to_linear_f32(r_srgb) * a_f;
    let g_lin = srgb_to_linear_f32(g_srgb) * a_f;
    let b_lin = srgb_to_linear_f32(b_srgb) * a_f;

    [
        f32_to_u16(r_lin),
        f32_to_u16(g_lin),
        f32_to_u16(b_lin),
        f32_to_u16(a_f),
    ]
}

#[inline]
fn concealment14_to_reveal_u16(conceal: u16) -> u16 {
    let reveal = (SAI2_VALUE_MAX - i32::from(conceal)).clamp(0, SAI2_VALUE_MAX);
    f32_to_u16((reveal as f32 / 16_384.0).clamp(0.0, 1.0))
}

fn get_or_insert_tile_within_budget<'a>(
    map: &'a mut HashMap<TileCoord, TileBuffer>,
    coord: TileCoord,
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
    default_fill: Option<[u16; 4]>,
) -> Result<&'a mut TileBuffer, StorageError> {
    match map.entry(coord) {
        std::collections::hash_map::Entry::Occupied(entry) => Ok(entry.into_mut()),
        std::collections::hash_map::Entry::Vacant(entry) => {
            bump_tile_budget(decoded_tile_count, max_decoded_tiles)?;
            let buf = match default_fill {
                Some(px) => TileBuffer::from_raw_pixels(vec![
                    px;
                    (TILE_SIZE as usize)
                        * (TILE_SIZE as usize)
                ])
                .expect("tile pixel count matches TILE_SIZE^2"),
                None => TileBuffer::new_empty(),
            };
            Ok(entry.insert(buf))
        }
    }
}

fn write_solid_subtile_rgba16(
    map: &mut HashMap<TileCoord, TileBuffer>,
    tx: i32,
    ty: i32,
    px: [u16; 4],
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<(), StorageError> {
    let base_x = i64::from(tx) * (SAI2_SUBTILE_SIZE as i64);
    let base_y = i64::from(ty) * (SAI2_SUBTILE_SIZE as i64);
    for sy in 0..SAI2_SUBTILE_SIZE {
        let doc_y_i64 = base_y + (sy as i64);
        if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_y_i64) {
            continue;
        }
        let doc_y = doc_y_i64 as i32;
        for sx in 0..SAI2_SUBTILE_SIZE {
            let doc_x_i64 = base_x + (sx as i64);
            if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_x_i64) {
                continue;
            }
            let doc_x = doc_x_i64 as i32;
            let coord = TileCoord::from_pixel(doc_x, doc_y);
            let (ox, oy) = coord.pixel_origin();
            let lx = (doc_x - ox) as u32;
            let ly = (doc_y - oy) as u32;
            let buf = get_or_insert_tile_within_budget(
                map,
                coord,
                decoded_tile_count,
                max_decoded_tiles,
                None,
            )?;
            buf.set_pixel(lx, ly, px);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn write_subtile_rgba16_into_map(
    map: &mut HashMap<TileCoord, TileBuffer>,
    tx: i32,
    ty: i32,
    b_plane: &[u16; SAI2_SUBTILE_PIXELS],
    g_plane: &[u16; SAI2_SUBTILE_PIXELS],
    r_plane: &[u16; SAI2_SUBTILE_PIXELS],
    a_plane: &[u16; SAI2_SUBTILE_PIXELS],
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<(), StorageError> {
    let base_x = i64::from(tx) * (SAI2_SUBTILE_SIZE as i64);
    let base_y = i64::from(ty) * (SAI2_SUBTILE_SIZE as i64);

    for sy in 0..SAI2_SUBTILE_SIZE {
        let doc_y_i64 = base_y + (sy as i64);
        if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_y_i64) {
            continue;
        }
        let doc_y = doc_y_i64 as i32;
        let row_off = sy * SAI2_SUBTILE_SIZE;
        for sx in 0..SAI2_SUBTILE_SIZE {
            let doc_x_i64 = base_x + (sx as i64);
            if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_x_i64) {
                continue;
            }
            let idx = row_off + sx;
            let a_raw = a_plane[idx];
            if a_raw == 0 {
                continue;
            }
            let doc_x = doc_x_i64 as i32;
            let px = bgra14_to_linear_rgba16(b_plane[idx], g_plane[idx], r_plane[idx], a_raw);
            let coord = TileCoord::from_pixel(doc_x, doc_y);
            let (ox, oy) = coord.pixel_origin();
            let lx = (doc_x - ox) as u32;
            let ly = (doc_y - oy) as u32;
            let buf = get_or_insert_tile_within_budget(
                map,
                coord,
                decoded_tile_count,
                max_decoded_tiles,
                None,
            )?;
            buf.set_pixel(lx, ly, px);
        }
    }
    Ok(())
}

fn write_solid_subtile_mask(
    map: &mut HashMap<TileCoord, TileBuffer>,
    tx: i32,
    ty: i32,
    reveal_u16: u16,
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<(), StorageError> {
    let base_x = i64::from(tx) * (SAI2_SUBTILE_SIZE as i64);
    let base_y = i64::from(ty) * (SAI2_SUBTILE_SIZE as i64);
    let px = [reveal_u16; 4];
    for sy in 0..SAI2_SUBTILE_SIZE {
        let doc_y_i64 = base_y + (sy as i64);
        if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_y_i64) {
            continue;
        }
        let doc_y = doc_y_i64 as i32;
        for sx in 0..SAI2_SUBTILE_SIZE {
            let doc_x_i64 = base_x + (sx as i64);
            if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_x_i64) {
                continue;
            }
            let doc_x = doc_x_i64 as i32;
            let coord = TileCoord::from_pixel(doc_x, doc_y);
            let (ox, oy) = coord.pixel_origin();
            let lx = (doc_x - ox) as u32;
            let ly = (doc_y - oy) as u32;
            let buf = get_or_insert_tile_within_budget(
                map,
                coord,
                decoded_tile_count,
                max_decoded_tiles,
                Some([65_535u16; 4]),
            )?;
            buf.set_pixel(lx, ly, px);
        }
    }
    Ok(())
}

fn write_subtile_mask_into_map(
    map: &mut HashMap<TileCoord, TileBuffer>,
    tx: i32,
    ty: i32,
    plane: &[u16; SAI2_SUBTILE_PIXELS],
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<(), StorageError> {
    if plane.iter().all(|&c| c == 0) {
        return Ok(());
    }
    let base_x = i64::from(tx) * (SAI2_SUBTILE_SIZE as i64);
    let base_y = i64::from(ty) * (SAI2_SUBTILE_SIZE as i64);

    for sy in 0..SAI2_SUBTILE_SIZE {
        let doc_y_i64 = base_y + (sy as i64);
        if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_y_i64) {
            continue;
        }
        let doc_y = doc_y_i64 as i32;
        let row_off = sy * SAI2_SUBTILE_SIZE;
        for sx in 0..SAI2_SUBTILE_SIZE {
            let doc_x_i64 = base_x + (sx as i64);
            if !(-MAX_OFFCANVAS_PIXEL_COORD..=MAX_OFFCANVAS_PIXEL_COORD).contains(&doc_x_i64) {
                continue;
            }
            let doc_x = doc_x_i64 as i32;
            let conceal = plane[row_off + sx];
            let coord = TileCoord::from_pixel(doc_x, doc_y);
            if conceal == 0 && !map.contains_key(&coord) {
                continue;
            }
            let au16 = concealment14_to_reveal_u16(conceal);
            let (ox, oy) = coord.pixel_origin();
            let lx = (doc_x - ox) as u32;
            let ly = (doc_y - oy) as u32;
            let buf = get_or_insert_tile_within_budget(
                map,
                coord,
                decoded_tile_count,
                max_decoded_tiles,
                Some([65_535u16; 4]),
            )?;
            buf.set_pixel(lx, ly, [au16; 4]);
        }
    }
    Ok(())
}

fn decode_and_store_intg_tiles(
    blob: &[u8],
    header: &Sai2Header,
    store: &mut DocumentStore,
    decoded_tile_count: &mut usize,
    max_decoded_tiles: usize,
) -> Result<Vec<TileDelta>, StorageError> {
    if blob.len() < 4 || &blob[0..4] != b"dpcm" {
        return Err(StorageError::InvalidFormat(
            "invalid SAI2 'intg' header (expected 'dpcm')".to_owned(),
        ));
    }

    let channels = if (header.canvas_bg_flags & 7) == 0 {
        4usize
    } else {
        3usize
    };
    let width = header.width as usize;
    let height = header.height as usize;
    let tiles_x = width.div_ceil(SAI2_INTG_TILE_SIZE);
    let tiles_y = height.div_ceil(SAI2_INTG_TILE_SIZE);
    let tiles_count = tiles_x
        .checked_mul(tiles_y)
        .ok_or_else(|| StorageError::CorruptData("SAI2 'intg' tile count overflow".to_owned()))?;
    let table_end = tiles_count
        .checked_mul(4)
        .and_then(|v| v.checked_add(4))
        .ok_or_else(|| StorageError::CorruptData("SAI2 'intg' table overflow".to_owned()))?;
    if table_end > blob.len() {
        return Err(StorageError::CorruptData(
            "truncated SAI2 'intg' tile length table".to_owned(),
        ));
    }

    let mut tile_sizes = Vec::with_capacity(tiles_count);
    for i in 0..tiles_count {
        tile_sizes.push(read_u32_le(blob, 4 + i * 4)? as usize);
    }

    let mut stream = &blob[table_end..];
    let mut deltas = Vec::new();

    for ty in 0..tiles_y {
        let tile_beg_y = ty * SAI2_INTG_TILE_SIZE;
        let tile_size_y = (height - tile_beg_y).min(SAI2_INTG_TILE_SIZE);

        for tx in 0..tiles_x {
            let tile_data_size = tile_sizes[ty * tiles_x + tx];
            if tile_data_size < 2 || tile_data_size > stream.len() {
                return Err(StorageError::CorruptData(
                    "truncated SAI2 'intg' tile payload".to_owned(),
                ));
            }
            if stream[0] != 0xff || stream[1] != (tx & 0xff) as u8 {
                return Err(StorageError::CorruptData(format!(
                    "invalid SAI2 'intg' tile header marker at ({tx},{ty})"
                )));
            }
            let mut tile_bytes = &stream[2..tile_data_size];
            stream = &stream[tile_data_size..];

            let tile_beg_x = tx * SAI2_INTG_TILE_SIZE;
            let tile_size_x = (width - tile_beg_x).min(SAI2_INTG_TILE_SIZE);
            let coord = TileCoord {
                x: tx as i32,
                y: ty as i32,
            };

            let mut prev_row = vec![[0u8; 4]; tile_size_x];
            let mut tile_buf = TileBuffer::new_empty();
            let mut has_non_empty = false;

            for row in 0..tile_size_y {
                let (row_deltas, consumed) = unpack_dpcm_rle16(tile_bytes, tile_size_x * channels)?;
                if consumed == 0 || consumed > tile_bytes.len() {
                    return Err(StorageError::CorruptData(
                        "invalid SAI2 'intg' DPCM row consumption".to_owned(),
                    ));
                }
                tile_bytes = &tile_bytes[consumed..];

                let mut sum = [0u16; 4];
                let mut prev_prev = [0u16; 4];
                let mut cur_row = vec![[0u8; 4]; tile_size_x];

                for x in 0..tile_size_x {
                    let cp = prev_row[x];
                    for c in 0..4 {
                        let d = if c < channels {
                            row_deltas[c * tile_size_x + x] as u16
                        } else {
                            0
                        };
                        let cp_c = u16::from(cp[c]);
                        let mut v = sum[c].wrapping_add(cp_c);
                        v = v.saturating_sub(prev_prev[c]);
                        v = v.saturating_add(0xff00);
                        v = v.saturating_sub(0xff00);
                        v = v.wrapping_add(d);
                        sum[c] = v;
                        prev_prev[c] = cp_c;
                    }
                    let b = sum[0].min(255) as u8;
                    let g = sum[1].min(255) as u8;
                    let r = sum[2].min(255) as u8;
                    let a = if channels == 3 {
                        255
                    } else {
                        sum[3].min(255) as u8
                    };
                    cur_row[x] = [b, g, r, a];
                    if a > 0 {
                        has_non_empty = true;
                        let af = f32::from(a) / 255.0;
                        tile_buf.set_pixel(
                            x as u32,
                            row as u32,
                            [
                                f32_to_u16(srgb_u8_to_linear(r) * af),
                                f32_to_u16(srgb_u8_to_linear(g) * af),
                                f32_to_u16(srgb_u8_to_linear(b) * af),
                                f32_to_u16(af),
                            ],
                        );
                    }
                }
                prev_row = cur_row;
            }

            if !tile_bytes.is_empty() && tile_bytes.iter().any(|&b| b != 0) {
                return Err(StorageError::CorruptData(format!(
                    "unexpected unread bytes in SAI2 'intg' tile ({tx},{ty})"
                )));
            }

            if has_non_empty {
                bump_tile_budget(decoded_tile_count, max_decoded_tiles)?;
                if let Some(tid) = store.pool_mut().insert(tile_buf) {
                    deltas.push(TileDelta {
                        coord,
                        before: None,
                        after: Some(tid),
                    });
                }
            }
        }

        if stream.len() < 2 || stream[0] != 0xff || stream[1] != (tiles_x & 0xff) as u8 {
            return Err(StorageError::CorruptData(format!(
                "missing or invalid SAI2 'intg' end-of-row marker at row {ty}"
            )));
        }
        stream = &stream[2..];
    }

    if stream.len() > 4 || stream.iter().any(|&b| b != 0) {
        return Err(StorageError::CorruptData(
            "unexpected trailing bytes in SAI2 'intg' chunk".to_owned(),
        ));
    }

    Ok(deltas)
}

/// Unpacks a SAI2 `dpcm` variable-length bit stream of `symbol_count` signed 16-bit deltas.
fn unpack_dpcm_rle16(input: &[u8], symbol_count: usize) -> Result<(Vec<i16>, usize), StorageError> {
    let mut out = vec![0i16; symbol_count];
    if symbol_count == 0 {
        return Ok((out, 0));
    }

    let mut off = 0usize;
    let mut rem_bits: u32 = 0;
    let mut mask: u64 = 0;
    let mut idx = 0usize;

    while idx < symbol_count {
        while rem_bits < 32 && off < input.len() {
            let left = input.len() - off;
            let (word, bits) = if left >= 4 {
                let w = u64::from(u32::from_le_bytes([
                    input[off],
                    input[off + 1],
                    input[off + 2],
                    input[off + 3],
                ]));
                off += 4;
                (w, 32u32)
            } else if left >= 2 {
                let w = u64::from(u16::from_le_bytes([input[off], input[off + 1]]));
                off += 2;
                (w, 16u32)
            } else {
                let w = u64::from(input[off]);
                off += 1;
                (w, 8u32)
            };
            let shift = rem_bits;
            if shift < 64 {
                mask |= word << shift;
            }
            rem_bits = rem_bits.saturating_add(bits);
        }

        if mask == 0 {
            return Err(StorageError::CorruptData(
                "unexpected end of SAI2 DPCM bit stream".to_owned(),
            ));
        }

        let first_set = mask.trailing_zeros();
        let next_mask = mask.checked_shr(first_set + 1).unwrap_or(0);
        let op = (2 * first_set) | ((next_mask & 1) as u32);
        let prefix_bits = 2 + first_set;
        if rem_bits < prefix_bits {
            return Err(StorageError::CorruptData(
                "truncated SAI2 DPCM opcode prefix".to_owned(),
            ));
        }
        rem_bits -= prefix_bits;
        mask = next_mask >> 1;

        if op == 0 {
            out[idx] = 0;
            idx += 1;
        } else if op <= 0x0e {
            let need_bits = op + 1;
            if rem_bits < need_bits {
                return Err(StorageError::CorruptData(
                    "truncated SAI2 DPCM delta payload".to_owned(),
                ));
            }
            let neg = ((mask >> op) & 1) != 0;
            let low_mask = (1u64 << op) - 1;
            let mag = (((1u64 << op) | (mask & low_mask)) - 1) as i32;
            let val = if neg { -mag } else { mag };
            out[idx] = val as i16;
            rem_bits -= need_bits;
            mask >>= need_bits;
            idx += 1;
        } else if op == 0x0f {
            if rem_bits < 7 {
                return Err(StorageError::CorruptData(
                    "truncated SAI2 DPCM zero-run length".to_owned(),
                ));
            }
            let zero_fill = ((mask & 0x7f) as usize) + 8;
            rem_bits -= 7;
            mask >>= 7;
            if idx + zero_fill > symbol_count {
                return Err(StorageError::CorruptData(
                    "SAI2 DPCM zero-run exceeds tile symbol count".to_owned(),
                ));
            }
            idx += zero_fill;
        } else {
            return Err(StorageError::CorruptData(format!(
                "invalid SAI2 DPCM opcode {op:#x}"
            )));
        }
    }

    let consumed = off.saturating_sub((rem_bits / 8) as usize);
    Ok((out, consumed))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, StorageError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| StorageError::CorruptData("unexpected EOF reading u32".to_owned()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32_le(bytes: &[u8], offset: usize) -> Result<i32, StorageError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| StorageError::CorruptData("unexpected EOF reading i32".to_owned()))?;
    Ok(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Result<u64, StorageError> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| StorageError::CorruptData("unexpected EOF reading u64".to_owned()))?;
    Ok(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn read_f32_le(bytes: &[u8], offset: usize) -> Result<f32, StorageError> {
    let slice = bytes
        .get(offset..offset + 4)
        .ok_or_else(|| StorageError::CorruptData("unexpected EOF reading f32".to_owned()))?;
    Ok(f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_f64_le(bytes: &[u8], offset: usize) -> Result<f64, StorageError> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| StorageError::CorruptData("unexpected EOF reading f64".to_owned()))?;
    Ok(f64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BitWriter {
        buf: u64,
        bits: u32,
        out: Vec<u8>,
    }

    impl BitWriter {
        fn new() -> Self {
            Self {
                buf: 0,
                bits: 0,
                out: Vec::new(),
            }
        }

        fn push_bits(&mut self, val: u64, n: u32) {
            self.buf |= (val & ((1u64 << n) - 1)) << self.bits;
            self.bits += n;
            while self.bits >= 8 {
                self.out.push((self.buf & 0xff) as u8);
                self.buf >>= 8;
                self.bits -= 8;
            }
        }

        fn finish(mut self) -> Vec<u8> {
            if self.bits > 0 {
                self.out.push((self.buf & 0xff) as u8);
            }
            self.out.extend_from_slice(&[0u8; 4]);
            self.out
        }
    }

    fn encode_dpcm_symbols(symbols: &[i16]) -> Vec<u8> {
        let mut bw = BitWriter::new();
        let mut i = 0;
        while i < symbols.len() {
            if symbols[i] == 0 {
                let mut run = 0usize;
                while i + run < symbols.len() && symbols[i + run] == 0 && run < 135 {
                    run += 1;
                }
                if run >= 8 {
                    bw.push_bits(1u64 << 7, 8);
                    bw.push_bits(1, 1);
                    bw.push_bits((run - 8) as u64, 7);
                    i += run;
                    continue;
                }
                bw.push_bits(0b01, 2);
                i += 1;
                continue;
            }

            let v = i32::from(symbols[i]);
            let neg = v < 0;
            let mag = v.unsigned_abs();
            let target = mag + 1;
            let op = (31 - target.leading_zeros()).clamp(1, 14);
            let first_set = op / 2;
            let next_bit = u64::from(op & 1);
            bw.push_bits(1u64 << first_set, first_set + 1);
            bw.push_bits(next_bit, 1);
            let low = u64::from(target & ((1u32 << op) - 1));
            bw.push_bits(low, op);
            bw.push_bits(u64::from(neg), 1);
            i += 1;
        }
        bw.finish()
    }

    #[test]
    fn dpcm_round_trip_covers_zero_runs_and_signed_deltas() {
        let mut syms = vec![0i16; 1024];
        syms[0] = 1;
        syms[1] = -1;
        syms[2] = 7;
        syms[3] = -25;
        syms[4] = 320;
        syms[5] = -4096;
        syms[6] = 16383;
        syms[500] = -12000;
        syms[1023] = 42;

        let encoded = encode_dpcm_symbols(&syms);
        let (decoded, consumed) = unpack_dpcm_rle16(&encoded, syms.len()).unwrap();
        assert_eq!(decoded, syms);
        assert!(consumed > 0 && consumed <= encoded.len());
    }

    #[test]
    fn dpcm_rejects_zero_run_overflow_and_invalid_opcode() {
        let mut bw = BitWriter::new();
        bw.push_bits(1u64 << 7, 8);
        bw.push_bits(1, 1);
        bw.push_bits(127, 7);
        let overflow_stream = bw.finish();
        assert!(matches!(
            unpack_dpcm_rle16(&overflow_stream, 16),
            Err(StorageError::CorruptData(_))
        ));

        let bad_stream = vec![0u8; 8];
        assert!(matches!(
            unpack_dpcm_rle16(&bad_stream, 16),
            Err(StorageError::CorruptData(_))
        ));
    }

    #[test]
    fn utf16le_name_decoding_handles_cjk_and_bad_surrogates() {
        let utf16: Vec<u16> = "線画层".encode_utf16().collect();
        let mut buf = Vec::new();
        buf.extend_from_slice(&(utf16.len() as u16).to_le_bytes());
        for cu in utf16 {
            buf.extend_from_slice(&cu.to_le_bytes());
        }
        assert_eq!(decode_sai2_name(&buf), "線画层");

        let mut bad = Vec::new();
        bad.extend_from_slice(&2u16.to_le_bytes());
        bad.extend_from_slice(&0xD800u16.to_le_bytes());
        bad.extend_from_slice(&0x0041u16.to_le_bytes());
        let decoded = decode_sai2_name(&bad);
        assert!(decoded.contains('A'));
    }
}
