//! Lightweight zero-dependency WebAssembly kernel matching `@saier/core` RGBA8
//! dab rasterization and weighted premultiplied region sampling bit-for-bit.

use std::alloc::{alloc, dealloc, Layout};
use std::f64::consts::PI;

pub const SAIER_WASM_ABI_VERSION: u32 = 1;

pub const MODE_SOURCE_OVER: u32 = 0;
pub const MODE_ERASE: u32 = 1;
pub const MODE_LOCK_ALPHA: u32 = 2;
pub const MODE_MAX_ALPHA: u32 = 3;

pub const FLAG_BINARY_MODE: u32 = 1 << 2;
pub const FLAG_BINARY_SINGLE_PIXEL: u32 = 1 << 3;
pub const FLAG_LEGACY_SAMPLING: u32 = 1 << 4;
pub const FLAG_NO_DAB: u32 = 1 << 5;

pub const TIP_ROUND: u32 = 0;
pub const TIP_TEXTURED_ROUND: u32 = 1;
pub const TIP_CHISEL: u32 = 2;
pub const TIP_FLAT_BRISTLE: u32 = 3;
pub const TIP_CHARCOAL_ROUGH: u32 = 4;
pub const TIP_SPECKLE: u32 = 5;
pub const TIP_BITMAP: u32 = 6;

pub const PAPER_NONE: u32 = 0;
pub const PAPER_COLD_PRESS: u32 = 1;
pub const PAPER_ROUGH: u32 = 2;
pub const PAPER_LINEN: u32 = 3;
pub const PAPER_WATERCOLOR_COTTON: u32 = 4;
pub const PAPER_CANVAS_WEAVE: u32 = 5;
pub const PAPER_BITMAP: u32 = 6;
pub const PAPER_CUSTOM_PROC: u32 = 7;

/// ABI-stable parameter struct shared between JS `DataView` and Rust `wasm32`.
///
/// Total size: 200 bytes (all `f64` fields first for natural 8-byte alignment).
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct WasmDabParams {
    pub dab_x: f64,
    pub dab_y: f64,
    pub radius: f64,
    pub cos_rot: f64,
    pub sin_rot: f64,
    pub roundness: f64,
    pub hardness: f64,
    pub coverage_alpha: f64,
    pub dab_r: f64,
    pub dab_g: f64,
    pub dab_b: f64,
    pub tip_tex_strength: f64,
    pub wet_edge: f64,
    pub paper_strength: f64,
    pub paper_scale: f64,
    pub paper_tex_scale: f64,
    pub paper_contrast: f64,
    pub paper_min: f64,
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    pub mode_flags: u32,
    pub tip_shape: u32,
    pub tip_seed: i32,
    pub tip_bmp_w: u32,
    pub tip_bmp_h: u32,
    pub paper_kind: u32,
    pub paper_seed: i32,
    pub paper_bmp_w: u32,
    pub paper_bmp_h: u32,
    pub _pad: u32,
}

#[no_mangle]
pub extern "C" fn saier_wasm_abi_version() -> u32 {
    SAIER_WASM_ABI_VERSION
}

/// Allocates `len` bytes with 8-byte alignment inside WASM linear memory.
///
/// # Safety
/// Callers must pair every non-null allocation with [`saier_wasm_dealloc`] using the same `len`.
#[no_mangle]
pub extern "C" fn saier_wasm_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::null_mut();
    }
    let Ok(layout) = Layout::from_size_align(len, 8) else {
        return std::ptr::null_mut();
    };
    unsafe { alloc(layout) }
}

