//! Deterministic visible text watermarking and cross-platform `SWM1` blind invisible watermarking.

use std::collections::HashMap;
use std::f64::consts::{PI, SQRT_2};
use std::sync::OnceLock;

use saier_scene::{
    f32_to_u16, srgb_to_linear_f32, srgb_u8_to_linear, TextAlign, TextLayerSpec, TextOrientation,
    TileBuffer, TileCoord, TILE_SIZE,
};

use crate::text_render::{layout_text_layer, rasterize_text_layer_to_tiles, text_box_doc_corners};

/// ASCII magic prefix for the cross-platform `SWM1` blind watermark frame.
pub const SWM1_MAGIC: [u8; 4] = *b"SWM1";
/// Total frame size in bytes (512 bits).
pub const SWM1_FRAME_BYTES: usize = 64;
/// Total frame bits embedded per 16×16 block macro-tile (128×128 px).
pub const SWM1_FRAME_BITS: usize = SWM1_FRAME_BYTES * 8;
/// Maximum UTF-8 payload byte length allowed in an `SWM1` frame.
pub const SWM1_MAX_PAYLOAD_BYTES: usize = 55;
/// Maximum UTF-8 secret key byte length allowed by `SWM1` across all platforms.
pub const SWM1_MAX_KEY_BYTES: usize = 64;
/// Maximum supported canvas edge length (pixels) for watermarking.
pub const MAX_WATERMARK_CANVAS_EDGE: u32 = 16_384;
/// Maximum supported canvas pixel count for visible watermarking.
pub const MAX_WATERMARK_VISIBLE_PIXELS: u64 = 64_000_000;
/// Maximum supported canvas pixel count for in-memory `SWM1` embedding/extraction.
pub const MAX_WATERMARK_INVISIBLE_PIXELS: u64 = 32_000_000;
/// Macro-tile side length in 8×8 pixel blocks.
const GRID_DIM: usize = 16;
/// Pixel side length of each DCT block.
const BLOCK_SIZE: usize = 8;
/// Minimum alpha (`0..=255`) required for every pixel in an opaque DCT block.
const MIN_BLOCK_ALPHA: u8 = 240;

/// Supported placement modes for one-click visible text watermarks.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum WatermarkLayout {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
    Center,
    DiagonalTile,
}

impl WatermarkLayout {
    #[must_use]
    pub fn from_wire(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bottom_left" | "bottom-left" => Self::BottomLeft,
            "top_right" | "top-right" => Self::TopRight,
            "top_left" | "top-left" => Self::TopLeft,
            "center" => Self::Center,
            "diagonal_tile" | "diagonal-tile" | "tile" => Self::DiagonalTile,
            _ => Self::BottomRight,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BottomRight => "bottom_right",
            Self::BottomLeft => "bottom_left",
            Self::TopRight => "top_right",
            Self::TopLeft => "top_left",
            Self::Center => "center",
            Self::DiagonalTile => "diagonal_tile",
        }
    }
}

/// Parameters controlling deterministic visible text watermark rasterization.
#[derive(Clone, Debug)]
pub struct VisibleWatermarkOptions {
    pub text: String,
    pub layout: WatermarkLayout,
    pub font_size: f32,
    pub opacity: f32,
    /// Straight sRGB RGBA `[0..=1]`. Layer opacity is applied separately on the scene node.
    pub color_srgb: [f32; 4],
    pub outline: bool,
    pub angle_deg: f32,
}

impl Default for VisibleWatermarkOptions {
    fn default() -> Self {
        Self {
            text: "© Saier".to_owned(),
            layout: WatermarkLayout::BottomRight,
            font_size: 36.0,
            opacity: 0.45,
            color_srgb: [1.0, 1.0, 1.0, 1.0],
            outline: true,
            angle_deg: -25.0,
        }
    }
}

/// Statistics returned after successfully embedding and verifying an `SWM1` blind watermark.
#[derive(Clone, Debug, PartialEq)]
pub struct InvisibleWatermarkEmbedStats {
    pub payload_bytes: usize,
    pub blocks_embedded: usize,
    pub redundant_copies: u32,
    pub strength: f64,
}

/// Verification result returned when a valid `SWM1` blind watermark is decoded.
#[derive(Clone, Debug, PartialEq)]
pub struct InvisibleWatermarkDetection {
    pub payload: String,
    pub confidence: f64,
    pub redundant_copies: u32,
    pub phase_offset: (usize, usize),
}

/// Checks canvas edge and total pixel budget using checked arithmetic.
pub fn validate_watermark_canvas_budget(w: u32, h: u32, max_pixels: u64) -> Result<(), String> {
    if w == 0 || h == 0 {
        return Err("画布尺寸无效".to_owned());
    }
    if w > MAX_WATERMARK_CANVAS_EDGE || h > MAX_WATERMARK_CANVAS_EDGE {
        return Err(format!(
            "画布单边尺寸 ({w}×{h}) 超过水印安全上限 {MAX_WATERMARK_CANVAS_EDGE}px"
        ));
    }
    let pixels = u64::from(w) * u64::from(h);
    if pixels > max_pixels {
        return Err(format!(
            "画布总像素 ({w}×{h} = {:.1} MP) 超过水印安全上限 {:.1} MP",
            pixels as f64 / 1_000_000.0,
            max_pixels as f64 / 1_000_000.0
        ));
    }
    Ok(())
}

/// Validates an `SWM1` secret key against the cross-platform UTF-8 byte cap.
pub fn validate_swm1_key(key: &str) -> Result<(), String> {
    if key.len() > SWM1_MAX_KEY_BYTES {
        return Err(format!(
            "隐式水印密钥超过 {SWM1_MAX_KEY_BYTES} 字节（当前 {} 字节）",
            key.len()
        ));
    }
    Ok(())
}

