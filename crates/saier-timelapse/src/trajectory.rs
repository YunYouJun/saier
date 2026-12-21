use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use saier_brush::{
    apply_blur_dab, apply_mixing_dab_with_dual_tip_and_version, combine_dual_brush_alpha,
    diffuse_watercolor_tiles, dry_media_tile_buffer, touched_tile_range_for_disk, BrushDab,
    BrushPreset, BrushTextureKind, ColorMixSpace, CustomBrushTexture, CustomBrushTip, DabGenerator,
    DualBrushBlendMode, MediaPhysicsParams, PressureCurve, SmudgeConfig, SmudgeState, StrokePoint,
    MAX_BRUSH_ASSET_DIM,
};
use saier_scene::{
    apply_impasto_relief_to_buffer, blend_premul_pixel, compute_fill_spread_field,
    compute_flood_fill_mask_rgba, eval_fill_spread_alpha, f32_to_u16, linear_to_srgb_f32,
    linear_to_srgb_u8, srgb_to_linear_f32, srgb_u8_to_linear, u16_to_f32, BlendMode,
    DocumentSnapshot, FillSpreadField, ImpastoLighting, NodeContent, NodeId, RectU32,
    SelectionMask, TileBuffer, TileCoord, TileId, TileSource, MEDIA_CH_GLOSS, MEDIA_CH_HEIGHT,
    TILE_SIZE,
};

use saier_storage::encode_rgba8_to_jpeg;

use crate::recorder::{downscale_rgba, ExportVideoReport, TimelapseError};
use crate::video_io::{encode_jpeg_frames_to_video_auto, find_ffmpeg, VideoEncoderBackend};

fn apply_layer_meta_to_stroke(
    s: &mut RecordedStroke,
    layer_z: Option<i32>,
    meta: &RecordedLayerMeta,
) -> bool {
    // Historical strokes recorded before `layer_meta` must preserve unlocked semantics
    // so retroactively enabling `lock_alpha` on the layer cannot erase initial replay ink.
    let lock_alpha = s.layer_meta.as_ref().is_some_and(|m| m.lock_alpha);
    let new_z = layer_z.or(s.layer_z);
    let new_meta = Some(RecordedLayerMeta {
        blend_mode: meta.blend_mode,
        clipping_mask: meta.clipping_mask,
        opacity_u8: meta.opacity_u8,
        lock_alpha,
        visible: meta.visible,
        clip_base: meta.clip_base.clone(),
        ancestor_clip_groups: meta.ancestor_clip_groups.clone(),
    });
    if s.layer_z != new_z || s.layer_meta != new_meta {
        s.layer_z = new_z;
        s.layer_meta = new_meta;
        true
    } else {
        false
    }
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_zero_i8(v: &i8) -> bool {
    *v == 0
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn push_subdivided_delta(
    deltas: &mut Vec<TrajectoryPointDelta>,
    cur_x_q: &mut i32,
    cur_y_q: &mut i32,
    cur_p_u8: &mut u8,
    target_x_q: i32,
    target_y_q: i32,
    target_p_u8: u8,
    tilt_x_i8: i8,
    tilt_y_i8: i8,
    dt_ms: u16,
    raw_dt_ms: f64,
    mut sub_dts: Option<&mut Vec<f32>>,
) {
    const MAX_HOP_Q: i32 = 16_384;
    let start_x_q = *cur_x_q;
    let start_y_q = *cur_y_q;
    let start_p_u8 = *cur_p_u8;
    let total_dx = target_x_q.saturating_sub(start_x_q);
    let total_dy = target_y_q.saturating_sub(start_y_q);
    let max_abs = total_dx.abs().max(total_dy.abs());
    let steps = (max_abs / MAX_HOP_Q + i32::from(max_abs % MAX_HOP_Q != 0)).max(1);
    let mut rem_dt = u32::from(dt_ms);
    let mut rem_sub_dt = raw_dt_ms.max(0.0);

    for step in 1..=steps {
        let (nx_q, ny_q, np_u8) = if step == steps {
            (target_x_q, target_y_q, target_p_u8)
        } else {
            let nx =
                start_x_q + ((i64::from(total_dx) * i64::from(step)) / i64::from(steps)) as i32;
            let ny =
                start_y_q + ((i64::from(total_dy) * i64::from(step)) / i64::from(steps)) as i32;
            let dp = i32::from(target_p_u8) - i32::from(start_p_u8);
            let np = (i32::from(start_p_u8) + (dp * step) / steps).clamp(0, 255) as u8;
            (nx, ny, np)
        };
        let rem_steps = (steps - step + 1) as u32;
        let step_dt = (rem_dt / rem_steps) as u16;
        rem_dt = rem_dt.saturating_sub(u32::from(step_dt));
        if let Some(ref mut out_sub) = sub_dts {
            let step_sub = if step == steps {
                rem_sub_dt
            } else {
                rem_sub_dt / f64::from(rem_steps)
            };
            rem_sub_dt = (rem_sub_dt - step_sub).max(0.0);
            out_sub.push(step_sub as f32);
        }
        deltas.push(TrajectoryPointDelta {
            dx_q: (nx_q - *cur_x_q).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            dy_q: (ny_q - *cur_y_q).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
            pressure_u8: np_u8,
            tilt_x_i8,
            tilt_y_i8,
            dt_ms: step_dt,
            continuation: step < steps,
        });
        *cur_x_q = nx_q;
        *cur_y_q = ny_q;
        *cur_p_u8 = np_u8;
    }
}

const fn default_true() -> bool {
    true
}

const fn default_u8_255() -> u8 {
    255
}

/// Recursive child description inside a [`ClipGroupSpec`] used when a clipping layer clips to a Group sibling.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipGroupChild {
    /// Non-clipping hidden or adjustment child that resets subsequent sibling clip bases to zero.
    EmptyBase,
    /// Visible raster or vector child layer.
    Layer { id: u64, clipping_mask: bool },
    /// Nested visible group child.
    Group {
        opacity_u8: u8,
        clipping_mask: bool,
        children: Vec<ClipGroupChild>,
    },
}

/// Captures a Group sibling tree for exact clipping-base alpha evaluation during replay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipGroupSpec {
    pub opacity_u8: u8,
    pub children: Vec<ClipGroupChild>,
}

/// Identifies how a clipping-mask layer resolves its base layer during trajectory replay.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipBaseRef {
    /// Legacy fallback for pre-v2 trajectories: clip against the preceding painted sibling in `ordered`.
    #[default]
    LegacyAdjacent,
    /// Clipped layer has no base sibling beneath it (renders unclipped, matching compositor behavior).
    None,
    /// Clipped layer binds to an explicit non-clipping leaf sibling node ID (even if blank or hidden).
    Layer(u64),
    /// Clipped layer binds to a non-clipping Group sibling tree.
    Group(ClipGroupSpec),
    /// Multi-source clip intersection (retained for forward/backward compatibility).
    All(Vec<ClipBaseRef>),
}

/// Ancestor clipping group entry ordered outermost-to-innermost so replay composites subgroups before masking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AncestorClipGroup {
    pub group_id: u64,
    #[serde(default = "default_u8_255")]
    pub opacity_u8: u8,
    #[serde(default)]
    pub blend_mode: BlendMode,
    pub clip_base: ClipBaseRef,
}

fn node_chain_visible(snap: &DocumentSnapshot, node_id: NodeId) -> bool {
    let mut visited = HashSet::new();
    let mut cur = Some(node_id);
    while let Some(nid) = cur {
        if !visited.insert(nid) {
            return false;
        }
        let Some(node) = snap.node(nid) else {
            return false;
        };
        if !node.visible {
            return false;
        }
        cur = node.parent;
    }
    true
}

fn collect_clip_group_children(
    snap: &DocumentSnapshot,
    group_id: NodeId,
    visited: &mut HashSet<NodeId>,
) -> Vec<ClipGroupChild> {
    let Some(group_node) = snap.node(group_id) else {
        return Vec::new();
    };
    let mut children = Vec::with_capacity(group_node.children.len());
    for &child_id in &group_node.children {
        let Some(child) = snap.node(child_id) else {
            continue;
        };
        if matches!(child.content, NodeContent::Ruler(_)) {
            continue;
        }
        if !child.visible || child.opacity <= 1e-6 {
            if !child.clipping_mask {
                children.push(ClipGroupChild::EmptyBase);
            }
            continue;
        }
        match &child.content {
            NodeContent::Adjustment(_) => {
                if !child.clipping_mask {
                    children.push(ClipGroupChild::EmptyBase);
                }
            }
            NodeContent::Ruler(_) => {}
            NodeContent::Group => {
                if !visited.insert(child.id) {
                    if !child.clipping_mask {
                        children.push(ClipGroupChild::EmptyBase);
                    }
                    continue;
                }
                let sub = collect_clip_group_children(snap, child.id, visited);
                children.push(ClipGroupChild::Group {
                    opacity_u8: (child.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                    clipping_mask: child.clipping_mask,
                    children: sub,
                });
            }
            NodeContent::Raster { .. } | NodeContent::Vector { .. } | NodeContent::Text { .. } => {
                children.push(ClipGroupChild::Layer {
                    id: child.id.0,
                    clipping_mask: child.clipping_mask,
                });
            }
        }
    }
    children
}

fn resolve_direct_clip_base_ref(snap: &DocumentSnapshot, layer_id: NodeId) -> ClipBaseRef {
    let Some(node) = snap.node(layer_id) else {
        return ClipBaseRef::None;
    };
    if !node.clipping_mask {
        return ClipBaseRef::None;
    }
    let Some(parent_id) = node.parent else {
        return ClipBaseRef::None;
    };
    let Some(parent) = snap.node(parent_id) else {
        return ClipBaseRef::None;
    };
    let Some(pos) = parent.children.iter().position(|&c| c == layer_id) else {
        return ClipBaseRef::None;
    };
    for &sib_id in parent.children[..pos].iter().rev() {
        let Some(sib) = snap.node(sib_id) else {
            continue;
        };
        if matches!(sib.content, NodeContent::Ruler(_)) {
            continue;
        }
        if !sib.clipping_mask {
            if matches!(sib.content, NodeContent::Group) {
                if !node_chain_visible(snap, sib.id) || sib.opacity <= 1e-6 {
                    return ClipBaseRef::Group(ClipGroupSpec {
                        opacity_u8: 0,
                        children: Vec::new(),
                    });
                }
                let mut visited = HashSet::new();
                visited.insert(sib.id);
                let children = collect_clip_group_children(snap, sib.id, &mut visited);
                return ClipBaseRef::Group(ClipGroupSpec {
                    opacity_u8: (sib.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                    children,
                });
            }
            return ClipBaseRef::Layer(sib.id.0);
        }
    }
    ClipBaseRef::None
}

/// Resolves the direct sibling clipping base for `layer_id` (matching [`saier_scene::compositor`] rules).
#[must_use]
pub fn resolve_clip_base_ref(snap: &DocumentSnapshot, layer_id: NodeId) -> ClipBaseRef {
    resolve_direct_clip_base_ref(snap, layer_id)
}

/// Resolves enclosing clipping groups (`node.clipping_mask == true`) from outermost to innermost
/// so replay can composite each clipped group in isolation before applying its ancestor clip mask.
#[must_use]
pub fn resolve_ancestor_clip_groups(
    snap: &DocumentSnapshot,
    layer_id: NodeId,
) -> Vec<AncestorClipGroup> {
    let mut groups = Vec::new();
    let mut visited = HashSet::new();
    visited.insert(layer_id);
    let mut cur = snap.node(layer_id).and_then(|n| n.parent);
    while let Some(nid) = cur {
        if !visited.insert(nid) {
            break;
        }
        let Some(node) = snap.node(nid) else {
            break;
        };
        if nid != snap.root_id && matches!(node.content, NodeContent::Group) {
            let opacity_u8 = (node.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
            let isolated = node.clipping_mask
                || opacity_u8 < 255
                || !matches!(node.blend_mode, BlendMode::Normal | BlendMode::PassThrough);
            if isolated {
                let clip_base = if node.clipping_mask {
                    resolve_direct_clip_base_ref(snap, nid)
                } else {
                    ClipBaseRef::None
                };
                groups.push(AncestorClipGroup {
                    group_id: nid.0,
                    opacity_u8,
                    blend_mode: node.blend_mode,
                    clip_base,
                });
            }
        }
        cur = node.parent;
    }
    groups.reverse();
    groups
}

impl ClipBaseRef {
    fn is_legacy(&self) -> bool {
        matches!(self, Self::LegacyAdjacent)
    }
}

/// Layer compositing properties captured alongside a trajectory entry for exact replay parity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedLayerMeta {
    #[serde(default)]
    pub blend_mode: BlendMode,
    #[serde(default)]
    pub clipping_mask: bool,
    #[serde(default = "default_u8_255")]
    pub opacity_u8: u8,
    #[serde(default)]
    pub lock_alpha: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "ClipBaseRef::is_legacy")]
    pub clip_base: ClipBaseRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ancestor_clip_groups: Vec<AncestorClipGroup>,
}

impl Default for RecordedLayerMeta {
    fn default() -> Self {
        Self {
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            opacity_u8: 255,
            lock_alpha: false,
            visible: true,
            clip_base: ClipBaseRef::LegacyAdjacent,
            ancestor_clip_groups: Vec::new(),
        }
    }
}

/// Optional per-stroke brush dynamics and texture overrides captured for exact replay parity.
/// Compact RLE-encoded custom brush tip bitmap (`0` = transparent, `255` = opaque).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedTipBitmap {
    pub id: String,
    pub width: u32,
    pub height: u32,
    /// Compact RLE-encoded u8 alpha bytes (`width * height`) using the existing `encode_rle_u8` / `decode_rle_u8`.
    pub alpha_rle: Vec<u8>,
}

impl RecordedTipBitmap {
    /// Encodes a [`CustomBrushTip`] into a compact RLE representation.
    #[must_use]
    pub fn from_tip(tip: &CustomBrushTip) -> Self {
        Self {
            id: tip.id.clone(),
            width: tip.width,
            height: tip.height,
            alpha_rle: encode_rle_u8(&tip.alpha),
        }
    }

    /// Returns `true` when `width` and `height` fall within supported bitmap bounds (`1..=512`).
    #[must_use]
    pub const fn has_valid_dimensions(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.width <= MAX_BRUSH_ASSET_DIM
            && self.height <= MAX_BRUSH_ASSET_DIM
    }

    /// Decodes this RLE bitmap back into a [`CustomBrushTip`].
    #[must_use]
    pub fn to_tip(&self) -> Option<CustomBrushTip> {
        if !self.has_valid_dimensions() {
            return None;
        }
        let expected_len = (self.width as usize).checked_mul(self.height as usize)?;
        let alpha = decode_rle_u8(&self.alpha_rle, expected_len);
        CustomBrushTip::new(
            self.id.clone(),
            self.id.clone(),
            self.width,
            self.height,
            alpha,
        )
    }

    /// Encodes a [`CustomBrushTexture`] into a compact RLE representation for replay.
    #[must_use]
    pub fn from_texture(id: impl Into<String>, tex: &CustomBrushTexture) -> Self {
        Self {
            id: id.into(),
            width: tex.width,
            height: tex.height,
            alpha_rle: encode_rle_u8(&tex.alpha),
        }
    }

    /// Decodes this RLE bitmap back into a [`CustomBrushTexture`].
    #[must_use]
    pub fn to_texture(&self) -> Option<CustomBrushTexture> {
        if !self.has_valid_dimensions() {
            return None;
        }
        let expected_len = (self.width as usize).checked_mul(self.height as usize)?;
        let alpha = decode_rle_u8(&self.alpha_rle, expected_len);
        CustomBrushTexture::new(self.id.clone(), self.width, self.height, alpha)
    }

    /// Computes a deterministic content key (`id + dims + decoded alpha`) with zero heap
    /// allocation when dimensions are within bounds, or `None` if dimensions are invalid.
    #[must_use]
    pub fn try_content_key(&self) -> Option<String> {
        if !self.has_valid_dimensions() {
            return None;
        }
        let expected_len = (self.width as usize).checked_mul(self.height as usize)?;
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let prime: u64 = 0x0100_0000_01b3;
        let mut feed = |b: u8| {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(prime);
        };
        for &b in self.id.as_bytes() {
            feed(b);
        }
        feed(0);
        for &b in &self.width.to_le_bytes() {
            feed(b);
        }
        for &b in &self.height.to_le_bytes() {
            feed(b);
        }
        let mut pos = 0usize;
        for &[count_u8, val] in self.alpha_rle.as_chunks::<2>().0 {
            let count = count_u8 as usize;
            if count == 0 {
                continue;
            }
            let take = count.min(expected_len.saturating_sub(pos));
            for _ in 0..take {
                feed(val);
            }
            pos += take;
            if pos >= expected_len {
                break;
            }
        }
        while pos < expected_len {
            feed(0);
            pos += 1;
        }
        Some(format!("{}:{hash:016x}", self.id))
    }

    /// Computes a deterministic content key (`id + dims + decoded alpha`) with zero heap
    /// allocation for pixel data, matching [`bitmap_asset_key`]. Invalid dimensions fall
    /// back to a header + bounded raw-RLE hash without looping over `width * height`.
    #[must_use]
    pub fn content_key(&self) -> String {
        self.try_content_key().unwrap_or_else(|| {
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            let prime: u64 = 0x0100_0000_01b3;
            let mut feed = |b: u8| {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(prime);
            };
            for &b in self.id.as_bytes() {
                feed(b);
            }
            feed(0xff);
            for &b in &self.width.to_le_bytes() {
                feed(b);
            }
            for &b in &self.height.to_le_bytes() {
                feed(b);
            }
            for &b in self.alpha_rle.iter().take(4096) {
                feed(b);
            }
            format!("{}:{hash:016x}", self.id)
        })
    }
}

/// Computes the canonical asset key matching [`RecordedTipBitmap::content_key`] for
/// deduplicated trajectory bitmap references.
#[must_use]
pub fn bitmap_asset_key(id: &str, width: u32, height: u32, alpha: &[u8]) -> String {
    if width == 0 || height == 0 || width > MAX_BRUSH_ASSET_DIM || height > MAX_BRUSH_ASSET_DIM {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let prime: u64 = 0x0100_0000_01b3;
        let mut feed = |b: u8| {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(prime);
        };
        for &b in id.as_bytes() {
            feed(b);
        }
        feed(0xff);
        for &b in &width.to_le_bytes() {
            feed(b);
        }
        for &b in &height.to_le_bytes() {
            feed(b);
        }
        for &b in alpha.iter().take(4096) {
            feed(b);
        }
        return format!("{id}:{hash:016x}");
    }
    let expected_len = (width as usize).saturating_mul(height as usize);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let prime: u64 = 0x0100_0000_01b3;
    let mut feed = |b: u8| {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(prime);
    };
    for &b in id.as_bytes() {
        feed(b);
    }
    feed(0);
    for &b in &width.to_le_bytes() {
        feed(b);
    }
    for &b in &height.to_le_bytes() {
        feed(b);
    }
    let slice = &alpha[..alpha.len().min(expected_len)];
    for &b in slice {
        feed(b);
    }
    for _ in slice.len()..expected_len {
        feed(0);
    }
    format!("{id}:{hash:016x}")
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecordedBrushOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix_pressure_floor: Option<f32>,
    /// Older records always used one interval per segment.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pressure_spacing: bool,
    /// Calibrated size and density at pen-down, when different from the preset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_curves: Option<[PressureCurve; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_kind: Option<BrushTextureKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_strength_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_scale_q: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_edge_only_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wet_edge_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dilution_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_jitter_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scatter_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roundness_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_deg: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_size_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_roundness_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_angle_follow_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_scatter_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_texture_density_u8: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pigment_mix: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_mix_space: Option<ColorMixSpace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pigment_luminance_preserve: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_amount: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_diffusion: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub granulation: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backrun_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impasto_depth: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impasto_gloss: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette_knife: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue_jitter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturation_jitter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightness_jitter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fg_bg_jitter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_pressure_shift: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_velocity_shift: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_color_srgb: Option<[u8; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_scatter: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_rotation: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_strength: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_blend: Option<DualBrushBlendMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip_disabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_color_linear: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secondary_color_linear: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_primary_tip: Option<RecordedTipBitmap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_primary_tip_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_dual_tip: Option<RecordedTipBitmap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_dual_tip_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_texture: Option<RecordedTipBitmap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_texture_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_mode: Option<bool>,
}

impl RecordedBrushOverrides {
    /// Returns `true` when no override field is set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.mix_pressure_floor.is_none()
            && !self.pressure_spacing
            && self.pressure_curves.is_none()
            && self.texture_kind.is_none()
            && self.texture_strength_u8.is_none()
            && self.texture_scale_q.is_none()
            && self.texture_edge_only_u8.is_none()
            && self.wet_edge_u8.is_none()
            && self.dilution_u8.is_none()
            && self.size_jitter_u8.is_none()
            && self.scatter_u8.is_none()
            && self.roundness_u8.is_none()
            && self.rotation_deg.is_none()
            && self.tilt_size_u8.is_none()
            && self.tilt_roundness_u8.is_none()
            && self.tilt_angle_follow_u8.is_none()
            && self.tilt_scatter_u8.is_none()
            && self.tilt_texture_density_u8.is_none()
            && self.pigment_mix.is_none()
            && self.color_mix_space.is_none()
            && self.pigment_luminance_preserve.is_none()
            && self.water_amount.is_none()
            && self.water_diffusion.is_none()
            && self.granulation.is_none()
            && self.backrun_strength.is_none()
            && self.impasto_depth.is_none()
            && self.impasto_gloss.is_none()
            && self.palette_knife.is_none()
            && self.hue_jitter.is_none()
            && self.saturation_jitter.is_none()
            && self.lightness_jitter.is_none()
            && self.fg_bg_jitter.is_none()
            && self.color_pressure_shift.is_none()
            && self.color_velocity_shift.is_none()
            && self.secondary_color_srgb.is_none()
            && self.dual_tip_id.is_none()
            && self.dual_tip_scale.is_none()
            && self.dual_tip_scatter.is_none()
            && self.dual_tip_rotation.is_none()
            && self.dual_tip_strength.is_none()
            && self.dual_tip_blend.is_none()
            && self.spacing.is_none()
            && self.tip_id.is_none()
            && self.dual_tip_disabled.is_none()
            && self.primary_color_linear.is_none()
            && self.secondary_color_linear.is_none()
            && self.custom_primary_tip.is_none()
            && self.custom_primary_tip_ref.is_none()
            && self.custom_dual_tip.is_none()
            && self.custom_dual_tip_ref.is_none()
            && self.custom_texture.is_none()
            && self.custom_texture_ref.is_none()
            && self.texture_scale.is_none()
            && self.seed.is_none()
            && self.binary_mode.is_none()
    }
}

/// Parameters captured for replaying a reference-layer flood fill inside a trajectory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedFillOp {
    pub seeds: Vec<[u32; 2]>,
    #[serde(default)]
    pub reference_layers: Vec<u64>,
    pub tolerance_u8: u8,
    pub close_gap_px: u8,
    pub expand_px: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expand_px_signed: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip_roi: Option<[u32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_bounds: Option<[u32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_rle: Option<Vec<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_alpha_rle: Option<Vec<[u32; 2]>>,
    /// Applies an authored mask at once, including disjoint islands without spread seeds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub instant: bool,
}

impl RecordedFillOp {
    /// Returns the effective signed post-fill edge adjustment (`> 0` expand, `< 0` contract).
    #[must_use]
    pub fn effective_expand_px(&self) -> i32 {
        self.expand_px_signed
            .map(i32::from)
            .unwrap_or_else(|| i32::from(self.expand_px))
    }

    /// Encodes a signed `expand_px` into backward-compatible `(expand_px, expand_px_signed)`.
    #[must_use]
    pub fn pack_expand_px(expand_px: i32) -> (u8, Option<i8>) {
        if expand_px < 0 {
            (0, Some(expand_px.clamp(-128, -1) as i8))
        } else {
            (expand_px.clamp(0, i32::from(u8::MAX)) as u8, None)
        }
    }
}

/// RLE-encodes per-pixel fractional alpha coverage `[0..=255]` as `[alpha_u8, run_length]` pairs.
#[must_use]
pub fn encode_fill_alpha_rle(coverage: &[u8]) -> Vec<[u32; 2]> {
    let mut rle = Vec::new();
    let mut iter = coverage.iter().copied();
    let Some(mut cur_alpha) = iter.next() else {
        return rle;
    };
    let mut run = 1u32;
    for a in iter {
        if a == cur_alpha && run < u32::MAX {
            run += 1;
        } else {
            rle.push([u32::from(cur_alpha), run]);
            cur_alpha = a;
            run = 1;
        }
    }
    rle.push([u32::from(cur_alpha), run]);
    rle
}

/// Decodes `[alpha_u8, run_length]` RLE coverage up to `expected_len` bytes.
#[must_use]
pub fn decode_fill_alpha_rle(runs: &[[u32; 2]], expected_len: usize) -> Vec<u8> {
    let mut out = vec![0u8; expected_len];
    let mut pos = 0usize;
    for &[alpha, count] in runs {
        let take = (count as usize).min(expected_len.saturating_sub(pos));
        if take > 0 && alpha > 0 {
            out[pos..pos + take].fill(alpha.min(255) as u8);
        }
        pos += take;
        if pos >= expected_len {
            break;
        }
    }
    out
}

/// RLE-encodes the filled pixels inside a [`FillSpreadField`] (`dist != u16::MAX`) as
/// alternating `(false_count, true_count, ...)` run lengths for exact trajectory replay.
#[must_use]
pub fn encode_fill_mask_rle(spread: &FillSpreadField) -> ([u32; 4], Vec<u32>) {
    let mut rle = Vec::new();
    let mut current = false;
    let mut run = 0u32;
    for &d in &spread.distances {
        let val = d != u16::MAX;
        if val == current {
            run = run.saturating_add(1);
        } else {
            rle.push(run);
            current = val;
            run = 1;
        }
    }
    if run > 0 {
        rle.push(run);
    }
    (
        [
            spread.bounds.x,
            spread.bounds.y,
            spread.bounds.width,
            spread.bounds.height,
        ],
        rle,
    )
}

/// Mixing / blur algorithm recorded for faithful semantic trajectory replay.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordedMixKind {
    Blur,
    Smudge,
    Watercolor,
}

/// Parameters captured for replaying a blur, smudge, or wet-watercolor mixing stroke.
fn default_color_amount_u8() -> u8 {
    255
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedMixOp {
    pub kind: RecordedMixKind,
    pub strength_u8: u8,
    pub hardness_u8: u8,
    pub persistence_u8: u8,
    pub blending_u8: u8,
    #[serde(default)]
    pub pressure_color_load_u8: u8,
    #[serde(default)]
    pub pressure_blending_u8: u8,
    #[serde(default)]
    pub pressure_dilution_u8: u8,
    pub dilution_u8: u8,
    #[serde(default)]
    pub keep_opacity: bool,
    #[serde(default = "default_color_amount_u8")]
    pub color_amount_u8: u8,
    #[serde(default, skip_serializing_if = "is_false")]
    pub pressure_strength: bool,
}

impl RecordedMixOp {
    /// Capture the same quantized wet stroke parameters for Studio and MCP.
    pub fn from_config(
        kind: RecordedMixKind,
        cfg: &SmudgeConfig,
        strength: f32,
        color_amount: f32,
    ) -> Self {
        let unit = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let color_amount_u8 = unit(color_amount);
        Self {
            kind,
            strength_u8: unit(strength),
            hardness_u8: unit(cfg.hardness),
            persistence_u8: unit(cfg.persistence),
            blending_u8: unit(cfg.blending),
            dilution_u8: unit(cfg.dilution),
            pressure_color_load_u8: unit(cfg.pressure_color_load),
            pressure_blending_u8: unit(cfg.pressure_blending),
            pressure_dilution_u8: unit(cfg.pressure_dilution),
            keep_opacity: cfg.keep_opacity,
            color_amount_u8,
            pressure_strength: matches!(kind, RecordedMixKind::Blur | RecordedMixKind::Smudge)
                || (kind == RecordedMixKind::Watercolor && color_amount_u8 == 0),
        }
    }

    fn uses_pressure_mix(self) -> bool {
        self.kind == RecordedMixKind::Watercolor
            && (self.pressure_color_load_u8 != 0
                || self.pressure_blending_u8 != 0
                || self.pressure_dilution_u8 != 0)
    }
}

/// Single delta-quantized stroke point (`0.25 px` spatial resolution).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrajectoryPointDelta {
    pub dx_q: i16,
    pub dy_q: i16,
    pub pressure_u8: u8,
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub tilt_x_i8: i8,
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub tilt_y_i8: i8,
    pub dt_ms: u16,
    #[serde(default, skip_serializing_if = "is_false")]
    pub continuation: bool,
}