/// Frees a buffer previously allocated by [`saier_wasm_alloc`].
///
/// # Safety
/// `ptr` must have been returned by [`saier_wasm_alloc`] with the exact same `len`.
#[no_mangle]
pub unsafe extern "C" fn saier_wasm_dealloc(ptr: *mut u8, len: usize) {
    if ptr.is_null() || len == 0 {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(len, 8) {
        dealloc(ptr, layout);
    }
}

/// Rasterizes a single dab into a contiguous premultiplied RGBA8 sub-rect buffer.
///
/// # Safety
/// `params_ptr` must reference a valid [`WasmDabParams`]. `buf_ptr` must point to at least
/// `width * height * 4` mutable bytes. Optional bitmap pointers must be valid when their
/// dimensions are non-zero.
#[no_mangle]
pub unsafe extern "C" fn saier_wasm_rasterize_dab_rgba8(
    params_ptr: *const WasmDabParams,
    buf_ptr: *mut u8,
    tip_bmp_ptr: *const u8,
    paper_bmp_ptr: *const u8,
) {
    if params_ptr.is_null() || buf_ptr.is_null() {
        return;
    }
    let params = &*params_ptr;
    let pixel_count = match params.width.checked_mul(params.height) {
        Some(n) => n as usize,
        None => return,
    };
    let byte_len = match pixel_count.checked_mul(4) {
        Some(n) => n,
        None => return,
    };
    if byte_len == 0 || params.coverage_alpha <= 0.0 {
        return;
    }
    let buf = std::slice::from_raw_parts_mut(buf_ptr, byte_len);
    let tip_bmp = optional_slice(tip_bmp_ptr, params.tip_bmp_w, params.tip_bmp_h);
    let paper_bmp = optional_slice(paper_bmp_ptr, params.paper_bmp_w, params.paper_bmp_h);
    rasterize_dab_rgba8(params, buf, tip_bmp, paper_bmp);
}

/// Computes the weighted premultiplied average over a contiguous RGBA8 sub-rect buffer
/// and writes straight `[r, g, b, a]` `f64` values to `out_rgba_ptr`.
///
/// # Safety
/// `params_ptr` must reference a valid [`WasmDabParams`]. `buf_ptr` must point to at least
/// `width * height * 4` readable bytes. `out_rgba_ptr` must point to 4 writable `f64` slots.
#[no_mangle]
pub unsafe extern "C" fn saier_wasm_sample_region_rgba8(
    params_ptr: *const WasmDabParams,
    buf_ptr: *const u8,
    tip_bmp_ptr: *const u8,
    paper_bmp_ptr: *const u8,
    out_rgba_ptr: *mut f64,
) {
    if out_rgba_ptr.is_null() {
        return;
    }
    let out = std::slice::from_raw_parts_mut(out_rgba_ptr, 4);
    out.copy_from_slice(&[0.0, 0.0, 0.0, 0.0]);
    if params_ptr.is_null() || buf_ptr.is_null() {
        return;
    }
    let params = &*params_ptr;
    let pixel_count = match params.width.checked_mul(params.height) {
        Some(n) => n as usize,
        None => return,
    };
    let byte_len = match pixel_count.checked_mul(4) {
        Some(n) => n,
        None => return,
    };
    if byte_len == 0 {
        return;
    }
    let buf = std::slice::from_raw_parts(buf_ptr, byte_len);
    let tip_bmp = optional_slice(tip_bmp_ptr, params.tip_bmp_w, params.tip_bmp_h);
    let paper_bmp = optional_slice(paper_bmp_ptr, params.paper_bmp_w, params.paper_bmp_h);
    let avg = sample_region_rgba8(params, buf, tip_bmp, paper_bmp);
    out.copy_from_slice(&avg);
}

unsafe fn optional_slice<'a>(ptr: *const u8, w: u32, h: u32) -> &'a [u8] {
    if ptr.is_null() || w == 0 || h == 0 {
        return &[];
    }
    match w.checked_mul(h) {
        Some(len) => std::slice::from_raw_parts(ptr, len as usize),
        None => &[],
    }
}

pub fn rasterize_dab_rgba8(
    params: &WasmDabParams,
    buf: &mut [u8],
    tip_bmp: &[u8],
    paper_bmp: &[u8],
) {
    let width = params.width as usize;
    let height = params.height as usize;
    if width == 0 || height == 0 || buf.len() < width * height * 4 {
        return;
    }
    let coverage_alpha = params.coverage_alpha;
    if coverage_alpha <= 0.0 {
        return;
    }

    let mode = params.mode_flags & 0x3;
    let binary_mode = (params.mode_flags & FLAG_BINARY_MODE) != 0;
    let binary_single_pixel = (params.mode_flags & FLAG_BINARY_SINGLE_PIXEL) != 0;
    let radius = params.radius;
    if !binary_single_pixel && radius <= 0.0 {
        return;
    }
    let inv_radius = if radius > 0.0 { 1.0 / radius } else { 0.0 };
    let edge_size = if radius > 0.0 { 0.5 / radius } else { 0.0 };
    let roundness = clamp_range(params.roundness, 0.05, 1.0);
    let inv_roundness = 1.0 / roundness;
    let hardness = clamp01(params.hardness);
    let wet_edge = clamp01(params.wet_edge);
    let paper_strength = clamp01(params.paper_strength);
    let has_paper = params.paper_kind != PAPER_NONE && paper_strength > 0.0;
    let dab_r = clamp01(params.dab_r);
    let dab_g = clamp01(params.dab_g);
    let dab_b = clamp01(params.dab_b);
    let cos = params.cos_rot;
    let sin = params.sin_rot;

    // Fast specialized path for standard round tips (zero per-pixel branch, zero sqrt inside interior).
    if params.tip_shape == TIP_ROUND
        && !binary_single_pixel
        && !binary_mode
        && wet_edge <= 0.0
        && !has_paper
    {
        let outer = 1.0 + edge_size;
        let outer_sq = outer * outer;
        let inner = if hardness == 0.0 {
            (1.0 - edge_size).max(0.0)
        } else {
            (1.0 - hardness).max(0.0)
        };
        let inner_sq = inner * inner;
        let inv_span = 1.0 / (outer - inner).max(0.000_001);
        rasterize_round_fast(
            params,
            buf,
            mode,
            inv_radius,
            inv_roundness,
            outer,
            outer_sq,
            inner_sq,
            inv_span,
            coverage_alpha,
            dab_r,
            dab_g,
            dab_b,
            cos,
            sin,
        );
        return;
    }

    for row in 0..height {
        let py = (params.origin_y + row as i32) as f64 + 0.5;
        let dy = py - params.dab_y;
        let row_offset = row * width * 4;

        for col in 0..width {
            let px = (params.origin_x + col as i32) as f64 + 0.5;
            let coverage = if binary_single_pixel {
                1.0
            } else {
                let dx = px - params.dab_x;
                let rx = (dx * cos - dy * sin) * inv_radius;
                let ry = (dx * sin + dy * cos) * inv_radius;
                sample_tip_alpha(params, tip_bmp, rx, ry, inv_roundness, hardness, edge_size)
            };
            if coverage <= 0.0 {
                continue;
            }

            let mut adjusted = if wet_edge > 0.0 {
                apply_wet_edge(coverage, wet_edge)
            } else {
                coverage
            };
            if has_paper {
                let grain = sample_paper(params, paper_bmp, px, py);
                adjusted *= 1.0 - paper_strength + grain * paper_strength;
            }
            let clamped = clamp01(adjusted);
            let final_cov = if binary_mode {
                if clamped >= 0.5 {
                    1.0
                } else {
                    0.0
                }
            } else {
                clamped
            };
            if final_cov <= 0.0 {
                continue;
            }

            let src_alpha = final_cov * coverage_alpha;
            let off = row_offset + col * 4;

            match mode {
                MODE_ERASE => {
                    let inv = 1.0 - src_alpha;
                    buf[off] = to_byte((buf[off] as f64 / 255.0) * inv);
                    buf[off + 1] = to_byte((buf[off + 1] as f64 / 255.0) * inv);
                    buf[off + 2] = to_byte((buf[off + 2] as f64 / 255.0) * inv);
                    buf[off + 3] = to_byte((buf[off + 3] as f64 / 255.0) * inv);
                }
                MODE_LOCK_ALPHA => {
                    let dst_alpha = buf[off + 3] as f64;
                    if dst_alpha <= 0.0 {
                        continue;
                    }
                    let inv = 1.0 - src_alpha;
                    let keep = src_alpha * dst_alpha;
                    buf[off] = to_byte((buf[off] as f64 * inv + dab_r * keep) / 255.0);
                    buf[off + 1] = to_byte((buf[off + 1] as f64 * inv + dab_g * keep) / 255.0);
                    buf[off + 2] = to_byte((buf[off + 2] as f64 * inv + dab_b * keep) / 255.0);
                }
                MODE_MAX_ALPHA => {
                    let dst_alpha = buf[off + 3] as f64 / 255.0;
                    if src_alpha <= dst_alpha {
                        continue;
                    }
                    buf[off] = to_byte(dab_r * src_alpha);
                    buf[off + 1] = to_byte(dab_g * src_alpha);
                    buf[off + 2] = to_byte(dab_b * src_alpha);
                    buf[off + 3] = to_byte(src_alpha);
                }
                _ => {
                    let inv = 1.0 - src_alpha;
                    buf[off] = to_byte(dab_r * src_alpha + (buf[off] as f64 / 255.0) * inv);
                    buf[off + 1] = to_byte(dab_g * src_alpha + (buf[off + 1] as f64 / 255.0) * inv);
                    buf[off + 2] = to_byte(dab_b * src_alpha + (buf[off + 2] as f64 / 255.0) * inv);
                    buf[off + 3] = to_byte(src_alpha + (buf[off + 3] as f64 / 255.0) * inv);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rasterize_round_fast(
    params: &WasmDabParams,
    buf: &mut [u8],
    mode: u32,
    inv_radius: f64,
    inv_roundness: f64,
    outer: f64,
    outer_sq: f64,
    inner_sq: f64,
    inv_span: f64,
    coverage_alpha: f64,
    dab_r: f64,
    dab_g: f64,
    dab_b: f64,
    cos: f64,
    sin: f64,
) {
    let width = params.width as usize;
    let height = params.height as usize;
    let origin_x = params.origin_x;
    let origin_y = params.origin_y;
    let dab_x = params.dab_x;
    let dab_y = params.dab_y;
    let scaled_cos = cos * inv_radius;
    let scaled_sin = sin * inv_radius;
    let inv_255 = 1.0 / 255.0;

    macro_rules! round_loop {
        ($blend:expr) => {
            for row in 0..height {
                let dy = (origin_y + row as i32) as f64 + 0.5 - dab_y;
                let row_offset = row * width * 4;
                let neg_dy_sin = -dy * scaled_sin;
                let dy_cos = dy * scaled_cos;

                for col in 0..width {
                    let dx = (origin_x + col as i32) as f64 + 0.5 - dab_x;
                    let nx = dx * scaled_cos + neg_dy_sin;
                    let ny = (dx * scaled_sin + dy_cos) * inv_roundness;
                    let dist_sq = nx * nx + ny * ny;
                    if dist_sq >= outer_sq {
                        continue;
                    }
                    let src_alpha = if dist_sq <= inner_sq {
                        coverage_alpha
                    } else {
                        ((outer - dist_sq.sqrt()) * inv_span).clamp(0.0, 1.0) * coverage_alpha
                    };
                    let off = row_offset + col * 4;
                    $blend(buf, off, src_alpha, dab_r, dab_g, dab_b, inv_255);
                }
            }
        };
    }

    match mode {
        MODE_ERASE => round_loop!(blend_erase),
        MODE_LOCK_ALPHA => round_loop!(blend_lock_alpha),
        MODE_MAX_ALPHA => round_loop!(blend_max_alpha),
        _ => round_loop!(blend_source_over),
    }
}

#[inline(always)]
fn blend_source_over(
    buf: &mut [u8],
    off: usize,
    src_alpha: f64,
    r: f64,
    g: f64,
    b: f64,
    inv_255: f64,
) {
    let inv = 1.0 - src_alpha;
    buf[off] = to_byte(r * src_alpha + (buf[off] as f64 * inv_255) * inv);
    buf[off + 1] = to_byte(g * src_alpha + (buf[off + 1] as f64 * inv_255) * inv);
    buf[off + 2] = to_byte(b * src_alpha + (buf[off + 2] as f64 * inv_255) * inv);
    buf[off + 3] = to_byte(src_alpha + (buf[off + 3] as f64 * inv_255) * inv);
}

#[inline(always)]
fn blend_erase(
    buf: &mut [u8],
    off: usize,
    src_alpha: f64,
    _r: f64,
    _g: f64,
    _b: f64,
    inv_255: f64,
) {
    let inv = 1.0 - src_alpha;
    buf[off] = to_byte((buf[off] as f64 * inv_255) * inv);
    buf[off + 1] = to_byte((buf[off + 1] as f64 * inv_255) * inv);
    buf[off + 2] = to_byte((buf[off + 2] as f64 * inv_255) * inv);
    buf[off + 3] = to_byte((buf[off + 3] as f64 * inv_255) * inv);
}

#[inline(always)]
fn blend_lock_alpha(
    buf: &mut [u8],
    off: usize,
    src_alpha: f64,
    r: f64,
    g: f64,
    b: f64,
    inv_255: f64,
) {
    let dst_alpha = buf[off + 3] as f64;
    if dst_alpha <= 0.0 {
        return;
    }
    let inv = 1.0 - src_alpha;
    let keep = src_alpha * dst_alpha;
    buf[off] = to_byte((buf[off] as f64 * inv + r * keep) * inv_255);
    buf[off + 1] = to_byte((buf[off + 1] as f64 * inv + g * keep) * inv_255);
    buf[off + 2] = to_byte((buf[off + 2] as f64 * inv + b * keep) * inv_255);
}

#[inline(always)]
fn blend_max_alpha(
    buf: &mut [u8],
    off: usize,
    src_alpha: f64,
    r: f64,
    g: f64,
    b: f64,
    inv_255: f64,
) {
    let dst_alpha = buf[off + 3] as f64 * inv_255;
    if src_alpha <= dst_alpha {
        return;
    }
    buf[off] = to_byte(r * src_alpha);
    buf[off + 1] = to_byte(g * src_alpha);
    buf[off + 2] = to_byte(b * src_alpha);
    buf[off + 3] = to_byte(src_alpha);
}

pub fn sample_region_rgba8(
    params: &WasmDabParams,
    buf: &[u8],
    tip_bmp: &[u8],
    paper_bmp: &[u8],
) -> [f64; 4] {
    let width = params.width as usize;
    let height = params.height as usize;
    if width == 0 || height == 0 || buf.len() < width * height * 4 {
        return [0.0, 0.0, 0.0, 0.0];
    }

    let has_dab = (params.mode_flags & FLAG_NO_DAB) == 0;
    let legacy_sampling = (params.mode_flags & FLAG_LEGACY_SAMPLING) != 0;
    let binary_mode = has_dab && !legacy_sampling && (params.mode_flags & FLAG_BINARY_MODE) != 0;
    let binary_single_pixel = binary_mode && params.radius > 0.0 && params.radius < 0.75;
    let radius = params.radius;
    if has_dab && radius <= 0.0 {
        return [0.0, 0.0, 0.0, 0.0];
    }

    let inv_radius = if radius > 0.0 { 1.0 / radius } else { 0.0 };
    let edge_size = if radius > 0.0 { 0.5 / radius } else { 0.0 };
    let roundness = if legacy_sampling {
        1.0
    } else {
        clamp_range(params.roundness, 0.05, 1.0)
    };
    let inv_roundness = 1.0 / roundness;
    let hardness = clamp01(params.hardness);
    let wet_edge = if binary_mode {
        clamp01(params.wet_edge)
    } else {
        0.0
    };
    let paper_strength = if binary_mode {
        clamp01(params.paper_strength)
    } else {
        0.0
    };
    let has_paper = binary_mode && params.paper_kind != PAPER_NONE && paper_strength > 0.0;
    let anchor_x = params.dab_x.floor() as i32;
    let anchor_y = params.dab_y.floor() as i32;
    let cos = params.cos_rot;
    let sin = params.sin_rot;

    let mut weight_sum = 0.0_f64;
    let mut alpha_sum = 0.0_f64;
    let mut r_sum = 0.0_f64;
    let mut g_sum = 0.0_f64;
    let mut b_sum = 0.0_f64;

    if has_dab && params.tip_shape == TIP_ROUND && !binary_mode {
        let outer = 1.0 + edge_size;
        let outer_sq = outer * outer;
        let inner = if hardness == 0.0 {
            (1.0 - edge_size).max(0.0)
        } else {
            (1.0 - hardness).max(0.0)
        };
        let inner_sq = inner * inner;
        let inv_span = 1.0 / (outer - inner).max(0.000_001);
        let scaled_cos = cos * inv_radius;
        let scaled_sin = sin * inv_radius;
        let inv_255 = 1.0 / 255.0;

        for row in 0..height {
            let dy = (params.origin_y + row as i32) as f64 + 0.5 - params.dab_y;
            let neg_dy_sin = -dy * scaled_sin;
            let dy_cos = dy * scaled_cos;
            let row_offset = row * width * 4;

            for col in 0..width {
                let dx = (params.origin_x + col as i32) as f64 + 0.5 - params.dab_x;
                let nx = dx * scaled_cos + neg_dy_sin;
                let ny = (dx * scaled_sin + dy_cos) * inv_roundness;
                let dist_sq = nx * nx + ny * ny;
                if dist_sq >= outer_sq {
                    continue;
                }
                let weight = if dist_sq <= inner_sq {
                    1.0
                } else {
                    ((outer - dist_sq.sqrt()) * inv_span).clamp(0.0, 1.0)
                };
                let off = row_offset + col * 4;
                let alpha = buf[off + 3] as f64 * inv_255;
                weight_sum += weight;
                alpha_sum += alpha * weight;
                if alpha <= 0.0 {
                    continue;
                }
                r_sum += (buf[off] as f64 * inv_255) * weight;
                g_sum += (buf[off + 1] as f64 * inv_255) * weight;
                b_sum += (buf[off + 2] as f64 * inv_255) * weight;
            }
        }

        if weight_sum <= 0.0 || alpha_sum <= 0.0 {
            return [0.0, 0.0, 0.0, 0.0];
        }
        return [
            clamp01(r_sum / alpha_sum),
            clamp01(g_sum / alpha_sum),
            clamp01(b_sum / alpha_sum),
            clamp01(alpha_sum / weight_sum),
        ];
    }

    for row in 0..height {
        let doc_y = params.origin_y + row as i32;
        let py = doc_y as f64 + 0.5;
        let dy = py - params.dab_y;
        let row_offset = row * width * 4;

        for col in 0..width {
            let doc_x = params.origin_x + col as i32;
            let weight = if !has_dab {
                1.0
            } else {
                let px = doc_x as f64 + 0.5;
                let mut cov = if binary_single_pixel {
                    if doc_x == anchor_x && doc_y == anchor_y {
                        1.0
                    } else {
                        0.0
                    }
                } else {
                    let dx = px - params.dab_x;
                    let rx = (dx * cos - dy * sin) * inv_radius;
                    let ry = (dx * sin + dy * cos) * inv_radius;
                    sample_tip_alpha(params, tip_bmp, rx, ry, inv_roundness, hardness, edge_size)
                };
                if binary_mode && cov > 0.0 {
                    if wet_edge > 0.0 {
                        cov = apply_wet_edge(cov, wet_edge);
                    }
                    if has_paper {
                        let grain = sample_paper(params, paper_bmp, px, py);
                        cov *= 1.0 - paper_strength + grain * paper_strength;
                    }
                    cov = if clamp01(cov) >= 0.5 { 1.0 } else { 0.0 };
                }
                cov
            };
            if weight <= 0.0 {
                continue;
            }

            let off = row_offset + col * 4;
            let alpha = buf[off + 3] as f64 / 255.0;
            weight_sum += weight;
            alpha_sum += alpha * weight;
            if alpha <= 0.0 {
                continue;
            }
            r_sum += (buf[off] as f64 / 255.0) * weight;
            g_sum += (buf[off + 1] as f64 / 255.0) * weight;
            b_sum += (buf[off + 2] as f64 / 255.0) * weight;
        }
    }

    if weight_sum <= 0.0 || alpha_sum <= 0.0 {
        return [0.0, 0.0, 0.0, 0.0];
    }

    [
        clamp01(r_sum / alpha_sum),
        clamp01(g_sum / alpha_sum),
        clamp01(b_sum / alpha_sum),
        clamp01(alpha_sum / weight_sum),
    ]
}

fn sample_tip_alpha(
    params: &WasmDabParams,
    tip_bmp: &[u8],
    x: f64,
    y: f64,
    inv_roundness: f64,
    hardness: f64,
    edge_size: f64,
) -> f64 {
    let nx = x;
    let ny = y * inv_roundness;

    if params.tip_shape == TIP_BITMAP {
        return sample_bitmap_tip(
            tip_bmp,
            params.tip_bmp_w as usize,
            params.tip_bmp_h as usize,
            nx,
            ny,
            hardness,
            edge_size,
        );
    }

    if params.tip_shape == TIP_ROUND {
        let outer = 1.0 + edge_size;
        let dist_sq = nx * nx + ny * ny;
        if dist_sq >= outer * outer {
            return 0.0;
        }
        let inner = if hardness == 0.0 {
            (1.0 - edge_size).max(0.0)
        } else {
            (1.0 - hardness).max(0.0)
        };
        if dist_sq <= inner * inner {
            return 1.0;
        }
        return clamp01((outer - dist_sq.sqrt()) / (outer - inner).max(0.000_001));
    }

    let distance = match params.tip_shape {
        TIP_CHISEL => (nx.abs() / 0.95).max(ny.abs() / 0.32),
        TIP_FLAT_BRISTLE => (nx.abs() / 0.96).max(ny.abs() / 0.36),
        _ => (nx * nx + ny * ny).sqrt(),
    };

    let mut alpha = edge_coverage(distance, hardness, edge_size);
    let seed = params.tip_seed;

    match params.tip_shape {
        TIP_TEXTURED_ROUND if alpha > 0.0 => {
            let grain = grain_at(nx, ny, seed);
            let strength = clamp01(params.tip_tex_strength);
            alpha *= (1.0 - strength) + strength * grain;
        }
        TIP_FLAT_BRISTLE if alpha > 0.0 => {
            let streak = bristle_at(nx, ny, seed);
            let strength = clamp01(params.tip_tex_strength);
            alpha *= (1.0 - strength) + strength * streak;
        }
        TIP_CHARCOAL_ROUGH if alpha > 0.0 => {
            let rough = charcoal_at(nx, ny, seed);
            let edge_jitter = (rough - 0.5) * 0.42;
            let shaped = edge_coverage(distance + edge_jitter, hardness, edge_size);
            alpha = shaped * (0.35 + rough * 0.65);
        }
        TIP_SPECKLE => {
            alpha = speckle_at(nx, ny, seed);
        }
        _ => {}
    }

    clamp01(alpha)
}

fn sample_bitmap_tip(
    data: &[u8],
    width: usize,
    height: usize,
    nx: f64,
    ny: f64,
    hardness: f64,
    edge_size: f64,
) -> f64 {
    if nx < -1.0 || nx > 1.0 || ny < -1.0 || ny > 1.0 || width == 0 || height == 0 {
        return 0.0;
    }
    if data.len() < width * height {
        return 0.0;
    }

    let u = ((nx + 1.0) * 0.5) * (width - 1) as f64;
    let v = ((ny + 1.0) * 0.5) * (height - 1) as f64;
    let x0 = (u.floor() as isize).clamp(0, width as isize - 1) as usize;
    let y0 = (v.floor() as isize).clamp(0, height as isize - 1) as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let fx = u - x0 as f64;
    let fy = v - y0 as f64;

    let a00 = data[y0 * width + x0] as f64 / 255.0;
    let a10 = data[y0 * width + x1] as f64 / 255.0;
    let a01 = data[y1 * width + x0] as f64 / 255.0;
    let a11 = data[y1 * width + x1] as f64 / 255.0;
    let top = a00 + (a10 - a00) * fx;
    let bottom = a01 + (a11 - a01) * fx;
    let mut alpha = top + (bottom - top) * fy;

    if hardness > 0.01 {
        alpha *= edge_coverage((nx * nx + ny * ny).sqrt(), hardness, edge_size);
    }
    clamp01(alpha)
}

fn sample_paper(params: &WasmDabParams, paper_bmp: &[u8], doc_x: f64, doc_y: f64) -> f64 {
    let safe_scale = clamp_range(params.paper_scale, 0.1, 16.0);
    let sx = doc_x / safe_scale;
    let sy = doc_y / safe_scale;

    if params.paper_kind == PAPER_BITMAP {
        let width = params.paper_bmp_w as usize;
        let height = params.paper_bmp_h as usize;
        if width == 0 || height == 0 || paper_bmp.len() < width * height {
            return 1.0;
        }
        let fx_floor = sx.floor();
        let fy_floor = sy.floor();
        let x0 = (fx_floor as i64).rem_euclid(width as i64) as usize;
        let y0 = (fy_floor as i64).rem_euclid(height as i64) as usize;
        let x1 = (x0 + 1) % width;
        let y1 = (y0 + 1) % height;
        let fx = sx - fx_floor;
        let fy = sy - fy_floor;

        let a00 = paper_bmp[y0 * width + x0] as f64 / 255.0;
        let a10 = paper_bmp[y0 * width + x1] as f64 / 255.0;
        let a01 = paper_bmp[y1 * width + x0] as f64 / 255.0;
        let a11 = paper_bmp[y1 * width + x1] as f64 / 255.0;
        let top = a00 + (a10 - a00) * fx;
        let bottom = a01 + (a11 - a01) * fx;
        return clamp01(top + (bottom - top) * fy);
    }

    let tex_scale = params.paper_tex_scale;
    let seed = params.paper_seed;
    let x = (sx / tex_scale).floor() as i32;
    let y = (sy / tex_scale).floor() as i32;
    let fine = hash2(sx.floor() as i32, sy.floor() as i32, seed);
    let coarse = smooth_noise(x, y, seed);

    let pattern = match params.paper_kind {
        PAPER_LINEN => ((sx * 0.9).sin() * (sy * 0.9).sin() + 1.0) * 0.5,
        PAPER_CANVAS_WEAVE => {
            ((sx * 0.72).sin() + 1.0) * 0.5 * 0.5 + ((sy * 0.72).sin() + 1.0) * 0.5 * 0.5
        }
        PAPER_WATERCOLOR_COTTON => smooth_noise(
            (sx / 22.0).floor() as i32,
            (sy / 22.0).floor() as i32,
            seed + 19,
        ),
        _ => 0.5,
    };

    let grain = clamp01(coarse * 0.62 + fine * 0.28 + pattern * 0.1);
    let shaped = grain.powf(1.0 + params.paper_contrast);
    clamp01(params.paper_min + shaped * (1.0 - params.paper_min))
}

fn edge_coverage(distance: f64, hardness: f64, edge_size: f64) -> f64 {
    let outer = 1.0 + edge_size;
    let inner = if hardness == 0.0 {
        (1.0 - edge_size).max(0.0)
    } else {
        (1.0 - hardness).max(0.0)
    };
    if distance <= inner {
        return 1.0;
    }
    if distance >= outer {
        return 0.0;
    }
    (outer - distance) / (outer - inner).max(0.000_001)
}

fn apply_wet_edge(coverage: f64, wet_edge: f64) -> f64 {
    let center_wash = coverage * (1.0 - wet_edge * 0.5);
    let edge_deposit = coverage * (1.0 - coverage) * wet_edge * 1.3;
    center_wash + edge_deposit
}

fn grain_at(x: f64, y: f64, seed: i32) -> f64 {
    let gx = ((x + 1.0) * 32.0).floor() as i32;
    let gy = ((y + 1.0) * 32.0).floor() as i32;
    let value = hash2(gx, gy, seed);
    0.25 + value * 0.75
}

fn bristle_at(x: f64, y: f64, seed: i32) -> f64 {
    let strand = ((x + 1.0) * 18.0).floor() as i32;
    let strand_bias = hash2(strand, 1, seed);
    let wave = (x * PI * 11.0 + strand_bias * 3.0).sin() * 0.5 + 0.5;
    let micro = hash2(
        ((x + 1.0) * 24.0).floor() as i32,
        ((y + 1.0) * 8.0).floor() as i32,
        seed + 37,
    );
    clamp01(0.2 + strand_bias * 0.35 + wave * 0.3 + micro * 0.25)
}

fn charcoal_at(x: f64, y: f64, seed: i32) -> f64 {
    let gx = ((x + 1.0) * 14.0).floor() as i32;
    let gy = ((y + 1.0) * 14.0).floor() as i32;
    let coarse = hash2(gx, gy, seed);
    let fine = hash2(
        ((x + 1.0) * 40.0).floor() as i32,
        ((y + 1.0) * 40.0).floor() as i32,
        seed + 91,
    );
    clamp01(coarse * 0.65 + fine * 0.35)
}

fn speckle_at(x: f64, y: f64, seed: i32) -> f64 {
    if x * x + y * y > 1.0 {
        return 0.0;
    }
    let mut max_alpha = 0.0_f64;
    for i in 0..9 {
        let angle = hash2(i, 1, seed) * PI * 2.0;
        let dist = hash2(i, 2, seed).sqrt() * 0.72;
        let cx = angle.cos() * dist;
        let cy = angle.sin() * dist;
        let r = 0.14 + hash2(i, 3, seed) * 0.14;
        let dx = x - cx;
        let dy = y - cy;
        let d = (dx * dx + dy * dy).sqrt() / r;
        if d < 1.0 {
            let a = 1.0 - d * d;
            if a > max_alpha {
                max_alpha = a;
            }
        }
    }
    clamp01(max_alpha)
}

fn smooth_noise(x: i32, y: i32, seed: i32) -> f64 {
    let corners = (hash2(x - 1, y - 1, seed)
        + hash2(x + 1, y - 1, seed)
        + hash2(x - 1, y + 1, seed)
        + hash2(x + 1, y + 1, seed))
        / 16.0;
    let sides = (hash2(x - 1, y, seed)
        + hash2(x + 1, y, seed)
        + hash2(x, y - 1, seed)
        + hash2(x, y + 1, seed))
        / 8.0;
    let center = hash2(x, y, seed) / 4.0;
    corners + sides + center
}

/// Exact JS-compatible 32-bit hash matching `packages/core/src/brush/{tips,paper}.ts`.
///
/// Uses `f64` multiply matching JavaScript IEEE-754 double arithmetic before `ToInt32`.
fn hash2(x: i32, y: i32, seed: i32) -> f64 {
    let sum =
        (x as f64) * 374_761_393.0 + (y as f64) * 668_265_263.0 + (seed as f64) * 1_442_695_041.0;
    let h0 = f64_to_i32_js(sum);
    let h1 = ((h0 ^ ((h0 as u32) >> 13) as i32) as f64) * 1_274_126_177.0;
    let h2 = f64_to_i32_js(h1);
    let h3 = h2 ^ ((h2 as u32) >> 16) as i32;
    ((h3 as u32) & 0xFFFF) as f64 / 65_535.0
}

#[inline]
fn f64_to_i32_js(v: f64) -> i32 {
    if !v.is_finite() || v == 0.0 {
        return 0;
    }
    // JavaScript ToInt32: trunc(v) mod 2^32, interpreted as signed i32.
    const TWO_32: f64 = 4_294_967_296.0;
    let mut rem = v.trunc() % TWO_32;
    if rem < 0.0 {
        rem += TWO_32;
    }
    (rem as u32) as i32
}

#[inline]
fn clamp_range(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

#[inline]
fn clamp01(value: f64) -> f64 {
    clamp_range(value, 0.0, 1.0)
}

#[inline]
fn to_byte(value: f64) -> u8 {
    // Matches JS `Math.round(Math.max(0, Math.min(1, value)) * 255)` (half toward +inf).
    (clamp01(value) * 255.0 + 0.5).floor() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_params(width: u32, height: u32) -> WasmDabParams {
        WasmDabParams {
            dab_x: width as f64 * 0.5,
            dab_y: height as f64 * 0.5,
            radius: 6.0,
            cos_rot: 1.0,
            sin_rot: 0.0,
            roundness: 1.0,
            hardness: 0.2,
            coverage_alpha: 1.0,
            dab_r: 1.0,
            dab_g: 0.2,
            dab_b: 0.1,
            tip_tex_strength: 0.5,
            wet_edge: 0.0,
            paper_strength: 0.0,
            paper_scale: 1.0,
            paper_tex_scale: 9.0,
            paper_contrast: 0.6,
            paper_min: 0.46,
            origin_x: 0,
            origin_y: 0,
            width,
            height,
            mode_flags: MODE_SOURCE_OVER,
            tip_shape: TIP_ROUND,
            tip_seed: 17,
            tip_bmp_w: 0,
            tip_bmp_h: 0,
            paper_kind: PAPER_NONE,
            paper_seed: 1729,
            paper_bmp_w: 0,
            paper_bmp_h: 0,
            _pad: 0,
        }
    }

    #[test]
    fn struct_size_matches_js_abi() {
        assert_eq!(std::mem::size_of::<WasmDabParams>(), 200);
        assert_eq!(std::mem::align_of::<WasmDabParams>(), 8);
    }

    #[test]
    fn rasterizes_all_composite_modes() {
        let mut params = base_params(16, 16);
        let mut buf = vec![0u8; 16 * 16 * 4];
        rasterize_dab_rgba8(&params, &mut buf, &[], &[]);
        let center = (8 * 16 + 8) * 4;
        assert_eq!(buf[center + 3], 255);
        assert_eq!(buf[center], 255);

        // Lock alpha keeps existing alpha (0 stays 0, 255 stays 255).
        params.mode_flags = MODE_LOCK_ALPHA;
        params.dab_r = 0.0;
        params.dab_g = 1.0;
        params.dab_b = 0.0;
        rasterize_dab_rgba8(&params, &mut buf, &[], &[]);
        assert_eq!(buf[center + 3], 255);
        assert_eq!(buf[center + 1], 255);
        assert_eq!(buf[3], 0);

        // Erase reduces alpha cleanly.
        params.mode_flags = MODE_ERASE;
        params.coverage_alpha = 0.5;
        rasterize_dab_rgba8(&params, &mut buf, &[], &[]);
        assert!(buf[center + 3] > 120 && buf[center + 3] < 135);

        // Max-alpha ignores weaker coverage.
        params.mode_flags = MODE_MAX_ALPHA;
        params.coverage_alpha = 0.2;
        let prev_a = buf[center + 3];
        rasterize_dab_rgba8(&params, &mut buf, &[], &[]);
        assert_eq!(buf[center + 3], prev_a);
    }

    #[test]
    fn rasterizes_all_procedural_and_bitmap_tips_and_paper() {
        let bitmap = vec![255u8; 4 * 4];
        let paper = vec![128u8; 4 * 4];
        for tip_shape in [
            TIP_ROUND,
            TIP_TEXTURED_ROUND,
            TIP_CHISEL,
            TIP_FLAT_BRISTLE,
            TIP_CHARCOAL_ROUGH,
            TIP_SPECKLE,
            TIP_BITMAP,
        ] {
            let mut params = base_params(16, 16);
            params.tip_shape = tip_shape;
            params.wet_edge = 0.3;
            params.paper_kind = if tip_shape == TIP_BITMAP {
                PAPER_BITMAP
            } else {
                PAPER_LINEN
            };
            params.paper_strength = 0.4;
            params.tip_bmp_w = if tip_shape == TIP_BITMAP { 4 } else { 0 };
            params.tip_bmp_h = if tip_shape == TIP_BITMAP { 4 } else { 0 };
            params.paper_bmp_w = if tip_shape == TIP_BITMAP { 4 } else { 0 };
            params.paper_bmp_h = if tip_shape == TIP_BITMAP { 4 } else { 0 };
            let mut buf = vec![0u8; 16 * 16 * 4];
            rasterize_dab_rgba8(&params, &mut buf, &bitmap, &paper);
            assert!(
                buf.iter().skip(3).step_by(4).any(|&a| a > 0),
                "tip_shape {tip_shape} should paint visible pixels"
            );
        }
    }

    #[test]
    fn samples_weighted_premultiplied_average() {
        let mut params = base_params(8, 8);
        params.dab_x = 4.0;
        params.dab_y = 4.0;
        params.radius = 3.0;
        let mut buf = vec![0u8; 8 * 8 * 4];
        // Fill premultiplied 50% red (128, 0, 0, 128).
        for px in buf.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[128, 0, 0, 128]);
        }
        let avg = sample_region_rgba8(&params, &buf, &[], &[]);
        assert!((avg[0] - 1.0).abs() < 1e-6);
        assert!(avg[1].abs() < 1e-6);
        assert!((avg[3] - 128.0 / 255.0).abs() < 1e-6);
    }

    #[test]
    fn binary_single_pixel_sample_respects_paper_valley_and_ridge() {
        // 4x1 bitmap paper: x=0..1 valley (0), x=2..3 ridge (255).
        let paper = [0u8, 0u8, 255u8, 255u8];
        let mut buf = vec![0u8; 4 * 4];
        // All pixels opaque red.
        for px in buf.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[255, 0, 0, 255]);
        }

        let mut valley = base_params(4, 1);
        valley.dab_x = 0.5;
        valley.dab_y = 0.5;
        valley.radius = 0.5;
        valley.mode_flags = FLAG_BINARY_MODE | FLAG_BINARY_SINGLE_PIXEL;
        valley.paper_kind = PAPER_BITMAP;
        valley.paper_strength = 1.0;
        valley.paper_bmp_w = 4;
        valley.paper_bmp_h = 1;
        let valley_avg = sample_region_rgba8(&valley, &buf, &[], &paper);
        assert_eq!(valley_avg[3], 0.0, "valley pixel must sample alpha 0");

        let mut ridge = valley;
        ridge.dab_x = 2.5;
        let ridge_avg = sample_region_rgba8(&ridge, &buf, &[], &paper);
        assert_eq!(ridge_avg[3], 1.0, "ridge pixel must sample alpha 1");
    }

    #[test]
    fn alloc_and_dealloc_roundtrip() {
        let ptr = saier_wasm_alloc(200);
        assert!(!ptr.is_null());
        unsafe { saier_wasm_dealloc(ptr, 200) };
        assert!(saier_wasm_alloc(0).is_null());
    }
}