/// Rasterizes a visible text watermark into sparse linear-premultiplied `256×256` tiles.
pub fn render_visible_watermark_tiles(
    canvas_w: u32,
    canvas_h: u32,
    opts: &VisibleWatermarkOptions,
) -> Result<HashMap<TileCoord, TileBuffer>, String> {
    let trimmed = opts.text.trim();
    if trimmed.is_empty() {
        return Err("水印文字不能为空".to_owned());
    }
    validate_watermark_canvas_budget(canvas_w, canvas_h, MAX_WATERMARK_VISIBLE_PIXELS)?;

    let font_size = opts.font_size.clamp(12.0, 180.0);
    let color_lin = [
        srgb_to_linear_f32(opts.color_srgb[0].clamp(0.0, 1.0)),
        srgb_to_linear_f32(opts.color_srgb[1].clamp(0.0, 1.0)),
        srgb_to_linear_f32(opts.color_srgb[2].clamp(0.0, 1.0)),
        opts.color_srgb[3].clamp(0.05, 1.0),
    ];
    let srgb_luma = 0.299 * opts.color_srgb[0].clamp(0.0, 1.0)
        + 0.587 * opts.color_srgb[1].clamp(0.0, 1.0)
        + 0.114 * opts.color_srgb[2].clamp(0.0, 1.0);
    let outline_width = if opts.outline {
        (font_size * 0.08).clamp(1.0, 4.0)
    } else {
        0.0
    };
    let outline_color = if srgb_luma > 0.55 {
        [0.02, 0.02, 0.03, 0.72]
    } else {
        [1.0, 1.0, 1.0, 0.80]
    };

    let make_spec = |x: f32, y: f32, rotation_deg: f32| TextLayerSpec {
        text: trimmed.to_owned(),
        font_family: "Default".to_owned(),
        font_size,
        font_weight: 600,
        italic: false,
        align: TextAlign::Left,
        box_width: None,
        box_height: None,
        color: color_lin,
        x,
        y,
        line_height: 1.25,
        letter_spacing: 0.0,
        orientation: TextOrientation::Horizontal,
        outline_width,
        outline_color,
        rotation_deg,
        flip_x: false,
        flip_y: false,
    };

    if opts.layout == WatermarkLayout::DiagonalTile {
        return render_diagonal_tile_watermark(
            canvas_w,
            canvas_h,
            &make_spec(0.0, 0.0, opts.angle_deg.clamp(-60.0, 60.0)),
            outline_width,
        );
    }

    let probe = make_spec(0.0, 0.0, 0.0);
    let layout = layout_text_layer(&probe);
    let [bx0, by0, bx1, by1] = layout.local_bounds;
    let text_w = (bx1 - bx0).max(1.0);
    let text_h = (by1 - by0).max(1.0);
    let margin = (canvas_w.min(canvas_h) as f32 * 0.04).max(16.0);
    let pad = outline_width.ceil();

    let (origin_x, origin_y) = match opts.layout {
        WatermarkLayout::BottomRight => (
            canvas_w as f32 - margin - pad - text_w - bx0,
            canvas_h as f32 - margin - pad - text_h - by0,
        ),
        WatermarkLayout::BottomLeft => (
            margin + pad - bx0,
            canvas_h as f32 - margin - pad - text_h - by0,
        ),
        WatermarkLayout::TopRight => (
            canvas_w as f32 - margin - pad - text_w - bx0,
            margin + pad - by0,
        ),
        WatermarkLayout::TopLeft => (margin + pad - bx0, margin + pad - by0),
        WatermarkLayout::Center => (
            (canvas_w as f32 - text_w) * 0.5 - bx0,
            (canvas_h as f32 - text_h) * 0.5 - by0,
        ),
        WatermarkLayout::DiagonalTile => unreachable!(),
    };

    let spec = make_spec(origin_x, origin_y, 0.0);
    let tiles = rasterize_text_layer_to_tiles(&spec, canvas_w, canvas_h);
    if tiles.is_empty() {
        return Err("水印文字超出画布或未能渲染像素".to_owned());
    }
    Ok(tiles)
}