fn encode_rle_u8(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut iter = bytes.iter().copied();
    let Some(mut cur) = iter.next() else {
        return out;
    };
    let mut count = 1u8;
    for b in iter {
        if b == cur && count < u8::MAX {
            count += 1;
        } else {
            out.push(count);
            out.push(cur);
            cur = b;
            count = 1;
        }
    }
    out.push(count);
    out.push(cur);
    out
}

fn decode_rle_u8(rle: &[u8], expected_len: usize) -> Vec<u8> {
    let mut out = vec![0u8; expected_len];
    let mut pos = 0usize;
    for &[count_u8, val] in rle.as_chunks::<2>().0 {
        let count = count_u8 as usize;
        if count == 0 {
            continue;
        }
        let take = count.min(expected_len.saturating_sub(pos));
        if take > 0 && val > 0 {
            out[pos..pos + take].fill(val);
        }
        pos += take;
        if pos >= expected_len {
            break;
        }
    }
    out
}

struct RawAlphaTileSource {
    tiles: HashMap<TileId, std::sync::Arc<TileBuffer>>,
}

impl TileSource for RawAlphaTileSource {
    fn get_tile(&self, id: TileId) -> Option<std::sync::Arc<TileBuffer>> {
        self.tiles.get(&id).cloned()
    }
}

/// Compact RLE-encoded selection coverage clip attached to a stroke for exact replay clipping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordedSelectionClip {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Compact RLE-encoded u8 alpha mask (`width * height` bytes, `0..=255`).
    pub alpha_rle: Vec<u8>,
}

impl RecordedSelectionClip {
    /// Extracts the tight non-zero bounding box of `mask` and RLE-encodes its u8 coverage.
    /// Returns `None` when `mask` is empty or contains no non-zero pixels.
    #[must_use]
    pub fn from_selection_mask(mask: &SelectionMask) -> Option<Self> {
        if mask.is_empty() || mask.width() == 0 || mask.height() == 0 {
            return None;
        }
        let bounds = mask.bounds()?;
        let x0 = bounds.x.min(mask.width());
        let y0 = bounds.y.min(mask.height());
        let x1 = bounds.x.saturating_add(bounds.width).min(mask.width());
        let y1 = bounds.y.saturating_add(bounds.height).min(mask.height());
        if x0 >= x1 || y0 >= y1 {
            return None;
        }

        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        for py in y0..y1 {
            for px in x0..x1 {
                let v = (mask.alpha_at(px as i32, py as i32) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                if v > 0 {
                    min_x = min_x.min(px);
                    min_y = min_y.min(py);
                    max_x = max_x.max(px);
                    max_y = max_y.max(py);
                }
            }
        }
        if min_x > max_x || min_y > max_y {
            return None;
        }

        let width = max_x - min_x + 1;
        let height = max_y - min_y + 1;
        let mut raw = Vec::with_capacity((width as usize).saturating_mul(height as usize));
        for py in min_y..=max_y {
            for px in min_x..=max_x {
                let v = (mask.alpha_at(px as i32, py as i32) * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                raw.push(v);
            }
        }
        Some(Self {
            x: min_x,
            y: min_y,
            width,
            height,
            alpha_rle: encode_rle_u8(&raw),
        })
    }

    /// Reconstructs a document-space [`SelectionMask`] for a canvas of size `(canvas_w, canvas_h)`.
    #[must_use]
    pub fn to_selection_mask(&self, canvas_w: u32, canvas_h: u32) -> SelectionMask {
        if self.width == 0
            || self.height == 0
            || canvas_w == 0
            || canvas_h == 0
            || self.x >= canvas_w
            || self.y >= canvas_h
        {
            return SelectionMask::new_empty(canvas_w, canvas_h);
        }
        let raw_len = (self.width as usize).saturating_mul(self.height as usize);
        let raw = decode_rle_u8(&self.alpha_rle, raw_len);
        let x1 = self.x.saturating_add(self.width).min(canvas_w);
        let y1 = self.y.saturating_add(self.height).min(canvas_h);
        let tile_size_i = TILE_SIZE as i32;
        let mut tile_bufs: BTreeMap<TileCoord, TileBuffer> = BTreeMap::new();
        for py in self.y..y1 {
            let row = (py - self.y) as usize * (self.width as usize);
            let ty = (py as i32).div_euclid(tile_size_i);
            let ly = py % TILE_SIZE;
            for px in self.x..x1 {
                let v = raw[row + (px - self.x) as usize];
                if v == 0 {
                    continue;
                }
                let tx = (px as i32).div_euclid(tile_size_i);
                let lx = px % TILE_SIZE;
                let coord = TileCoord { x: tx, y: ty };
                let buf = tile_bufs.entry(coord).or_insert_with(TileBuffer::new_empty);
                buf.set_pixel(lx, ly, [0, 0, 0, f32_to_u16(f32::from(v) / 255.0)]);
            }
        }
        if tile_bufs.is_empty() {
            return SelectionMask::new_empty(canvas_w, canvas_h);
        }
        let mut tile_ids = BTreeMap::new();
        let mut source_tiles = HashMap::with_capacity(tile_bufs.len());
        for (idx, (coord, buf)) in tile_bufs.into_iter().enumerate() {
            let tid = TileId((idx as u64) + 1);
            tile_ids.insert(coord, tid);
            source_tiles.insert(tid, std::sync::Arc::new(buf));
        }
        let source = RawAlphaTileSource {
            tiles: source_tiles,
        };
        SelectionMask::from_layer_alpha(&tile_ids, &source, canvas_w, canvas_h)
    }
}

/// Compact delta-encoded representation of a single stroke, pen-up hover travel segment,
/// reference-layer flood fill, or layer clear event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordedStroke {
    pub seq: u64,
    pub layer_id: u64,
    pub preset_id: String,
    pub color_srgb: [u8; 4],
    pub radius_q: u16,
    pub opacity_u8: u8,
    pub hardness_u8: u8,
    pub erase: bool,
    #[serde(default)]
    pub hover: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<RecordedFillOp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix_op: Option<RecordedMixOp>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_layer: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub delete_layer: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub dry_layer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impasto_lighting: Option<ImpastoLighting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_z: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_meta: Option<RecordedLayerMeta>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush_overrides: Option<RecordedBrushOverrides>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection_clip: Option<RecordedSelectionClip>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub tilt_dynamics_v2: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub stamp_v2: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_tiles: Vec<[i32; 2]>,
    pub start_x_q: i32,
    pub start_y_q: i32,
    pub start_pressure_u8: u8,
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub start_tilt_x_i8: i8,
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub start_tilt_y_i8: i8,
    pub deltas: Vec<TrajectoryPointDelta>,
    /// First normalized 16-bit pressure followed by signed differences per
    /// logical point. Continuation hops have no entry. Legacy readers use u8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_deltas: Option<Vec<i32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dt_sub_ms: Option<Vec<f32>>,
    /// Exact coordinates per logical point when 1 px / binary strokes require
    /// sub-quarter-pixel floor boundaries (`floor(x)`) to match live rasterization.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact_points_xy: Option<Vec<[f32; 2]>>,
}

impl RecordedStroke {
    #[must_use]
    pub fn point_count(&self) -> usize {
        1 + self.deltas.iter().filter(|d| !d.continuation).count()
    }

    #[must_use]
    pub fn replay_units(&self, animate_fills: bool) -> usize {
        if self.delete_layer
            || self.clear_layer
            || self.dry_layer
            || self.impasto_lighting.is_some()
        {
            1
        } else if self.fill.as_ref().is_some_and(|fill| !fill.instant) && animate_fills {
            8
        } else {
            self.point_count()
        }
    }

    #[must_use]
    pub fn start_point(&self) -> [f32; 2] {
        if let Some(&first) = self
            .exact_points_xy
            .as_deref()
            .filter(|pts| pts.len() == self.point_count())
            .and_then(|pts| pts.first())
            .filter(|p| p[0].is_finite() && p[1].is_finite())
        {
            return first;
        }
        [
            (self.start_x_q as f32) * 0.25,
            (self.start_y_q as f32) * 0.25,
        ]
    }

    #[must_use]
    pub fn end_point(&self) -> [f32; 2] {
        if let Some(&last) = self
            .exact_points_xy
            .as_deref()
            .filter(|pts| pts.len() == self.point_count())
            .and_then(|pts| pts.last())
            .filter(|p| p[0].is_finite() && p[1].is_finite())
        {
            return last;
        }
        let mut x_q = self.start_x_q;
        let mut y_q = self.start_y_q;
        for d in &self.deltas {
            x_q += i32::from(d.dx_q);
            y_q += i32::from(d.dy_q);
        }
        [(x_q as f32) * 0.25, (y_q as f32) * 0.25]
    }

    #[must_use]
    pub fn to_points(&self) -> Vec<StrokePoint> {
        let count = self.point_count();
        let mut out = Vec::with_capacity(count);
        let mut x_q = self.start_x_q;
        let mut y_q = self.start_y_q;
        let mut time_ms = 0.0_f64;
        let sub_ms = self
            .dt_sub_ms
            .as_ref()
            .filter(|v| v.len() == self.deltas.len());
        out.push(StrokePoint {
            x: (x_q as f32) * 0.25,
            y: (y_q as f32) * 0.25,
            pressure: f32::from(self.start_pressure_u8) / 255.0,
            tilt_x: f32::from(self.start_tilt_x_i8) / 127.0,
            tilt_y: f32::from(self.start_tilt_y_i8) / 127.0,
            time_ms,
        });
        for (idx, d) in self.deltas.iter().enumerate() {
            x_q = x_q.saturating_add(i32::from(d.dx_q));
            y_q = y_q.saturating_add(i32::from(d.dy_q));
            let dt = sub_ms
                .map(|v| f64::from(v[idx].max(0.0)))
                .unwrap_or_else(|| f64::from(d.dt_ms));
            time_ms += dt;
            if d.continuation {
                continue;
            }
            out.push(StrokePoint {
                x: (x_q as f32) * 0.25,
                y: (y_q as f32) * 0.25,
                pressure: f32::from(d.pressure_u8) / 255.0,
                tilt_x: f32::from(d.tilt_x_i8) / 127.0,
                tilt_y: f32::from(d.tilt_y_i8) / 127.0,
                time_ms,
            });
        }
        // Validate the extension before replacing any legacy samples.
        if let Some(deltas) = self.pressure_deltas.as_deref().filter(|d| d.len() == count) {
            let valid = deltas.iter().try_fold(0_u16, |prev, delta| {
                u16::try_from(i32::from(prev).checked_add(*delta)?).ok()
            });
            if valid.is_some() {
                let mut value = 0_i32;
                for (pt, delta) in out.iter_mut().zip(deltas) {
                    value += delta;
                    pt.pressure = value as f32 / 65535.0;
                }
            }
        }
        if let Some(exact) = self.exact_points_xy.as_deref().filter(|pts| {
            pts.len() == count && pts.iter().all(|p| p[0].is_finite() && p[1].is_finite())
        }) {
            for (pt, &[ex, ey]) in out.iter_mut().zip(exact) {
                pt.x = ex;
                pt.y = ey;
            }
        }
        out
    }

    fn dab_generator(&self) -> DabGenerator {
        DabGenerator::for_replay(
            self.brush_overrides
                .as_ref()
                .is_some_and(|ov| ov.pressure_spacing),
        )
    }

