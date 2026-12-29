//! Deterministic print-friendly sRGB -> CMYK separation (smooth GCR, 300% TAC ceiling).
//!
//! Mirrors `packages/print/src/cmyk.ts`.

#[inline]
fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

/// Convert one sRGB triple (`0..=255`) into CMYK ink bytes (`0..=255`) using smooth GCR
/// black generation and a 300% total area coverage (TAC) ceiling approximating Japan Color 2001 Coated.
#[must_use]
pub fn srgb_to_cmyk(r: u8, g: u8, b: u8) -> [u8; 4] {
    let rn = clamp01(f64::from(r) / 255.0);
    let gn = clamp01(f64::from(g) / 255.0);
    let bn = clamp01(f64::from(b) / 255.0);

    let mut c = 1.0 - rn;
    let mut m = 1.0 - gn;
    let mut y = 1.0 - bn;
    let k_raw = c.min(m).min(y);

    let k = if k_raw <= 0.15 {
        0.0
    } else {
        (((k_raw - 0.15) / 0.85).powf(1.35) * 0.92).min(0.95)
    };

    let ucr = k * 0.85;
    let denom = 1.0 - ucr;
    if denom > 1e-6 {
        c = clamp01((c - ucr) / denom);
        m = clamp01((m - ucr) / denom);
        y = clamp01((y - ucr) / denom);
    } else {
        c = 0.0;
        m = 0.0;
        y = 0.0;
    }

    let cmy = c + m + y;
    let max_cmy = (3.0 - k).max(0.0);
    if cmy > max_cmy && cmy > 1e-6 {
        let scale = max_cmy / cmy;
        c *= scale;
        m *= scale;
        y *= scale;
    }

    [
        (c * 255.0).round() as u8,
        (m * 255.0).round() as u8,
        (y * 255.0).round() as u8,
        (k * 255.0).round() as u8,
    ]
}

/// Convert an RGBA8 buffer to interleaved CMYK8 bytes (`width * height * 4`).
/// When `matte_white` is true, semi-transparent pixels are composited over white paper.
#[must_use]
pub fn rgba_to_cmyk_bytes(rgba: &[u8], width: usize, height: usize, matte_white: bool) -> Vec<u8> {
    let total = width.saturating_mul(height);
    let mut out = vec![0u8; total * 4];
    for i in 0..total {
        let o = i * 4;
        if o + 4 > rgba.len() {
            break;
        }
        let mut r = rgba[o];
        let mut g = rgba[o + 1];
        let mut b = rgba[o + 2];
        let a = rgba[o + 3];
        if matte_white && a < 255 {
            let af = f64::from(a) / 255.0;
            let inv = 1.0 - af;
            r = (f64::from(r) * af + 255.0 * inv).round() as u8;
            g = (f64::from(g) * af + 255.0 * inv).round() as u8;
            b = (f64::from(b) * af + 255.0 * inv).round() as u8;
        }
        out[o..o + 4].copy_from_slice(&srgb_to_cmyk(r, g, b));
    }
    out
}