fn render_diagonal_tile_watermark(
    canvas_w: u32,
    canvas_h: u32,
    base_spec: &TextLayerSpec,
    outline_width: f32,
) -> Result<HashMap<TileCoord, TileBuffer>, String> {
    let layout = layout_text_layer(base_spec);
    let [bx0, _by0, bx1, _by1] = layout.local_bounds;
    let unrot_w = (bx1 - bx0).max(1.0);
    let corners = text_box_doc_corners(base_spec, &layout);
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for [cx, cy] in corners {
        min_x = min_x.min(cx);
        min_y = min_y.min(cy);
        max_x = max_x.max(cx);
        max_y = max_y.max(cy);
    }
    let rot_w = (max_x - min_x).max(1.0);
    let rot_h = (max_y - min_y).max(1.0);
    let pad = outline_width.ceil() + 8.0;

    let patch_w = ((rot_w + pad * 2.0).ceil() as u32).max(16);
    let patch_h = ((rot_h + pad * 2.0).ceil() as u32).max(16);
    validate_watermark_canvas_budget(patch_w, patch_h, MAX_WATERMARK_INVISIBLE_PIXELS)?;

    let mut spec = base_spec.clone();
    // Translate the rotated box's true top-left corner inside the padded patch so long text never clips.
    spec.x = base_spec.x - min_x + pad;
    spec.y = base_spec.y - min_y + pad;

    let patch_tiles = rasterize_text_layer_to_tiles(&spec, patch_w, patch_h);
    if patch_tiles.is_empty() {
        return Err("平铺水印未能渲染像素".to_owned());
    }

    // Collect non-empty pixels from the small rotated stamp once for fast tiling.
    let mut non_empty: Vec<(i32, i32, [u16; 4])> = Vec::new();
    for (&coord, buf) in &patch_tiles {
        let (ox, oy) = coord.pixel_origin();
        for ly in 0..TILE_SIZE {
            let py = oy + ly as i32;
            if py < 0 || py >= patch_h as i32 {
                continue;
            }
            for lx in 0..TILE_SIZE {
                let px = ox + lx as i32;
                if px < 0 || px >= patch_w as i32 {
                    continue;
                }
                let p = buf.get_pixel(lx, ly);
                if p[3] > 0 {
                    non_empty.push((px, py, p));
                }
            }
        }
    }
    if non_empty.is_empty() {
        return Err("平铺水印未能渲染像素".to_owned());
    }

    let step_x = ((unrot_w * 1.45).max(spec.font_size * 4.5)).round() as i32;
    let step_y = ((rot_h * 1.65).max(spec.font_size * 3.2)).round() as i32;
    let step_x = step_x.max(48);
    let step_y = step_y.max(48);

    let cw = canvas_w as i32;
    let ch = canvas_h as i32;
    let half_pw = patch_w as i32 / 2;
    let half_ph = patch_h as i32 / 2;

    let mut out_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut row_idx = 0i32;
    let mut cy = -half_ph;
    while cy < ch + step_y {
        let stagger = if row_idx % 2 == 0 { 0 } else { step_x / 2 };
        let mut cx = -half_pw - stagger;
        while cx < cw + step_x {
            let dst_x0 = cx;
            let dst_y0 = cy;
            if dst_x0 + patch_w as i32 > 0
                && dst_x0 < cw
                && dst_y0 + patch_h as i32 > 0
                && dst_y0 < ch
            {
                for &(sx, sy, src) in &non_empty {
                    let dx = dst_x0 + sx;
                    let dy = dst_y0 + sy;
                    if dx < 0 || dx >= cw || dy < 0 || dy >= ch {
                        continue;
                    }
                    let coord = TileCoord::from_pixel(dx, dy);
                    let (ox, oy) = coord.pixel_origin();
                    let buf = out_tiles.entry(coord).or_default();
                    let lx = (dx - ox) as u32;
                    let ly = (dy - oy) as u32;
                    let dst = buf.get_pixel(lx, ly);
                    if dst[3] == 0 {
                        buf.set_pixel(lx, ly, src);
                    } else {
                        // Porter-Duff SrcOver in linear premultiplied u16 space.
                        let inv_a = 1.0 - f32::from(src[3]) / 65535.0;
                        let out = [
                            (f32::from(src[0]) + f32::from(dst[0]) * inv_a).min(65535.0) as u16,
                            (f32::from(src[1]) + f32::from(dst[1]) * inv_a).min(65535.0) as u16,
                            (f32::from(src[2]) + f32::from(dst[2]) * inv_a).min(65535.0) as u16,
                            (f32::from(src[3]) + f32::from(dst[3]) * inv_a).min(65535.0) as u16,
                        ];
                        buf.set_pixel(lx, ly, out);
                    }
                }
            }
            cx += step_x;
        }
        row_idx += 1;
        cy += step_y;
    }

    if out_tiles.is_empty() {
        return Err("平铺水印未能渲染像素".to_owned());
    }
    Ok(out_tiles)
}

/// Converts a straight sRGB RGBA8 buffer into sparse linear-premultiplied `256×256` tiles.
#[must_use]
pub fn srgb_rgba8_to_tiles(rgba: &[u8], w: u32, h: u32) -> HashMap<TileCoord, TileBuffer> {
    let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if w == 0 || h == 0 || rgba.len() < expected {
        return tiles;
    }
    let tx_count = w.div_ceil(TILE_SIZE);
    let ty_count = h.div_ceil(TILE_SIZE);
    for ty in 0..ty_count {
        for tx in 0..tx_count {
            let x0 = tx * TILE_SIZE;
            let y0 = ty * TILE_SIZE;
            let x1 = (x0 + TILE_SIZE).min(w);
            let y1 = (y0 + TILE_SIZE).min(h);
            let mut buf = TileBuffer::new_empty();
            let mut any_non_zero = false;
            for py in y0..y1 {
                let row_off = (py as usize) * (w as usize) * 4;
                let ly = py - y0;
                for px in x0..x1 {
                    let i = row_off + (px as usize) * 4;
                    let a_u8 = rgba[i + 3];
                    if a_u8 == 0 {
                        continue;
                    }
                    any_non_zero = true;
                    let a = f32::from(a_u8) / 255.0;
                    let r = f32_to_u16(srgb_u8_to_linear(rgba[i]) * a);
                    let g = f32_to_u16(srgb_u8_to_linear(rgba[i + 1]) * a);
                    let b = f32_to_u16(srgb_u8_to_linear(rgba[i + 2]) * a);
                    let a16 = f32_to_u16(a);
                    buf.set_pixel(px - x0, ly, [r, g, b, a16]);
                }
            }
            if any_non_zero {
                tiles.insert(TileCoord::from_pixel(x0 as i32, y0 as i32), buf);
            }
        }
    }
    tiles
}