    fn build_preset(&self) -> BrushPreset {
        let radius = (f32::from(self.radius_q) / 10.0).max(0.5);
        // Preserve legacy Pen fallback and dab generation for pre-stamp_v2 records.
        let mut preset = if !self.stamp_v2
            && matches!(
                self.preset_id.as_str(),
                "blur"
                    | "sai2_blur"
                    | "sai2-blur"
                    | "smudge"
                    | "sai2_smudge"
                    | "sai2-smudge"
                    | "binary"
                    | "binary_pen"
                    | "binary-pen"
                    | "sai2_pencil"
                    | "sai2-pencil"
                    | "sai2_marker"
                    | "sai2-marker"
                    | "sai2_airbrush"
                    | "sai2-airbrush"
            ) {
            let mut pen = BrushPreset::default_pen(radius);
            pen.id = self.preset_id.clone();
            pen
        } else {
            BrushPreset::from_id(&self.preset_id, radius)
        };
        if self.stamp_v2 {
            preset.base_radius = radius;
        } else {
            preset.legacy_dab_radius = true;
        }
        let opacity_floor = if self.mix_op.is_some_and(RecordedMixOp::uses_pressure_mix) {
            0.0
        } else if self.stamp_v2 {
            0.01
        } else {
            0.05
        };
        preset.opacity = (f32::from(self.opacity_u8) / 255.0).max(opacity_floor);
        preset.hardness = (f32::from(self.hardness_u8) / 255.0).clamp(0.0, 1.0);
        let has_explicit_tilt_override = self.brush_overrides.as_ref().is_some_and(|ov| {
            ov.tilt_size_u8.is_some()
                || ov.tilt_roundness_u8.is_some()
                || ov.tilt_angle_follow_u8.is_some()
                || ov.tilt_scatter_u8.is_some()
                || ov.tilt_texture_density_u8.is_some()
        });
        // Preserve pre-M5-03 legacy tilt evaluator for archived trajectories without v2 metadata.
        if !self.tilt_dynamics_v2 && !has_explicit_tilt_override {
            preset.legacy_tilt = true;
        }
        if let Some(ov) = &self.brush_overrides {
            if let Some(v) = ov.mix_pressure_floor.filter(|v| v.is_finite()) {
                preset.mix_pressure_floor = v.clamp(0.0, 0.99);
            }
            if let Some([ref size, ref opacity]) = ov.pressure_curves {
                let valid_size = (0.05..=8.0).contains(&size.gamma)
                    && (0.0..=1.0).contains(&size.min)
                    && (0.0..=4.0).contains(&size.max);
                let valid_opacity = (0.05..=8.0).contains(&opacity.gamma)
                    && (0.0..=1.0).contains(&opacity.min)
                    && (0.0..=1.0).contains(&opacity.max);
                if valid_size && valid_opacity {
                    preset.pressure_size = size.clone();
                    preset.pressure_opacity = opacity.clone();
                }
            }
            if let Some(kind) = ov.texture_kind {
                preset.texture_kind = kind;
            }
            if let Some(v) = ov.texture_strength_u8 {
                preset.texture_strength = f32::from(v) / 255.0;
            }
            if let Some(v) = ov.texture_scale_q {
                preset.texture_scale = (f32::from(v) / 10.0).max(0.1);
            }
            if let Some(v) = ov.texture_scale.filter(|v| v.is_finite() && *v > 0.0) {
                preset.texture_scale = v.clamp(0.1, 16.0);
            }
            if let Some(v) = ov.texture_edge_only_u8 {
                preset.texture_edge_only = f32::from(v) / 255.0;
            }
            if let Some(v) = ov.wet_edge_u8 {
                preset.wet_edge = f32::from(v) / 255.0;
            }
            if let Some(v) = ov.dilution_u8 {
                preset.dilution = f32::from(v) / 255.0;
            }
            if let Some(v) = ov.size_jitter_u8 {
                preset.size_jitter = f32::from(v) / 255.0;
            }
            if let Some(v) = ov.scatter_u8 {
                preset.scatter = f32::from(v) / 50.0;
            }
            if let Some(v) = ov.roundness_u8 {
                preset.roundness = (f32::from(v) / 255.0).clamp(0.05, 1.0);
            }
            if let Some(deg) = ov.rotation_deg {
                preset.rotation = f32::from(deg).to_radians();
                preset.angle_follow = false;
            }
            if let Some(v) = ov.tilt_size_u8 {
                preset.tilt_size = (f32::from(v) / 255.0 * 2.0).clamp(0.0, 2.0);
            }
            if let Some(v) = ov.tilt_roundness_u8 {
                preset.tilt_roundness = (f32::from(v) / 255.0).clamp(0.0, 1.0);
            }
            if let Some(v) = ov.tilt_angle_follow_u8 {
                preset.tilt_angle_follow = (f32::from(v) / 255.0).clamp(0.0, 1.0);
            }
            if let Some(v) = ov.tilt_scatter_u8 {
                preset.tilt_scatter = (f32::from(v) / 255.0 * 2.0).clamp(0.0, 2.0);
            }
            if let Some(v) = ov.tilt_texture_density_u8 {
                preset.tilt_texture_density = (f32::from(v) / 255.0).clamp(0.0, 1.0);
            }
            if let Some(v) = ov.pigment_mix.filter(|v| v.is_finite()) {
                preset.pigment_mix = v.clamp(0.0, 1.0);
            }
            if let Some(space) = ov.color_mix_space {
                preset.color_mix_space = space;
            }
            if let Some(v) = ov.pigment_luminance_preserve.filter(|v| v.is_finite()) {
                preset.pigment_luminance_preserve = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.water_amount.filter(|v| v.is_finite()) {
                preset.water_amount = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.water_diffusion.filter(|v| v.is_finite()) {
                preset.water_diffusion = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.granulation.filter(|v| v.is_finite()) {
                preset.granulation = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.backrun_strength.filter(|v| v.is_finite()) {
                preset.backrun_strength = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.impasto_depth.filter(|v| v.is_finite()) {
                preset.impasto_depth = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.impasto_gloss.filter(|v| v.is_finite()) {
                preset.impasto_gloss = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.hue_jitter.filter(|v| v.is_finite()) {
                preset.hue_jitter = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.saturation_jitter.filter(|v| v.is_finite()) {
                preset.saturation_jitter = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.lightness_jitter.filter(|v| v.is_finite()) {
                preset.lightness_jitter = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.fg_bg_jitter.filter(|v| v.is_finite()) {
                preset.fg_bg_jitter = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ov.color_pressure_shift.filter(|v| v.is_finite()) {
                preset.color_pressure_shift = v.clamp(-1.0, 1.0);
            }
            if let Some(v) = ov.color_velocity_shift.filter(|v| v.is_finite()) {
                preset.color_velocity_shift = v.clamp(-1.0, 1.0);
            }
            if let Some(v) = ov.spacing.filter(|v| v.is_finite()) {
                preset.spacing = v.clamp(0.01, 4.0);
            }
            if let Some(id) = ov.tip_id.as_deref().filter(|s| !s.is_empty()) {
                preset.tip_id = id.to_owned();
            }
            if ov.dual_tip_disabled == Some(true) {
                preset.dual_tip_id = None;
                preset.dual_tip_strength = 0.0;
            } else {
                if let Some(id) = ov.dual_tip_id.as_deref().filter(|s| !s.is_empty()) {
                    preset.dual_tip_id = Some(id.to_owned());
                }
                if let Some(v) = ov.dual_tip_strength.filter(|v| v.is_finite()) {
                    preset.dual_tip_strength = v.clamp(0.0, 1.0);
                }
            }
            if let Some(v) = ov.dual_tip_scale.filter(|v| v.is_finite()) {
                preset.dual_tip_scale = v.clamp(0.1, 4.0);
            }
            if let Some(v) = ov.dual_tip_scatter.filter(|v| v.is_finite()) {
                preset.dual_tip_scatter = v.clamp(0.0, 2.0);
            }
            if let Some(v) = ov.dual_tip_rotation.filter(|v| v.is_finite()) {
                preset.dual_tip_rotation = v;
            }
            if let Some(blend) = ov.dual_tip_blend {
                preset.dual_tip_blend = blend;
            }
            if let Some(seed) = ov.seed {
                preset.seed = seed;
            }
            if self.stamp_v2 {
                if let Some(binary_mode) = ov.binary_mode {
                    preset.binary_mode = binary_mode;
                }
            }
        }
        preset
    }

    #[doc(hidden)]
    #[must_use]
    pub fn build_preset_for_test(&self) -> BrushPreset {
        self.build_preset()
    }

    fn color_f32(&self) -> [f32; 4] {
        [
            f32::from(self.color_srgb[0]) / 255.0,
            f32::from(self.color_srgb[1]) / 255.0,
            f32::from(self.color_srgb[2]) / 255.0,
            f32::from(self.color_srgb[3]) / 255.0,
        ]
    }

    fn resolve_replay_colors(&self, preset: &BrushPreset) -> ([f32; 4], Option<[f32; 4]>, bool) {
        let ov = self.brush_overrides.as_ref();
        let has_color_dynamics = preset.hue_jitter.abs() > 1e-4
            || preset.saturation_jitter.abs() > 1e-4
            || preset.lightness_jitter.abs() > 1e-4
            || preset.fg_bg_jitter.abs() > 1e-4
            || preset.color_pressure_shift.abs() > 1e-4
            || preset.color_velocity_shift.abs() > 1e-4;
        let has_linear_override = ov.is_some_and(|o| {
            o.primary_color_linear.is_some() || o.secondary_color_linear.is_some()
        });
        let color_is_linear = has_color_dynamics || has_linear_override;

        if color_is_linear {
            let primary = ov.and_then(|o| o.primary_color_linear).unwrap_or_else(|| {
                [
                    srgb_u8_to_linear(self.color_srgb[0]),
                    srgb_u8_to_linear(self.color_srgb[1]),
                    srgb_u8_to_linear(self.color_srgb[2]),
                    f32::from(self.color_srgb[3]) / 255.0,
                ]
            });
            let secondary = ov.and_then(|o| o.secondary_color_linear).or_else(|| {
                ov.and_then(|o| o.secondary_color_srgb).map(|c| {
                    [
                        srgb_u8_to_linear(c[0]),
                        srgb_u8_to_linear(c[1]),
                        srgb_u8_to_linear(c[2]),
                        f32::from(c[3]) / 255.0,
                    ]
                })
            });
            (primary, secondary, true)
        } else {
            let primary = self.color_f32();
            let secondary = ov.and_then(|o| o.secondary_color_srgb).map(|c| {
                [
                    f32::from(c[0]) / 255.0,
                    f32::from(c[1]) / 255.0,
                    f32::from(c[2]) / 255.0,
                    f32::from(c[3]) / 255.0,
                ]
            });
            (primary, secondary, false)
        }
    }

    /// Computes every tile `[tx, ty]` touched by the deterministic `DabGenerator` footprint
    /// for this brush/eraser stroke (matches replay rasterization segment-for-segment).
    #[must_use]
    pub fn touched_tiles(&self) -> Vec<[i32; 2]> {
        if self.hover
            || self.clear_layer
            || self.delete_layer
            || self.dry_layer
            || self.impasto_lighting.is_some()
            || self.fill.is_some()
        {
            return Vec::new();
        }
        let preset = self.build_preset();
        let primary_tip = self
            .brush_overrides
            .as_ref()
            .and_then(|ov| ov.custom_primary_tip.as_ref())
            .and_then(RecordedTipBitmap::to_tip)
            .or_else(|| CustomBrushTip::builtin_by_id_cached(&preset.tip_id).cloned());
        if primary_tip
            .as_ref()
            .is_some_and(|t| t.alpha.iter().all(|&a| a == 0))
        {
            return Vec::new();
        }
        let dual_tip = if preset.dual_tip_id.is_none() || preset.dual_tip_strength <= 1e-4 {
            None
        } else {
            self.brush_overrides
                .as_ref()
                .and_then(|ov| ov.custom_dual_tip.as_ref())
                .and_then(RecordedTipBitmap::to_tip)
                .or_else(|| {
                    preset
                        .dual_tip_id
                        .as_deref()
                        .and_then(CustomBrushTip::builtin_by_id_cached)
                        .cloned()
                })
        };
        if preset.dual_tip_strength >= 1.0 - 1e-4
            && preset.dual_tip_blend == DualBrushBlendMode::Multiply
            && dual_tip
                .as_ref()
                .is_some_and(|t| t.alpha.iter().all(|&a| a == 0))
        {
            return Vec::new();
        }
        let (color, secondary_color, _) = self.resolve_replay_colors(&preset);
        let mut dg = self.dab_generator();
        dg.begin_stroke();
        let mut out: Vec<[i32; 2]> = Vec::new();
        let mut record_dab = |dab: &BrushDab| {
            let (min_tx, max_tx, min_ty, max_ty) = saier_brush::touched_tile_range_for_dab(dab);
            if max_tx < min_tx || max_ty < min_ty {
                return;
            }
            for ty in min_ty..=max_ty {
                for tx in min_tx..=max_tx {
                    let coord = [tx, ty];
                    if !out.contains(&coord) {
                        out.push(coord);
                    }
                }
            }
        };
        for &pt in &self.to_points() {
            for dab in dg.add_point_with_secondary(&preset, color, secondary_color, pt) {
                record_dab(&dab);
            }
        }
        for dab in dg.finish_stroke_with_secondary(&preset, color, secondary_color) {
            record_dab(&dab);
        }
        out
    }
}

/// Summary footprint metrics for recorded brush trajectories.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrajectoryStats {
    pub stroke_count: usize,
    #[serde(default)]
    pub hover_segment_count: usize,
    pub total_points: usize,
    pub raw_bytes: usize,
    pub compressed_bytes: usize,
}

/// Rendering & export options for stroke trajectory replay.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrajectoryReplayOptions {
    pub paper_rgba: [u8; 4],
    pub show_cursor: bool,
    pub include_hover: bool,
    #[serde(default = "default_true")]
    pub animate_fills: bool,
}

impl Default for TrajectoryReplayOptions {
    fn default() -> Self {
        Self {
            paper_rgba: [251, 250, 247, 255],
            show_cursor: true,
            include_hover: true,
            animate_fills: true,
        }
    }
}

/// Ultra-compact delta + zstd stroke trajectory recorder & deterministic video/scrubbing replayer.
#[derive(Clone, Debug, Default)]
pub struct TrajectoryRecorder {
    strokes: Vec<RecordedStroke>,
    next_seq: u64,
    revision: u64,
    cached_stats: OnceLock<TrajectoryStats>,
    defined_tip_keys: HashSet<String>,
    defined_texture_keys: HashSet<String>,
}

impl TrajectoryRecorder {
    #[inline]
    fn mark_mutated(&mut self) {
        self.cached_stats.take();
        self.revision = self.revision.wrapping_add(1);
    }

    /// Monotonic revision counter bumped whenever recorded strokes or metadata mutate.
    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }
}

fn dedup_bitmap_slot(
    inline: &mut Option<RecordedTipBitmap>,
    asset_ref: &mut Option<String>,
    defined_keys: &mut HashSet<String>,
) {
    let Some(key) = inline.as_ref().and_then(RecordedTipBitmap::try_content_key) else {
        return;
    };
    if defined_keys.insert(key.clone()) {
        *asset_ref = None;
    } else {
        *inline = None;
        *asset_ref = Some(key);
    }
}

fn hydrate_bitmap_slot(
    inline: &mut Option<RecordedTipBitmap>,
    asset_ref: &mut Option<String>,
    inline_map: &HashMap<String, RecordedTipBitmap>,
) {
    if inline.is_some() {
        return;
    }
    if let Some(bmp) = asset_ref.as_deref().and_then(|key| inline_map.get(key)) {
        *inline = Some(bmp.clone());
        *asset_ref = None;
    }
}

fn promote_bitmap_slot(
    inline: &mut Option<RecordedTipBitmap>,
    asset_ref: &mut Option<String>,
    surviving_keys: &mut HashSet<String>,
    inline_map: &HashMap<String, RecordedTipBitmap>,
) {
    if inline.is_some() {
        return;
    }
    let Some(key) = asset_ref.as_ref() else {
        return;
    };
    if surviving_keys.contains(key) {
        return;
    }
    if let Some(bmp) = inline_map.get(key) {
        *inline = Some(bmp.clone());
        if let Some(taken_key) = asset_ref.take() {
            surviving_keys.insert(taken_key);
        }
    }
}

impl TrajectoryRecorder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when the given tip or texture bitmap content key is already defined inline
    /// in an earlier recorded stroke.
    #[must_use]
    pub fn has_bitmap_asset(&self, key: &str) -> bool {
        self.defined_tip_keys.contains(key) || self.defined_texture_keys.contains(key)
    }

    /// Returns `true` when a custom tip bitmap with `key` is already defined inline in the log.
    #[must_use]
    pub fn has_tip_asset(&self, key: &str) -> bool {
        self.defined_tip_keys.contains(key)
    }

    /// Returns `true` when a custom paper texture bitmap with `key` is already defined inline in the log.
    #[must_use]
    pub fn has_texture_asset(&self, key: &str) -> bool {
        self.defined_texture_keys.contains(key)
    }

    fn rebuild_defined_bitmap_keys(&mut self) {
        self.defined_tip_keys.clear();
        self.defined_texture_keys.clear();
        for s in &self.strokes {
            let Some(ov) = s.brush_overrides.as_ref() else {
                continue;
            };
            if let Some(ref bmp) = ov.custom_primary_tip {
                if let Some(key) = bmp.try_content_key() {
                    self.defined_tip_keys.insert(key);
                }
            }
            if let Some(ref bmp) = ov.custom_dual_tip {
                if let Some(key) = bmp.try_content_key() {
                    self.defined_tip_keys.insert(key);
                }
            }
            if let Some(ref bmp) = ov.custom_texture {
                if let Some(key) = bmp.try_content_key() {
                    self.defined_texture_keys.insert(key);
                }
            }
        }
    }

    fn deduplicate_overrides(&mut self, ov: &mut RecordedBrushOverrides) {
        dedup_bitmap_slot(
            &mut ov.custom_primary_tip,
            &mut ov.custom_primary_tip_ref,
            &mut self.defined_tip_keys,
        );
        dedup_bitmap_slot(
            &mut ov.custom_dual_tip,
            &mut ov.custom_dual_tip_ref,
            &mut self.defined_tip_keys,
        );
        dedup_bitmap_slot(
            &mut ov.custom_texture,
            &mut ov.custom_texture_ref,
            &mut self.defined_texture_keys,
        );
    }

    /// Quantizes and appends a completed stroke.
    #[allow(clippy::too_many_arguments)]
    pub fn record_stroke(
        &mut self,
        layer_id: u64,
        preset_id: &str,
        color_srgb: [f32; 4],
        radius: f32,
        opacity: f32,
        hardness: f32,
        erase: bool,
        points: &[StrokePoint],
    ) {
        self.record_stroke_with_meta(
            layer_id, None, None, preset_id, color_srgb, radius, opacity, hardness, erase, points,
        );
    }

    /// Quantizes and appends a completed stroke with explicit z-order and commit metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn record_stroke_with_meta(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        commit_id: Option<u64>,
        preset_id: &str,
        color_srgb: [f32; 4],
        radius: f32,
        opacity: f32,
        hardness: f32,
        erase: bool,
        points: &[StrokePoint],
    ) {
        self.record_stroke_complete(
            layer_id, layer_z, commit_id, preset_id, color_srgb, radius, opacity, hardness, erase,
            points, None, None,
        );
    }

    /// Quantizes and appends a completed stroke along with optional layer and brush metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn record_stroke_complete(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        commit_id: Option<u64>,
        preset_id: &str,
        color_srgb: [f32; 4],
        radius: f32,
        opacity: f32,
        hardness: f32,
        erase: bool,
        points: &[StrokePoint],
        layer_meta: Option<RecordedLayerMeta>,
        mut brush_overrides: Option<RecordedBrushOverrides>,
    ) {
        let Some(&first) = points.first() else {
            return;
        };
        let mut prev_x_q = (first.x * 4.0).round() as i32;
        let mut prev_y_q = (first.y * 4.0).round() as i32;
        let quantize = |p: f32| (p.clamp(0.0, 1.0) * 65535.0).round() as i32;
        let mut prev_pressure = quantize(first.pressure);
        let mut pressure_deltas = Vec::with_capacity(points.len());
        pressure_deltas.push(prev_pressure);
        let mut prev_p_u8 = (first.pressure.clamp(0.0, 1.0) * 255.0).round() as u8;
        let mut prev_tx_i8 = (first.tilt_x.clamp(-1.0, 1.0) * 127.0).round() as i8;
        let mut prev_ty_i8 = (first.tilt_y.clamp(-1.0, 1.0) * 127.0).round() as i8;
        let mut prev_t = first.time_ms;

        let start_x_q = prev_x_q;
        let start_y_q = prev_y_q;
        let preserve_exact_xy = radius < 0.75
            || BrushPreset::from_id(preset_id, radius.max(0.5)).binary_mode
            || brush_overrides
                .as_ref()
                .is_some_and(|ov| ov.binary_mode == Some(true));
        let mut exact_xy = if preserve_exact_xy {
            vec![[first.x, first.y]]
        } else {
            Vec::new()
        };
        let mut prev_exact_x = first.x;
        let mut prev_exact_y = first.y;
        let mut has_sub_quarter_xy = preserve_exact_xy
            && ((first.x - (start_x_q as f32) * 0.25).abs() > 1e-5
                || (first.y - (start_y_q as f32) * 0.25).abs() > 1e-5);
        let start_pressure_u8 = prev_p_u8;
        let mut high_precision = prev_pressure != i32::from(prev_p_u8) * 257;
        let start_tilt_x_i8 = prev_tx_i8;
        let start_tilt_y_i8 = prev_ty_i8;

        let mut deltas = Vec::with_capacity(points.len().saturating_sub(1));
        let mut sub_dts = Vec::with_capacity(points.len().saturating_sub(1));
        let mut has_sub_ms = false;
        for (idx, pt) in points.iter().enumerate().skip(1) {
            let x_q = (pt.x * 4.0).round() as i32;
            let y_q = (pt.y * 4.0).round() as i32;
            let pressure = quantize(pt.pressure);
            let p_u8 = (pt.pressure.clamp(0.0, 1.0) * 255.0).round() as u8;
            let tx_i8 = (pt.tilt_x.clamp(-1.0, 1.0) * 127.0).round() as i8;
            let ty_i8 = (pt.tilt_y.clamp(-1.0, 1.0) * 127.0).round() as i8;
            let dx = x_q - prev_x_q;
            let dy = y_q - prev_y_q;
            let is_last = idx + 1 == points.len();
            let exact_moved = preserve_exact_xy
                && ((pt.x - prev_exact_x).abs() > 1e-5 || (pt.y - prev_exact_y).abs() > 1e-5);
            if !is_last
                && dx == 0
                && dy == 0
                && !exact_moved
                && pressure == prev_pressure
                && tx_i8.abs_diff(prev_tx_i8) <= 1
                && ty_i8.abs_diff(prev_ty_i8) <= 1
            {
                continue;
            }
            if preserve_exact_xy {
                has_sub_quarter_xy |= (pt.x - (x_q as f32) * 0.25).abs() > 1e-5
                    || (pt.y - (y_q as f32) * 0.25).abs() > 1e-5;
                exact_xy.push([pt.x, pt.y]);
                prev_exact_x = pt.x;
                prev_exact_y = pt.y;
            }
            pressure_deltas.push(pressure - prev_pressure);
            high_precision |= pressure != i32::from(p_u8) * 257;
            prev_pressure = pressure;
            let raw_dt = (pt.time_ms - prev_t).max(0.0);
            let dt_ms = raw_dt.min(f64::from(u16::MAX)).round() as u16;
            if raw_dt < f64::from(u16::MAX) && (raw_dt - raw_dt.round()).abs() > 1e-3 {
                has_sub_ms = true;
            }
            push_subdivided_delta(
                &mut deltas,
                &mut prev_x_q,
                &mut prev_y_q,
                &mut prev_p_u8,
                x_q,
                y_q,
                p_u8,
                tx_i8,
                ty_i8,
                dt_ms,
                raw_dt,
                Some(&mut sub_dts),
            );
            prev_tx_i8 = tx_i8;
            prev_ty_i8 = ty_i8;
            prev_t = pt.time_ms;
        }

        if let Some(ref mut ov) = brush_overrides {
            self.deduplicate_overrides(ov);
        }
        self.next_seq += 1;
        self.strokes.push(RecordedStroke {
            seq: self.next_seq,
            layer_id,
            preset_id: preset_id.to_owned(),
            color_srgb: [
                (color_srgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (color_srgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (color_srgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                (color_srgb[3].clamp(0.0, 1.0) * 255.0).round() as u8,
            ],
            radius_q: (radius.clamp(0.5, 500.0) * 10.0).round() as u16,
            opacity_u8: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            hardness_u8: (hardness.clamp(0.0, 1.0) * 255.0).round() as u8,
            erase,
            hover: false,
            fill: None,
            mix_op: None,
            clear_layer: false,
            delete_layer: false,
            dry_layer: false,
            impasto_lighting: None,
            layer_z,
            layer_meta,
            brush_overrides: brush_overrides.filter(|ov| !ov.is_empty()),
            selection_clip: None,
            tilt_dynamics_v2: true,
            stamp_v2: true,
            commit_id,
            excluded_tiles: Vec::new(),
            start_x_q,
            start_y_q,
            start_pressure_u8,
            start_tilt_x_i8,
            start_tilt_y_i8,
            deltas,
            pressure_deltas: high_precision.then_some(pressure_deltas),
            dt_sub_ms: has_sub_ms.then_some(sub_dts),
            exact_points_xy: (preserve_exact_xy && has_sub_quarter_xy).then_some(exact_xy),
        });
        self.mark_mutated();
    }

    /// Appends a reference-layer flood fill event to the trajectory recorder.
    pub fn record_flood_fill(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        commit_id: Option<u64>,
        color_srgb: [f32; 4],
        fill: RecordedFillOp,
    ) {
        self.record_fill(layer_id, layer_z, commit_id, color_srgb, fill, false);
    }

    /// Appends an authored polygon fill or erase using its selection-clipped coverage.
    pub fn record_polygon_fill(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        commit_id: u64,
        color_srgb: [f32; 4],
        erase: bool,
        (bounds, coverage): (RectU32, Vec<u8>),
    ) {
        self.record_fill(
            layer_id,
            layer_z,
            Some(commit_id),
            color_srgb,
            RecordedFillOp {
                seeds: vec![[bounds.x + bounds.width / 2, bounds.y + bounds.height / 2]],
                reference_layers: Vec::new(),
                tolerance_u8: 0,
                close_gap_px: 0,
                expand_px: 0,
                expand_px_signed: None,
                clip_roi: None,
                mask_bounds: Some([bounds.x, bounds.y, bounds.width, bounds.height]),
                mask_rle: None,
                mask_alpha_rle: Some(encode_fill_alpha_rle(&coverage)),
                instant: true,
            },
            erase,
        );
    }

    fn record_fill(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        commit_id: Option<u64>,
        color_srgb: [f32; 4],
        fill: RecordedFillOp,
        erase: bool,
    ) {
        let Some(&[sx, sy]) = fill.seeds.first() else {
            return;
        };
        self.next_seq += 1;
        self.strokes.push(RecordedStroke {
            seq: self.next_seq,
            layer_id,
            preset_id: "fill".to_owned(),
            color_srgb: [
                (color_srgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (color_srgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (color_srgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                (color_srgb[3].clamp(0.0, 1.0) * 255.0).round() as u8,
            ],
            radius_q: 100,
            opacity_u8: 255,
            hardness_u8: 255,
            erase,
            hover: false,
            fill: Some(fill),
            mix_op: None,
            clear_layer: false,
            delete_layer: false,
            dry_layer: false,
            impasto_lighting: None,
            layer_z,
            layer_meta: None,
            brush_overrides: None,
            selection_clip: None,
            tilt_dynamics_v2: false,
            stamp_v2: false,
            commit_id,
            excluded_tiles: Vec::new(),
            start_x_q: (sx as i32) * 4,
            start_y_q: (sy as i32) * 4,
            start_pressure_u8: 255,
            start_tilt_x_i8: 0,
            start_tilt_y_i8: 0,
            deltas: Vec::new(),
            pressure_deltas: None,
            dt_sub_ms: None,
            exact_points_xy: None,
        });
        self.mark_mutated();
    }

    /// Appends a layer-clear event to the trajectory recorder.
    pub fn record_clear_layer(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        commit_id: Option<u64>,
    ) {
        self.next_seq += 1;
        self.strokes.push(RecordedStroke {
            seq: self.next_seq,
            layer_id,
            preset_id: "clear".to_owned(),
            color_srgb: [0, 0, 0, 0],
            radius_q: 10,
            opacity_u8: 0,
            hardness_u8: 0,
            erase: false,
            hover: false,
            fill: None,
            mix_op: None,
            clear_layer: true,
            delete_layer: false,
            dry_layer: false,
            impasto_lighting: None,
            layer_z,
            layer_meta: None,
            brush_overrides: None,
            selection_clip: None,
            tilt_dynamics_v2: false,
            stamp_v2: false,
            commit_id,
            excluded_tiles: Vec::new(),
            start_x_q: 0,
            start_y_q: 0,
            start_pressure_u8: 0,
            start_tilt_x_i8: 0,
            start_tilt_y_i8: 0,
            deltas: Vec::new(),
            pressure_deltas: None,
            dt_sub_ms: None,
            exact_points_xy: None,
        });
        self.mark_mutated();
    }

    /// Appends a layer-deletion sentinel to the trajectory recorder.
    pub fn record_delete_layer(&mut self, layer_id: u64, commit_id: Option<u64>) {
        self.next_seq += 1;
        self.strokes.push(RecordedStroke {
            seq: self.next_seq,
            layer_id,
            preset_id: "delete".to_owned(),
            color_srgb: [0, 0, 0, 0],
            radius_q: 10,
            opacity_u8: 0,
            hardness_u8: 0,
            erase: false,
            hover: false,
            fill: None,
            mix_op: None,
            clear_layer: false,
            delete_layer: true,
            dry_layer: false,
            impasto_lighting: None,
            layer_z: None,
            layer_meta: None,
            brush_overrides: None,
            selection_clip: None,
            tilt_dynamics_v2: false,
            stamp_v2: false,
            commit_id,
            excluded_tiles: Vec::new(),
            start_x_q: 0,
            start_y_q: 0,
            start_pressure_u8: 0,
            start_tilt_x_i8: 0,
            start_tilt_y_i8: 0,
            deltas: Vec::new(),
            pressure_deltas: None,
            dt_sub_ms: None,
            exact_points_xy: None,
        });
        self.mark_mutated();
    }

    /// Appends a layer-drying event (`DryLayer`) to the trajectory recorder.
    pub fn record_dry_layer(&mut self, layer_id: u64, commit_id: Option<u64>) {
        self.next_seq += 1;
        self.strokes.push(RecordedStroke {
            seq: self.next_seq,
            layer_id,
            preset_id: "dry".to_owned(),
            color_srgb: [0, 0, 0, 0],
            radius_q: 10,
            opacity_u8: 0,
            hardness_u8: 0,
            erase: false,
            hover: false,
            fill: None,
            mix_op: None,
            clear_layer: false,
            delete_layer: false,
            dry_layer: true,
            impasto_lighting: None,
            layer_z: None,
            layer_meta: None,
            brush_overrides: None,
            selection_clip: None,
            tilt_dynamics_v2: false,
            stamp_v2: false,
            commit_id,
            excluded_tiles: Vec::new(),
            start_x_q: 0,
            start_y_q: 0,
            start_pressure_u8: 0,
            start_tilt_x_i8: 0,
            start_tilt_y_i8: 0,
            deltas: Vec::new(),
            pressure_deltas: None,
            dt_sub_ms: None,
            exact_points_xy: None,
        });
        self.mark_mutated();
    }

    /// Appends an impasto relief lighting update (`SetImpastoLighting`) to the trajectory recorder.
    pub fn record_set_impasto_lighting(
        &mut self,
        lighting: ImpastoLighting,
        commit_id: Option<u64>,
    ) {
        self.next_seq += 1;
        self.strokes.push(RecordedStroke {
            seq: self.next_seq,
            layer_id: 0,
            preset_id: "impasto_lighting".to_owned(),
            color_srgb: [0, 0, 0, 0],
            radius_q: 10,
            opacity_u8: 0,
            hardness_u8: 0,
            erase: false,
            hover: false,
            fill: None,
            mix_op: None,
            clear_layer: false,
            delete_layer: false,
            dry_layer: false,
            impasto_lighting: Some(lighting.sanitized()),
            layer_z: None,
            layer_meta: None,
            brush_overrides: None,
            selection_clip: None,
            tilt_dynamics_v2: false,
            stamp_v2: false,
            commit_id,
            excluded_tiles: Vec::new(),
            start_x_q: 0,
            start_y_q: 0,
            start_pressure_u8: 0,
            start_tilt_x_i8: 0,
            start_tilt_y_i8: 0,
            deltas: Vec::new(),
            pressure_deltas: None,
            dt_sub_ms: None,
            exact_points_xy: None,
        });
        self.mark_mutated();
    }

    /// Appends `delete_layer` sentinels for any currently live recorded layers that are missing
    /// from `existing_layer_ids`.
    pub fn record_missing_deleted_layers(
        &mut self,
        existing_layer_ids: &HashSet<u64>,
        commit_id: Option<u64>,
    ) {
        let mut live_order: Vec<u64> = Vec::new();
        for s in &self.strokes {
            if s.hover || s.impasto_lighting.is_some() {
                continue;
            }
            if s.delete_layer {
                live_order.retain(|&id| id != s.layer_id);
            } else if !live_order.contains(&s.layer_id) {
                live_order.push(s.layer_id);
            }
        }
        for lid in live_order {
            if !existing_layer_ids.contains(&lid) {
                self.record_delete_layer(lid, commit_id);
            }
        }
    }

    /// Returns whether `layer_id` currently has live (non-deleted) entries in this trajectory.
    #[must_use]
    pub fn has_live_layer(&self, layer_id: u64) -> bool {
        let mut present = false;
        for s in &self.strokes {
            if !s.hover && s.impasto_lighting.is_none() && s.layer_id == layer_id {
                present = !s.delete_layer;
            }
        }
        present
    }

    /// Returns the last recorded canvas point (ignoring clear-layer, delete-layer, dry-layer, and lighting sentinels).
    #[must_use]
    pub fn last_point(&self) -> Option<[f32; 2]> {
        self.strokes
            .iter()
            .rev()
            .find(|s| {
                !s.clear_layer && !s.delete_layer && !s.dry_layer && s.impasto_lighting.is_none()
            })
            .map(RecordedStroke::end_point)
    }

    /// Attaches [`RecordedLayerMeta`] to the most recently recorded non-hover entry.
    pub fn set_last_layer_meta(&mut self, meta: RecordedLayerMeta) {
        if let Some(last) = self
            .strokes
            .iter_mut()
            .rev()
            .find(|s| !s.hover && s.impasto_lighting.is_none())
        {
            last.layer_meta = Some(meta);
            self.mark_mutated();
        }
    }

    /// Attaches [`RecordedBrushOverrides`] to the most recently recorded non-hover brush stroke.
    pub fn set_last_brush_overrides(&mut self, mut overrides: RecordedBrushOverrides) {
        if overrides.is_empty() {
            return;
        }
        let target_idx = self.strokes.iter().rposition(|s| {
            !s.hover
                && s.fill.is_none()
                && !s.clear_layer
                && !s.delete_layer
                && !s.dry_layer
                && s.impasto_lighting.is_none()
        });
        let Some(idx) = target_idx else {
            return;
        };
        let had_inline = self.strokes[idx]
            .brush_overrides
            .as_ref()
            .is_some_and(|ov| {
                ov.custom_primary_tip.is_some()
                    || ov.custom_dual_tip.is_some()
                    || ov.custom_texture.is_some()
            });
        self.strokes[idx].brush_overrides = None;
        if had_inline {
            self.rebuild_defined_bitmap_keys();
        }
        self.deduplicate_overrides(&mut overrides);
        self.strokes[idx].brush_overrides = Some(overrides);
        self.mark_mutated();
    }

    /// Attaches sub-millisecond delta timings to the most recently recorded non-hover brush stroke.
    pub fn set_last_sub_ms_deltas(&mut self, dts: Vec<f32>) {
        if let Some(last) = self.strokes.iter_mut().rev().find(|s| {
            !s.hover
                && s.fill.is_none()
                && !s.clear_layer
                && !s.delete_layer
                && !s.dry_layer
                && s.impasto_lighting.is_none()
        }) {
            if dts.len() == last.deltas.len() {
                last.dt_sub_ms = Some(dts);
                self.mark_mutated();
            }
        }
    }

    /// Attaches an optional [`RecordedSelectionClip`] to the most recently recorded non-hover brush stroke.
    pub fn set_last_selection_clip(&mut self, clip: Option<RecordedSelectionClip>) {
        if let Some(last) = self.strokes.iter_mut().rev().find(|s| {
            !s.hover
                && s.fill.is_none()
                && !s.clear_layer
                && !s.delete_layer
                && !s.dry_layer
                && s.impasto_lighting.is_none()
        }) {
            last.selection_clip = clip;
            self.mark_mutated();
        }
    }

    /// Attaches [`RecordedMixOp`] to the most recently recorded non-hover brush stroke.
    pub fn set_last_mix_op(&mut self, mix_op: RecordedMixOp) {
        if let Some(last) = self.strokes.iter_mut().rev().find(|s| {
            !s.hover
                && s.fill.is_none()
                && !s.clear_layer
                && !s.delete_layer
                && !s.dry_layer
                && s.impasto_lighting.is_none()
        }) {
            last.mix_op = Some(mix_op);
            self.mark_mutated();
        }
    }

    /// Synchronizes `layer_z` and compositing metadata (`blend_mode`, `clipping_mask`, `opacity_u8`, `visible`)
    /// across all recorded non-hover entries on `layer_id`, preserving per-stroke `lock_alpha`
    /// (defaulting to `false` when historical strokes lack `layer_meta`).
    pub fn sync_layer_meta(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        meta: RecordedLayerMeta,
    ) {
        let mut changed = false;
        for s in &mut self.strokes {
            if !s.hover
                && s.impasto_lighting.is_none()
                && s.layer_id == layer_id
                && apply_layer_meta_to_stroke(s, layer_z, &meta)
            {
                changed = true;
            }
        }
        if changed {
            self.mark_mutated();
        }
    }

    /// Synchronizes `layer_z` and compositing metadata across all layers in a single pass,
    /// invalidating the cached sizes only if a stroke changed.
    pub fn sync_all_layer_meta(
        &mut self,
        updates: &HashMap<u64, (Option<i32>, RecordedLayerMeta)>,
    ) {
        if updates.is_empty() || self.strokes.is_empty() {
            return;
        }
        let mut changed = false;
        for s in &mut self.strokes {
            if !s.hover && s.impasto_lighting.is_none() {
                if let Some((layer_z, meta)) = updates.get(&s.layer_id) {
                    if apply_layer_meta_to_stroke(s, *layer_z, meta) {
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.mark_mutated();
        }
    }

    /// Retags strokes belonging to `old_commit_ids` (and any interleaved hover bridges)
    /// with `new_commit_id` after squashing a batch or merging a proposal.
    pub fn retag_commits(&mut self, old_commit_ids: &[u64], new_commit_id: u64) {
        if old_commit_ids.is_empty() {
            return;
        }
        let mut first_idx = None;
        let mut last_idx = None;
        for (idx, s) in self.strokes.iter().enumerate() {
            if let Some(cid) = s.commit_id {
                if old_commit_ids.contains(&cid) {
                    if first_idx.is_none() {
                        first_idx = Some(idx);
                    }
                    last_idx = Some(idx);
                }
            }
        }
        if let (Some(lo), Some(hi)) = (first_idx, last_idx) {
            for s in &mut self.strokes[lo..=hi] {
                if s.commit_id.is_some_and(|cid| old_commit_ids.contains(&cid))
                    || (s.hover && s.commit_id.is_none())
                {
                    s.commit_id = Some(new_commit_id);
                }
            }
            self.mark_mutated();
        }
    }

    /// Retags all strokes at index `>= start_idx` with `new_commit_id`.
    pub fn retag_since(&mut self, start_idx: usize, new_commit_id: u64) {
        if start_idx >= self.strokes.len() {
            return;
        }
        for s in &mut self.strokes[start_idx..] {
            s.commit_id = Some(new_commit_id);
        }
        self.mark_mutated();
    }

    /// Removes and returns all recorded strokes associated with `commit_id`.
    pub fn remove_by_commit_id(&mut self, commit_id: u64) -> Vec<RecordedStroke> {
        if !self.strokes.iter().any(|s| s.commit_id == Some(commit_id)) {
            return Vec::new();
        }

        let has_any_custom_bitmap = self.strokes.iter().any(|s| {
            s.brush_overrides.as_ref().is_some_and(|ov| {
                ov.custom_primary_tip.is_some()
                    || ov.custom_primary_tip_ref.is_some()
                    || ov.custom_dual_tip.is_some()
                    || ov.custom_dual_tip_ref.is_some()
                    || ov.custom_texture.is_some()
                    || ov.custom_texture_ref.is_some()
            })
        });

        let mut inline_tips: HashMap<String, RecordedTipBitmap> = HashMap::new();
        let mut inline_textures: HashMap<String, RecordedTipBitmap> = HashMap::new();
        if has_any_custom_bitmap {
            for s in &self.strokes {
                let Some(ov) = s.brush_overrides.as_ref() else {
                    continue;
                };
                for bmp in [ov.custom_primary_tip.as_ref(), ov.custom_dual_tip.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    if let Some(key) = bmp.try_content_key() {
                        inline_tips.entry(key).or_insert_with(|| bmp.clone());
                    }
                }
                if let Some(ref bmp) = ov.custom_texture {
                    if let Some(key) = bmp.try_content_key() {
                        inline_textures.entry(key).or_insert_with(|| bmp.clone());
                    }
                }
            }
        }

        let mut removed = Vec::new();
        let mut kept = Vec::with_capacity(self.strokes.len());
        for s in self.strokes.drain(..) {
            if s.commit_id == Some(commit_id) {
                removed.push(s);
            } else {
                kept.push(s);
            }
        }

        if has_any_custom_bitmap && (!inline_tips.is_empty() || !inline_textures.is_empty()) {
            // Hydrate removed strokes so re-appending them on redo remains self-contained.
            for s in &mut removed {
                let Some(ov) = s.brush_overrides.as_mut() else {
                    continue;
                };
                hydrate_bitmap_slot(
                    &mut ov.custom_primary_tip,
                    &mut ov.custom_primary_tip_ref,
                    &inline_tips,
                );
                hydrate_bitmap_slot(
                    &mut ov.custom_dual_tip,
                    &mut ov.custom_dual_tip_ref,
                    &inline_tips,
                );
                hydrate_bitmap_slot(
                    &mut ov.custom_texture,
                    &mut ov.custom_texture_ref,
                    &inline_textures,
                );
            }

            // Track inline keys still surviving in `kept` and promote the earliest surviving
            // reference for any bitmap whose inline owner was removed.
            let mut surviving_tips: HashSet<String> = HashSet::new();
            let mut surviving_textures: HashSet<String> = HashSet::new();
            for s in &kept {
                let Some(ov) = s.brush_overrides.as_ref() else {
                    continue;
                };
                for bmp in [ov.custom_primary_tip.as_ref(), ov.custom_dual_tip.as_ref()]
                    .into_iter()
                    .flatten()
                {
                    if let Some(key) = bmp.try_content_key() {
                        surviving_tips.insert(key);
                    }
                }
                if let Some(ref bmp) = ov.custom_texture {
                    if let Some(key) = bmp.try_content_key() {
                        surviving_textures.insert(key);
                    }
                }
            }

            for s in &mut kept {
                let Some(ov) = s.brush_overrides.as_mut() else {
                    continue;
                };
                promote_bitmap_slot(
                    &mut ov.custom_primary_tip,
                    &mut ov.custom_primary_tip_ref,
                    &mut surviving_tips,
                    &inline_tips,
                );
                promote_bitmap_slot(
                    &mut ov.custom_dual_tip,
                    &mut ov.custom_dual_tip_ref,
                    &mut surviving_tips,
                    &inline_tips,
                );
                promote_bitmap_slot(
                    &mut ov.custom_texture,
                    &mut ov.custom_texture_ref,
                    &mut surviving_textures,
                    &inline_textures,
                );
            }
        }

        self.strokes = kept;
        self.rebuild_defined_bitmap_keys();
        self.mark_mutated();
        removed
    }

    /// Truncates the trajectory log back to `len` entries (used on batch rollback).
    pub fn truncate(&mut self, len: usize) {
        if len < self.strokes.len() {
            self.strokes.truncate(len);
            self.next_seq = self.strokes.iter().map(|s| s.seq).max().unwrap_or(0);
            self.rebuild_defined_bitmap_keys();
            self.mark_mutated();
        }
    }

    /// Returns total number of recorded entries (ink strokes, fills, clears, and hover paths).
    #[must_use]
    pub fn len(&self) -> usize {
        self.strokes.len()
    }

    /// Downsamples and appends a pen-up/hover cursor travel path (no ink stamped).
    pub fn record_hover_path(&mut self, points: &[StrokePoint]) -> usize {
        if points.len() < 2 {
            return 0;
        }
        let first = points[0];
        let mut prev_x_q = (first.x * 4.0).round() as i32;
        let mut prev_y_q = (first.y * 4.0).round() as i32;
        let mut prev_t = first.time_ms;

        let start_x_q = prev_x_q;
        let start_y_q = prev_y_q;

        let mut deltas = Vec::with_capacity(points.len().saturating_sub(1));
        for (idx, pt) in points.iter().enumerate().skip(1) {
            let x_q = (pt.x * 4.0).round() as i32;
            let y_q = (pt.y * 4.0).round() as i32;
            let dx = x_q - prev_x_q;
            let dy = y_q - prev_y_q;
            let dist_px = ((dx as f32) * 0.25).hypot((dy as f32) * 0.25);
            let dt = pt.time_ms - prev_t;
            let is_last = idx + 1 == points.len();
            if is_last {
                if dx == 0 && dy == 0 {
                    continue;
                }
            } else if dist_px < 6.0 || (dt < 25.0 && dist_px < 24.0) {
                continue;
            }
            let dt_ms = dt.clamp(1.0, 300.0).round() as u16;
            let mut hover_p = 0u8;
            push_subdivided_delta(
                &mut deltas,
                &mut prev_x_q,
                &mut prev_y_q,
                &mut hover_p,
                x_q,
                y_q,
                0,
                0,
                0,
                dt_ms,
                dt,
                None,
            );
            prev_t = pt.time_ms;
        }

        if deltas.is_empty() {
            return 0;
        }

        let point_count = 1 + deltas.len();
        self.next_seq += 1;
        self.strokes.push(RecordedStroke {
            seq: self.next_seq,
            layer_id: 0,
            preset_id: "cursor".to_owned(),
            color_srgb: [0, 0, 0, 0],
            radius_q: 60,
            opacity_u8: 0,
            hardness_u8: 0,
            erase: false,
            hover: true,
            fill: None,
            mix_op: None,
            clear_layer: false,
            delete_layer: false,
            dry_layer: false,
            impasto_lighting: None,
            layer_z: None,
            layer_meta: None,
            brush_overrides: None,
            selection_clip: None,
            tilt_dynamics_v2: false,
            stamp_v2: false,
            commit_id: None,
            excluded_tiles: Vec::new(),
            start_x_q,
            start_y_q,
            start_pressure_u8: 0,
            start_tilt_x_i8: 0,
            start_tilt_y_i8: 0,
            deltas,
            pressure_deltas: None,
            dt_sub_ms: None,
            exact_points_xy: None,
        });
        self.mark_mutated();
        point_count
    }

    /// Generates and records a subtle natural travel arc between two strokes when no raw hover points exist.
    pub fn record_travel_bridge(&mut self, from: [f32; 2], to: [f32; 2]) -> usize {
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let dist = dx.hypot(dy);
        if !dist.is_finite() || dist < 12.0 {
            return 0;
        }
        let steps = ((dist / 48.0).ceil() as usize).clamp(4, 10);
        let nx = -dy / dist;
        let ny = dx / dist;
        let arc_amp = (dist * 0.06).min(18.0);
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = (i as f32) / (steps as f32);
            let eased = t * t * (3.0 - 2.0 * t);
            let lift = (std::f32::consts::PI * t).sin() * arc_amp;
            pts.push(StrokePoint {
                x: from[0] + dx * eased + nx * lift,
                y: from[1] + dy * eased + ny * lift,
                pressure: 0.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: (i as f64) * 28.0,
            });
        }
        self.record_hover_path(&pts)
    }

    pub fn replace_strokes(&mut self, strokes: Vec<RecordedStroke>) {
        self.next_seq = strokes.iter().map(|s| s.seq).max().unwrap_or(0);
        self.strokes = strokes;
        self.rebuild_defined_bitmap_keys();
        self.mark_mutated();
    }

    /// Clears all recorded strokes and resets byte counters.
    pub fn clear(&mut self) {
        self.replace_strokes(Vec::new());
    }

    /// Appends strokes with monotonically increasing sequence numbers.
    pub fn append_strokes(&mut self, strokes: impl IntoIterator<Item = RecordedStroke>) {
        let mut added = false;
        for mut stroke in strokes {
            if let Some(ref mut ov) = stroke.brush_overrides {
                self.deduplicate_overrides(ov);
            }
            self.next_seq += 1;
            stroke.seq = self.next_seq;
            self.strokes.push(stroke);
            added = true;
        }
        if added {
            self.mark_mutated();
        }
    }

    /// Consumes the recorder and returns the underlying strokes.
    #[must_use]
    pub fn into_strokes(self) -> Vec<RecordedStroke> {
        self.strokes
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
    }

    #[must_use]
    pub fn strokes(&self) -> &[RecordedStroke] {
        &self.strokes
    }

    #[must_use]
    pub fn stats(&self) -> TrajectoryStats {
        // One wet stroke can append a hover, paint, selection and mixing metadata.
        // Never serialize or compress intermediate states on the pen-up path.
        *self.cached_stats.get_or_init(|| {
            if self.strokes.is_empty() {
                return TrajectoryStats::default();
            }
            let stroke_count = self.strokes.iter().filter(|s| !s.hover).count();
            let json = serde_json::to_vec(&self.strokes).unwrap_or_default();
            TrajectoryStats {
                stroke_count,
                hover_segment_count: self.strokes.len() - stroke_count,
                total_points: self.strokes.iter().map(RecordedStroke::point_count).sum(),
                raw_bytes: json.len(),
                compressed_bytes: zstd::encode_all(json.as_slice(), 6).map_or(0, |z| z.len()),
            }
        })
    }

    /// Serializes and zstd-compresses all recorded strokes into a tiny binary payload.
    pub fn encode_zstd(&self) -> Result<Vec<u8>, TimelapseError> {
        let json = serde_json::to_vec(&self.strokes)
            .map_err(|e| TimelapseError::Png(format!("serialize trajectory: {e}")))?;
        zstd::encode_all(json.as_slice(), 6).map_err(TimelapseError::Io)
    }

    /// Decodes a zstd-compressed stroke trajectory blob produced by [`Self::encode_zstd`].
    pub fn decode_zstd(bytes: &[u8]) -> Result<Vec<RecordedStroke>, TimelapseError> {
        let raw = zstd::decode_all(bytes).map_err(TimelapseError::Io)?;
        serde_json::from_slice(&raw)
            .map_err(|e| TimelapseError::Png(format!("decode trajectory: {e}")))
    }

    /// Deterministically renders a flat RGBA8 frame representing trajectory progress in `0.0..=1.0`.
    #[must_use]
    pub fn render_replay_rgba(
        &self,
        canvas_w: u32,
        canvas_h: u32,
        progress_01: f32,
        paper_rgba: [u8; 4],
    ) -> Vec<u8> {
        self.render_replay_rgba_with_options(
            canvas_w,
            canvas_h,
            progress_01,
            TrajectoryReplayOptions {
                paper_rgba,
                show_cursor: true,
                include_hover: true,
                animate_fills: true,
            },
        )
    }

    /// Deterministically renders a flat RGBA8 frame with explicit cursor/hover options.
    #[must_use]
    pub fn render_replay_rgba_with_options(
        &self,
        canvas_w: u32,
        canvas_h: u32,
        progress_01: f32,
        opts: TrajectoryReplayOptions,
    ) -> Vec<u8> {
        let mut player = TrajectoryReplayPlayer::new();
        player
            .render_progress(self, canvas_w, canvas_h, progress_01, opts)
            .to_vec()
    }

    /// Replays all non-hover operations to completion and returns per-layer raster buffers
    /// suitable for committing directly onto a live document ("redraw to canvas").
    #[must_use]
    pub fn render_final_layers(
        &self,
        canvas_w: u32,
        canvas_h: u32,
    ) -> crate::document::RenderedTrajectoryLayers {
        if canvas_w == 0 || canvas_h == 0 {
            return crate::document::RenderedTrajectoryLayers {
                width: canvas_w,
                height: canvas_h,
                layers: Vec::new(),
                impasto_lighting: ImpastoLighting::default(),
            };
        }
        let mut player = TrajectoryReplayPlayer::new();
        let _ = player.render_progress(
            self,
            canvas_w,
            canvas_h,
            1.0,
            TrajectoryReplayOptions {
                paper_rgba: [0, 0, 0, 0],
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
        );
        let Some(canvas) = player.canvas.take() else {
            return crate::document::RenderedTrajectoryLayers {
                width: canvas_w,
                height: canvas_h,
                layers: Vec::new(),
                impasto_lighting: ImpastoLighting::default(),
            };
        };
        let mut layers: Vec<crate::document::RenderedTrajectoryLayer> = canvas
            .layers
            .into_iter()
            .map(
                |(layer_id, layer)| crate::document::RenderedTrajectoryLayer {
                    layer_id,
                    z: layer.z,
                    blend_mode: layer.blend_mode,
                    opacity: layer.opacity,
                    visible: layer.visible,
                    clipping_mask: layer.clipping_mask,
                    lock_alpha: layer.lock_alpha,
                    rgba: layer.rgba,
                    media_tiles: layer.media_tiles,
                },
            )
            .collect();
        layers.sort_by_key(|l| (l.z, l.layer_id));
        crate::document::RenderedTrajectoryLayers {
            width: canvas_w,
            height: canvas_h,
            layers,
            impasto_lighting: canvas.impasto_lighting,
        }
    }

    /// Exports progressive stroke-by-stroke replay video using FFmpeg streaming when available,
    /// falling back seamlessly to macOS `avconvert` H.264 MP4 or built-in QuickTime Photo-JPEG `.mov`.
    #[allow(clippy::too_many_arguments)]
    pub fn export_trajectory_mp4(
        &self,
        output_path: &Path,
        canvas_w: u32,
        canvas_h: u32,
        out_max_dim: u32,
        target_seconds: u32,
        fps: u32,
        paper_rgba: [u8; 4],
    ) -> Result<ExportVideoReport, TimelapseError> {
        self.export_trajectory_mp4_with_options(
            output_path,
            canvas_w,
            canvas_h,
            out_max_dim,
            target_seconds,
            fps,
            TrajectoryReplayOptions {
                paper_rgba,
                show_cursor: true,
                include_hover: true,
                animate_fills: true,
            },
        )
    }

    /// Exports progressive stroke-by-stroke replay video with explicit cursor/hover options.
    #[allow(clippy::too_many_arguments)]
    pub fn export_trajectory_mp4_with_options(
        &self,
        output_path: &Path,
        canvas_w: u32,
        canvas_h: u32,
        out_max_dim: u32,
        target_seconds: u32,
        fps: u32,
        opts: TrajectoryReplayOptions,
    ) -> Result<ExportVideoReport, TimelapseError> {
        self.export_trajectory_mp4_with_hold_ms(
            output_path,
            canvas_w,
            canvas_h,
            out_max_dim,
            target_seconds,
            fps,
            opts,
            500,
        )
    }

    /// Exports progressive stroke-by-stroke replay video with configurable final freeze duration (`end_hold_ms`).
    #[allow(clippy::too_many_arguments)]
    pub fn export_trajectory_mp4_with_hold_ms(
        &self,
        output_path: &Path,
        canvas_w: u32,
        canvas_h: u32,
        out_max_dim: u32,
        target_seconds: u32,
        fps: u32,
        opts: TrajectoryReplayOptions,
        end_hold_ms: u32,
    ) -> Result<ExportVideoReport, TimelapseError> {
        let active: Vec<&RecordedStroke> = self
            .strokes
            .iter()
            .filter(|s| opts.include_hover || !s.hover)
            .collect();
        let total_units: usize = active
            .iter()
            .map(|s| s.replay_units(opts.animate_fills))
            .sum();
        if total_units == 0 {
            return Err(TimelapseError::Ffmpeg(
                "no trajectory strokes recorded".to_owned(),
            ));
        }
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let out_fps = fps.max(1);
        let max_dim = out_max_dim.max(64);
        let scale = (max_dim as f32) / (canvas_w.max(canvas_h).max(1) as f32);
        let (out_w, out_h) = if scale < 1.0 {
            (
                ((canvas_w as f32) * scale).round().max(2.0) as u32 & !1,
                ((canvas_h as f32) * scale).round().max(2.0) as u32 & !1,
            )
        } else {
            ((canvas_w & !1).max(2), (canvas_h & !1).max(2))
        };
        let overlay_scale = (out_w.max(out_h) as f32) / (canvas_w.max(canvas_h).max(1) as f32);

        let target_frames = ((target_seconds.max(1) as usize) * (out_fps as usize))
            .min(total_units.max(out_fps as usize))
            .max(15);

        if let Some(ffmpeg_path) = find_ffmpeg(None) {
            if let Ok(report) = self.export_trajectory_via_ffmpeg(
                &ffmpeg_path,
                output_path,
                canvas_w,
                canvas_h,
                out_w,
                out_h,
                out_fps,
                target_frames,
                total_units,
                overlay_scale,
                &active,
                opts,
                end_hold_ms,
            ) {
                return Ok(report);
            }
        }

        #[cfg(target_os = "windows")]
        {
            if crate::windows_mf::is_available() {
                if let Ok(report) = self.export_trajectory_via_windows_mf(
                    output_path,
                    canvas_w,
                    canvas_h,
                    out_w,
                    out_h,
                    out_fps,
                    target_seconds,
                    total_units,
                    overlay_scale,
                    &active,
                    opts,
                    end_hold_ms,
                ) {
                    return Ok(report);
                }
            }
        }

        // Zero-dependency path: render scaled frames incrementally & compress to JPEG (~20MB in RAM max)
        let mut canvas = ReplayCanvas::new(canvas_w, canvas_h, &self.strokes);
        let mut current_unit = 0usize;
        let mut pacer = ReplayFramePacer::new(total_units, target_frames);
        let mut jpeg_frames: Vec<Vec<u8>> = Vec::with_capacity(target_frames + 16);
        let mut trail: Vec<([f32; 2], bool)> = Vec::with_capacity(TRAIL_CAPACITY);

        for stroke in &active {
            let pts = stroke.to_points();
            if stroke.hover {
                for &pt in &pts {
                    push_trail(&mut trail, [pt.x, pt.y], false);
                    current_unit += 1;
                    if pacer.should_emit(current_unit) {
                        let cs = CursorOverlayState {
                            pos: [pt.x, pt.y],
                            pen_down: false,
                            radius: 8.0,
                            color_srgb: [90, 110, 145, 255],
                            erase: false,
                        };
                        let exact = render_scaled_replay_frame(
                            &canvas,
                            out_w,
                            out_h,
                            opts.paper_rgba,
                            (opts.show_cursor && current_unit < total_units).then_some((
                                &cs,
                                trail.as_slice(),
                                overlay_scale,
                            )),
                        );
                        let jpg = encode_rgba8_to_jpeg(&exact, out_w, out_h, 88)
                            .map_err(|e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")))?;
                        jpeg_frames.push(jpg);
                        pacer.mark_emitted(current_unit);
                    }
                }
                continue;
            }

            if let Some(lighting) = stroke.impasto_lighting {
                canvas.set_impasto_lighting(lighting);
                current_unit += stroke.replay_units(opts.animate_fills);
                let exact =
                    render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
                let jpg = encode_rgba8_to_jpeg(&exact, out_w, out_h, 88)
                    .map_err(|e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")))?;
                jpeg_frames.push(jpg);
                pacer.mark_emitted(current_unit);
                continue;
            }

            if stroke.delete_layer {
                canvas.delete_layer(stroke.layer_id);
                current_unit += stroke.replay_units(opts.animate_fills);
                let exact =
                    render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
                let jpg = encode_rgba8_to_jpeg(&exact, out_w, out_h, 88)
                    .map_err(|e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")))?;
                jpeg_frames.push(jpg);
                pacer.mark_emitted(current_unit);
                continue;
            }

            if stroke.clear_layer {
                canvas.clear_layer(
                    stroke.layer_id,
                    stroke.layer_z,
                    stroke.layer_meta.as_ref(),
                    &stroke.excluded_tiles,
                );
                current_unit += pts.len();
                let exact =
                    render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
                let jpg = encode_rgba8_to_jpeg(&exact, out_w, out_h, 88)
                    .map_err(|e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")))?;
                jpeg_frames.push(jpg);
                pacer.mark_emitted(current_unit);
                continue;
            }

            if stroke.dry_layer {
                canvas.dry_layer(stroke.layer_id);
                current_unit += stroke.replay_units(opts.animate_fills);
                if pacer.should_emit(current_unit) {
                    let exact =
                        render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
                    let jpg = encode_rgba8_to_jpeg(&exact, out_w, out_h, 88)
                        .map_err(|e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")))?;
                    jpeg_frames.push(jpg);
                    pacer.mark_emitted(current_unit);
                }
                continue;
            }

            if let Some(fill) = &stroke.fill {
                let units = stroke.replay_units(opts.animate_fills);
                let unit_base = current_unit;
                let unit_end = unit_base + units;
                let pos = fill
                    .seeds
                    .first()
                    .map(|&[x, y]| [x as f32, y as f32])
                    .unwrap_or([0.0, 0.0]);
                push_trail(&mut trail, pos, true);

                if let Some(spread) =
                    canvas.prepare_flood_fill(stroke.layer_id, fill, &stroke.excluded_tiles)
                {
                    let base_rect = canvas.snapshot_layer_rect(
                        stroke.layer_id,
                        stroke.layer_z,
                        stroke.layer_meta.as_ref(),
                        spread.bounds,
                    );
                    if !opts.animate_fills || !pacer.fill_crosses_emit(unit_end) {
                        current_unit = unit_end;
                        canvas.apply_flood_fill_progress(stroke, &spread, &base_rect, 1.0);
                    } else {
                        let steps = adaptive_fill_steps(&spread);
                        let mut last_applied_t = 0.0_f32;
                        for step in 1..=steps {
                            let t = (step as f32) / (steps as f32);
                            current_unit = unit_base + (step * units) / steps;
                            if pacer.should_emit(current_unit) {
                                canvas.apply_flood_fill_progress(stroke, &spread, &base_rect, t);
                                last_applied_t = t;
                                let cs = CursorOverlayState {
                                    pos,
                                    pen_down: true,
                                    radius: if t < 1.0 { 8.0 + t * 14.0 } else { 10.0 },
                                    color_srgb: stroke.color_srgb,
                                    erase: false,
                                };
                                let exact =
                                    render_scaled_replay_frame(
                                        &canvas,
                                        out_w,
                                        out_h,
                                        opts.paper_rgba,
                                        (opts.show_cursor && current_unit < total_units)
                                            .then_some((&cs, trail.as_slice(), overlay_scale)),
                                    );
                                let jpg = encode_rgba8_to_jpeg(&exact, out_w, out_h, 88).map_err(
                                    |e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")),
                                )?;
                                jpeg_frames.push(jpg);
                                pacer.mark_emitted(current_unit);
                            }
                        }
                        if last_applied_t < 0.999 {
                            canvas.apply_flood_fill_progress(stroke, &spread, &base_rect, 1.0);
                        }
                        current_unit = unit_end;
                    }
                } else {
                    current_unit = unit_end;
                }
                continue;
            }

            let mut session = StrokeReplaySession::begin(stroke, &canvas);

            for &pt in &pts {
                session.apply_point(stroke, &mut canvas, pt);
                push_trail(&mut trail, [pt.x, pt.y], true);
                current_unit += 1;
                if pacer.should_emit(current_unit) {
                    session.flush_mix_tiles_to_canvas(stroke, &mut canvas);
                    let cs = CursorOverlayState {
                        pos: [pt.x, pt.y],
                        pen_down: true,
                        radius: session.preset.base_radius,
                        color_srgb: stroke.color_srgb,
                        erase: stroke.erase,
                    };
                    let exact = render_scaled_replay_frame(
                        &canvas,
                        out_w,
                        out_h,
                        opts.paper_rgba,
                        (opts.show_cursor && current_unit < total_units).then_some((
                            &cs,
                            trail.as_slice(),
                            overlay_scale,
                        )),
                    );
                    let jpg = encode_rgba8_to_jpeg(&exact, out_w, out_h, 88)
                        .map_err(|e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")))?;
                    jpeg_frames.push(jpg);
                    pacer.mark_emitted(current_unit);
                }
            }
            session.finish(stroke, &mut canvas);
        }

        let final_exact = render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
        let final_jpg = encode_rgba8_to_jpeg(&final_exact, out_w, out_h, 90)
            .map_err(|e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")))?;
        let hold_frames = replay_end_hold_frames(out_fps, end_hold_ms);
        for _ in 0..hold_frames {
            jpeg_frames.push(final_jpg.clone());
        }

        let outcome =
            encode_jpeg_frames_to_video_auto(&jpeg_frames, out_w, out_h, out_fps, output_path)
                .map_err(TimelapseError::Ffmpeg)?;
        Ok(ExportVideoReport {
            output_path: outcome.output_path,
            backend: outcome.backend,
            frame_count: outcome.frame_count,
            duration_secs: outcome.duration_secs,
            file_bytes: outcome.file_bytes,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn replay_trajectory_rgba_stream<F>(
        &self,
        canvas_w: u32,
        canvas_h: u32,
        out_w: u32,
        out_h: u32,
        out_fps: u32,
        target_frames: usize,
        total_units: usize,
        overlay_scale: f32,
        active: &[&RecordedStroke],
        opts: TrajectoryReplayOptions,
        end_hold_ms: u32,
        mut emit_frame: F,
    ) -> Result<usize, TimelapseError>
    where
        F: FnMut(&[u8]) -> Result<(), TimelapseError>,
    {
        let mut canvas = ReplayCanvas::new(canvas_w, canvas_h, &self.strokes);
        let mut current_unit = 0usize;
        let mut frame_idx = 0usize;
        let mut pacer = ReplayFramePacer::new(total_units, target_frames);
        let mut trail: Vec<([f32; 2], bool)> = Vec::with_capacity(TRAIL_CAPACITY);

        for stroke in active {
            let pts = stroke.to_points();
            if stroke.hover {
                for &pt in &pts {
                    push_trail(&mut trail, [pt.x, pt.y], false);
                    current_unit += 1;
                    if pacer.should_emit(current_unit) {
                        let cs = CursorOverlayState {
                            pos: [pt.x, pt.y],
                            pen_down: false,
                            radius: 8.0,
                            color_srgb: [90, 110, 145, 255],
                            erase: false,
                        };
                        let exact = render_scaled_replay_frame(
                            &canvas,
                            out_w,
                            out_h,
                            opts.paper_rgba,
                            (opts.show_cursor && current_unit < total_units).then_some((
                                &cs,
                                trail.as_slice(),
                                overlay_scale,
                            )),
                        );
                        emit_frame(&exact)?;
                        frame_idx += 1;
                        pacer.mark_emitted(current_unit);
                    }
                }
                continue;
            }

            if let Some(lighting) = stroke.impasto_lighting {
                canvas.set_impasto_lighting(lighting);
                current_unit += stroke.replay_units(opts.animate_fills);
                let exact =
                    render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
                emit_frame(&exact)?;
                frame_idx += 1;
                pacer.mark_emitted(current_unit);
                continue;
            }

            if stroke.delete_layer {
                canvas.delete_layer(stroke.layer_id);
                current_unit += stroke.replay_units(opts.animate_fills);
                let exact =
                    render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
                emit_frame(&exact)?;
                frame_idx += 1;
                pacer.mark_emitted(current_unit);
                continue;
            }

            if stroke.clear_layer {
                canvas.clear_layer(
                    stroke.layer_id,
                    stroke.layer_z,
                    stroke.layer_meta.as_ref(),
                    &stroke.excluded_tiles,
                );
                current_unit += pts.len();
                let exact =
                    render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
                emit_frame(&exact)?;
                frame_idx += 1;
                pacer.mark_emitted(current_unit);
                continue;
            }

            if stroke.dry_layer {
                canvas.dry_layer(stroke.layer_id);
                current_unit += stroke.replay_units(opts.animate_fills);
                if pacer.should_emit(current_unit) {
                    let exact =
                        render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
                    emit_frame(&exact)?;
                    frame_idx += 1;
                    pacer.mark_emitted(current_unit);
                }
                continue;
            }

            if let Some(fill) = &stroke.fill {
                let units = stroke.replay_units(opts.animate_fills);
                let unit_base = current_unit;
                let unit_end = unit_base + units;
                let pos = fill
                    .seeds
                    .first()
                    .map(|&[x, y]| [x as f32, y as f32])
                    .unwrap_or([0.0, 0.0]);
                push_trail(&mut trail, pos, true);

                if let Some(spread) =
                    canvas.prepare_flood_fill(stroke.layer_id, fill, &stroke.excluded_tiles)
                {
                    let base_rect = canvas.snapshot_layer_rect(
                        stroke.layer_id,
                        stroke.layer_z,
                        stroke.layer_meta.as_ref(),
                        spread.bounds,
                    );
                    if !opts.animate_fills || !pacer.fill_crosses_emit(unit_end) {
                        current_unit = unit_end;
                        canvas.apply_flood_fill_progress(stroke, &spread, &base_rect, 1.0);
                    } else {
                        let steps = adaptive_fill_steps(&spread);
                        let mut last_applied_t = 0.0_f32;
                        for step in 1..=steps {
                            let t = (step as f32) / (steps as f32);
                            current_unit = unit_base + (step * units) / steps;
                            if pacer.should_emit(current_unit) {
                                canvas.apply_flood_fill_progress(stroke, &spread, &base_rect, t);
                                last_applied_t = t;
                                let cs = CursorOverlayState {
                                    pos,
                                    pen_down: true,
                                    radius: if t < 1.0 { 8.0 + t * 14.0 } else { 10.0 },
                                    color_srgb: stroke.color_srgb,
                                    erase: false,
                                };
                                let exact =
                                    render_scaled_replay_frame(
                                        &canvas,
                                        out_w,
                                        out_h,
                                        opts.paper_rgba,
                                        (opts.show_cursor && current_unit < total_units)
                                            .then_some((&cs, trail.as_slice(), overlay_scale)),
                                    );
                                emit_frame(&exact)?;
                                frame_idx += 1;
                                pacer.mark_emitted(current_unit);
                            }
                        }
                        if last_applied_t < 0.999 {
                            canvas.apply_flood_fill_progress(stroke, &spread, &base_rect, 1.0);
                        }
                        current_unit = unit_end;
                    }
                } else {
                    current_unit = unit_end;
                }
                continue;
            }

            let mut session = StrokeReplaySession::begin(stroke, &canvas);

            for &pt in &pts {
                session.apply_point(stroke, &mut canvas, pt);
                push_trail(&mut trail, [pt.x, pt.y], true);
                current_unit += 1;
                if pacer.should_emit(current_unit) {
                    session.flush_mix_tiles_to_canvas(stroke, &mut canvas);
                    let cs = CursorOverlayState {
                        pos: [pt.x, pt.y],
                        pen_down: true,
                        radius: session.preset.base_radius,
                        color_srgb: stroke.color_srgb,
                        erase: stroke.erase,
                    };
                    let exact = render_scaled_replay_frame(
                        &canvas,
                        out_w,
                        out_h,
                        opts.paper_rgba,
                        (opts.show_cursor && current_unit < total_units).then_some((
                            &cs,
                            trail.as_slice(),
                            overlay_scale,
                        )),
                    );
                    emit_frame(&exact)?;
                    frame_idx += 1;
                    pacer.mark_emitted(current_unit);
                }
            }
            session.finish(stroke, &mut canvas);
        }

        let final_frame = render_scaled_replay_frame(&canvas, out_w, out_h, opts.paper_rgba, None);
        let hold_frames = replay_end_hold_frames(out_fps, end_hold_ms);
        for _ in 0..hold_frames {
            emit_frame(&final_frame)?;
            frame_idx += 1;
        }
        Ok(frame_idx)
    }

    #[cfg(target_os = "windows")]
    #[allow(clippy::too_many_arguments)]
    fn export_trajectory_via_windows_mf(
        &self,
        output_path: &Path,
        canvas_w: u32,
        canvas_h: u32,
        out_w: u32,
        out_h: u32,
        out_fps: u32,
        target_seconds: u32,
        total_units: usize,
        overlay_scale: f32,
        active: &[&RecordedStroke],
        opts: TrajectoryReplayOptions,
        end_hold_ms: u32,
    ) -> Result<ExportVideoReport, TimelapseError> {
        let mf_fps = out_fps.clamp(1, 60);
        let mf_target_frames = ((target_seconds.max(1) as usize) * (mf_fps as usize))
            .min(total_units.max(mf_fps as usize))
            .max(15);
        let mut writer =
            crate::windows_mf::WindowsMfMp4Writer::create(output_path, out_w, out_h, mf_fps)
                .map_err(TimelapseError::Ffmpeg)?;
        self.replay_trajectory_rgba_stream(
            canvas_w,
            canvas_h,
            out_w,
            out_h,
            mf_fps,
            mf_target_frames,
            total_units,
            overlay_scale,
            active,
            opts,
            end_hold_ms,
            |frame| {
                writer
                    .push_rgba_frame(frame, out_w, out_h)
                    .map_err(TimelapseError::Ffmpeg)
            },
        )?;
        let outcome = writer.finish().map_err(TimelapseError::Ffmpeg)?;
        Ok(ExportVideoReport {
            output_path: outcome.output_path,
            backend: outcome.backend,
            frame_count: outcome.frame_count,
            duration_secs: outcome.duration_secs,
            file_bytes: outcome.file_bytes,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn export_trajectory_via_ffmpeg(
        &self,
        ffmpeg_path: &Path,
        output_path: &Path,
        canvas_w: u32,
        canvas_h: u32,
        out_w: u32,
        out_h: u32,
        out_fps: u32,
        target_frames: usize,
        total_units: usize,
        overlay_scale: f32,
        active: &[&RecordedStroke],
        opts: TrajectoryReplayOptions,
        end_hold_ms: u32,
    ) -> Result<ExportVideoReport, TimelapseError> {
        let mut cmd = Command::new(ffmpeg_path);
        let mut child = crate::video_io::configure_silent_command(&mut cmd)
            .args([
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                &format!("{out_w}x{out_h}"),
                "-r",
                &out_fps.to_string(),
                "-i",
                "-",
                "-vf",
                "scale=trunc(iw/2)*2:trunc(ih/2)*2",
                "-c:v",
                "libx264",
                "-crf",
                "22",
                "-preset",
                "medium",
                "-pix_fmt",
                "yuv420p",
                "-movflags",
                "+faststart",
                &output_path.to_string_lossy(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| TimelapseError::Ffmpeg(format!("failed to launch ffmpeg: {e}")))?;

        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| TimelapseError::Ffmpeg("missing ffmpeg stdin".to_owned()))?;

        let frame_idx = self.replay_trajectory_rgba_stream(
            canvas_w,
            canvas_h,
            out_w,
            out_h,
            out_fps,
            target_frames,
            total_units,
            overlay_scale,
            active,
            opts,
            end_hold_ms,
            |frame| Ok(stdin.write_all(frame)?),
        )?;

        drop(stdin);
        let output = child.wait_with_output()?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(TimelapseError::Ffmpeg(format!(
                "ffmpeg failed ({}): {err}",
                output.status
            )));
        }

        let file_bytes = std::fs::metadata(output_path).map_or(0, |m| m.len());
        Ok(ExportVideoReport {
            output_path: output_path.to_path_buf(),
            backend: VideoEncoderBackend::Ffmpeg,
            frame_count: frame_idx,
            duration_secs: (frame_idx as f32) / (out_fps as f32),
            file_bytes,
        })
    }
}

const TRAIL_CAPACITY: usize = 18;

fn replay_end_hold_frames(out_fps: u32, end_hold_ms: u32) -> usize {
    if end_hold_ms == 0 {
        1
    } else {
        ((u64::from(end_hold_ms) * u64::from(out_fps) + 500) / 1000).max(4) as usize
    }
}

/// Monotonic replay frame scheduler decoupled from emitted frame counts so bursty
/// fill animations never overflow `target_frames` or starve later line-art strokes.
struct ReplayFramePacer {
    total_units: usize,
    units_per_frame: f64,
    next_emit_at: f64,
}

impl ReplayFramePacer {
    fn new(total_units: usize, target_frames: usize) -> Self {
        let frames = target_frames.max(1) as f64;
        let units_per_frame = ((total_units.max(1) as f64) / frames).max(1e-6);
        Self {
            total_units,
            units_per_frame,
            next_emit_at: 1.0,
        }
    }

    fn should_emit(&self, current_unit: usize) -> bool {
        current_unit >= self.total_units || (current_unit as f64) + 1e-6 >= self.next_emit_at
    }

    fn fill_crosses_emit(&self, unit_end: usize) -> bool {
        unit_end >= self.total_units || (unit_end as f64) + 1e-6 >= self.next_emit_at
    }

    fn mark_emitted(&mut self, current_unit: usize) {
        let cur = current_unit as f64;
        if cur + 1e-6 >= self.next_emit_at {
            let steps =
                ((cur + 1e-6 - self.next_emit_at) / self.units_per_frame).floor() as usize + 1;
            self.next_emit_at += (steps as f64) * self.units_per_frame;
        }
    }
}

type TrailPoint = ([f32; 2], bool);
type CursorOverlayInput<'a> = (&'a CursorOverlayState, &'a [TrailPoint], f32);

#[derive(Clone, Copy, Debug, PartialEq)]
struct CursorOverlayState {
    pos: [f32; 2],
    pen_down: bool,
    radius: f32,
    color_srgb: [u8; 4],
    erase: bool,
}

struct ActiveStrokeReplay {
    stroke_idx: usize,
    pts: Vec<StrokePoint>,
    pt_cursor: usize,
    session: StrokeReplaySession,
}

struct ActiveHoverReplay {
    stroke_idx: usize,
    pts: Vec<StrokePoint>,
    pt_cursor: usize,
}

struct ActiveFillReplay {
    stroke_idx: usize,
    units: usize,
    unit_cursor: usize,
    spread_state: Option<(FillSpreadField, Vec<u8>)>,
}

/// Stateful incremental stroke-by-stroke replay engine that advances only new units across frames,
/// caches decoded brush tips/textures and composited base frames, and reuses per-stroke linear tile
/// buffers for smooth watercolor playback and scrubbing.
pub struct TrajectoryReplayPlayer {
    source_key: Option<(u32, u32, u64, usize, u64)>,
    opts_key: Option<(bool, bool)>,
    total_units: usize,
    canvas: Option<ReplayCanvas>,
    current_unit: usize,
    stroke_idx: usize,
    active_stroke: Option<ActiveStrokeReplay>,
    active_hover: Option<ActiveHoverReplay>,
    active_fill: Option<ActiveFillReplay>,
    trail: Vec<TrailPoint>,
    cursor_state: Option<CursorOverlayState>,
    base_rgba_cache: Vec<u8>,
    base_rgba_unit: Option<usize>,
    base_rgba_paper: [u8; 4],
    frame_cache: Vec<u8>,
    frame_cache_key: Option<(usize, bool, [u8; 4])>,
}

impl Default for TrajectoryReplayPlayer {
    fn default() -> Self {
        Self::new()
    }
}

impl TrajectoryReplayPlayer {
    /// Creates an empty incremental replay player ready for [`Self::render_progress`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            source_key: None,
            opts_key: None,
            total_units: 0,
            canvas: None,
            current_unit: 0,
            stroke_idx: 0,
            active_stroke: None,
            active_hover: None,
            active_fill: None,
            trail: Vec::with_capacity(TRAIL_CAPACITY),
            cursor_state: None,
            base_rgba_cache: Vec::new(),
            base_rgba_unit: None,
            base_rgba_paper: [0; 4],
            frame_cache: Vec::new(),
            frame_cache_key: None,
        }
    }

    fn reset_progress_state(&mut self) {
        if let Some(canvas) = self.canvas.as_mut() {
            canvas.layers.clear();
            canvas.impasto_lighting = ImpastoLighting::default();
        }
        self.current_unit = 0;
        self.stroke_idx = 0;
        self.active_stroke = None;
        self.active_hover = None;
        self.active_fill = None;
        self.trail.clear();
        self.cursor_state = None;
        self.base_rgba_unit = None;
        self.frame_cache_key = None;
    }

    /// Renders trajectory progress in `0.0..=1.0`, advancing incrementally when moving forward
    /// on the same recording and reusing cached frames on repeated queries.
    pub fn render_progress(
        &mut self,
        recorder: &TrajectoryRecorder,
        canvas_w: u32,
        canvas_h: u32,
        progress_01: f32,
        opts: TrajectoryReplayOptions,
    ) -> &[u8] {
        let last_seq = recorder.strokes.last().map_or(0, |s| s.seq);
        let new_source_key = (
            canvas_w,
            canvas_h,
            recorder.revision(),
            recorder.strokes.len(),
            last_seq,
        );
        let new_opts_key = (opts.include_hover, opts.animate_fills);

        if self.source_key != Some(new_source_key) {
            self.canvas = Some(ReplayCanvas::new(canvas_w, canvas_h, &recorder.strokes));
            self.source_key = Some(new_source_key);
            self.opts_key = Some(new_opts_key);
            self.total_units = recorder
                .strokes
                .iter()
                .filter(|s| opts.include_hover || !s.hover)
                .map(|s| s.replay_units(opts.animate_fills))
                .sum();
            self.reset_progress_state();
        } else if self.opts_key != Some(new_opts_key) {
            self.opts_key = Some(new_opts_key);
            self.total_units = recorder
                .strokes
                .iter()
                .filter(|s| opts.include_hover || !s.hover)
                .map(|s| s.replay_units(opts.animate_fills))
                .sum();
            self.reset_progress_state();
        }

        let target_units = if self.total_units > 0 && progress_01 > 0.0 {
            ((progress_01.clamp(0.0, 1.0) * (self.total_units as f32)).ceil() as usize)
                .min(self.total_units)
        } else {
            0
        };

        let show_cursor_now =
            opts.show_cursor && target_units < self.total_units && target_units > 0;
        let requested_frame_key = (target_units, show_cursor_now, opts.paper_rgba);
        if self.frame_cache_key == Some(requested_frame_key) {
            return if show_cursor_now && self.cursor_state.is_some() {
                &self.frame_cache
            } else {
                &self.base_rgba_cache
            };
        }

        if target_units < self.current_unit {
            self.reset_progress_state();
        }

        let canvas = self.canvas.as_mut().expect("ReplayCanvas initialized");
        while self.current_unit < target_units {
            if let Some(mut active) = self.active_stroke.take() {
                let stroke = &recorder.strokes[active.stroke_idx];
                let remaining = target_units - self.current_unit;
                let left = active.pts.len().saturating_sub(active.pt_cursor);
                let take = left.min(remaining);
                for &pt in &active.pts[active.pt_cursor..active.pt_cursor + take] {
                    active.session.apply_point(stroke, canvas, pt);
                    push_trail(&mut self.trail, [pt.x, pt.y], true);
                    self.cursor_state = Some(CursorOverlayState {
                        pos: [pt.x, pt.y],
                        pen_down: true,
                        radius: active.session.preset.base_radius,
                        color_srgb: stroke.color_srgb,
                        erase: stroke.erase,
                    });
                }
                active.pt_cursor += take;
                self.current_unit += take;
                if active.pt_cursor >= active.pts.len() {
                    active.session.finish(stroke, canvas);
                    self.stroke_idx = active.stroke_idx + 1;
                } else {
                    active.session.flush_mix_tiles_to_canvas(stroke, canvas);
                    self.active_stroke = Some(active);
                }
                continue;
            }

            if let Some(mut active) = self.active_hover.take() {
                let remaining = target_units - self.current_unit;
                let left = active.pts.len().saturating_sub(active.pt_cursor);
                let take = left.min(remaining);
                for &pt in &active.pts[active.pt_cursor..active.pt_cursor + take] {
                    push_trail(&mut self.trail, [pt.x, pt.y], false);
                    self.cursor_state = Some(CursorOverlayState {
                        pos: [pt.x, pt.y],
                        pen_down: false,
                        radius: 8.0,
                        color_srgb: [90, 110, 145, 255],
                        erase: false,
                    });
                }
                active.pt_cursor += take;
                self.current_unit += take;
                if active.pt_cursor >= active.pts.len() {
                    self.stroke_idx = active.stroke_idx + 1;
                } else {
                    self.active_hover = Some(active);
                }
                continue;
            }

            if let Some(mut active) = self.active_fill.take() {
                let stroke = &recorder.strokes[active.stroke_idx];
                let fill = stroke.fill.as_ref().expect("active fill stroke has fill");
                let remaining = target_units - self.current_unit;
                let left = active.units.saturating_sub(active.unit_cursor);
                let take = left.min(remaining);
                let first_step = active.unit_cursor == 0;
                active.unit_cursor += take;
                self.current_unit += take;
                let fill_t = if !opts.animate_fills || active.unit_cursor >= active.units {
                    1.0
                } else {
                    (active.unit_cursor as f32) / (active.units as f32)
                };
                if let Some((spread, base_rect)) = active.spread_state.as_ref() {
                    canvas.apply_flood_fill_progress(stroke, spread, base_rect, fill_t);
                }
                if let Some(&[sx, sy]) = fill.seeds.first() {
                    let pos = [sx as f32, sy as f32];
                    if first_step {
                        push_trail(&mut self.trail, pos, true);
                    }
                    self.cursor_state = Some(CursorOverlayState {
                        pos,
                        pen_down: true,
                        radius: if fill_t < 1.0 {
                            8.0 + fill_t * 14.0
                        } else {
                            10.0
                        },
                        color_srgb: stroke.color_srgb,
                        erase: false,
                    });
                }
                if active.unit_cursor >= active.units {
                    self.stroke_idx = active.stroke_idx + 1;
                } else {
                    self.active_fill = Some(active);
                }
                continue;
            }

            if self.stroke_idx >= recorder.strokes.len() {
                break;
            }
            let idx = self.stroke_idx;
            let stroke = &recorder.strokes[idx];
            if !opts.include_hover && stroke.hover {
                self.stroke_idx = idx + 1;
                continue;
            }
            let units = stroke.replay_units(opts.animate_fills);

            if stroke.hover {
                let pts = stroke.to_points();
                if pts.is_empty() {
                    self.current_unit += units;
                    self.stroke_idx = idx + 1;
                } else {
                    self.active_hover = Some(ActiveHoverReplay {
                        stroke_idx: idx,
                        pts,
                        pt_cursor: 0,
                    });
                }
                continue;
            }

            if let Some(lighting) = stroke.impasto_lighting {
                canvas.set_impasto_lighting(lighting);
                self.current_unit += units;
                self.stroke_idx = idx + 1;
                continue;
            }

            if stroke.delete_layer {
                canvas.delete_layer(stroke.layer_id);
                self.current_unit += units;
                self.stroke_idx = idx + 1;
                continue;
            }

            if stroke.clear_layer {
                canvas.clear_layer(
                    stroke.layer_id,
                    stroke.layer_z,
                    stroke.layer_meta.as_ref(),
                    &stroke.excluded_tiles,
                );
                self.current_unit += units;
                self.stroke_idx = idx + 1;
                continue;
            }

            if stroke.dry_layer {
                canvas.dry_layer(stroke.layer_id);
                self.current_unit += units;
                self.stroke_idx = idx + 1;
                continue;
            }

            if let Some(fill) = &stroke.fill {
                let spread_state = canvas
                    .prepare_flood_fill(stroke.layer_id, fill, &stroke.excluded_tiles)
                    .map(|spread| {
                        let base_rect = canvas.snapshot_layer_rect(
                            stroke.layer_id,
                            stroke.layer_z,
                            stroke.layer_meta.as_ref(),
                            spread.bounds,
                        );
                        (spread, base_rect)
                    });
                self.active_fill = Some(ActiveFillReplay {
                    stroke_idx: idx,
                    units,
                    unit_cursor: 0,
                    spread_state,
                });
                continue;
            }

            let pts = stroke.to_points();
            let mut session = StrokeReplaySession::begin(stroke, canvas);
            if pts.is_empty() {
                session.finish(stroke, canvas);
                self.current_unit += units;
                self.stroke_idx = idx + 1;
            } else {
                self.active_stroke = Some(ActiveStrokeReplay {
                    stroke_idx: idx,
                    pts,
                    pt_cursor: 0,
                    session,
                });
            }
        }

        if self.base_rgba_unit != Some(self.current_unit) || self.base_rgba_paper != opts.paper_rgba
        {
            self.base_rgba_cache = canvas.composite_over_paper(opts.paper_rgba);
            self.base_rgba_unit = Some(self.current_unit);
            self.base_rgba_paper = opts.paper_rgba;
        }
        self.frame_cache_key = Some(requested_frame_key);
        if show_cursor_now {
            if let Some(cs) = self.cursor_state {
                self.frame_cache.clear();
                self.frame_cache.extend_from_slice(&self.base_rgba_cache);
                draw_cursor_overlay(
                    &mut self.frame_cache,
                    canvas_w,
                    canvas_h,
                    &cs,
                    &self.trail,
                    1.0,
                );
                return &self.frame_cache;
            }
        }
        &self.base_rgba_cache
    }
}

fn push_trail(trail: &mut Vec<TrailPoint>, pos: [f32; 2], pen_down: bool) {
    if trail.len() >= TRAIL_CAPACITY {
        trail.remove(0);
    }
    trail.push((pos, pen_down));
}

struct ReplayLayer {
    z: i32,
    linear_over_paper: bool,
    blend_mode: BlendMode,
    clipping_mask: bool,
    lock_alpha: bool,
    opacity: f32,
    visible: bool,
    clip_base: ClipBaseRef,
    ancestor_clip_groups: Vec<AncestorClipGroup>,
    rgba: Vec<u8>,
    media_tiles: HashMap<TileCoord, TileBuffer>,
}

struct ReplayCanvas {
    width: u32,
    height: u32,
    layers: BTreeMap<u64, ReplayLayer>,
    pressure_mix_layers: HashSet<u64>,
    impasto_lighting: ImpastoLighting,
    cached_tips: HashMap<String, Arc<CustomBrushTip>>,
    cached_textures: HashMap<String, Arc<CustomBrushTexture>>,
}

struct StrokeReplaySession {
    preset: BrushPreset,
    color: [f32; 4],
    secondary_color: Option<[f32; 4]>,
    color_is_linear: bool,
    primary_tip: Option<Arc<CustomBrushTip>>,
    dual_tip: Option<Arc<CustomBrushTip>>,
    custom_texture: Option<Arc<CustomBrushTexture>>,
    palette_knife: bool,
    binary_mode: bool,
    selection_mask: Option<SelectionMask>,
    dg: DabGenerator,
    mix_state: SmudgeState,
    mix_tiles: HashMap<TileCoord, TileBuffer>,
    mix_tiles_linear: Option<bool>,
    mix_dirty_rects: HashMap<TileCoord, [u32; 4]>,
    wc_params: Option<MediaPhysicsParams>,
    wc_dirty_bounds: Option<[u32; 4]>,
}

fn resolve_cached_tip(
    inline: Option<&RecordedTipBitmap>,
    asset_ref: Option<&str>,
    cached_tips: &HashMap<String, Arc<CustomBrushTip>>,
) -> Option<Arc<CustomBrushTip>> {
    inline
        .and_then(|bmp| {
            bmp.try_content_key()
                .and_then(|key| cached_tips.get(&key).cloned())
                .or_else(|| bmp.to_tip().map(Arc::new))
        })
        .or_else(|| asset_ref.and_then(|key| cached_tips.get(key).cloned()))
}

impl StrokeReplaySession {
    fn begin(stroke: &RecordedStroke, canvas: &ReplayCanvas) -> Self {
        let preset = stroke.build_preset();
        let (color, secondary_color, color_is_linear) = stroke.resolve_replay_colors(&preset);
        let primary_tip = stroke
            .brush_overrides
            .as_ref()
            .and_then(|ov| {
                resolve_cached_tip(
                    ov.custom_primary_tip.as_ref(),
                    ov.custom_primary_tip_ref.as_deref(),
                    &canvas.cached_tips,
                )
            })
            .or_else(|| {
                CustomBrushTip::builtin_by_id_cached(&preset.tip_id)
                    .cloned()
                    .map(Arc::new)
            });
        let dual_tip = if preset.dual_tip_id.is_none() || preset.dual_tip_strength <= 1e-4 {
            None
        } else {
            stroke
                .brush_overrides
                .as_ref()
                .and_then(|ov| {
                    resolve_cached_tip(
                        ov.custom_dual_tip.as_ref(),
                        ov.custom_dual_tip_ref.as_deref(),
                        &canvas.cached_tips,
                    )
                })
                .or_else(|| {
                    preset
                        .dual_tip_id
                        .as_deref()
                        .and_then(CustomBrushTip::builtin_by_id_cached)
                        .cloned()
                        .map(Arc::new)
                })
        };
        let custom_texture = stroke.brush_overrides.as_ref().and_then(|ov| {
            ov.custom_texture
                .as_ref()
                .and_then(|bmp| {
                    bmp.try_content_key()
                        .and_then(|key| canvas.cached_textures.get(&key).cloned())
                        .or_else(|| bmp.to_texture().map(Arc::new))
                })
                .or_else(|| {
                    ov.custom_texture_ref
                        .as_deref()
                        .and_then(|key| canvas.cached_textures.get(key).cloned())
                })
        });
        let palette_knife = stroke
            .brush_overrides
            .as_ref()
            .and_then(|ov| ov.palette_knife)
            .unwrap_or_else(|| preset.id == "palette_knife");
        let binary_mode = if stroke.stamp_v2 {
            stroke
                .brush_overrides
                .as_ref()
                .and_then(|ov| ov.binary_mode)
                .unwrap_or(matches!(
                    stroke.preset_id.as_str(),
                    "binary" | "binary_pen" | "binary-pen"
                ))
        } else {
            stroke.preset_id == "binary_pen"
                || stroke
                    .brush_overrides
                    .as_ref()
                    .and_then(|ov| ov.binary_mode)
                    == Some(true)
        };
        let selection_mask = stroke
            .selection_clip
            .as_ref()
            .map(|clip| clip.to_selection_mask(canvas.width, canvas.height));
        let mut dg = stroke.dab_generator();
        dg.begin_stroke();
        let wc_params = (!stroke.erase
            && (preset.water_diffusion > 1e-4
                || preset.granulation > 1e-4
                || preset.backrun_strength > 1e-4))
            .then(|| MediaPhysicsParams {
                water_amount: preset.water_amount.clamp(0.0, 1.0),
                water_diffusion: preset.water_diffusion.clamp(0.0, 1.0),
                granulation: preset.granulation.clamp(0.0, 1.0),
                backrun_strength: preset.backrun_strength.clamp(0.0, 1.0),
                impasto_depth: preset.impasto_depth.clamp(0.0, 1.0),
                impasto_gloss: preset.impasto_gloss.clamp(0.0, 1.0),
                pigment_mix: preset.pigment_mix.clamp(0.0, 1.0),
                pigment_luminance_preserve: preset.pigment_luminance_preserve.clamp(0.0, 1.0),
                palette_knife,
                texture_kind: preset.texture_kind,
                texture_scale: preset.texture_scale.clamp(0.1, 16.0),
            });
        Self {
            preset,
            color,
            secondary_color,
            color_is_linear,
            primary_tip,
            dual_tip,
            custom_texture,
            palette_knife,
            binary_mode,
            selection_mask,
            dg,
            mix_state: SmudgeState::default(),
            mix_tiles: HashMap::new(),
            mix_tiles_linear: None,
            mix_dirty_rects: HashMap::new(),
            wc_params,
            wc_dirty_bounds: None,
        }
    }

    fn flush_mix_tiles_to_canvas(&mut self, stroke: &RecordedStroke, canvas: &mut ReplayCanvas) {
        if self.mix_dirty_rects.is_empty() {
            return;
        }
        let Some(use_linear_pigment) = self.mix_tiles_linear else {
            self.mix_dirty_rects.clear();
            return;
        };
        let w = canvas.width;
        let h = canvas.height;
        let layer =
            canvas.ensure_layer_mut(stroke.layer_id, stroke.layer_z, stroke.layer_meta.as_ref());
        for (coord, rect) in self.mix_dirty_rects.drain() {
            if stroke.excluded_tiles.contains(&[coord.x, coord.y]) {
                continue;
            }
            if let Some(buf) = self.mix_tiles.get(&coord) {
                writeback_rgba_tile_rect(
                    &mut layer.rgba,
                    w,
                    h,
                    coord,
                    buf,
                    rect,
                    use_linear_pigment,
                );
            }
        }
    }

    fn apply_dab(&mut self, stroke: &RecordedStroke, canvas: &mut ReplayCanvas, dab: &BrushDab) {
        let mut dab = *dab;
        if self.binary_mode {
            dab.binary_mode = true;
        }
        let dab = &dab;
        if let Some(mix_op) = &stroke.mix_op {
            let use_linear_pigment = dab.pigment_mix > 1e-4
                || dab.color_mix_space == ColorMixSpace::Srgb
                || self.color_is_linear
                || mix_op.uses_pressure_mix();
            if let Some(prev_linear) = self.mix_tiles_linear {
                if prev_linear != use_linear_pigment {
                    self.flush_mix_tiles_to_canvas(stroke, canvas);
                    self.mix_tiles.clear();
                }
            }
            self.mix_tiles_linear = Some(use_linear_pigment);
            canvas.apply_mix_dab(
                stroke.layer_id,
                stroke.layer_z,
                stroke.layer_meta.as_ref(),
                mix_op,
                &mut self.mix_state,
                &mut self.mix_tiles,
                &mut self.mix_dirty_rects,
                use_linear_pigment,
                dab,
                self.color_is_linear,
                stroke.stamp_v2,
                self.selection_mask.as_ref(),
                &stroke.excluded_tiles,
                self.primary_tip.as_deref(),
                self.dual_tip.as_deref(),
                self.custom_texture.as_deref(),
            );
        } else {
            canvas.stamp_dab(
                stroke.layer_id,
                stroke.layer_z,
                stroke.layer_meta.as_ref(),
                dab,
                self.color_is_linear,
                stroke.erase,
                stroke.stamp_v2,
                self.selection_mask.as_ref(),
                &stroke.excluded_tiles,
                self.primary_tip.as_deref(),
                self.dual_tip.as_deref(),
                self.custom_texture.as_deref(),
            );
        }

        let dab_media = MediaPhysicsParams::from_dab(dab, self.palette_knife);
        let layer_has_media = canvas.layer_has_media(stroke.layer_id);
        if (!stroke.erase && dab_media.is_any_active()) || (stroke.erase && layer_has_media) {
            let preloaded_linear = (self.mix_tiles_linear == Some(true)
                && !self.mix_tiles.is_empty())
            .then_some(&self.mix_tiles);
            canvas.stamp_media_dab(
                stroke.layer_id,
                stroke.layer_meta.as_ref(),
                dab,
                &dab_media,
                stroke.erase,
                preloaded_linear,
                self.primary_tip.as_deref(),
                self.dual_tip.as_deref(),
                self.custom_texture.as_deref(),
                self.selection_mask.as_ref(),
                &stroke.excluded_tiles,
                stroke.stamp_v2,
            );
        }

        if self.wc_params.is_some() && dab.radius > 0.0 && dab.opacity > 0.0 {
            let pad = if dab.rotation.abs() > 1e-4 {
                (dab.radius * 1.45).ceil() as i32 + 1
            } else {
                dab.radius.ceil() as i32 + 1
            };
            let x0 = (dab.x.floor() as i32 - pad).clamp(0, canvas.width as i32) as u32;
            let y0 = (dab.y.floor() as i32 - pad).clamp(0, canvas.height as i32) as u32;
            let x1 = (dab.x.ceil() as i32 + pad + 1).clamp(0, canvas.width as i32) as u32;
            let y1 = (dab.y.ceil() as i32 + pad + 1).clamp(0, canvas.height as i32) as u32;
            if x1 > x0 && y1 > y0 {
                self.wc_dirty_bounds = Some(match self.wc_dirty_bounds {
                    Some([bx0, by0, bx1, by1]) => {
                        [bx0.min(x0), by0.min(y0), bx1.max(x1), by1.max(y1)]
                    }
                    None => [x0, y0, x1, y1],
                });
            }
        }
    }

    fn apply_point(&mut self, stroke: &RecordedStroke, canvas: &mut ReplayCanvas, pt: StrokePoint) {
        let dabs =
            self.dg
                .add_point_with_secondary(&self.preset, self.color, self.secondary_color, pt);
        for dab in dabs {
            self.apply_dab(stroke, canvas, &dab);
        }
    }

    fn finish(&mut self, stroke: &RecordedStroke, canvas: &mut ReplayCanvas) {
        let dabs =
            self.dg
                .finish_stroke_with_secondary(&self.preset, self.color, self.secondary_color);
        for dab in dabs {
            self.apply_dab(stroke, canvas, &dab);
        }
        if let (Some(wc_params), Some([x0, y0, x1, y1])) = (self.wc_params, self.wc_dirty_bounds) {
            if x1 > x0 && y1 > y0 {
                if self.mix_tiles_linear == Some(true) && !self.mix_tiles.is_empty() {
                    for &[tx, ty] in &stroke.excluded_tiles {
                        let coord = TileCoord { x: tx, y: ty };
                        self.mix_tiles.remove(&coord);
                        self.mix_dirty_rects.remove(&coord);
                    }
                    let remaining_dirty = std::mem::take(&mut self.mix_dirty_rects);
                    canvas.diffuse_watercolor_roi_with_tiles(
                        stroke.layer_id,
                        stroke.layer_meta.as_ref(),
                        RectU32::new(x0, y0, x1 - x0, y1 - y0),
                        &wc_params,
                        self.selection_mask.as_ref(),
                        &stroke.excluded_tiles,
                        self.custom_texture.as_deref(),
                        &mut self.mix_tiles,
                        remaining_dirty,
                    );
                    self.mix_tiles.clear();
                    self.mix_tiles_linear = None;
                    return;
                }
                self.flush_mix_tiles_to_canvas(stroke, canvas);
                self.mix_tiles.clear();
                self.mix_tiles_linear = None;
                canvas.diffuse_watercolor_roi(
                    stroke.layer_id,
                    stroke.layer_meta.as_ref(),
                    RectU32::new(x0, y0, x1 - x0, y1 - y0),
                    &wc_params,
                    self.selection_mask.as_ref(),
                    &stroke.excluded_tiles,
                    self.custom_texture.as_deref(),
                );
                return;
            }
        }
        self.flush_mix_tiles_to_canvas(stroke, canvas);
        self.mix_tiles.clear();
        self.mix_tiles_linear = None;
    }
}

impl ReplayCanvas {
    fn new(width: u32, height: u32, strokes: &[RecordedStroke]) -> Self {
        // Choose once per layer so earlier marks do not change color at the first wet dab.
        // Keep legacy recordings on their original sRGB paper-compositing path.
        let pressure_mix_layers = strokes
            .iter()
            .filter(|s| s.mix_op.is_some_and(RecordedMixOp::uses_pressure_mix))
            .map(|s| s.layer_id)
            .collect();
        let mut cached_tips: HashMap<String, Arc<CustomBrushTip>> = HashMap::new();
        let mut cached_textures: HashMap<String, Arc<CustomBrushTexture>> = HashMap::new();
        for s in strokes {
            let Some(ov) = s.brush_overrides.as_ref() else {
                continue;
            };
            for bmp in [ov.custom_primary_tip.as_ref(), ov.custom_dual_tip.as_ref()]
                .into_iter()
                .flatten()
            {
                let Some(key) = bmp.try_content_key() else {
                    continue;
                };
                if let std::collections::hash_map::Entry::Vacant(entry) = cached_tips.entry(key) {
                    if let Some(tip) = bmp.to_tip() {
                        entry.insert(Arc::new(tip));
                    }
                }
            }
            if let Some(bmp) = ov.custom_texture.as_ref() {
                if let Some(key) = bmp.try_content_key() {
                    if let std::collections::hash_map::Entry::Vacant(entry) =
                        cached_textures.entry(key)
                    {
                        if let Some(tex) = bmp.to_texture() {
                            entry.insert(Arc::new(tex));
                        }
                    }
                }
            }
        }
        Self {
            pressure_mix_layers,
            width,
            height,
            layers: BTreeMap::new(),
            impasto_lighting: ImpastoLighting::default(),
            cached_tips,
            cached_textures,
        }
    }

    fn set_impasto_lighting(&mut self, lighting: ImpastoLighting) {
        self.impasto_lighting = lighting.sanitized();
    }

    fn delete_layer(&mut self, layer_id: u64) {
        self.layers.remove(&layer_id);
    }

    fn layer_has_media(&self, layer_id: u64) -> bool {
        self.layers
            .get(&layer_id)
            .is_some_and(|l| !l.media_tiles.is_empty())
    }

    fn dry_layer(&mut self, layer_id: u64) {
        let Some(layer) = self.layers.get_mut(&layer_id) else {
            return;
        };
        if layer.media_tiles.is_empty() {
            return;
        }
        let coords: Vec<TileCoord> = layer.media_tiles.keys().copied().collect();
        for coord in coords {
            if let Some(buf) = layer.media_tiles.get(&coord) {
                match dry_media_tile_buffer(buf) {
                    Some(dried) => {
                        layer.media_tiles.insert(coord, dried);
                    }
                    None => {
                        layer.media_tiles.remove(&coord);
                    }
                }
            }
        }
    }

    fn ensure_layer_mut(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        layer_meta: Option<&RecordedLayerMeta>,
    ) -> &mut ReplayLayer {
        let len = (self.width as usize) * (self.height as usize) * 4;
        let entry = self.layers.entry(layer_id).or_insert_with(|| ReplayLayer {
            z: layer_z.unwrap_or(layer_id as i32),
            linear_over_paper: self.pressure_mix_layers.contains(&layer_id),
            blend_mode: BlendMode::Normal,
            clipping_mask: false,
            lock_alpha: false,
            opacity: 1.0,
            visible: true,
            clip_base: ClipBaseRef::LegacyAdjacent,
            ancestor_clip_groups: Vec::new(),
            rgba: vec![0u8; len],
            media_tiles: HashMap::new(),
        });
        if let Some(z) = layer_z {
            entry.z = z;
        }
        if let Some(meta) = layer_meta {
            entry.blend_mode = meta.blend_mode;
            entry.clipping_mask = meta.clipping_mask;
            entry.lock_alpha = meta.lock_alpha;
            entry.opacity = f32::from(meta.opacity_u8) / 255.0;
            entry.visible = meta.visible;
            entry.clip_base = meta.clip_base.clone();
            entry.ancestor_clip_groups = meta.ancestor_clip_groups.clone();
        }
        entry
    }

    #[allow(clippy::too_many_arguments)]
    fn stamp_dab(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        layer_meta: Option<&RecordedLayerMeta>,
        dab: &BrushDab,
        color_is_linear: bool,
        erase: bool,
        stamp_v2: bool,
        selection: Option<&SelectionMask>,
        excluded_tiles: &[[i32; 2]],
        primary_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
        custom_texture: Option<&CustomBrushTexture>,
    ) {
        let w = self.width;
        let h = self.height;
        let lock_alpha = layer_meta.is_some_and(|m| m.lock_alpha);
        let layer = self.ensure_layer_mut(layer_id, layer_z, layer_meta);
        stamp_dab_rgba(
            &mut layer.rgba,
            w,
            h,
            dab,
            color_is_linear,
            erase,
            lock_alpha,
            stamp_v2,
            selection,
            excluded_tiles,
            primary_tip,
            dual_tip,
            custom_texture,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_mix_dab(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        layer_meta: Option<&RecordedLayerMeta>,
        mix_op: &RecordedMixOp,
        mix_state: &mut SmudgeState,
        tiles: &mut HashMap<TileCoord, TileBuffer>,
        dirty_rects: &mut HashMap<TileCoord, [u32; 4]>,
        use_linear_pigment: bool,
        dab: &BrushDab,
        color_is_linear: bool,
        stamp_v2: bool,
        selection: Option<&SelectionMask>,
        excluded_tiles: &[[i32; 2]],
        primary_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
        custom_texture: Option<&CustomBrushTexture>,
    ) {
        let w = self.width;
        let h = self.height;
        if w == 0 || h == 0 || dab.radius <= 0.0 {
            return;
        }
        let lock_alpha = layer_meta.is_some_and(|m| m.lock_alpha);
        let layer = self.ensure_layer_mut(layer_id, layer_z, layer_meta);
        let (min_tx, max_tx, min_ty, max_ty) =
            touched_tile_range_for_disk(dab.x, dab.y, dab.radius);
        let max_canvas_tx = ((w as i32) - 1).div_euclid(TILE_SIZE as i32);
        let max_canvas_ty = ((h as i32) - 1).div_euclid(TILE_SIZE as i32);
        let pad = dab.radius.ceil() as i32 + 2;
        let dab_x0 = (dab.x.floor() as i32 - pad).max(0);
        let dab_y0 = (dab.y.floor() as i32 - pad).max(0);
        let dab_x1 = (dab.x.ceil() as i32 + pad).min(w as i32);
        let dab_y1 = (dab.y.ceil() as i32 + pad).min(h as i32);
        let mut saved_excluded: Vec<(TileCoord, TileBuffer)> = Vec::new();
        for ty in min_ty.max(0)..=max_ty.min(max_canvas_ty) {
            for tx in min_tx.max(0)..=max_tx.min(max_canvas_tx) {
                let coord = TileCoord { x: tx, y: ty };
                let buf = tiles.entry(coord).or_insert_with(|| {
                    extract_rgba_tile(&layer.rgba, w, h, coord, use_linear_pigment)
                        .unwrap_or_default()
                });
                if excluded_tiles.contains(&[coord.x, coord.y]) {
                    saved_excluded.push((coord, buf.clone()));
                } else {
                    let (ox, oy) = coord.pixel_origin();
                    let lx0 = (dab_x0 - ox).clamp(0, TILE_SIZE as i32) as u32;
                    let ly0 = (dab_y0 - oy).clamp(0, TILE_SIZE as i32) as u32;
                    let lx1 = (dab_x1 - ox).clamp(0, TILE_SIZE as i32) as u32;
                    let ly1 = (dab_y1 - oy).clamp(0, TILE_SIZE as i32) as u32;
                    if lx1 > lx0 && ly1 > ly0 {
                        dirty_rects
                            .entry(coord)
                            .and_modify(|r| {
                                r[0] = r[0].min(lx0);
                                r[1] = r[1].min(ly0);
                                r[2] = r[2].max(lx1);
                                r[3] = r[3].max(ly1);
                            })
                            .or_insert([lx0, ly0, lx1, ly1]);
                    }
                }
            }
        }
        match mix_op.kind {
            RecordedMixKind::Blur => {
                let eff_strength = if mix_op.pressure_strength {
                    let base_strength = (f32::from(mix_op.strength_u8) / 255.0).clamp(0.0, 1.0);
                    dab.opacity.clamp(0.0, 1.0).min(base_strength)
                } else {
                    (f32::from(mix_op.strength_u8) / 255.0).clamp(0.1, 1.0)
                };
                apply_blur_dab(
                    tiles,
                    dab.x,
                    dab.y,
                    dab.radius,
                    eff_strength,
                    f32::from(mix_op.hardness_u8) / 255.0,
                    lock_alpha,
                    selection,
                );
            }
            RecordedMixKind::Smudge | RecordedMixKind::Watercolor => {
                let mut mix_dab = *dab;
                let is_pure_smudge =
                    mix_op.kind == RecordedMixKind::Smudge || mix_op.color_amount_u8 == 0;
                let strength_floor = if stamp_v2 || mix_op.pressure_strength {
                    0.01
                } else {
                    0.15
                };
                let cfg_strength =
                    (f32::from(mix_op.strength_u8) / 255.0).clamp(strength_floor, 1.0);
                if is_pure_smudge && !mix_op.pressure_strength {
                    // Preserve constant pre-M12-04 strength for legacy pure-smudge recordings.
                    mix_dab.opacity = cfg_strength;
                }
                if use_linear_pigment && !color_is_linear {
                    mix_dab.color[0] = srgb_to_linear_f32(dab.color[0]);
                    mix_dab.color[1] = srgb_to_linear_f32(dab.color[1]);
                    mix_dab.color[2] = srgb_to_linear_f32(dab.color[2]);
                } else if !use_linear_pigment && color_is_linear {
                    mix_dab.color[0] = linear_to_srgb_f32(dab.color[0]);
                    mix_dab.color[1] = linear_to_srgb_f32(dab.color[1]);
                    mix_dab.color[2] = linear_to_srgb_f32(dab.color[2]);
                }
                let cfg = SmudgeConfig {
                    persistence: f32::from(mix_op.persistence_u8) / 255.0,
                    hardness: if mix_op.kind == RecordedMixKind::Smudge {
                        (f32::from(mix_op.hardness_u8) / 255.0).min(0.65)
                    } else {
                        f32::from(mix_op.hardness_u8) / 255.0
                    },
                    strength: cfg_strength,
                    // The record is authoritative even when a built-in preset gains new defaults.
                    pressure_color_load: f32::from(mix_op.pressure_color_load_u8) / 255.0,
                    pressure_blending: f32::from(mix_op.pressure_blending_u8) / 255.0,
                    pressure_dilution: f32::from(mix_op.pressure_dilution_u8) / 255.0,
                    blending: f32::from(mix_op.blending_u8) / 255.0,
                    dilution: f32::from(mix_op.dilution_u8) / 255.0,
                    keep_opacity: mix_op.keep_opacity,
                    pigment_mix: dab.pigment_mix,
                    color_mix_space: dab.color_mix_space,
                    pigment_luminance_preserve: dab.pigment_luminance_preserve,
                    paint_load: if mix_op.kind == RecordedMixKind::Smudge
                        || mix_op.color_amount_u8 == 0
                    {
                        [0.0, 0.0, 0.0, 0.0]
                    } else {
                        let color_amount = f32::from(mix_op.color_amount_u8) / 255.0;
                        [
                            mix_dab.color[0],
                            mix_dab.color[1],
                            mix_dab.color[2],
                            mix_dab.color[3].clamp(0.15, 1.0) * color_amount,
                        ]
                    },
                };
                apply_mixing_dab_with_dual_tip_and_version(
                    tiles,
                    None,
                    mix_state,
                    &cfg,
                    &mix_dab,
                    lock_alpha,
                    selection,
                    custom_texture,
                    primary_tip,
                    dual_tip,
                    stamp_v2,
                );
            }
        }
        for (coord, prev) in saved_excluded {
            tiles.insert(coord, prev);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn stamp_media_dab(
        &mut self,
        layer_id: u64,
        layer_meta: Option<&RecordedLayerMeta>,
        dab: &BrushDab,
        params: &MediaPhysicsParams,
        erase: bool,
        preloaded_linear_color: Option<&HashMap<TileCoord, TileBuffer>>,
        primary_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
        custom_texture: Option<&CustomBrushTexture>,
        selection: Option<&SelectionMask>,
        excluded_tiles: &[[i32; 2]],
        stamp_v2: bool,
    ) {
        let lock_alpha = layer_meta.is_some_and(|m| m.lock_alpha);
        let w = self.width;
        let h = self.height;
        let Some(layer) = self.layers.get_mut(&layer_id) else {
            return;
        };
        let ReplayLayer {
            rgba, media_tiles, ..
        } = layer;
        let saved_excluded = if excluded_tiles.is_empty() {
            Vec::new()
        } else {
            excluded_tiles
                .iter()
                .map(|&[tx, ty]| {
                    let coord = TileCoord { x: tx, y: ty };
                    (coord, media_tiles.get(&coord).cloned())
                })
                .collect()
        };
        let mut touched = HashSet::new();
        let base_media = |_coord: TileCoord| -> Option<TileBuffer> { None };
        let base_color = |coord: TileCoord| -> Option<TileBuffer> {
            if lock_alpha {
                preloaded_linear_color
                    .and_then(|m| m.get(&coord).cloned())
                    .or_else(|| extract_rgba_tile(rgba, w, h, coord, true))
            } else {
                None
            }
        };
        saier_brush::stamp_media_dab_with_tips_alpha_lock_and_version(
            media_tiles,
            &base_media,
            dab,
            params,
            erase,
            lock_alpha,
            None,
            Some(&base_color),
            primary_tip,
            dual_tip,
            custom_texture,
            selection,
            &mut touched,
            stamp_v2,
        );
        for (coord, prev) in saved_excluded {
            match prev {
                Some(buf) => {
                    media_tiles.insert(coord, buf);
                }
                None => {
                    media_tiles.remove(&coord);
                }
            }
        }
        if erase {
            for coord in touched {
                if media_tiles.get(&coord).is_some_and(TileBuffer::is_empty) {
                    media_tiles.remove(&coord);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn diffuse_watercolor_roi(
        &mut self,
        layer_id: u64,
        layer_meta: Option<&RecordedLayerMeta>,
        roi: RectU32,
        params: &MediaPhysicsParams,
        selection: Option<&SelectionMask>,
        excluded_tiles: &[[i32; 2]],
        custom_texture: Option<&CustomBrushTexture>,
    ) {
        let mut color_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
        self.diffuse_watercolor_roi_with_tiles(
            layer_id,
            layer_meta,
            roi,
            params,
            selection,
            excluded_tiles,
            custom_texture,
            &mut color_tiles,
            HashMap::new(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn diffuse_watercolor_roi_with_tiles(
        &mut self,
        layer_id: u64,
        layer_meta: Option<&RecordedLayerMeta>,
        roi: RectU32,
        params: &MediaPhysicsParams,
        selection: Option<&SelectionMask>,
        excluded_tiles: &[[i32; 2]],
        custom_texture: Option<&CustomBrushTexture>,
        color_tiles: &mut HashMap<TileCoord, TileBuffer>,
        mut remaining_dirty: HashMap<TileCoord, [u32; 4]>,
    ) {
        let w = self.width;
        let h = self.height;
        if w == 0 || h == 0 || roi.width == 0 || roi.height == 0 {
            return;
        }
        let lock_alpha = layer_meta.is_some_and(|m| m.lock_alpha);
        let Some(layer) = self.layers.get_mut(&layer_id) else {
            return;
        };
        let ReplayLayer {
            rgba, media_tiles, ..
        } = layer;
        let saved_excluded_media = if excluded_tiles.is_empty() {
            Vec::new()
        } else {
            excluded_tiles
                .iter()
                .map(|&[tx, ty]| {
                    let coord = TileCoord { x: tx, y: ty };
                    (coord, media_tiles.get(&coord).cloned())
                })
                .collect()
        };
        let mut touched_color = HashSet::new();
        let mut touched_media = HashSet::new();
        // Replay layer buffers store sRGB-encoded RGBA; always decode to linear premultiplied
        // before running watercolor diffusion and encode back to sRGB on writeback.
        let base_color =
            |coord: TileCoord| -> Option<TileBuffer> { extract_rgba_tile(rgba, w, h, coord, true) };
        let base_media = |_coord: TileCoord| -> Option<TileBuffer> { None };
        diffuse_watercolor_tiles(
            color_tiles,
            media_tiles,
            &base_color,
            &base_media,
            roi,
            (w, h),
            params,
            custom_texture,
            lock_alpha,
            selection,
            &mut touched_color,
            &mut touched_media,
        );
        for (coord, prev) in saved_excluded_media {
            match prev {
                Some(buf) => {
                    media_tiles.insert(coord, buf);
                }
                None => {
                    media_tiles.remove(&coord);
                }
            }
        }
        for coord in touched_color {
            remaining_dirty.remove(&coord);
            if excluded_tiles.contains(&[coord.x, coord.y]) {
                continue;
            }
            if let Some(buf) = color_tiles.get(&coord) {
                writeback_rgba_tile(rgba, w, h, coord, buf, true);
            }
        }
        for (coord, rect) in remaining_dirty {
            if excluded_tiles.contains(&[coord.x, coord.y]) {
                continue;
            }
            if let Some(buf) = color_tiles.get(&coord) {
                writeback_rgba_tile_rect(rgba, w, h, coord, buf, rect, true);
            }
        }
    }

    fn clear_layer(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        layer_meta: Option<&RecordedLayerMeta>,
        excluded_tiles: &[[i32; 2]],
    ) {
        let w = self.width;
        let h = self.height;
        let layer = self.ensure_layer_mut(layer_id, layer_z, layer_meta);
        if excluded_tiles.is_empty() {
            layer.rgba.fill(0);
            layer.media_tiles.clear();
        } else {
            for y in 0..h {
                for x in 0..w {
                    if pixel_in_excluded_tiles(x, y, excluded_tiles) {
                        continue;
                    }
                    let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
                    layer.rgba[idx..idx + 4].fill(0);
                }
            }
            layer
                .media_tiles
                .retain(|coord, _| excluded_tiles.contains(&[coord.x, coord.y]));
        }
    }

    fn prepare_flood_fill(
        &self,
        layer_id: u64,
        fill: &RecordedFillOp,
        excluded_tiles: &[[i32; 2]],
    ) -> Option<FillSpreadField> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        if let (Some([bx, by, bw, bh]), Some(alpha_rle)) =
            (fill.mask_bounds, fill.mask_alpha_rle.as_deref())
        {
            if bw > 0 && bh > 0 && bx < self.width && by < self.height {
                let cw = bw.min(self.width - bx);
                let ch = bh.min(self.height - by);
                let bw_us = bw as usize;
                let cw_us = cw as usize;
                let ch_us = ch as usize;
                let total = bw_us.saturating_mul(bh as usize);
                let max_area = if fill.instant { 80_000_000 } else { 64_000_000 };
                if total > 0 && total <= max_area {
                    let raw_cov = decode_fill_alpha_rle(alpha_rle, total);
                    let mut coverage = vec![0u8; cw_us * ch_us];
                    let mut filled = vec![false; cw_us * ch_us];
                    for ly in 0..ch_us {
                        let doc_y = by + ly as u32;
                        for lx in 0..cw_us {
                            let doc_x = bx + lx as u32;
                            if !excluded_tiles.is_empty()
                                && pixel_in_excluded_tiles(doc_x, doc_y, excluded_tiles)
                            {
                                continue;
                            }
                            let a = raw_cov[ly * bw_us + lx];
                            if a > 0 {
                                coverage[ly * cw_us + lx] = a;
                                filled[ly * cw_us + lx] = true;
                            }
                        }
                    }
                    if !filled.iter().any(|&v| v) {
                        return None;
                    }
                    if fill.instant {
                        return Some(FillSpreadField {
                            bounds: RectU32::new(bx, by, cw, ch),
                            distances: filled
                                .into_iter()
                                .map(|visible| if visible { 0 } else { u16::MAX })
                                .collect(),
                            max_dist: 0,
                            coverage: Some(coverage),
                        });
                    }
                    let mut local_seeds: Vec<(usize, usize)> = fill
                        .seeds
                        .iter()
                        .filter(|&&[sx, sy]| sx >= bx && sx < bx + cw && sy >= by && sy < by + ch)
                        .map(|&[sx, sy]| ((sx - bx) as usize, (sy - by) as usize))
                        .collect();
                    if local_seeds.is_empty() {
                        if let Some((first_idx, _)) = filled.iter().enumerate().find(|(_, v)| **v) {
                            local_seeds.push((first_idx % cw_us, first_idx / cw_us));
                        }
                    }
                    let mut field = compute_fill_spread_field(
                        &filled,
                        RectU32::new(bx, by, cw, ch),
                        &local_seeds,
                    )?;
                    let sx = (field.bounds.x - bx) as usize;
                    let sy = (field.bounds.y - by) as usize;
                    let sw = field.bounds.width as usize;
                    let sh = field.bounds.height as usize;
                    let mut sub_cov = vec![0u8; sw * sh];
                    for ly in 0..sh {
                        let src_off = (sy + ly) * cw_us + sx;
                        let dst_off = ly * sw;
                        sub_cov[dst_off..dst_off + sw]
                            .copy_from_slice(&coverage[src_off..src_off + sw]);
                    }
                    field.coverage = Some(sub_cov);
                    return Some(field);
                }
            }
        }
        if let (Some([bx, by, bw, bh]), Some(rle)) = (fill.mask_bounds, fill.mask_rle.as_deref()) {
            if bw > 0 && bh > 0 && bx < self.width && by < self.height {
                let cw = bw.min(self.width - bx);
                let ch = bh.min(self.height - by);
                let bw_us = bw as usize;
                let cw_us = cw as usize;
                let ch_us = ch as usize;
                let total = bw_us.saturating_mul(bh as usize);
                let mut filled = vec![false; cw_us * ch_us];
                let mut pos = 0usize;
                let mut val = false;
                for &count in rle {
                    let take = (count as usize).min(total.saturating_sub(pos));
                    if val && take > 0 {
                        for offset in 0..take {
                            let idx = pos + offset;
                            let lx = idx % bw_us;
                            let ly = idx / bw_us;
                            if lx < cw_us && ly < ch_us {
                                filled[ly * cw_us + lx] = true;
                            }
                        }
                    }
                    pos += take;
                    val = !val;
                    if pos >= total {
                        break;
                    }
                }
                if !excluded_tiles.is_empty() {
                    for ly in 0..ch_us {
                        let doc_y = by + ly as u32;
                        for lx in 0..cw_us {
                            let doc_x = bx + lx as u32;
                            if pixel_in_excluded_tiles(doc_x, doc_y, excluded_tiles) {
                                filled[ly * cw_us + lx] = false;
                            }
                        }
                    }
                }
                if !filled.iter().any(|&v| v) {
                    return None;
                }
                let mut local_seeds: Vec<(usize, usize)> = fill
                    .seeds
                    .iter()
                    .filter(|&&[sx, sy]| sx >= bx && sx < bx + cw && sy >= by && sy < by + ch)
                    .map(|&[sx, sy]| ((sx - bx) as usize, (sy - by) as usize))
                    .collect();
                if local_seeds.is_empty() {
                    if let Some((first_idx, _)) = filled.iter().enumerate().find(|(_, v)| **v) {
                        local_seeds.push((first_idx % cw_us, first_idx / cw_us));
                    }
                }
                return compute_fill_spread_field(
                    &filled,
                    RectU32::new(bx, by, cw, ch),
                    &local_seeds,
                );
            }
        }
        if fill.seeds.is_empty() {
            return None;
        }
        let (rx0, ry0, roi_w, roi_h) = match fill.clip_roi {
            Some([rx, ry, rw, rh]) => {
                let x0 = rx.min(self.width);
                let y0 = ry.min(self.height);
                let x1 = rx.saturating_add(rw).min(self.width);
                let y1 = ry.saturating_add(rh).min(self.height);
                if x0 >= x1 || y0 >= y1 {
                    return None;
                }
                (x0, y0, x1 - x0, y1 - y0)
            }
            None => (0, 0, self.width, self.height),
        };
        let canvas_w = self.width as usize;
        let w = roi_w as usize;
        let h = roi_h as usize;
        let len = w * h;

        let ref_ids: Vec<u64> = if fill.reference_layers.is_empty() {
            vec![layer_id]
        } else {
            fill.reference_layers.clone()
        };
        let mut ref_rgba = vec![[0u8; 4]; len];
        let mut ordered_refs: Vec<(&u64, &ReplayLayer)> = ref_ids
            .iter()
            .filter_map(|id| self.layers.get(id).map(|l| (id, l)))
            .collect();
        ordered_refs.sort_by_key(|(&id, l)| (l.z, id));
        for (_, layer) in ordered_refs {
            for ly in 0..h {
                let src_row = ((ry0 as usize + ly) * canvas_w + (rx0 as usize)) * 4;
                let dst_row = ly * w;
                for lx in 0..w {
                    let sidx = src_row + lx * 4;
                    let src = &layer.rgba[sidx..sidx + 4];
                    if src[3] == 0 {
                        continue;
                    }
                    let dst = &mut ref_rgba[dst_row + lx];
                    let sa = f32::from(src[3]) / 255.0;
                    let da = f32::from(dst[3]) / 255.0;
                    let out_a = sa + da * (1.0 - sa);
                    if out_a > 1e-4 {
                        dst[0] = ((f32::from(src[0]) * sa + f32::from(dst[0]) * da * (1.0 - sa))
                            / out_a)
                            .clamp(0.0, 255.0) as u8;
                        dst[1] = ((f32::from(src[1]) * sa + f32::from(dst[1]) * da * (1.0 - sa))
                            / out_a)
                            .clamp(0.0, 255.0) as u8;
                        dst[2] = ((f32::from(src[2]) * sa + f32::from(dst[2]) * da * (1.0 - sa))
                            / out_a)
                            .clamp(0.0, 255.0) as u8;
                        dst[3] = (out_a * 255.0).round() as u8;
                    }
                }
            }
        }

        let mut local_seeds = Vec::new();
        for &[sx, sy] in &fill.seeds {
            if sx >= rx0 && sx < rx0 + roi_w && sy >= ry0 && sy < ry0 + roi_h {
                local_seeds.push(((sx - rx0) as usize, (sy - ry0) as usize));
            }
        }
        if local_seeds.is_empty() {
            return None;
        }

        let has_external_reference =
            !fill.reference_layers.is_empty() && !fill.reference_layers.contains(&layer_id);
        let mut mask_res = compute_flood_fill_mask_rgba(
            &ref_rgba,
            w,
            h,
            &local_seeds,
            fill.tolerance_u8,
            u32::from(fill.close_gap_px),
            fill.effective_expand_px(),
            has_external_reference,
        );
        if !excluded_tiles.is_empty() {
            for ly in 0..h {
                let doc_y = ry0 + ly as u32;
                for lx in 0..w {
                    let doc_x = rx0 + lx as u32;
                    if pixel_in_excluded_tiles(doc_x, doc_y, excluded_tiles) {
                        mask_res.filled[ly * w + lx] = false;
                    }
                }
            }
            if !mask_res.filled.iter().any(|&v| v) {
                return None;
            }
        }

        compute_fill_spread_field(
            &mask_res.filled,
            RectU32::new(rx0, ry0, roi_w, roi_h),
            &mask_res.active_seeds,
        )
    }

    fn snapshot_layer_rect(
        &mut self,
        layer_id: u64,
        layer_z: Option<i32>,
        layer_meta: Option<&RecordedLayerMeta>,
        bounds: RectU32,
    ) -> Vec<u8> {
        let w = self.width as usize;
        let layer = self.ensure_layer_mut(layer_id, layer_z, layer_meta);
        let mut out = Vec::with_capacity((bounds.width as usize) * (bounds.height as usize) * 4);
        let row_bytes = (bounds.width as usize) * 4;
        for dy in 0..bounds.height {
            let src_start = (((bounds.y + dy) as usize) * w + (bounds.x as usize)) * 4;
            out.extend_from_slice(&layer.rgba[src_start..src_start + row_bytes]);
        }
        out
    }

    fn apply_flood_fill_progress(
        &mut self,
        stroke: &RecordedStroke,
        spread: &FillSpreadField,
        base_rect_rgba: &[u8],
        progress_01: f32,
    ) {
        let color_srgb = stroke.color_srgb;
        let layer_meta = stroke.layer_meta.as_ref();
        let instant = stroke.fill.as_ref().is_some_and(|fill| fill.instant);
        if color_srgb[3] == 0 {
            return;
        }
        let canvas_w = self.width as usize;
        let bw = spread.bounds.width as usize;
        let bh = spread.bounds.height as usize;
        let lock_alpha = layer_meta.is_some_and(|m| m.lock_alpha);
        let layer = self.ensure_layer_mut(stroke.layer_id, stroke.layer_z, layer_meta);

        let sr = f32::from(color_srgb[0]);
        let sg = f32::from(color_srgb[1]);
        let sb = f32::from(color_srgb[2]);
        let base_sa = f32::from(color_srgb[3]) / 255.0;
        let feather = (f32::from(spread.max_dist) * 0.14).clamp(4.0, 26.0);
        let animate_crest = progress_01 < 0.999;

        for dy in 0..bh {
            let doc_y = spread.bounds.y as usize + dy;
            for dx in 0..bw {
                let bidx = dy * bw + dx;
                let dist = spread.distances[bidx];
                if dist == u16::MAX {
                    continue;
                }
                let src_base = bidx * 4;
                let dst_base = (doc_y * canvas_w + spread.bounds.x as usize + dx) * 4;
                let k = eval_fill_spread_alpha(dist, spread.max_dist, progress_01, feather);
                let cov_alpha = spread
                    .coverage
                    .as_deref()
                    .map_or(1.0, |c| f32::from(c[bidx]) / 255.0);
                let sa = base_sa * k * cov_alpha;
                if sa <= 1e-6 {
                    layer.rgba[dst_base..dst_base + 4]
                        .copy_from_slice(&base_rect_rgba[src_base..src_base + 4]);
                    continue;
                }

                let da = f32::from(base_rect_rgba[src_base + 3]) / 255.0;
                if lock_alpha && da <= 1e-4 {
                    continue;
                }
                if stroke.erase {
                    if !lock_alpha {
                        let alpha = (da * (1.0 - sa) * 255.0).round() as u8;
                        let pixel = &mut layer.rgba[dst_base..dst_base + 4];
                        pixel.copy_from_slice(&base_rect_rgba[src_base..src_base + 4]);
                        pixel[3] = alpha;
                        if alpha == 0 {
                            pixel.fill(0);
                        }
                    }
                    continue;
                }
                let inv = 1.0 - sa;
                let out_a = if lock_alpha { da } else { sa + da * inv };
                if instant && out_a > 1e-4 {
                    let (src_weight, dst_weight) = if lock_alpha {
                        (sa, inv)
                    } else {
                        (sa / out_a, da * inv / out_a)
                    };
                    for channel in 0..3 {
                        let src = srgb_u8_to_linear(color_srgb[channel]);
                        let dst = srgb_u8_to_linear(base_rect_rgba[src_base + channel]);
                        layer.rgba[dst_base + channel] =
                            linear_to_srgb_u8(src * src_weight + dst * dst_weight);
                    }
                    layer.rgba[dst_base + 3] = (out_a * 255.0).round() as u8;
                    continue;
                }
                if out_a > 1e-4 {
                    let crest = if animate_crest && k > 0.08 && k < 0.88 {
                        (1.0 - (2.0 * k - 1.0).abs()) * 22.0
                    } else {
                        0.0
                    };
                    if lock_alpha {
                        layer.rgba[dst_base] = ((sr + crest).min(255.0) * sa
                            + f32::from(base_rect_rgba[src_base]) * inv)
                            .clamp(0.0, 255.0) as u8;
                        layer.rgba[dst_base + 1] = ((sg + crest).min(255.0) * sa
                            + f32::from(base_rect_rgba[src_base + 1]) * inv)
                            .clamp(0.0, 255.0)
                            as u8;
                        layer.rgba[dst_base + 2] = ((sb + crest).min(255.0) * sa
                            + f32::from(base_rect_rgba[src_base + 2]) * inv)
                            .clamp(0.0, 255.0)
                            as u8;
                        layer.rgba[dst_base + 3] = base_rect_rgba[src_base + 3];
                    } else {
                        layer.rgba[dst_base] = ((((sr + crest).min(255.0) * sa
                            + f32::from(base_rect_rgba[src_base]) * da * inv)
                            / out_a)
                            .clamp(0.0, 255.0))
                            as u8;
                        layer.rgba[dst_base + 1] = ((((sg + crest).min(255.0) * sa
                            + f32::from(base_rect_rgba[src_base + 1]) * da * inv)
                            / out_a)
                            .clamp(0.0, 255.0))
                            as u8;
                        layer.rgba[dst_base + 2] = ((((sb + crest).min(255.0) * sa
                            + f32::from(base_rect_rgba[src_base + 2]) * da * inv)
                            / out_a)
                            .clamp(0.0, 255.0))
                            as u8;
                        layer.rgba[dst_base + 3] = (out_a * 255.0).round() as u8;
                    }
                }
            }
        }
    }

    fn composite_over_paper(&self, paper_rgba: [u8; 4]) -> Vec<u8> {
        let pixel_count = (self.width as usize) * (self.height as usize);
        let mut out = vec![0u8; pixel_count * 4];
        for px in out.as_chunks_mut::<4>().0 {
            px[0] = paper_rgba[0];
            px[1] = paper_rgba[1];
            px[2] = paper_rgba[2];
            px[3] = 255;
        }

        let mut ordered: Vec<(u64, &ReplayLayer)> =
            self.layers.iter().map(|(&id, l)| (id, l)).collect();
        ordered.sort_by_key(|(id, l)| (l.z, *id));

        let mut explicit_clip_cache: BTreeMap<u64, Option<Vec<f32>>> = BTreeMap::new();
        let mut target = ReplayCompositeTarget::RootSrgb(&mut out);
        composite_replay_slice(
            &mut target,
            &ordered,
            0,
            &self.layers,
            &mut explicit_clip_cache,
            self.width,
            self.height,
            self.impasto_lighting,
        );
        out
    }
}

fn extract_rgba_tile(
    rgba: &[u8],
    w: u32,
    h: u32,
    coord: TileCoord,
    use_linear_pigment: bool,
) -> Option<TileBuffer> {
    let (ox, oy) = coord.pixel_origin();
    let ly0 = (-oy).clamp(0, TILE_SIZE as i32) as u32;
    let ly1 = (h as i32 - oy).clamp(0, TILE_SIZE as i32) as u32;
    let lx0 = (-ox).clamp(0, TILE_SIZE as i32) as u32;
    let lx1 = (w as i32 - ox).clamp(0, TILE_SIZE as i32) as u32;
    if lx0 >= lx1 || ly0 >= ly1 {
        return None;
    }
    let mut buf = TileBuffer::new_empty();
    let mut any = false;
    let w_us = w as usize;
    for ly in ly0..ly1 {
        let py = (oy + ly as i32) as usize;
        let row_off = py * w_us;
        for lx in lx0..lx1 {
            let px = (ox + lx as i32) as usize;
            let idx = (row_off + px) * 4;
            let a_u8 = rgba[idx + 3];
            if a_u8 == 0 {
                continue;
            }
            let a = f32::from(a_u8) / 255.0;
            if a > 1e-4 {
                let [r, g, b] = if use_linear_pigment {
                    [
                        srgb_u8_to_linear(rgba[idx]),
                        srgb_u8_to_linear(rgba[idx + 1]),
                        srgb_u8_to_linear(rgba[idx + 2]),
                    ]
                } else {
                    [
                        f32::from(rgba[idx]) / 255.0,
                        f32::from(rgba[idx + 1]) / 255.0,
                        f32::from(rgba[idx + 2]) / 255.0,
                    ]
                };
                buf.set_pixel(
                    lx,
                    ly,
                    [
                        f32_to_u16(r * a),
                        f32_to_u16(g * a),
                        f32_to_u16(b * a),
                        f32_to_u16(a),
                    ],
                );
                any = true;
            }
        }
    }
    any.then_some(buf)
}

fn writeback_rgba_tile_rect(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    coord: TileCoord,
    buf: &TileBuffer,
    rect: [u32; 4],
    use_linear_pigment: bool,
) {
    let (ox, oy) = coord.pixel_origin();
    let ly0 = rect[1].max((-oy).clamp(0, TILE_SIZE as i32) as u32);
    let ly1 = rect[3].min((h as i32 - oy).clamp(0, TILE_SIZE as i32) as u32);
    let lx0 = rect[0].max((-ox).clamp(0, TILE_SIZE as i32) as u32);
    let lx1 = rect[2].min((w as i32 - ox).clamp(0, TILE_SIZE as i32) as u32);
    if lx0 >= lx1 || ly0 >= ly1 {
        return;
    }
    let w_us = w as usize;
    for ly in ly0..ly1 {
        let py = (oy + ly as i32) as usize;
        let row_off = py * w_us;
        for lx in lx0..lx1 {
            let px = (ox + lx as i32) as usize;
            let raw = buf.get_pixel(lx, ly);
            let idx = (row_off + px) * 4;
            let a = u16_to_f32(raw[3]);
            if a <= 1e-4 {
                rgba[idx..idx + 4].fill(0);
            } else {
                let r = u16_to_f32(raw[0]) / a;
                let g = u16_to_f32(raw[1]) / a;
                let b = u16_to_f32(raw[2]) / a;
                if use_linear_pigment {
                    rgba[idx] = linear_to_srgb_u8(r.clamp(0.0, 1.0));
                    rgba[idx + 1] = linear_to_srgb_u8(g.clamp(0.0, 1.0));
                    rgba[idx + 2] = linear_to_srgb_u8(b.clamp(0.0, 1.0));
                } else {
                    rgba[idx] = (r * 255.0).round().clamp(0.0, 255.0) as u8;
                    rgba[idx + 1] = (g * 255.0).round().clamp(0.0, 255.0) as u8;
                    rgba[idx + 2] = (b * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                rgba[idx + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn writeback_rgba_tile(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    coord: TileCoord,
    buf: &TileBuffer,
    use_linear_pigment: bool,
) {
    writeback_rgba_tile_rect(
        rgba,
        w,
        h,
        coord,
        buf,
        [0, 0, TILE_SIZE, TILE_SIZE],
        use_linear_pigment,
    );
}

fn sample_replay_layer_media(
    layer: &ReplayLayer,
    w: usize,
    h: usize,
) -> Option<(Vec<f32>, Vec<f32>)> {
    if layer.media_tiles.is_empty() || w == 0 || h == 0 {
        return None;
    }
    let len = w * h;
    let mut height_map = vec![0.0_f32; len];
    let mut gloss_map = vec![0.0_f32; len];
    let mut any_height = false;
    for (coord, tile) in &layer.media_tiles {
        let (ox, oy) = coord.pixel_origin();
        let src_pixels = tile.as_pixels();
        for ly in 0..TILE_SIZE {
            let py = oy + ly as i32;
            if py < 0 || py >= h as i32 {
                continue;
            }
            let row_off = (py as usize) * w;
            let src_row = (ly as usize) * (TILE_SIZE as usize);
            for lx in 0..TILE_SIZE {
                let px = ox + lx as i32;
                if px < 0 || px >= w as i32 {
                    continue;
                }
                let mpx = src_pixels[src_row + lx as usize];
                if mpx[MEDIA_CH_HEIGHT] > 0 {
                    any_height = true;
                    let idx = row_off + (px as usize);
                    height_map[idx] = u16_to_f32(mpx[MEDIA_CH_HEIGHT]);
                    gloss_map[idx] = u16_to_f32(mpx[MEDIA_CH_GLOSS]);
                }
            }
        }
    }
    any_height.then_some((height_map, gloss_map))
}

enum ReplayCompositeTarget<'a> {
    RootSrgb(&'a mut [u8]),
    GroupLinear(&'a mut [[f32; 4]]),
}

impl ReplayCompositeTarget<'_> {
    fn blend_premul_group(
        &mut self,
        px_idx: usize,
        src_lin: [f32; 4],
        scale: f32,
        blend_mode: BlendMode,
    ) {
        let src_a = src_lin[3].clamp(0.0, 1.0);
        let sa = (src_a * scale).clamp(0.0, 1.0);
        if src_a <= 1e-6 || sa <= 1e-6 {
            return;
        }
        let scaled_lin = [
            src_lin[0] * scale,
            src_lin[1] * scale,
            src_lin[2] * scale,
            sa,
        ];
        match self {
            Self::RootSrgb(out) => {
                let dst = &mut out[px_idx * 4..px_idx * 4 + 4];
                if matches!(blend_mode, BlendMode::Normal | BlendMode::PassThrough) {
                    let src_rgb = [
                        linear_to_srgb_u8((src_lin[0] / src_a).clamp(0.0, 1.0)),
                        linear_to_srgb_u8((src_lin[1] / src_a).clamp(0.0, 1.0)),
                        linear_to_srgb_u8((src_lin[2] / src_a).clamp(0.0, 1.0)),
                    ];
                    blend_srgb_lerp(dst, src_rgb, sa);
                } else {
                    blend_premul_onto_root(dst, scaled_lin, blend_mode);
                }
            }
            Self::GroupLinear(buf) => {
                buf[px_idx] = blend_premul_pixel(buf[px_idx], scaled_lin, blend_mode);
            }
        }
    }

    fn blend_srgb_leaf(
        &mut self,
        px_idx: usize,
        src: &[u8],
        sa: f32,
        blend_mode: BlendMode,
        linear_over_paper: bool,
    ) {
        match self {
            Self::RootSrgb(out) => {
                let dst = &mut out[px_idx * 4..px_idx * 4 + 4];
                if (!linear_over_paper || sa >= 1.0)
                    && matches!(blend_mode, BlendMode::Normal | BlendMode::PassThrough)
                {
                    blend_srgb_lerp(dst, [src[0], src[1], src[2]], sa);
                } else {
                    let src_lin = [
                        srgb_u8_to_linear(src[0]) * sa,
                        srgb_u8_to_linear(src[1]) * sa,
                        srgb_u8_to_linear(src[2]) * sa,
                        sa,
                    ];
                    blend_premul_onto_root(dst, src_lin, blend_mode);
                }
            }
            Self::GroupLinear(buf) => {
                let src_lin = [
                    srgb_u8_to_linear(src[0]) * sa,
                    srgb_u8_to_linear(src[1]) * sa,
                    srgb_u8_to_linear(src[2]) * sa,
                    sa,
                ];
                buf[px_idx] = blend_premul_pixel(buf[px_idx], src_lin, blend_mode);
            }
        }
    }
}

fn blend_srgb_lerp(dst: &mut [u8], src_rgb: [u8; 3], sa: f32) {
    let inv = 1.0 - sa;
    dst[0] = (f32::from(src_rgb[0]) * sa + f32::from(dst[0]) * inv)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[1] = (f32::from(src_rgb[1]) * sa + f32::from(dst[1]) * inv)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[2] = (f32::from(src_rgb[2]) * sa + f32::from(dst[2]) * inv)
        .round()
        .clamp(0.0, 255.0) as u8;
}

fn blend_premul_onto_root(dst: &mut [u8], src_lin: [f32; 4], blend_mode: BlendMode) {
    let dst_lin = [
        srgb_u8_to_linear(dst[0]),
        srgb_u8_to_linear(dst[1]),
        srgb_u8_to_linear(dst[2]),
        1.0,
    ];
    let out_lin = blend_premul_pixel(dst_lin, src_lin, blend_mode);
    dst[0] = linear_to_srgb_u8(out_lin[0].clamp(0.0, 1.0));
    dst[1] = linear_to_srgb_u8(out_lin[1].clamp(0.0, 1.0));
    dst[2] = linear_to_srgb_u8(out_lin[2].clamp(0.0, 1.0));
}

fn replay_thread_count(work_units: usize) -> usize {
    if work_units < 4 {
        return 1;
    }
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8)
        .min(work_units)
}

#[inline]
fn blend_premul_group_root(dst: &mut [u8], src_lin: [f32; 4], scale: f32, blend_mode: BlendMode) {
    let src_a = src_lin[3].clamp(0.0, 1.0);
    let sa = (src_a * scale).clamp(0.0, 1.0);
    if src_a <= 1e-6 || sa <= 1e-6 {
        return;
    }
    if matches!(blend_mode, BlendMode::Normal | BlendMode::PassThrough) {
        let src_rgb = [
            linear_to_srgb_u8((src_lin[0] / src_a).clamp(0.0, 1.0)),
            linear_to_srgb_u8((src_lin[1] / src_a).clamp(0.0, 1.0)),
            linear_to_srgb_u8((src_lin[2] / src_a).clamp(0.0, 1.0)),
        ];
        blend_srgb_lerp(dst, src_rgb, sa);
    } else {
        let scaled_lin = [
            src_lin[0] * scale,
            src_lin[1] * scale,
            src_lin[2] * scale,
            sa,
        ];
        blend_premul_onto_root(dst, scaled_lin, blend_mode);
    }
}

#[inline]
fn blend_srgb_leaf_root(
    dst: &mut [u8],
    src: &[u8],
    sa: f32,
    blend_mode: BlendMode,
    linear_over_paper: bool,
) {
    if (!linear_over_paper || sa >= 1.0)
        && matches!(blend_mode, BlendMode::Normal | BlendMode::PassThrough)
    {
        blend_srgb_lerp(dst, [src[0], src[1], src[2]], sa);
    } else {
        let src_lin = [
            srgb_u8_to_linear(src[0]) * sa,
            srgb_u8_to_linear(src[1]) * sa,
            srgb_u8_to_linear(src[2]) * sa,
            sa,
        ];
        blend_premul_onto_root(dst, src_lin, blend_mode);
    }
}

#[allow(clippy::too_many_arguments)]
fn composite_replay_slice(
    dst: &mut ReplayCompositeTarget<'_>,
    slice: &[(u64, &ReplayLayer)],
    depth: usize,
    all_layers: &BTreeMap<u64, ReplayLayer>,
    explicit_clip_cache: &mut BTreeMap<u64, Option<Vec<f32>>>,
    canvas_w: u32,
    canvas_h: u32,
    impasto_lighting: ImpastoLighting,
) {
    let pixel_count = (canvas_w as usize) * (canvas_h as usize);
    let mut clip_base_alpha: Option<Vec<f32>> = None;
    let mut i = 0usize;
    while i < slice.len() {
        if let Some(grp) = slice[i].1.ancestor_clip_groups.get(depth) {
            let group_id = grp.group_id;
            let mut end = i + 1;
            while end < slice.len()
                && slice[end]
                    .1
                    .ancestor_clip_groups
                    .get(depth)
                    .is_some_and(|g| g.group_id == group_id)
            {
                end += 1;
            }
            let grp_op = (f32::from(grp.opacity_u8) / 255.0).clamp(0.0, 1.0);
            if grp_op > 1e-6 {
                let mask_opt = match resolve_replay_clip_mask(
                    &grp.clip_base,
                    clip_base_alpha.as_deref(),
                    all_layers,
                    explicit_clip_cache,
                    pixel_count,
                ) {
                    ClipMaskEval::Skip => None,
                    ClipMaskEval::Unclipped => Some(None),
                    ClipMaskEval::Owned(buf) => Some(Some(buf)),
                    ClipMaskEval::CachedLayer(id) => {
                        Some(explicit_clip_cache.get(&id).and_then(|o| o.clone()))
                    }
                };
                if let Some(mask) = mask_opt {
                    let mut group_buf = vec![[0.0_f32; 4]; pixel_count];
                    let mut group_target = ReplayCompositeTarget::GroupLinear(&mut group_buf);
                    composite_replay_slice(
                        &mut group_target,
                        &slice[i..end],
                        depth + 1,
                        all_layers,
                        explicit_clip_cache,
                        canvas_w,
                        canvas_h,
                        impasto_lighting,
                    );
                    let mask_ref = mask.as_deref();
                    let threads = if pixel_count >= 65_536 {
                        replay_thread_count(pixel_count / 16_384)
                    } else {
                        1
                    };
                    if threads > 1 {
                        let chunk_px = pixel_count.div_ceil(threads);
                        let blend_mode = grp.blend_mode;
                        match dst {
                            ReplayCompositeTarget::RootSrgb(out) => {
                                std::thread::scope(|s| {
                                    for (ci, out_chunk) in out.chunks_mut(chunk_px * 4).enumerate()
                                    {
                                        let px_start = ci * chunk_px;
                                        let n_px = out_chunk.len() / 4;
                                        let src_chunk = &group_buf[px_start..px_start + n_px];
                                        let m_chunk =
                                            mask_ref.map(|m| &m[px_start..px_start + n_px]);
                                        s.spawn(move || {
                                            for (i, (dst_px, &src_lin)) in out_chunk
                                                .as_chunks_mut::<4>()
                                                .0
                                                .iter_mut()
                                                .zip(src_chunk.iter())
                                                .enumerate()
                                            {
                                                let scale = match m_chunk {
                                                    Some(m) => grp_op * m[i],
                                                    None => grp_op,
                                                };
                                                if scale <= 1e-6 {
                                                    continue;
                                                }
                                                blend_premul_group_root(
                                                    dst_px, src_lin, scale, blend_mode,
                                                );
                                            }
                                        });
                                    }
                                });
                            }
                            ReplayCompositeTarget::GroupLinear(buf) => {
                                std::thread::scope(|s| {
                                    for (ci, dst_chunk) in buf.chunks_mut(chunk_px).enumerate() {
                                        let px_start = ci * chunk_px;
                                        let n_px = dst_chunk.len();
                                        let src_chunk = &group_buf[px_start..px_start + n_px];
                                        let m_chunk =
                                            mask_ref.map(|m| &m[px_start..px_start + n_px]);
                                        s.spawn(move || {
                                            for (i, (dst_px, &src_lin)) in dst_chunk
                                                .iter_mut()
                                                .zip(src_chunk.iter())
                                                .enumerate()
                                            {
                                                let scale = match m_chunk {
                                                    Some(m) => grp_op * m[i],
                                                    None => grp_op,
                                                };
                                                if scale <= 1e-6 {
                                                    continue;
                                                }
                                                let src_a = src_lin[3].clamp(0.0, 1.0);
                                                let sa = (src_a * scale).clamp(0.0, 1.0);
                                                if src_a <= 1e-6 || sa <= 1e-6 {
                                                    continue;
                                                }
                                                *dst_px = blend_premul_pixel(
                                                    *dst_px,
                                                    [
                                                        src_lin[0] * scale,
                                                        src_lin[1] * scale,
                                                        src_lin[2] * scale,
                                                        sa,
                                                    ],
                                                    blend_mode,
                                                );
                                            }
                                        });
                                    }
                                });
                            }
                        }
                    } else {
                        for (px_idx, src_lin) in group_buf.into_iter().enumerate() {
                            let mut scale = grp_op;
                            if let Some(m) = mask_ref {
                                scale *= m[px_idx];
                            }
                            if scale <= 1e-6 {
                                continue;
                            }
                            dst.blend_premul_group(px_idx, src_lin, scale, grp.blend_mode);
                        }
                    }
                }
            }
            i = end;
            continue;
        }

        let (_, layer) = slice[i];
        i += 1;
        let next_is_clipping = slice
            .get(i)
            .is_some_and(|(_, n)| n.ancestor_clip_groups.get(depth).is_none() && n.clipping_mask);
        let opacity = layer.opacity.clamp(0.0, 1.0);
        let effectively_hidden = !layer.visible || opacity <= 1e-6;

        if !layer.clipping_mask {
            clip_base_alpha = if next_is_clipping {
                if effectively_hidden {
                    Some(vec![0.0; pixel_count])
                } else {
                    let mut mask = Vec::with_capacity(pixel_count);
                    for px in layer.rgba.as_chunks::<4>().0 {
                        mask.push((f32::from(px[3]) / 255.0) * opacity);
                    }
                    Some(mask)
                }
            } else {
                None
            };
        }

        if effectively_hidden {
            continue;
        }

        let owned_mask_buf: Option<Vec<f32>>;
        let clip_mask = if layer.clipping_mask {
            match resolve_replay_clip_mask(
                &layer.clip_base,
                clip_base_alpha.as_deref(),
                all_layers,
                explicit_clip_cache,
                pixel_count,
            ) {
                ClipMaskEval::Skip => continue,
                ClipMaskEval::Unclipped => None,
                ClipMaskEval::Owned(buf) => {
                    owned_mask_buf = Some(buf);
                    owned_mask_buf.as_deref()
                }
                ClipMaskEval::CachedLayer(id) => {
                    explicit_clip_cache.get(&id).and_then(|o| o.as_deref())
                }
            }
        } else {
            None
        };

        if impasto_lighting.is_active() && !layer.media_tiles.is_empty() {
            let w = canvas_w as usize;
            let h = canvas_h as usize;
            if let Some((height_map, gloss_map)) = sample_replay_layer_media(layer, w, h) {
                let mut shaded = vec![[0.0_f32; 4]; pixel_count];
                for (px_idx, src) in layer.rgba.as_chunks::<4>().0.iter().enumerate() {
                    let a = f32::from(src[3]) / 255.0;
                    if a > 1e-4 {
                        shaded[px_idx] = [
                            srgb_u8_to_linear(src[0]) * a,
                            srgb_u8_to_linear(src[1]) * a,
                            srgb_u8_to_linear(src[2]) * a,
                            a,
                        ];
                    }
                }
                apply_impasto_relief_to_buffer(
                    &mut shaded,
                    w,
                    h,
                    &height_map,
                    &gloss_map,
                    impasto_lighting,
                );
                for (px_idx, src_lin) in shaded.into_iter().enumerate() {
                    if src_lin[3] <= 1e-6 {
                        continue;
                    }
                    let mut scale = opacity;
                    if let Some(mask) = clip_mask {
                        scale *= mask[px_idx];
                    }
                    if scale <= 1e-6 {
                        continue;
                    }
                    dst.blend_premul_group(px_idx, src_lin, scale, layer.blend_mode);
                }
                continue;
            }
        }

        let threads = if pixel_count >= 65_536 {
            replay_thread_count(pixel_count / 16_384)
        } else {
            1
        };
        if threads > 1 {
            let chunk_px = pixel_count.div_ceil(threads);
            let blend_mode = layer.blend_mode;
            let linear_over_paper = layer.linear_over_paper;
            let src_rgba = &layer.rgba;
            match dst {
                ReplayCompositeTarget::RootSrgb(out) => {
                    std::thread::scope(|s| {
                        for (ci, out_chunk) in out.chunks_mut(chunk_px * 4).enumerate() {
                            let px_start = ci * chunk_px;
                            let n_px = out_chunk.len() / 4;
                            let src_chunk = &src_rgba[px_start * 4..(px_start + n_px) * 4];
                            let m_chunk = clip_mask.map(|m| &m[px_start..px_start + n_px]);
                            s.spawn(move || {
                                for (i, (dst_px, src)) in out_chunk
                                    .as_chunks_mut::<4>()
                                    .0
                                    .iter_mut()
                                    .zip(src_chunk.as_chunks::<4>().0.iter())
                                    .enumerate()
                                {
                                    if src[3] == 0 {
                                        continue;
                                    }
                                    let mut sa = (f32::from(src[3]) / 255.0) * opacity;
                                    if let Some(m) = m_chunk {
                                        sa *= m[i];
                                    }
                                    if sa <= 1e-6 {
                                        continue;
                                    }
                                    blend_srgb_leaf_root(
                                        dst_px,
                                        src,
                                        sa,
                                        blend_mode,
                                        linear_over_paper,
                                    );
                                }
                            });
                        }
                    });
                }
                ReplayCompositeTarget::GroupLinear(buf) => {
                    std::thread::scope(|s| {
                        for (ci, dst_chunk) in buf.chunks_mut(chunk_px).enumerate() {
                            let px_start = ci * chunk_px;
                            let n_px = dst_chunk.len();
                            let src_chunk = &src_rgba[px_start * 4..(px_start + n_px) * 4];
                            let m_chunk = clip_mask.map(|m| &m[px_start..px_start + n_px]);
                            s.spawn(move || {
                                for (i, (dst_px, src)) in dst_chunk
                                    .iter_mut()
                                    .zip(src_chunk.as_chunks::<4>().0.iter())
                                    .enumerate()
                                {
                                    if src[3] == 0 {
                                        continue;
                                    }
                                    let mut sa = (f32::from(src[3]) / 255.0) * opacity;
                                    if let Some(m) = m_chunk {
                                        sa *= m[i];
                                    }
                                    if sa <= 1e-6 {
                                        continue;
                                    }
                                    let src_lin = [
                                        srgb_u8_to_linear(src[0]) * sa,
                                        srgb_u8_to_linear(src[1]) * sa,
                                        srgb_u8_to_linear(src[2]) * sa,
                                        sa,
                                    ];
                                    *dst_px = blend_premul_pixel(*dst_px, src_lin, blend_mode);
                                }
                            });
                        }
                    });
                }
            }
        } else {
            for (px_idx, src) in layer.rgba.as_chunks::<4>().0.iter().enumerate() {
                if src[3] == 0 {
                    continue;
                }
                let mut sa = (f32::from(src[3]) / 255.0) * opacity;
                if let Some(mask) = clip_mask {
                    sa *= mask[px_idx];
                }
                if sa <= 1e-6 {
                    continue;
                }
                dst.blend_srgb_leaf(px_idx, src, sa, layer.blend_mode, layer.linear_over_paper);
            }
        }
    }
}

enum ClipMaskEval {
    Skip,
    Unclipped,
    Owned(Vec<f32>),
    CachedLayer(u64),
}

fn resolve_replay_clip_mask(
    clip_ref: &ClipBaseRef,
    legacy_alpha: Option<&[f32]>,
    layers: &BTreeMap<u64, ReplayLayer>,
    explicit_clip_cache: &mut BTreeMap<u64, Option<Vec<f32>>>,
    pixel_count: usize,
) -> ClipMaskEval {
    match clip_ref {
        ClipBaseRef::None => ClipMaskEval::Unclipped,
        ClipBaseRef::LegacyAdjacent => match legacy_alpha {
            Some(buf) => ClipMaskEval::Owned(buf.to_vec()),
            None => ClipMaskEval::Unclipped,
        },
        ClipBaseRef::Layer(base_id) => {
            let entry = explicit_clip_cache.entry(*base_id).or_insert_with(|| {
                layers.get(base_id).and_then(|base| {
                    let base_op = base.opacity.clamp(0.0, 1.0);
                    if !base.visible || base_op <= 1e-6 {
                        return None;
                    }
                    let mut mask = Vec::with_capacity(pixel_count);
                    for px in base.rgba.as_chunks::<4>().0 {
                        mask.push((f32::from(px[3]) / 255.0) * base_op);
                    }
                    Some(mask)
                })
            });
            if entry.is_some() {
                ClipMaskEval::CachedLayer(*base_id)
            } else {
                ClipMaskEval::Skip
            }
        }
        ClipBaseRef::Group(spec) => {
            let group_op = (f32::from(spec.opacity_u8) / 255.0).clamp(0.0, 1.0);
            match eval_clip_group(&spec.children, group_op, layers, pixel_count) {
                Some(mask) => ClipMaskEval::Owned(mask),
                None => ClipMaskEval::Skip,
            }
        }
        ClipBaseRef::All(refs) => {
            let mut combined: Option<Vec<f32>> = None;
            for sub in refs {
                match resolve_replay_clip_mask(
                    sub,
                    legacy_alpha,
                    layers,
                    explicit_clip_cache,
                    pixel_count,
                ) {
                    ClipMaskEval::Skip => return ClipMaskEval::Skip,
                    ClipMaskEval::Unclipped => {}
                    ClipMaskEval::Owned(buf) => match &mut combined {
                        Some(acc) => {
                            for (a, b) in acc.iter_mut().zip(buf) {
                                *a *= b;
                            }
                        }
                        None => combined = Some(buf),
                    },
                    ClipMaskEval::CachedLayer(id) => {
                        if let Some(Some(buf)) = explicit_clip_cache.get(&id) {
                            match &mut combined {
                                Some(acc) => {
                                    for (a, &b) in acc.iter_mut().zip(buf) {
                                        *a *= b;
                                    }
                                }
                                None => combined = Some(buf.clone()),
                            }
                        } else {
                            return ClipMaskEval::Skip;
                        }
                    }
                }
            }
            match combined {
                Some(buf) => ClipMaskEval::Owned(buf),
                None => ClipMaskEval::Unclipped,
            }
        }
    }
}

fn eval_clip_group(
    children: &[ClipGroupChild],
    group_opacity: f32,
    layers: &BTreeMap<u64, ReplayLayer>,
    pixel_count: usize,
) -> Option<Vec<f32>> {
    let group_op = group_opacity.clamp(0.0, 1.0);
    if group_op <= 1e-6 || children.is_empty() {
        return None;
    }

    let mut acc = vec![0.0_f32; pixel_count];
    let mut clip_base: Option<Vec<f32>> = None;
    let mut any_non_zero = false;

    for child in children {
        let (child_alpha, is_clipping) = match child {
            ClipGroupChild::EmptyBase => {
                clip_base = Some(vec![0.0_f32; pixel_count]);
                continue;
            }
            ClipGroupChild::Layer { id, clipping_mask } => {
                let ca = layers.get(id).and_then(|layer| {
                    let op = layer.opacity.clamp(0.0, 1.0);
                    if !layer.visible || op <= 1e-6 {
                        return None;
                    }
                    let mut buf = Vec::with_capacity(pixel_count);
                    for px in layer.rgba.as_chunks::<4>().0 {
                        buf.push((f32::from(px[3]) / 255.0) * op);
                    }
                    Some(buf)
                });
                (ca, *clipping_mask)
            }
            ClipGroupChild::Group {
                opacity_u8,
                clipping_mask,
                children: sub_children,
            } => {
                let sub_op = (f32::from(*opacity_u8) / 255.0).clamp(0.0, 1.0);
                (
                    eval_clip_group(sub_children, sub_op, layers, pixel_count),
                    *clipping_mask,
                )
            }
        };

        if !is_clipping {
            if let Some(ca) = child_alpha {
                for (dst_a, &sa) in acc.iter_mut().zip(&ca) {
                    if sa > 0.0 {
                        *dst_a += sa * (1.0 - *dst_a);
                        any_non_zero = true;
                    }
                }
                clip_base = Some(ca);
            } else {
                clip_base = Some(vec![0.0_f32; pixel_count]);
            }
        } else if let Some(ca) = child_alpha {
            if let Some(mask) = &clip_base {
                for (dst_a, (&src_a, &m)) in acc.iter_mut().zip(ca.iter().zip(mask)) {
                    let sa = src_a * m;
                    if sa > 0.0 {
                        *dst_a += sa * (1.0 - *dst_a);
                        any_non_zero = true;
                    }
                }
            } else {
                for (dst_a, &sa) in acc.iter_mut().zip(&ca) {
                    if sa > 0.0 {
                        *dst_a += sa * (1.0 - *dst_a);
                        any_non_zero = true;
                    }
                }
            }
        }
    }

    if !any_non_zero {
        return None;
    }
    if (group_op - 1.0).abs() > 1e-6 {
        for a in &mut acc {
            *a *= group_op;
        }
    }
    Some(acc)
}

const fn adaptive_fill_steps(spread: &FillSpreadField) -> usize {
    if spread.max_dist <= 12 {
        2
    } else if spread.max_dist <= 60 {
        5
    } else {
        8
    }
}

fn render_scaled_replay_frame(
    canvas: &ReplayCanvas,
    out_w: u32,
    out_h: u32,
    paper_rgba: [u8; 4],
    cursor_overlay: Option<CursorOverlayInput<'_>>,
) -> Vec<u8> {
    let composited = canvas.composite_over_paper(paper_rgba);
    let (scaled, _, _) = downscale_rgba(&composited, canvas.width, canvas.height, out_w.max(out_h));
    let mut exact = fit_even_rgba(&scaled, out_w, out_h);
    if let Some((cs, trail, scale)) = cursor_overlay {
        draw_cursor_overlay(&mut exact, out_w, out_h, cs, trail, scale);
    }
    exact
}

fn blend_px_rgba(buf: &mut [u8], width: u32, height: u32, x: i32, y: i32, rgba: [u8; 4]) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 || rgba[3] == 0 {
        return;
    }
    let idx = ((y as u32 * width + x as u32) as usize) * 4;
    let sa = f32::from(rgba[3]) / 255.0;
    let inv = 1.0 - sa;
    buf[idx] = (f32::from(rgba[0]) * sa + f32::from(buf[idx]) * inv).round() as u8;
    buf[idx + 1] = (f32::from(rgba[1]) * sa + f32::from(buf[idx + 1]) * inv).round() as u8;
    buf[idx + 2] = (f32::from(rgba[2]) * sa + f32::from(buf[idx + 2]) * inv).round() as u8;
    buf[idx + 3] = 255;
}

fn draw_line_segment_rgba(
    buf: &mut [u8],
    width: u32,
    height: u32,
    a: [f32; 2],
    b: [f32; 2],
    rgba: [u8; 4],
    dashed: bool,
) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let dist = dx.hypot(dy);
    let steps = dist.ceil().max(1.0) as i32;
    for i in 0..=steps {
        if dashed && (i / 4) % 2 == 1 {
            continue;
        }
        let t = (i as f32) / (steps as f32);
        let x = (a[0] + dx * t).round() as i32;
        let y = (a[1] + dy * t).round() as i32;
        blend_px_rgba(buf, width, height, x, y, rgba);
    }
}

fn draw_cursor_overlay(
    buf: &mut [u8],
    width: u32,
    height: u32,
    cs: &CursorOverlayState,
    trail: &[([f32; 2], bool)],
    scale: f32,
) {
    // 1. Recent fading motion trail.
    if trail.len() >= 2 {
        let n = trail.len() - 1;
        for (i, win) in trail.windows(2).enumerate() {
            let frac = (i + 1) as f32 / (n as f32);
            let p0 = [win[0].0[0] * scale, win[0].0[1] * scale];
            let p1 = [win[1].0[0] * scale, win[1].0[1] * scale];
            let pen_down = win[1].1;
            let (color, dashed) = if pen_down {
                ([245, 165, 65, (frac * 150.0).round() as u8], false)
            } else {
                ([95, 145, 225, (frac * 170.0).round() as u8], true)
            };
            draw_line_segment_rgba(buf, width, height, p0, p1, color, dashed);
        }
    }

    // 2. Active brush cursor ring + nib.
    let cx = cs.pos[0] * scale;
    let cy = cs.pos[1] * scale;
    let r = if cs.pen_down {
        (cs.radius * scale).clamp(6.0, 26.0)
    } else {
        8.0
    };
    let pad = (r + 3.0).ceil() as i32;
    let x0 = (cx.floor() as i32 - pad).max(0);
    let x1 = (cx.ceil() as i32 + pad).min(width as i32 - 1);
    let y0 = (cy.floor() as i32 - pad).max(0);
    let y1 = (cy.ceil() as i32 + pad).min(height as i32 - 1);

    for py in y0..=y1 {
        let dy = (py as f32 + 0.5) - cy;
        for px in x0..=x1 {
            let dx = (px as f32 + 0.5) - cx;
            let d = dx.hypot(dy);
            if cs.pen_down {
                if (d - (r + 1.2)).abs() <= 0.75 {
                    blend_px_rgba(buf, width, height, px, py, [255, 255, 255, 220]);
                } else if (d - r).abs() <= 0.75 {
                    let ring_col = if cs.erase {
                        [225, 70, 70, 235]
                    } else {
                        [24, 24, 30, 230]
                    };
                    blend_px_rgba(buf, width, height, px, py, ring_col);
                } else if d <= 2.2 {
                    let nib_col = if cs.erase {
                        [235, 90, 90, 220]
                    } else {
                        [cs.color_srgb[0], cs.color_srgb[1], cs.color_srgb[2], 230]
                    };
                    blend_px_rgba(buf, width, height, px, py, nib_col);
                }
            } else {
                // Pen-up hover ring: translucent cool blue + white halo + tiny center dot.
                if (d - (r + 1.1)).abs() <= 0.7 {
                    blend_px_rgba(buf, width, height, px, py, [255, 255, 255, 190]);
                } else if (d - r).abs() <= 0.7 {
                    blend_px_rgba(buf, width, height, px, py, [70, 125, 215, 220]);
                } else if d <= 1.6 {
                    blend_px_rgba(buf, width, height, px, py, [70, 125, 215, 210]);
                }
            }
        }
    }
}

fn fit_even_rgba(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    let expected = (w as usize) * (h as usize) * 4;
    if src.len() == expected {
        return src.to_vec();
    }
    let mut out = vec![255u8; expected];
    let n = src.len().min(expected);
    out[..n].copy_from_slice(&src[..n]);
    out
}

#[inline]
fn pixel_in_excluded_tiles(x: u32, y: u32, excluded_tiles: &[[i32; 2]]) -> bool {
    if excluded_tiles.is_empty() {
        return false;
    }
    let tx = (x / TILE_SIZE) as i32;
    let ty = (y / TILE_SIZE) as i32;
    excluded_tiles.contains(&[tx, ty])
}

#[allow(clippy::too_many_arguments)]
fn stamp_dab_rgba(
    buf: &mut [u8],
    width: u32,
    height: u32,
    dab: &BrushDab,
    color_is_linear: bool,
    erase: bool,
    lock_alpha: bool,
    stamp_v2: bool,
    selection: Option<&SelectionMask>,
    excluded_tiles: &[[i32; 2]],
    custom_tip: Option<&CustomBrushTip>,
    dual_tip: Option<&CustomBrushTip>,
    custom_texture: Option<&CustomBrushTexture>,
) {
    if dab.radius <= 0.0 {
        return;
    }
    let subpixel_scale = if !stamp_v2 || dab.binary_mode {
        1.0
    } else {
        (dab.radius / 0.5).clamp(0.0, 1.0)
    };
    let eff_opacity = dab.opacity * (1.0 - dab.dilution.clamp(0.0, 1.0)) * subpixel_scale;
    if eff_opacity <= 0.0 {
        return;
    }
    let r = dab.radius.max(0.5);
    let has_rotation = dab.rotation.abs() > 1e-4;
    let pad = if custom_tip.is_some() && has_rotation {
        (r * 1.45).ceil() as i32 + 1
    } else {
        r.ceil() as i32 + 1
    };
    let x0 = (dab.x.floor() as i32 - pad).max(0);
    let x1 = (dab.x.ceil() as i32 + pad).min(width as i32 - 1);
    let y0 = (dab.y.floor() as i32 - pad).max(0);
    let y1 = (dab.y.ceil() as i32 + pad).min(height as i32 - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }

    let inv_r = 1.0 / r;
    let inv_roundness = 1.0 / dab.roundness.clamp(0.05, 1.0);
    let (sin_r, cos_r) = if has_rotation {
        (-dab.rotation).sin_cos()
    } else {
        (0.0, 1.0)
    };
    let inner_norm = if stamp_v2 {
        dab.hardness
            .clamp(0.0, 0.99)
            .min((1.0 - 0.5 * inv_r).max(0.0))
    } else {
        dab.hardness.clamp(0.0, 0.99)
    };
    let inner_norm_sq = inner_norm * inner_norm;
    let outer = 1.0 + 0.5 * inv_r;
    let outer_sq = outer * outer;
    let inv_edge = 1.0 / (outer - inner_norm).max(0.01);
    let wet_edge = dab.wet_edge.clamp(0.0, 1.0);
    let has_wet_edge = wet_edge > 0.0;
    let edge_only = dab.texture_edge_only.clamp(0.0, 1.0);
    let has_texture = (dab.texture_kind != BrushTextureKind::None || custom_texture.is_some())
        && dab.texture_strength > 1e-4;

    let (sr, sg, sb) = if color_is_linear {
        (
            (linear_to_srgb_f32(dab.color[0]) * 255.0).round(),
            (linear_to_srgb_f32(dab.color[1]) * 255.0).round(),
            (linear_to_srgb_f32(dab.color[2]) * 255.0).round(),
        )
    } else {
        (
            (dab.color[0].clamp(0.0, 1.0) * 255.0).round(),
            (dab.color[1].clamp(0.0, 1.0) * 255.0).round(),
            (dab.color[2].clamp(0.0, 1.0) * 255.0).round(),
        )
    };
    let use_pigment = !erase && dab.pigment_mix > 1e-4;
    let src_lin = if use_pigment {
        if color_is_linear {
            [
                dab.color[0].clamp(0.0, 1.0),
                dab.color[1].clamp(0.0, 1.0),
                dab.color[2].clamp(0.0, 1.0),
            ]
        } else {
            [
                srgb_to_linear_f32(dab.color[0]),
                srgb_to_linear_f32(dab.color[1]),
                srgb_to_linear_f32(dab.color[2]),
            ]
        }
    } else {
        [0.0; 3]
    };

    let binary_single_pixel = stamp_v2 && dab.binary_mode && dab.radius < 0.75;
    let anchor_x = dab.x.floor() as i32;
    let anchor_y = dab.y.floor() as i32;

    for py in y0..=y1 {
        let dy = (py as f32 + 0.5) - dab.y;
        for px in x0..=x1 {
            if pixel_in_excluded_tiles(px as u32, py as u32, excluded_tiles) {
                continue;
            }
            let sel_cov = match selection {
                Some(sel) => {
                    let cov = sel.alpha_at(px, py);
                    if cov <= 1e-4 {
                        continue;
                    }
                    cov
                }
                None => 1.0,
            };
            let dx = (px as f32 + 0.5) - dab.x;
            let (rx, ry) = if has_rotation {
                (
                    (dx * cos_r - dy * sin_r) * inv_r,
                    (dx * sin_r + dy * cos_r) * inv_r,
                )
            } else {
                (dx * inv_r, dy * inv_r)
            };
            let ny = ry * inv_roundness;
            let mut falloff = if binary_single_pixel {
                if px == anchor_x && py == anchor_y {
                    1.0
                } else {
                    continue;
                }
            } else if let Some(tip) = custom_tip {
                tip.sample_normalized(rx, ny)
            } else {
                let d2 = rx * rx + ny * ny;
                if d2 >= outer_sq {
                    continue;
                }
                if d2 <= inner_norm_sq {
                    1.0
                } else {
                    let t = ((d2.sqrt() - inner_norm) * inv_edge).clamp(0.0, 1.0);
                    1.0 - t * t * (3.0 - 2.0 * t)
                }
            };
            if falloff <= 0.0 {
                continue;
            }
            if dab.dual_tip_strength > 1e-4 {
                if let Some(dt) = dual_tip {
                    let sec_a = dt.sample_dual_tiled(
                        dx,
                        dy,
                        r,
                        dab.dual_tip_scale,
                        dab.dual_tip_rotation,
                        dab.dual_tip_offset,
                    );
                    falloff = combine_dual_brush_alpha(
                        falloff,
                        sec_a,
                        dab.dual_tip_strength,
                        dab.dual_tip_blend,
                    );
                    if falloff <= 0.0 {
                        continue;
                    }
                }
            }
            if !stamp_v2 && dab.binary_mode {
                falloff = if falloff >= 0.5 { 1.0 } else { 0.0 };
                if falloff <= 0.0 {
                    continue;
                }
            }
            if has_wet_edge {
                let center_wash = falloff * (1.0 - wet_edge * 0.5);
                let edge_deposit = falloff * (1.0 - falloff) * wet_edge * 1.3;
                falloff = (center_wash + edge_deposit).clamp(0.0, 1.0);
            }
            let tex_mul = if has_texture {
                let eff_tex_strength = saier_brush::effective_texture_strength(
                    dab.texture_strength,
                    edge_only,
                    rx,
                    ny,
                );
                if eff_tex_strength <= 1e-4 {
                    1.0
                } else {
                    saier_brush::sample_brush_texture(
                        dab.texture_kind,
                        px,
                        py,
                        dab.texture_scale,
                        eff_tex_strength,
                        custom_texture,
                    )
                }
            } else {
                1.0
            };
            let sa = if stamp_v2 {
                let cov_raw = (falloff * tex_mul).clamp(0.0, 1.0);
                let cov = if dab.binary_mode {
                    if cov_raw >= 0.5 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    cov_raw
                };
                (eff_opacity * cov * sel_cov).clamp(0.0, 1.0)
            } else {
                let raw_sa = (eff_opacity * falloff * tex_mul * sel_cov).clamp(0.0, 1.0);
                if dab.binary_mode {
                    if raw_sa >= 0.5 {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    raw_sa
                }
            };
            if sa <= 0.0 {
                continue;
            }
            let idx = ((py as u32 * width + px as u32) as usize) * 4;
            if erase {
                let keep = 1.0 - sa;
                buf[idx + 3] = (f32::from(buf[idx + 3]) * keep).round() as u8;
            } else if use_pigment {
                let dst_a = f32::from(buf[idx + 3]) / 255.0;
                if lock_alpha && dst_a <= 1e-5 {
                    continue;
                }
                let dst_premul = if dst_a > 1e-5 {
                    [
                        srgb_u8_to_linear(buf[idx]) * dst_a,
                        srgb_u8_to_linear(buf[idx + 1]) * dst_a,
                        srgb_u8_to_linear(buf[idx + 2]) * dst_a,
                        dst_a,
                    ]
                } else {
                    [0.0, 0.0, 0.0, 0.0]
                };
                let out = saier_brush::composite_pigment_over_premul(
                    dst_premul,
                    src_lin,
                    sa,
                    lock_alpha,
                    dab.pigment_mix,
                    dab.pigment_luminance_preserve,
                );
                let out_a = out[3].clamp(0.0, 1.0);
                if out_a <= 1e-5 {
                    buf[idx..idx + 4].fill(0);
                } else {
                    let inv_out_a = 1.0 / out_a;
                    buf[idx] = linear_to_srgb_u8((out[0] * inv_out_a).clamp(0.0, 1.0));
                    buf[idx + 1] = linear_to_srgb_u8((out[1] * inv_out_a).clamp(0.0, 1.0));
                    buf[idx + 2] = linear_to_srgb_u8((out[2] * inv_out_a).clamp(0.0, 1.0));
                    if !lock_alpha {
                        buf[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            } else if lock_alpha {
                if buf[idx + 3] == 0 {
                    continue;
                }
                let inv = 1.0 - sa;
                if color_is_linear {
                    let dr = srgb_u8_to_linear(buf[idx]);
                    let dg = srgb_u8_to_linear(buf[idx + 1]);
                    let db = srgb_u8_to_linear(buf[idx + 2]);
                    buf[idx] = linear_to_srgb_u8(
                        (dab.color[0].clamp(0.0, 1.0) * sa + dr * inv).clamp(0.0, 1.0),
                    );
                    buf[idx + 1] = linear_to_srgb_u8(
                        (dab.color[1].clamp(0.0, 1.0) * sa + dg * inv).clamp(0.0, 1.0),
                    );
                    buf[idx + 2] = linear_to_srgb_u8(
                        (dab.color[2].clamp(0.0, 1.0) * sa + db * inv).clamp(0.0, 1.0),
                    );
                } else {
                    buf[idx] = (sr * sa + f32::from(buf[idx]) * inv).clamp(0.0, 255.0) as u8;
                    buf[idx + 1] =
                        (sg * sa + f32::from(buf[idx + 1]) * inv).clamp(0.0, 255.0) as u8;
                    buf[idx + 2] =
                        (sb * sa + f32::from(buf[idx + 2]) * inv).clamp(0.0, 255.0) as u8;
                }
            } else {
                let da = f32::from(buf[idx + 3]) / 255.0;
                let out_a = sa + da * (1.0 - sa);
                if out_a > 1e-4 {
                    if color_is_linear {
                        let dr = srgb_u8_to_linear(buf[idx]);
                        let dg = srgb_u8_to_linear(buf[idx + 1]);
                        let db = srgb_u8_to_linear(buf[idx + 2]);
                        let lr = (dab.color[0].clamp(0.0, 1.0) * sa + dr * da * (1.0 - sa)) / out_a;
                        let lg = (dab.color[1].clamp(0.0, 1.0) * sa + dg * da * (1.0 - sa)) / out_a;
                        let lb = (dab.color[2].clamp(0.0, 1.0) * sa + db * da * (1.0 - sa)) / out_a;
                        buf[idx] = linear_to_srgb_u8(lr.clamp(0.0, 1.0));
                        buf[idx + 1] = linear_to_srgb_u8(lg.clamp(0.0, 1.0));
                        buf[idx + 2] = linear_to_srgb_u8(lb.clamp(0.0, 1.0));
                    } else {
                        buf[idx] = ((sr * sa + f32::from(buf[idx]) * da * (1.0 - sa)) / out_a)
                            .clamp(0.0, 255.0) as u8;
                        buf[idx + 1] = ((sg * sa + f32::from(buf[idx + 1]) * da * (1.0 - sa))
                            / out_a)
                            .clamp(0.0, 255.0) as u8;
                        buf[idx + 2] = ((sb * sa + f32::from(buf[idx + 2]) * da * (1.0 - sa))
                            / out_a)
                            .clamp(0.0, 255.0) as u8;
                    }
                    buf[idx + 3] = (out_a * 255.0).round() as u8;
                }
            }
        }
    }
}
