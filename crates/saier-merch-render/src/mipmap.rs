//! CPU mipmap chain generator with premultiplied sRGB filtering.
//!
//! Avoids dark fringes on transparent die-cut borders when sampling downscaled artwork.

use std::sync::OnceLock;

/// Number of mip levels for a 2D texture of dimensions `width × height`.
#[must_use]
pub fn mip_level_count(width: u32, height: u32) -> u32 {
    let max_dim = width.max(height).max(1);
    u32::BITS - max_dim.leading_zeros()
}

fn srgb_to_linear_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut lut = [0.0f32; 256];
        for (i, slot) in lut.iter_mut().enumerate() {
            let c = i as f32 / 255.0;
            *slot = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
        }
        lut
    })
}

fn linear_to_srgb_u8(c: f32) -> u8 {
    let clamped = c.clamp(0.0, 1.0);
    let srgb = if clamped <= 0.003_130_8 {
        clamped * 12.92
    } else {
        1.055 * clamped.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Generate a complete mipmap chain starting from level 0 (`width × height`).
///
/// When `is_srgb` is `true`, RGB channels are decoded to linear space, alpha-weighted during
/// 2×2 box filtering to prevent dark fringes on transparent boundaries, and re-encoded to sRGB.
#[must_use]
pub fn generate_rgba_mipmaps(
    width: u32,
    height: u32,
    rgba: &[u8],
    is_srgb: bool,
) -> Vec<(u32, u32, Vec<u8>)> {
    let w0 = width.max(1);
    let h0 = height.max(1);
    let expected = (w0 as usize) * (h0 as usize) * 4;
    debug_assert_eq!(rgba.len(), expected);

    let levels = mip_level_count(w0, h0) as usize;
    let mut chain = Vec::with_capacity(levels);
    chain.push((w0, h0, rgba.to_vec()));

    let lut = srgb_to_linear_lut();

    while let Some((pw, ph, prev)) = chain.last() {
        let pw = *pw;
        let ph = *ph;
        if pw == 1 && ph == 1 {
            break;
        }
        let nw = (pw / 2).max(1);
        let nh = (ph / 2).max(1);
        let mut next = vec![0u8; (nw as usize) * (nh as usize) * 4];

        for y in 0..nh {
            let sy0 = (y * 2).min(ph - 1) as usize;
            let sy1 = (y * 2 + 1).min(ph - 1) as usize;
            for x in 0..nw {
                let sx0 = (x * 2).min(pw - 1) as usize;
                let sx1 = (x * 2 + 1).min(pw - 1) as usize;

                let coords = [(sx0, sy0), (sx1, sy0), (sx0, sy1), (sx1, sy1)];
                let dst_off = ((y * nw + x) as usize) * 4;

                if is_srgb {
                    let mut sum_r = 0.0f32;
                    let mut sum_g = 0.0f32;
                    let mut sum_b = 0.0f32;
                    let mut sum_a = 0.0f32;
                    for (sx, sy) in coords {
                        let off = (sy * pw as usize + sx) * 4;
                        let a = prev[off + 3] as f32 / 255.0;
                        sum_r += lut[prev[off] as usize] * a;
                        sum_g += lut[prev[off + 1] as usize] * a;
                        sum_b += lut[prev[off + 2] as usize] * a;
                        sum_a += a;
                    }
                    let avg_a = sum_a * 0.25;
                    if sum_a > 1e-6 {
                        let inv_a = 1.0 / sum_a;
                        next[dst_off] = linear_to_srgb_u8(sum_r * inv_a);
                        next[dst_off + 1] = linear_to_srgb_u8(sum_g * inv_a);
                        next[dst_off + 2] = linear_to_srgb_u8(sum_b * inv_a);
                    } else {
                        next[dst_off] = 0;
                        next[dst_off + 1] = 0;
                        next[dst_off + 2] = 0;
                    }
                    next[dst_off + 3] = (avg_a * 255.0).round().clamp(0.0, 255.0) as u8;
                } else {
                    let mut sr = 0u32;
                    let mut sg = 0u32;
                    let mut sb = 0u32;
                    let mut sa = 0u32;
                    for (sx, sy) in coords {
                        let off = (sy * pw as usize + sx) * 4;
                        sr += u32::from(prev[off]);
                        sg += u32::from(prev[off + 1]);
                        sb += u32::from(prev[off + 2]);
                        sa += u32::from(prev[off + 3]);
                    }
                    next[dst_off] = ((sr + 2) / 4) as u8;
                    next[dst_off + 1] = ((sg + 2) / 4) as u8;
                    next[dst_off + 2] = ((sb + 2) / 4) as u8;
                    next[dst_off + 3] = ((sa + 2) / 4) as u8;
                }
            }
        }

        chain.push((nw, nh, next));
    }

    chain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mip_count_matches_dimensions() {
        assert_eq!(mip_level_count(1, 1), 1);
        assert_eq!(mip_level_count(2, 2), 2);
        assert_eq!(mip_level_count(4, 2), 3);
        assert_eq!(mip_level_count(256, 256), 9);
        assert_eq!(mip_level_count(512, 512), 10);
        assert_eq!(mip_level_count(640, 404), 10);
    }

    #[test]
    fn srgb_mipmap_preserves_solid_midgray() {
        let mut src = vec![0u8; 8 * 8 * 4];
        for px in src.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[128, 128, 128, 255]);
        }
        let mips = generate_rgba_mipmaps(8, 8, &src, true);
        assert_eq!(mips.len(), 4);
        assert_eq!(mips[3].0, 1);
        assert_eq!(mips[3].1, 1);
        assert_eq!(mips[3].2, vec![128, 128, 128, 255]);
    }

    #[test]
    fn srgb_mipmap_prevents_transparent_border_darkening() {
        // 2x2: one opaque white pixel, three fully transparent black pixels.
        let src = vec![
            255, 255, 255, 255, 0, 0, 0, 0, //
            0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let mips = generate_rgba_mipmaps(2, 2, &src, true);
        assert_eq!(mips.len(), 2);
        // Alpha averages to 25%, RGB stays pure white (255,255,255) instead of darkening to 64.
        assert_eq!(mips[1].2[0], 255);
        assert_eq!(mips[1].2[1], 255);
        assert_eq!(mips[1].2[2], 255);
        assert_eq!(mips[1].2[3], 64);
    }
}