/// Emits sparse opaque tiles containing ONLY pixels that were fully opaque (`alpha == 255`)
/// in `orig_rgba` and whose RGB changed in `next_rgba`.
/// Compositing this layer via normal `SrcOver` leaves all translucent and unmodified pixels untouched.
#[must_use]
pub fn srgb_rgba8_diff_opaque_to_tiles(
    orig_rgba: &[u8],
    next_rgba: &[u8],
    w: u32,
    h: u32,
) -> HashMap<TileCoord, TileBuffer> {
    let mut tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if w == 0 || h == 0 || orig_rgba.len() < expected || next_rgba.len() < expected {
        return tiles;
    }
    let tx_count = w.div_ceil(TILE_SIZE);
    let ty_count = h.div_ceil(TILE_SIZE);
    for ty in 0..ty_count {
        for tx in 0..tx_count {
            let x0 = tx * TILE_SIZE;
            let y0 = ty * TILE_SIZE;
            let x1 = (x0 + TILE_SIZE).min(w);
            let y1 = (y0 + TILE_SIZE).min(h);
            let mut buf = TileBuffer::new_empty();
            let mut any_changed = false;
            for py in y0..y1 {
                let row_off = (py as usize) * (w as usize) * 4;
                let ly = py - y0;
                for px in x0..x1 {
                    let i = row_off + (px as usize) * 4;
                    if orig_rgba[i + 3] != 255 {
                        continue;
                    }
                    if next_rgba[i] == orig_rgba[i]
                        && next_rgba[i + 1] == orig_rgba[i + 1]
                        && next_rgba[i + 2] == orig_rgba[i + 2]
                    {
                        continue;
                    }
                    any_changed = true;
                    buf.set_pixel(
                        px - x0,
                        ly,
                        [
                            f32_to_u16(srgb_u8_to_linear(next_rgba[i])),
                            f32_to_u16(srgb_u8_to_linear(next_rgba[i + 1])),
                            f32_to_u16(srgb_u8_to_linear(next_rgba[i + 2])),
                            65535,
                        ],
                    );
                }
            }
            if any_changed {
                tiles.insert(TileCoord::from_pixel(x0 as i32, y0 as i32), buf);
            }
        }
    }
    tiles
}

// ============================================================================
// SWM1 Blind Invisible Watermark Codec (bit-identical with TypeScript)
// ============================================================================

struct DctBasis {
    d0: [f64; 64],
    d1: [f64; 64],
}

fn dct_basis() -> &'static DctBasis {
    static BASIS: OnceLock<DctBasis> = OnceLock::new();
    BASIS.get_or_init(|| {
        let b = |u: usize, v: usize, x: usize, y: usize| -> f64 {
            0.25 * (((2 * x + 1) * u) as f64 * PI / 16.0).cos()
                * (((2 * y + 1) * v) as f64 * PI / 16.0).cos()
        };
        let mut d0 = [0.0f64; 64];
        let mut d1 = [0.0f64; 64];
        for y in 0..BLOCK_SIZE {
            for x in 0..BLOCK_SIZE {
                let idx = y * BLOCK_SIZE + x;
                d0[idx] = (b(2, 3, x, y) - b(3, 2, x, y)) / SQRT_2;
                d1[idx] = (b(1, 4, x, y) - b(4, 1, x, y)) / SQRT_2;
            }
        }
        DctBasis { d0, d1 }
    })
}

/// IEEE 802.3 CRC-32 (`0xEDB88320`) matching TypeScript implementation bit-for-bit.
#[must_use]
pub fn swm1_crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

/// FNV-1a 32-bit hash over UTF-8 bytes of `"SWM1:" + key`, expanded via SplitMix32 into 512 mask bits.
#[must_use]
pub fn swm1_mask_words(key: &str) -> [u32; 16] {
    let mut hash = 0x811C_9DC5u32;
    for &b in b"SWM1:" {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193u32);
    }
    for &b in key.as_bytes() {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193u32);
    }
    let mut state = hash;
    let mut words = [0u32; 16];
    for word in &mut words {
        state = state.wrapping_add(0x9E37_79B9u32);
        let mut z = state;
        z = (z ^ (z >> 16)).wrapping_mul(0x85EB_CA6Bu32);
        z = (z ^ (z >> 13)).wrapping_mul(0xC2B2_AE35u32);
        *word = z ^ (z >> 16);
    }
    words
}

#[inline]
fn mask_bit_at(words: &[u32; 16], slot: usize) -> u8 {
    ((words[slot >> 5] >> (slot & 31)) & 1) as u8
}

/// Encodes a UTF-8 payload (`1..=55` bytes) into a 64-byte `SWM1` frame with trailing CRC-32.
pub fn swm1_build_frame(payload: &str) -> Result<[u8; SWM1_FRAME_BYTES], String> {
    let bytes = payload.as_bytes();
    if bytes.is_empty() {
        return Err("隐式水印内容不能为空".to_owned());
    }
    if bytes.len() > SWM1_MAX_PAYLOAD_BYTES {
        return Err(format!(
            "隐式水印内容超过 {SWM1_MAX_PAYLOAD_BYTES} 字节（当前 {} 字节，中文每字约占 3 字节）",
            bytes.len()
        ));
    }
    let mut frame = [0u8; SWM1_FRAME_BYTES];
    frame[0..4].copy_from_slice(&SWM1_MAGIC);
    frame[4] = bytes.len() as u8;
    frame[5..5 + bytes.len()].copy_from_slice(bytes);
    let crc = swm1_crc32(&frame[0..60]);
    frame[60..64].copy_from_slice(&crc.to_be_bytes());
    Ok(frame)
}

/// Builds the 512 XOR-masked bits embedded into each 16×16 block macro-tile.
pub fn swm1_build_masked_bits(payload: &str, key: &str) -> Result<[u8; SWM1_FRAME_BITS], String> {
    validate_swm1_key(key)?;
    let frame = swm1_build_frame(payload)?;
    let words = swm1_mask_words(key);
    let mut bits = [0u8; SWM1_FRAME_BITS];
    for (slot, out) in bits.iter_mut().enumerate() {
        let frame_bit = (frame[slot >> 3] >> (7 - (slot & 7))) & 1;
        *out = frame_bit ^ mask_bit_at(&words, slot);
    }
    Ok(bits)
}

#[inline]
fn is_opaque_block(rgba: &[u8], w: usize, bx: usize, by: usize) -> bool {
    let x0 = bx * BLOCK_SIZE;
    let y0 = by * BLOCK_SIZE;
    for dy in 0..BLOCK_SIZE {
        let row = (y0 + dy) * w + x0;
        for dx in 0..BLOCK_SIZE {
            if rgba[(row + dx) * 4 + 3] < MIN_BLOCK_ALPHA {
                return false;
            }
        }
    }
    true
}

/// Embeds an `SWM1` blind watermark in-place into a straight sRGB RGBA8 buffer.
/// Preflights grid coverage, bounds per-pixel distortion on a working copy, and verifies
/// immediate blind extraction before mutating `rgba` so failures never corrupt input pixels.
pub fn embed_invisible_watermark_rgba(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    payload: &str,
    key: &str,
    strength: f64,
) -> Result<InvisibleWatermarkEmbedStats, String> {
    validate_watermark_canvas_budget(w, h, MAX_WATERMARK_INVISIBLE_PIXELS)?;
    validate_swm1_key(key)?;
    let wu = w as usize;
    let hu = h as usize;
    let expected = wu
        .checked_mul(hu)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "图像缓冲尺寸溢出".to_owned())?;
    if rgba.len() < expected {
        return Err("图像缓冲尺寸无效".to_owned());
    }
    let blocks_x = wu / BLOCK_SIZE;
    let blocks_y = hu / BLOCK_SIZE;
    if blocks_x < GRID_DIM || blocks_y < GRID_DIM {
        return Err("画布至少需要 128×128 像素的不透明区域才能写入隐式水印".to_owned());
    }

    let strength = if strength.is_finite() {
        strength.clamp(0.15, 1.0)
    } else {
        0.50
    };
    let margin = strength * 18.0;
    let max_step = (strength * 24.0).clamp(8.0, 28.0);
    let max_total = (strength * 48.0).clamp(16.0, 48.0).round() as i32;
    let masked_bits = swm1_build_masked_bits(payload, key)?;
    let basis = dct_basis();

    // Preflight full 16×16 phase-cell coverage before allocating or modifying pixels.
    let mut cell_counts = [0u32; GRID_DIM * GRID_DIM];
    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            if is_opaque_block(rgba, wu, bx, by) {
                cell_counts[(by & 15) * GRID_DIM + (bx & 15)] += 1;
            }
        }
    }
    let min_copies = cell_counts.iter().copied().min().unwrap_or(0);
    if min_copies == 0 {
        return Err("不透明区域不足以覆盖完整的 128×128 隐式水印网格".to_owned());
    }

    // Mutate only a working copy so any verification failure leaves `rgba` byte-for-byte untouched.
    let mut working = rgba[..expected].to_vec();
    let mut blocks_embedded = 0usize;

    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            if !is_opaque_block(&working, wu, bx, by) {
                continue;
            }
            let cell = (by & 15) * GRID_DIM + (bx & 15);
            let slot0 = cell * 2;
            let s0 = if masked_bits[slot0] != 0 { 1.0 } else { -1.0 };
            let s1 = if masked_bits[slot0 + 1] != 0 {
                1.0
            } else {
                -1.0
            };
            let x0 = bx * BLOCK_SIZE;
            let y0 = by * BLOCK_SIZE;

            let mut orig_rgb = [[0i32; 3]; 64];
            for dy in 0..BLOCK_SIZE {
                let row = (y0 + dy) * wu + x0;
                for dx in 0..BLOCK_SIZE {
                    let i = (row + dx) * 4;
                    let k = dy * BLOCK_SIZE + dx;
                    orig_rgb[k] = [
                        i32::from(working[i]),
                        i32::from(working[i + 1]),
                        i32::from(working[i + 2]),
                    ];
                }
            }

            for pass in 0..4 {
                let mut lum = [0.0f64; 64];
                for dy in 0..BLOCK_SIZE {
                    let row = (y0 + dy) * wu + x0;
                    for dx in 0..BLOCK_SIZE {
                        let i = (row + dx) * 4;
                        lum[dy * BLOCK_SIZE + dx] = 0.299 * f64::from(working[i])
                            + 0.587 * f64::from(working[i + 1])
                            + 0.114 * f64::from(working[i + 2]);
                    }
                }
                let mut p0 = 0.0f64;
                let mut p1 = 0.0f64;
                for k in 0..64 {
                    p0 += lum[k] * basis.d0[k];
                    p1 += lum[k] * basis.d1[k];
                }
                if pass > 0 && s0 * p0 >= margin * 0.85 && s1 * p1 >= margin * 0.85 {
                    break;
                }
                let mut delta_y = [0.0f64; 64];
                let mut modified = false;
                if s0 * p0 < margin {
                    let need = (margin - s0 * p0) + 1.0;
                    let scale = s0 * need;
                    for k in 0..64 {
                        delta_y[k] += scale * basis.d0[k];
                    }
                    modified = true;
                }
                if s1 * p1 < margin {
                    let need = (margin - s1 * p1) + 1.0;
                    let scale = s1 * need;
                    for k in 0..64 {
                        delta_y[k] += scale * basis.d1[k];
                    }
                    modified = true;
                }
                if !modified {
                    break;
                }
                let mut block_changed = false;
                for dy in 0..BLOCK_SIZE {
                    let row = (y0 + dy) * wu + x0;
                    for dx in 0..BLOCK_SIZE {
                        let k = dy * BLOCK_SIZE + dx;
                        let clamped_step = delta_y[k].clamp(-max_step, max_step);
                        let d = clamped_step.round() as i32;
                        if d == 0 {
                            continue;
                        }
                        let i = (row + dx) * 4;
                        let base = orig_rgb[k];
                        let nr = (i32::from(working[i]) + d)
                            .clamp(base[0] - max_total, base[0] + max_total)
                            .clamp(0, 255) as u8;
                        let ng = (i32::from(working[i + 1]) + d)
                            .clamp(base[1] - max_total, base[1] + max_total)
                            .clamp(0, 255) as u8;
                        let nb = (i32::from(working[i + 2]) + d)
                            .clamp(base[2] - max_total, base[2] + max_total)
                            .clamp(0, 255) as u8;
                        if nr != working[i] || ng != working[i + 1] || nb != working[i + 2] {
                            working[i] = nr;
                            working[i + 1] = ng;
                            working[i + 2] = nb;
                            block_changed = true;
                        }
                    }
                }
                if !block_changed {
                    break;
                }
            }

            blocks_embedded += 1;
        }
    }

    match extract_invisible_watermark_rgba(&working, w, h, key) {
        Some(det) if det.payload == payload => {
            rgba[..expected].copy_from_slice(&working);
            Ok(InvisibleWatermarkEmbedStats {
                payload_bytes: payload.len(),
                blocks_embedded,
                redundant_copies: min_copies,
                strength,
            })
        }
        _ => Err(
            "当前画面高对比度或透明区域限制导致隐式水印校验未通过，请提高嵌入强度或增大画布"
                .to_owned(),
        ),
    }
}

/// Blindly detects and decodes an `SWM1` watermark from a straight sRGB RGBA8 buffer.
/// Scans all 256 cyclic 8px-aligned phase offsets so cropped exports remain verifiable.
#[must_use]
pub fn extract_invisible_watermark_rgba(
    rgba: &[u8],
    w: u32,
    h: u32,
    key: &str,
) -> Option<InvisibleWatermarkDetection> {
    if validate_watermark_canvas_budget(w, h, MAX_WATERMARK_INVISIBLE_PIXELS).is_err()
        || validate_swm1_key(key).is_err()
    {
        return None;
    }
    let wu = w as usize;
    let hu = h as usize;
    let expected = wu.checked_mul(hu)?.checked_mul(4)?;
    if rgba.len() < expected {
        return None;
    }
    let blocks_x = wu / BLOCK_SIZE;
    let blocks_y = hu / BLOCK_SIZE;
    if blocks_x < GRID_DIM || blocks_y < GRID_DIM {
        return None;
    }

    let basis = dct_basis();
    let mut votes = [[0.0f64; 2]; GRID_DIM * GRID_DIM];
    let mut counts = [0u32; GRID_DIM * GRID_DIM];

    for by in 0..blocks_y {
        for bx in 0..blocks_x {
            if !is_opaque_block(rgba, wu, bx, by) {
                continue;
            }
            let x0 = bx * BLOCK_SIZE;
            let y0 = by * BLOCK_SIZE;
            let mut p0 = 0.0f64;
            let mut p1 = 0.0f64;
            for dy in 0..BLOCK_SIZE {
                let row = (y0 + dy) * wu + x0;
                for dx in 0..BLOCK_SIZE {
                    let i = (row + dx) * 4;
                    let y_val = 0.299 * f64::from(rgba[i])
                        + 0.587 * f64::from(rgba[i + 1])
                        + 0.114 * f64::from(rgba[i + 2]);
                    let k = dy * BLOCK_SIZE + dx;
                    p0 += y_val * basis.d0[k];
                    p1 += y_val * basis.d1[k];
                }
            }
            let cell = (by & 15) * GRID_DIM + (bx & 15);
            votes[cell][0] += p0;
            votes[cell][1] += p1;
            counts[cell] += 1;
        }
    }

    let min_copies = counts.iter().copied().min().unwrap_or(0);
    if min_copies == 0 {
        return None;
    }

    let words = swm1_mask_words(key);

    // Check unshifted phase (0, 0) first, then scan the remaining 255 cyclic offsets.
    for phase_y in 0..GRID_DIM {
        for phase_x in 0..GRID_DIM {
            let mut frame = [0u8; SWM1_FRAME_BYTES];
            let mut mag_sum = 0.0f64;
            for slot in 0..SWM1_FRAME_BITS {
                let cell_idx = slot >> 1;
                let pair = slot & 1;
                let cy = cell_idx / GRID_DIM;
                let cx = cell_idx % GRID_DIM;
                let src_cell = ((cy + phase_y) & 15) * GRID_DIM + ((cx + phase_x) & 15);
                let v = votes[src_cell][pair];
                let c = f64::from(counts[src_cell]);
                mag_sum += v.abs() / c;
                let raw_bit = u8::from(v >= 0.0);
                let decoded_bit = raw_bit ^ mask_bit_at(&words, slot);
                if decoded_bit != 0 {
                    frame[slot >> 3] |= 1 << (7 - (slot & 7));
                }
            }

            if frame[0..4] != SWM1_MAGIC {
                continue;
            }
            let len = frame[4] as usize;
            if len == 0 || len > SWM1_MAX_PAYLOAD_BYTES {
                continue;
            }
            if frame[5 + len..60].iter().any(|&b| b != 0) {
                continue;
            }
            let expected_crc = swm1_crc32(&frame[0..60]);
            let actual_crc = u32::from_be_bytes([frame[60], frame[61], frame[62], frame[63]]);
            if actual_crc != expected_crc {
                continue;
            }
            let Ok(payload) = std::str::from_utf8(&frame[5..5 + len]) else {
                continue;
            };
            let confidence = ((mag_sum / SWM1_FRAME_BITS as f64) / 9.0).clamp(0.0, 1.0);
            return Some(InvisibleWatermarkDetection {
                payload: payload.to_owned(),
                confidence,
                redundant_copies: min_copies,
                phase_offset: (phase_x, phase_y),
            });
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_gradient_rgba(w: u32, h: u32) -> Vec<u8> {
        let mut rgba = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                rgba[i] = ((x * 255) / w.max(1)) as u8;
                rgba[i + 1] = ((y * 255) / h.max(1)) as u8;
                rgba[i + 2] = (((x + y) * 127) / (w + h).max(1)) as u8;
                rgba[i + 3] = 255;
            }
        }
        rgba
    }

    #[test]
    fn visible_watermark_renders_pixels_for_all_layouts_and_extreme_angles() {
        for layout in [
            WatermarkLayout::BottomRight,
            WatermarkLayout::BottomLeft,
            WatermarkLayout::TopRight,
            WatermarkLayout::TopLeft,
            WatermarkLayout::Center,
            WatermarkLayout::DiagonalTile,
        ] {
            let opts = VisibleWatermarkOptions {
                text: "© Saier".to_owned(),
                layout,
                font_size: 28.0,
                opacity: 0.5,
                color_srgb: [1.0, 1.0, 1.0, 1.0],
                outline: true,
                angle_deg: -25.0,
            };
            let tiles = render_visible_watermark_tiles(640, 480, &opts).unwrap();
            assert!(!tiles.is_empty(), "layout {layout:?} should produce tiles");
            let mut non_zero = 0usize;
            for buf in tiles.values() {
                for ly in 0..TILE_SIZE {
                    for lx in 0..TILE_SIZE {
                        if buf.get_pixel(lx, ly)[3] > 0 {
                            non_zero += 1;
                        }
                    }
                }
            }
            assert!(
                non_zero > 50,
                "layout {layout:?} should render visible pixels, got {non_zero}"
            );
        }

        // Long CJK signature at extreme ±60° angles must succeed and render densely.
        for angle in [-60.0f32, 60.0] {
            let opts = VisibleWatermarkOptions {
                text: "© Saier 云绘作品版权所有 禁止盗图".to_owned(),
                layout: WatermarkLayout::DiagonalTile,
                font_size: 26.0,
                opacity: 0.45,
                color_srgb: [1.0, 1.0, 1.0, 1.0],
                outline: true,
                angle_deg: angle,
            };
            let tiles = render_visible_watermark_tiles(800, 600, &opts).unwrap();
            assert!(!tiles.is_empty(), "angle {angle} should produce tiles");
        }

        // Oversized canvas is rejected gracefully before allocating.
        let opts = VisibleWatermarkOptions::default();
        assert!(render_visible_watermark_tiles(20_000, 20_000, &opts).is_err());
    }

    #[test]
    fn invisible_watermark_roundtrips_gradient_white_black_and_cjk() {
        let mut grad = make_gradient_rgba(256, 256);
        let stats =
            embed_invisible_watermark_rgba(&mut grad, 256, 256, "© Saier 云绘", "", 0.5).unwrap();
        assert_eq!(stats.redundant_copies, 4);
        let det = extract_invisible_watermark_rgba(&grad, 256, 256, "").unwrap();
        assert_eq!(det.payload, "© Saier 云绘");
        assert_eq!(det.phase_offset, (0, 0));
        assert!(det.confidence > 0.3);

        let mut white = vec![255u8; 128 * 128 * 4];
        embed_invisible_watermark_rgba(&mut white, 128, 128, "white-ok", "", 0.5).unwrap();
        assert_eq!(
            extract_invisible_watermark_rgba(&white, 128, 128, "")
                .unwrap()
                .payload,
            "white-ok"
        );

        let mut black = vec![0u8; 128 * 128 * 4];
        for px in black.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        embed_invisible_watermark_rgba(&mut black, 128, 128, "black-ok", "", 0.5).unwrap();
        assert_eq!(
            extract_invisible_watermark_rgba(&black, 128, 128, "")
                .unwrap()
                .payload,
            "black-ok"
        );

        // Leading UTF-8 BOM must be preserved verbatim.
        let bom_payload = "\u{FEFF}云";
        let mut bom_img = make_gradient_rgba(128, 128);
        embed_invisible_watermark_rgba(&mut bom_img, 128, 128, bom_payload, "", 0.5).unwrap();
        assert_eq!(
            extract_invisible_watermark_rgba(&bom_img, 128, 128, "")
                .unwrap()
                .payload,
            bom_payload
        );
    }

    #[test]
    fn invisible_watermark_never_false_succeeds_or_mutates_on_failure() {
        // Codex repro #1: opaque white 128x128 with black square covering 31..=91.
        let mut img_base = vec![255u8; 128 * 128 * 4];
        for y in 31..=91usize {
            for x in 31..=91usize {
                let i = (y * 128 + x) * 4;
                img_base[i] = 0;
                img_base[i + 1] = 0;
                img_base[i + 2] = 0;
                img_base[i + 3] = 255;
            }
        }
        for strength in [0.15, 0.50, 1.00] {
            let mut buf = img_base.clone();
            match embed_invisible_watermark_rgba(&mut buf, 128, 128, "@saier", "", strength) {
                Ok(_) => {
                    let det = extract_invisible_watermark_rgba(&buf, 128, 128, "")
                        .expect("Ok embed must immediately extract");
                    assert_eq!(det.payload, "@saier");
                }
                Err(_) => {
                    assert_eq!(buf, img_base, "failed embed must leave buffer unchanged");
                }
            }
        }

        // Codex repro #14: single alpha=239 pixel breaks coverage and must leave buffer untouched.
        let mut partial = vec![255u8; 128 * 128 * 4];
        partial[3] = 239;
        let snapshot = partial.clone();
        assert!(embed_invisible_watermark_rgba(&mut partial, 128, 128, "@saier", "", 0.5).is_err());
        assert_eq!(partial, snapshot);
    }

    #[test]
    fn invisible_watermark_rejects_unwatermarked_wrong_key_and_limits() {
        let plain = make_gradient_rgba(256, 256);
        assert!(extract_invisible_watermark_rgba(&plain, 256, 256, "").is_none());

        let mut marked = plain.clone();
        embed_invisible_watermark_rgba(&mut marked, 256, 256, "@artist", "secret-42", 0.5).unwrap();
        assert!(extract_invisible_watermark_rgba(&marked, 256, 256, "").is_none());
        assert!(extract_invisible_watermark_rgba(&marked, 256, 256, "wrong-key").is_none());
        assert_eq!(
            extract_invisible_watermark_rgba(&marked, 256, 256, "secret-42")
                .unwrap()
                .payload,
            "@artist"
        );

        let mut small = make_gradient_rgba(128, 128);
        let too_long_payload = "a".repeat(SWM1_MAX_PAYLOAD_BYTES + 1);
        let too_long_key = "k".repeat(SWM1_MAX_KEY_BYTES + 1);
        assert!(
            embed_invisible_watermark_rgba(&mut small, 128, 128, &too_long_payload, "", 0.5)
                .is_err()
        );
        assert!(embed_invisible_watermark_rgba(&mut small, 128, 128, "", "", 0.5).is_err());
        assert!(
            embed_invisible_watermark_rgba(&mut small, 128, 128, "ok", &too_long_key, 0.5).is_err()
        );
        assert!(extract_invisible_watermark_rgba(&small, 128, 128, &too_long_key).is_none());
    }

    #[test]
    fn invisible_watermark_survives_aligned_crop_and_quantization_noise() {
        let (w, h) = (256u32, 256u32);
        let mut img = make_gradient_rgba(w, h);
        embed_invisible_watermark_rgba(&mut img, w, h, "crop-safe", "k", 0.6).unwrap();

        let (cw, ch) = (192u32, 192u32);
        let mut cropped = vec![0u8; (cw * ch * 4) as usize];
        for y in 0..ch {
            for x in 0..cw {
                let si = (((y + 24) * w + (x + 16)) * 4) as usize;
                let di = ((y * cw + x) * 4) as usize;
                cropped[di..di + 4].copy_from_slice(&img[si..si + 4]);
            }
        }
        let det = extract_invisible_watermark_rgba(&cropped, cw, ch, "k").unwrap();
        assert_eq!(det.payload, "crop-safe");
        assert_eq!(det.phase_offset, (14, 13));

        let mut noisy = img.clone();
        let mut state = 0x1234_5678u32;
        for px in noisy.as_chunks_mut::<4>().0 {
            for c in &mut px[0..3] {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let delta = ((state >> 28) % 5) as i32 - 2;
                *c = (i32::from(*c) + delta).clamp(0, 255) as u8;
            }
        }
        assert_eq!(
            extract_invisible_watermark_rgba(&noisy, w, h, "k")
                .unwrap()
                .payload,
            "crop-safe"
        );
    }

    #[test]
    fn invisible_watermark_golden_vector_and_pixel_parity_fixture() {
        let frame = swm1_build_frame("© Saier 云绘").unwrap();
        let crc = swm1_crc32(&frame[0..60]);
        let bits = swm1_build_masked_bits("© Saier 云绘", "saier-test").unwrap();
        let mut first8 = [0u8; 8];
        for (i, &bit) in bits[0..64].iter().enumerate() {
            if bit != 0 {
                first8[i >> 3] |= 1 << (7 - (i & 7));
            }
        }
        let mask_words = swm1_mask_words("saier-test");

        // Exact cross-platform golden vector checked identically in test/watermark-invisible.test.ts.
        assert_eq!(crc, 0x0843_02E4);
        assert_eq!(mask_words[0], 0xE052_B79B);
        assert_eq!(mask_words[1], 0x2A88_AA8F);
        assert_eq!(first8, [138, 186, 7, 54, 254, 151, 184, 116]);

        // Near-rounding-boundary fixture (Codex #8) ensuring f64 bit-exact pixel parity with TS.
        let mut boundary = vec![128u8; 128 * 128 * 4];
        for px in boundary.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        boundary[4] = 169;
        boundary[5] = 207;
        boundary[6] = 128;
        embed_invisible_watermark_rgba(&mut boundary, 128, 128, "@saier", "", 0.7).unwrap();
        let det = extract_invisible_watermark_rgba(&boundary, 128, 128, "").unwrap();
        assert_eq!(det.payload, "@saier");
        let p42_idx = (2 * 128 + 4) * 4;
        let p42 = [
            boundary[p42_idx],
            boundary[p42_idx + 1],
            boundary[p42_idx + 2],
        ];
        let buf_crc = swm1_crc32(&boundary);
        assert_eq!(p42, [125, 125, 125]);
        assert_eq!(buf_crc, 0x2E36_DFC6);
        assert!((det.confidence - 1.0).abs() < 1e-12);
    }
}
