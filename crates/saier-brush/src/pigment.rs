//! 6-band smooth visible-spectrum Kubelka-Munk optical pigment mixing with
//! linear residual preservation and Rec.709 relative luminance correction,
//! plus optional gamma-encoded sRGB mixing matching PaintTool SAI / SAI2.
//!
//! Zero third-party dependencies; uses public-domain Kubelka-Munk equations
//! (`K/S = (1 - R)^2 / (2 R)`) over 6 broadband primary reflectance spectra whose
//! rows sum strictly to `1.0` so pure white `(1, 1, 1)` maps identically to `[1; 6]`.

use saier_scene::{linear_to_srgb_f32, srgb_to_linear_f32};
use serde::{Deserialize, Serialize};

/// Color space used for non-optical RGB color mixing and dab compositing.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMixSpace {
    /// Physically linear light RGB interpolation.
    #[default]
    Linear,
    /// Gamma-encoded sRGB interpolation matching PaintTool SAI / SAI2.
    Srgb,
}

#[inline]
#[must_use]
fn srgb_to_linear_channel(c: f32) -> f32 {
    srgb_to_linear_f32(c)
}

#[inline]
#[must_use]
fn linear_to_srgb_channel(c: f32) -> f32 {
    linear_to_srgb_f32(c)
}

/// Converts a straight linear-RGB color `[0.0, 1.0]` to gamma-encoded sRGB.
#[inline]
#[must_use]
pub fn linear_rgb_to_srgb(rgb: [f32; 3]) -> [f32; 3] {
    [
        linear_to_srgb_channel(rgb[0]),
        linear_to_srgb_channel(rgb[1]),
        linear_to_srgb_channel(rgb[2]),
    ]
}

/// Mixes two linear-RGB colors (`a`, `b`) at weight `t` in `[0.0, 1.0]` inside
/// gamma-encoded sRGB space (matching PaintTool SAI / SAI2 digital mixing),
/// returning linear RGB.
#[inline]
#[must_use]
pub fn mix_srgb_linear_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let a = [
        a[0].clamp(0.0, 1.0),
        a[1].clamp(0.0, 1.0),
        a[2].clamp(0.0, 1.0),
    ];
    let b = [
        b[0].clamp(0.0, 1.0),
        b[1].clamp(0.0, 1.0),
        b[2].clamp(0.0, 1.0),
    ];
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let inv_t = 1.0 - t;
    let sr = linear_to_srgb_channel(a[0]) * inv_t + linear_to_srgb_channel(b[0]) * t;
    let sg = linear_to_srgb_channel(a[1]) * inv_t + linear_to_srgb_channel(b[1]) * t;
    let sb = linear_to_srgb_channel(a[2]) * inv_t + linear_to_srgb_channel(b[2]) * t;
    [
        srgb_to_linear_channel(sr).clamp(0.0, 1.0),
        srgb_to_linear_channel(sg).clamp(0.0, 1.0),
        srgb_to_linear_channel(sb).clamp(0.0, 1.0),
    ]
}

/// Composites a straight linear-RGB source with precomputed sRGB encoding `src_srgb`
/// and coverage `src_alpha` over a premultiplied linear-RGB destination pixel `dst_premul`.
#[inline]
#[must_use]
pub fn composite_srgb_over_premul_with_src_srgb(
    dst_premul: [f32; 4],
    src_straight_rgb: [f32; 3],
    src_srgb: [f32; 3],
    src_alpha: f32,
    lock_alpha: bool,
) -> [f32; 4] {
    let sa = src_alpha.clamp(0.0, 1.0);
    if sa <= 0.0 {
        return dst_premul;
    }
    let dst_a = dst_premul[3].clamp(0.0, 1.0);
    if lock_alpha && dst_a <= 1e-5 {
        return dst_premul;
    }
    let src_rgb = [
        src_straight_rgb[0].clamp(0.0, 1.0),
        src_straight_rgb[1].clamp(0.0, 1.0),
        src_straight_rgb[2].clamp(0.0, 1.0),
    ];
    if dst_a <= 1e-5 || sa >= 1.0 {
        let inv_sa = 1.0 - sa;
        if lock_alpha {
            return [
                (src_rgb[0] * sa * dst_a + dst_premul[0] * inv_sa).clamp(0.0, 1.0),
                (src_rgb[1] * sa * dst_a + dst_premul[1] * inv_sa).clamp(0.0, 1.0),
                (src_rgb[2] * sa * dst_a + dst_premul[2] * inv_sa).clamp(0.0, 1.0),
                dst_premul[3],
            ];
        }
        return [
            (src_rgb[0] * sa + dst_premul[0] * inv_sa).clamp(0.0, 1.0),
            (src_rgb[1] * sa + dst_premul[1] * inv_sa).clamp(0.0, 1.0),
            (src_rgb[2] * sa + dst_premul[2] * inv_sa).clamp(0.0, 1.0),
            (sa + dst_a * inv_sa).clamp(0.0, 1.0),
        ];
    }

    let inv_dst_a = 1.0 / dst_a;
    let dst_straight = [
        (dst_premul[0] * inv_dst_a).clamp(0.0, 1.0),
        (dst_premul[1] * inv_dst_a).clamp(0.0, 1.0),
        (dst_premul[2] * inv_dst_a).clamp(0.0, 1.0),
    ];
    if lock_alpha {
        let inv_t = 1.0 - sa;
        let sr = linear_to_srgb_channel(dst_straight[0]) * inv_t + src_srgb[0] * sa;
        let sg = linear_to_srgb_channel(dst_straight[1]) * inv_t + src_srgb[1] * sa;
        let sb = linear_to_srgb_channel(dst_straight[2]) * inv_t + src_srgb[2] * sa;
        return [
            (srgb_to_linear_channel(sr) * dst_a).clamp(0.0, 1.0),
            (srgb_to_linear_channel(sg) * dst_a).clamp(0.0, 1.0),
            (srgb_to_linear_channel(sb) * dst_a).clamp(0.0, 1.0),
            dst_premul[3],
        ];
    }

    let out_a = (sa + dst_a * (1.0 - sa)).clamp(0.0, 1.0);
    let t_srgb = (sa / out_a).clamp(0.0, 1.0);
    let inv_t = 1.0 - t_srgb;
    let sr = linear_to_srgb_channel(dst_straight[0]) * inv_t + src_srgb[0] * t_srgb;
    let sg = linear_to_srgb_channel(dst_straight[1]) * inv_t + src_srgb[1] * t_srgb;
    let sb = linear_to_srgb_channel(dst_straight[2]) * inv_t + src_srgb[2] * t_srgb;
    [
        (srgb_to_linear_channel(sr) * out_a).clamp(0.0, 1.0),
        (srgb_to_linear_channel(sg) * out_a).clamp(0.0, 1.0),
        (srgb_to_linear_channel(sb) * out_a).clamp(0.0, 1.0),
        out_a,
    ]
}

/// Composites a straight linear-RGB source with coverage `src_alpha` over a
/// premultiplied linear-RGB destination pixel `dst_premul`, interpolating color
/// in gamma-encoded sRGB space to match PaintTool SAI / SAI2.
#[inline]
#[must_use]
pub fn composite_srgb_over_premul(
    dst_premul: [f32; 4],
    src_straight_rgb: [f32; 3],
    src_alpha: f32,
    lock_alpha: bool,
) -> [f32; 4] {
    let src_rgb = [
        src_straight_rgb[0].clamp(0.0, 1.0),
        src_straight_rgb[1].clamp(0.0, 1.0),
        src_straight_rgb[2].clamp(0.0, 1.0),
    ];
    let src_srgb = linear_rgb_to_srgb(src_rgb);
    composite_srgb_over_premul_with_src_srgb(dst_premul, src_rgb, src_srgb, src_alpha, lock_alpha)
}

/// Default Rec.709 luminance preservation factor for pigment mixing (`0.0..=1.0`).
pub const DEFAULT_PIGMENT_LUMINANCE_PRESERVE: f32 = 0.35;

/// Singularity protection floor for spectral reflectance (`R >= REFLECTANCE_EPS`).
pub const REFLECTANCE_EPS: f32 = 0.005;

/// 6-band broadband reflectance spectrum for linear Red primary (`sum_RGB == 1.0` per band).
pub const SPEC_R: [f32; 6] = [0.01, 0.01, 0.02, 0.08, 0.70, 0.95];

/// 6-band broadband reflectance spectrum for linear Green primary (`sum_RGB == 1.0` per band).
pub const SPEC_G: [f32; 6] = [0.03, 0.11, 0.56, 0.78, 0.28, 0.04];

/// 6-band broadband reflectance spectrum for linear Blue primary (`sum_RGB == 1.0` per band).
pub const SPEC_B: [f32; 6] = [0.96, 0.88, 0.42, 0.14, 0.02, 0.01];

/// Exact least-squares Moore-Penrose pseudoinverse `P = (S^T S)^{-1} S^T` (`3x6`)
/// mapping 6-band reflectance back to linear RGB (`P * S == I_3`, row sums `== 1.0`).
pub const SPEC_TO_RGB: [[f32; 6]; 3] = [
    [
        0.036989745,
        0.01376092,
        -0.10960037,
        -0.12967454,
        0.46815827,
        0.720366,
    ],
    [
        -0.248321,
        -0.128872,
        0.5434443,
        0.8744232,
        0.15364005,
        -0.19431458,
    ],
    [
        0.56852096,
        0.49695998,
        0.08880366,
        -0.14174397,
        -0.04328898,
        0.030_748_34,
    ],
];

#[inline]
#[must_use]
fn rgb_to_spec_clamped(rgb: [f32; 3]) -> [f32; 6] {
    let mut spec = [0.0_f32; 6];
    for (i, s) in spec.iter_mut().enumerate() {
        *s = (rgb[0] * SPEC_R[i] + rgb[1] * SPEC_G[i] + rgb[2] * SPEC_B[i])
            .clamp(REFLECTANCE_EPS, 1.0);
    }
    spec
}

#[inline]
#[must_use]
fn spec_to_rgb(spec: [f32; 6]) -> [f32; 3] {
    let mut rgb = [0.0_f32; 3];
    for (c, out) in rgb.iter_mut().enumerate() {
        let row = &SPEC_TO_RGB[c];
        *out = row[0] * spec[0]
            + row[1] * spec[1]
            + row[2] * spec[2]
            + row[3] * spec[3]
            + row[4] * spec[4]
            + row[5] * spec[5];
    }
    rgb
}

#[inline]
#[must_use]
fn ks_from_reflectance(r: f32) -> f32 {
    let one_minus_r = 1.0 - r;
    (one_minus_r * one_minus_r) / (2.0 * r)
}

#[inline]
#[must_use]
fn reflectance_from_ks(ks: f32) -> f32 {
    let k = ks.max(0.0);
    (1.0 + k - (k * k + 2.0 * k).sqrt()).clamp(0.0, 1.0)
}

#[inline]
#[must_use]
fn rec709_luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// Mixes two linear-RGB colors (`a`, `b`) at weight `t` in `[0.0, 1.0]` using 6-band
/// Kubelka-Munk spectral absorption/scattering with residual fidelity and Rec.709
/// relative luminance correction.
#[must_use]
pub fn mix_pigment_linear_rgb(
    a: [f32; 3],
    b: [f32; 3],
    t: f32,
    luminance_preserve: f32,
) -> [f32; 3] {
    let a = [
        a[0].clamp(0.0, 1.0),
        a[1].clamp(0.0, 1.0),
        a[2].clamp(0.0, 1.0),
    ];
    let b = [
        b[0].clamp(0.0, 1.0),
        b[1].clamp(0.0, 1.0),
        b[2].clamp(0.0, 1.0),
    ];
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    let inv_t = 1.0 - t;

    let spec_a = rgb_to_spec_clamped(a);
    let spec_b = rgb_to_spec_clamped(b);
    let recon_a = spec_to_rgb(spec_a);
    let recon_b = spec_to_rgb(spec_b);

    let res_a = [a[0] - recon_a[0], a[1] - recon_a[1], a[2] - recon_a[2]];
    let res_b = [b[0] - recon_b[0], b[1] - recon_b[1], b[2] - recon_b[2]];

    let mut r_mix = [0.0_f32; 6];
    for i in 0..6 {
        let ks_mix = ks_from_reflectance(spec_a[i]) * inv_t + ks_from_reflectance(spec_b[i]) * t;
        r_mix[i] = reflectance_from_ks(ks_mix);
    }

    let base_rgb = spec_to_rgb(r_mix);
    let mut km_rgb = [
        (base_rgb[0] + res_a[0] * inv_t + res_b[0] * t).clamp(0.0, 1.0),
        (base_rgb[1] + res_a[1] * inv_t + res_b[1] * t).clamp(0.0, 1.0),
        (base_rgb[2] + res_a[2] * inv_t + res_b[2] * t).clamp(0.0, 1.0),
    ];

    let lum_p = luminance_preserve.clamp(0.0, 1.0);
    if lum_p > 1e-4 {
        let rgb_lin = [
            a[0] * inv_t + b[0] * t,
            a[1] * inv_t + b[1] * t,
            a[2] * inv_t + b[2] * t,
        ];
        let y_lin = rec709_luminance(rgb_lin);
        let y_km = rec709_luminance(km_rgb);
        if y_km > 1e-5 {
            let y_target = y_km + (y_lin - y_km) * lum_p;
            let scale = (y_target / y_km).clamp(0.5, 2.0);
            let scaled = [km_rgb[0] * scale, km_rgb[1] * scale, km_rgb[2] * scale];
            let peak = scaled[0].max(scaled[1]).max(scaled[2]);
            if peak > 1.0 {
                let y_clip = y_target.clamp(0.0, 1.0);
                let alpha = ((1.0 - y_clip) / (peak - y_clip).max(1e-5)).clamp(0.0, 1.0);
                km_rgb = [
                    (y_clip + alpha * (scaled[0] - y_clip)).clamp(0.0, 1.0),
                    (y_clip + alpha * (scaled[1] - y_clip)).clamp(0.0, 1.0),
                    (y_clip + alpha * (scaled[2] - y_clip)).clamp(0.0, 1.0),
                ];
            } else {
                km_rgb = [
                    scaled[0].clamp(0.0, 1.0),
                    scaled[1].clamp(0.0, 1.0),
                    scaled[2].clamp(0.0, 1.0),
                ];
            }
        }
    }

    km_rgb
}

/// Mixes two linear-RGB colors (`a`, `b`) at weight `t`, blending smoothly between
/// standard linear RGB interpolation (`pigment_mix == 0.0`) and Kubelka-Munk optical
/// pigment mixing (`pigment_mix == 1.0`).
///
/// When `pigment_mix <= 1e-4`, returns pure linear RGB interpolation with zero spectral overhead.
#[inline]
#[must_use]
pub fn mix_linear_rgb_with_pigment(
    a: [f32; 3],
    b: [f32; 3],
    t: f32,
    pigment_mix: f32,
    luminance_preserve: f32,
) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    let inv_t = 1.0 - t;
    let lin = [
        (a[0].clamp(0.0, 1.0) * inv_t + b[0].clamp(0.0, 1.0) * t).clamp(0.0, 1.0),
        (a[1].clamp(0.0, 1.0) * inv_t + b[1].clamp(0.0, 1.0) * t).clamp(0.0, 1.0),
        (a[2].clamp(0.0, 1.0) * inv_t + b[2].clamp(0.0, 1.0) * t).clamp(0.0, 1.0),
    ];
    let pm = pigment_mix.clamp(0.0, 1.0);
    if pm <= 1e-4 {
        return lin;
    }
    let km = mix_pigment_linear_rgb(a, b, t, luminance_preserve);
    if pm >= 1.0 - 1e-4 {
        return km;
    }
    let inv_pm = 1.0 - pm;
    [
        (lin[0] * inv_pm + km[0] * pm).clamp(0.0, 1.0),
        (lin[1] * inv_pm + km[1] * pm).clamp(0.0, 1.0),
        (lin[2] * inv_pm + km[2] * pm).clamp(0.0, 1.0),
    ]
}

/// Composites a straight-RGB source with coverage `src_alpha` over a premultiplied-alpha
/// destination pixel `dst_premul`, applying optical pigment mixing on the overlapping
/// canvas region when `pigment_mix > 1e-4`, `dst_premul[3] > 1e-5`, and `0 < src_alpha < 1`.
#[inline]
#[must_use]
pub fn composite_pigment_over_premul(
    dst_premul: [f32; 4],
    src_straight_rgb: [f32; 3],
    src_alpha: f32,
    lock_alpha: bool,
    pigment_mix: f32,
    luminance_preserve: f32,
) -> [f32; 4] {
    let sa = src_alpha.clamp(0.0, 1.0);
    if sa <= 0.0 {
        return dst_premul;
    }
    let dst_a = dst_premul[3].clamp(0.0, 1.0);
    let src_rgb = [
        src_straight_rgb[0].clamp(0.0, 1.0),
        src_straight_rgb[1].clamp(0.0, 1.0),
        src_straight_rgb[2].clamp(0.0, 1.0),
    ];

    if lock_alpha && dst_a <= 1e-5 {
        return dst_premul;
    }

    if pigment_mix <= 1e-4 || dst_a <= 1e-5 || sa >= 1.0 {
        let inv_sa = 1.0 - sa;
        if lock_alpha {
            return [
                (src_rgb[0] * sa * dst_a + dst_premul[0] * inv_sa).clamp(0.0, 1.0),
                (src_rgb[1] * sa * dst_a + dst_premul[1] * inv_sa).clamp(0.0, 1.0),
                (src_rgb[2] * sa * dst_a + dst_premul[2] * inv_sa).clamp(0.0, 1.0),
                dst_premul[3],
            ];
        }
        return [
            (src_rgb[0] * sa + dst_premul[0] * inv_sa).clamp(0.0, 1.0),
            (src_rgb[1] * sa + dst_premul[1] * inv_sa).clamp(0.0, 1.0),
            (src_rgb[2] * sa + dst_premul[2] * inv_sa).clamp(0.0, 1.0),
            (sa + dst_a * inv_sa).clamp(0.0, 1.0),
        ];
    }

    let inv_dst_a = 1.0 / dst_a;
    let dst_straight = [
        (dst_premul[0] * inv_dst_a).clamp(0.0, 1.0),
        (dst_premul[1] * inv_dst_a).clamp(0.0, 1.0),
        (dst_premul[2] * inv_dst_a).clamp(0.0, 1.0),
    ];

    let mixed =
        mix_linear_rgb_with_pigment(dst_straight, src_rgb, sa, pigment_mix, luminance_preserve);

    if lock_alpha {
        return [
            (mixed[0] * dst_a).clamp(0.0, 1.0),
            (mixed[1] * dst_a).clamp(0.0, 1.0),
            (mixed[2] * dst_a).clamp(0.0, 1.0),
            dst_premul[3],
        ];
    }

    let src_only_a = sa * (1.0 - dst_a);
    let out_a = (sa + dst_a * (1.0 - sa)).clamp(0.0, 1.0);
    [
        (mixed[0] * dst_a + src_rgb[0] * src_only_a).clamp(0.0, 1.0),
        (mixed[1] * dst_a + src_rgb[1] * src_only_a).clamp(0.0, 1.0),
        (mixed[2] * dst_a + src_rgb[2] * src_only_a).clamp(0.0, 1.0),
        out_a,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb_to_hsv_deg(rgb: [f32; 3]) -> (f32, f32, f32) {
        let r = rgb[0];
        let g = rgb[1];
        let b = rgb[2];
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let delta = max_c - min_c;
        let h = if delta <= 1e-6 {
            0.0
        } else if (max_c - r).abs() <= 1e-6 {
            60.0 * (((g - b) / delta).rem_euclid(6.0))
        } else if (max_c - g).abs() <= 1e-6 {
            60.0 * (((b - r) / delta) + 2.0)
        } else {
            60.0 * (((r - g) / delta) + 4.0)
        };
        let s = if max_c <= 1e-6 { 0.0 } else { delta / max_c };
        (h, s, max_c)
    }

    #[test]
    fn spectral_projection_matrix_is_exact_pseudoinverse() {
        for (c, row) in SPEC_TO_RGB.iter().enumerate() {
            let row_sum: f32 = row.iter().sum();
            assert!(
                (row_sum - 1.0).abs() < 1e-5,
                "SPEC_TO_RGB row {c} sum expected ~1.0, got {row_sum}"
            );
        }

        let s_cols = [SPEC_R, SPEC_G, SPEC_B];
        for (row_idx, row) in SPEC_TO_RGB.iter().enumerate() {
            for (col_idx, col) in s_cols.iter().enumerate() {
                let dot: f32 = (0..6).map(|k| row[k] * col[k]).sum();
                let expected = if row_idx == col_idx { 1.0 } else { 0.0 };
                assert!(
                    (dot - expected).abs() < 1e-5,
                    "(P * S)[{row_idx}][{col_idx}] expected {expected}, got {dot}"
                );
            }
        }
    }

    #[test]
    fn pigment_mix_satisfies_identity_endpoints_and_symmetry() {
        let palette = [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.85, 0.0],
            [0.0, 0.15, 0.95],
            [0.37, 0.62, 0.21],
        ];

        for &c in &palette {
            for &t in &[0.0, 0.25, 0.5, 0.75, 1.0] {
                let m = mix_pigment_linear_rgb(c, c, t, DEFAULT_PIGMENT_LUMINANCE_PRESERVE);
                for ch in 0..3 {
                    assert!(
                        (m[ch] - c[ch]).abs() < 1e-5,
                        "self-mix drift for {c:?} at t={t}: {m:?}"
                    );
                }
            }
        }

        for &a in &palette {
            for &b in &palette {
                let m0 = mix_pigment_linear_rgb(a, b, 0.0, DEFAULT_PIGMENT_LUMINANCE_PRESERVE);
                let m1 = mix_pigment_linear_rgb(a, b, 1.0, DEFAULT_PIGMENT_LUMINANCE_PRESERVE);
                for ch in 0..3 {
                    assert!((m0[ch] - a[ch]).abs() < 1e-5);
                    assert!((m1[ch] - b[ch]).abs() < 1e-5);
                }

                for &t in &[0.2, 0.35, 0.5, 0.8] {
                    let ab = mix_pigment_linear_rgb(a, b, t, DEFAULT_PIGMENT_LUMINANCE_PRESERVE);
                    let ba =
                        mix_pigment_linear_rgb(b, a, 1.0 - t, DEFAULT_PIGMENT_LUMINANCE_PRESERVE);
                    for ch in 0..3 {
                        assert!(
                            (ab[ch] - ba[ch]).abs() < 1e-5,
                            "asymmetry for {a:?} + {b:?} at t={t}: {ab:?} vs {ba:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn yellow_and_blue_mix_to_vibrant_green() {
        let yellow = [1.0, 0.85, 0.0];
        let blue = [0.0, 0.15, 0.95];

        let km = mix_pigment_linear_rgb(yellow, blue, 0.5, DEFAULT_PIGMENT_LUMINANCE_PRESERVE);
        let lin =
            mix_linear_rgb_with_pigment(yellow, blue, 0.5, 0.0, DEFAULT_PIGMENT_LUMINANCE_PRESERVE);

        assert!(
            km[1] > km[0] && km[1] > km[2],
            "expected green-dominant KM mix, got {km:?}"
        );
        let (h_km, s_km, _) = rgb_to_hsv_deg(km);
        let (_, s_lin, _) = rgb_to_hsv_deg(lin);
        assert!(
            (90.0..=165.0).contains(&h_km),
            "expected hue in green range [90, 165], got {h_km:.2} deg ({km:?})"
        );
        assert!(
            s_km > s_lin + 0.5,
            "expected KM saturation {s_km:.3} significantly higher than linear {s_lin:.3}"
        );
    }

    #[test]
    fn composite_pigment_over_premul_preserves_alpha_and_transparent_base() {
        let yellow_premul = [1.0, 0.85, 0.0, 1.0];
        let blue_rgb = [0.0, 0.15, 0.95];

        // Transparent destination matches standard source-over identically.
        let on_empty = composite_pigment_over_premul(
            [0.0, 0.0, 0.0, 0.0],
            blue_rgb,
            0.5,
            false,
            1.0,
            DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        );
        for (got, exp) in on_empty.iter().zip([0.0, 0.075, 0.475, 0.5]) {
            assert!((got - exp).abs() < 1e-6);
        }

        // Lock alpha strictly preserves dst_a and yields mix(dst, src, src_alpha).
        let locked = composite_pigment_over_premul(
            [0.6, 0.51, 0.0, 0.6],
            blue_rgb,
            0.5,
            true,
            1.0,
            DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        );
        assert!((locked[3] - 0.6).abs() < 1e-6);
        let expected_mix = mix_linear_rgb_with_pigment(
            [1.0, 0.85, 0.0],
            blue_rgb,
            0.5,
            1.0,
            DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        );
        for ch in 0..3 {
            assert!((locked[ch] - expected_mix[ch] * 0.6).abs() < 1e-5);
        }

        // Un-locked alpha strictly matches Porter-Duff out_a = src_a + dst_a * (1 - src_a).
        let partial = composite_pigment_over_premul(
            [0.6, 0.51, 0.0, 0.6],
            blue_rgb,
            0.4,
            false,
            1.0,
            DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        );
        let expected_a = 0.4 + 0.6 * (1.0 - 0.4);
        assert!((partial[3] - expected_a).abs() < 1e-6);

        // Same straight color stays invariant.
        let same = composite_pigment_over_premul(
            [0.6, 0.51, 0.0, 0.6],
            [1.0, 0.85, 0.0],
            0.5,
            false,
            1.0,
            DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        );
        let same_a = same[3];
        assert!((same[0] / same_a - 1.0).abs() < 1e-5);
        assert!((same[1] / same_a - 0.85).abs() < 1e-5);
        assert!((same[2] / same_a - 0.0).abs() < 1e-5);

        // Full opaque yellow + 50% blue composite yields green.
        let over_yellow = composite_pigment_over_premul(
            yellow_premul,
            blue_rgb,
            0.5,
            false,
            1.0,
            DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        );
        assert!((over_yellow[3] - 1.0).abs() < 1e-6);
        assert!(over_yellow[1] > over_yellow[0] && over_yellow[1] > over_yellow[2]);
    }

    #[test]
    fn composite_pigment_boundary_min_u16_alpha_and_src_alpha_continuity() {
        // 1. Minimum non-zero 16-bit alpha (`dst_u16.a = 1`, ~1.526e-5 > 1e-5) stays finite & valid.
        let min_a = 1.0_f32 / 65535.0;
        let dst_min_premul = [min_a, min_a * 0.85, 0.0, min_a];
        let blue = [0.0, 0.15, 0.95];
        for lock_alpha in [false, true] {
            let out = composite_pigment_over_premul(
                dst_min_premul,
                blue,
                0.5,
                lock_alpha,
                1.0,
                DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            );
            assert!(
                out.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
                "non-finite or out-of-range output at dst_u16.a=1 (lock={lock_alpha}): {out:?}"
            );
            for ch in 0..3 {
                assert!(
                    out[ch] <= out[3] + 1e-6,
                    "premultiplied invariant violated at dst_u16.a=1: {out:?}"
                );
            }
            let expected_a = if lock_alpha { min_a } else { 0.5 + min_a * 0.5 };
            assert!((out[3] - expected_a).abs() < 1e-6);
        }

        // 2. Continuity across the `src_alpha = 1.0 - 1e-5` fast-path threshold.
        let yellow_half = [0.5, 0.425, 0.0, 0.5];
        let sa_below = 1.0 - 2e-5;
        let sa_above = 1.0 - 5e-6;
        let sa_exact = 1.0;
        for lock_alpha in [false, true] {
            let below = composite_pigment_over_premul(
                yellow_half,
                blue,
                sa_below,
                lock_alpha,
                1.0,
                DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            );
            let above = composite_pigment_over_premul(
                yellow_half,
                blue,
                sa_above,
                lock_alpha,
                1.0,
                DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            );
            let exact = composite_pigment_over_premul(
                yellow_half,
                blue,
                sa_exact,
                lock_alpha,
                1.0,
                DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            );
            for ch in 0..4 {
                assert!(
                    (below[ch] - above[ch]).abs() < 2e-3,
                    "discontinuity across 1 - 1e-5 (lock={lock_alpha}, ch={ch}): {below:?} vs {above:?}"
                );
                assert!(
                    (above[ch] - exact[ch]).abs() < 2e-3,
                    "discontinuity between 1 - 5e-6 and 1.0 (lock={lock_alpha}, ch={ch}): {above:?} vs {exact:?}"
                );
            }
        }
    }

    #[test]
    fn composite_pigment_white_over_black_continuous_near_opaque() {
        let black_premul = [0.0, 0.0, 0.0, 1.0];
        let white_rgb = [1.0, 1.0, 1.0];
        for lock_alpha in [false, true] {
            let below = composite_pigment_over_premul(
                black_premul,
                white_rgb,
                0.999_989,
                lock_alpha,
                1.0,
                DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            );
            let above = composite_pigment_over_premul(
                black_premul,
                white_rgb,
                0.999_991,
                lock_alpha,
                1.0,
                DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            );
            for ch in 0..3 {
                assert!(
                    below[ch] < above[ch] && above[ch] < 1.0,
                    "expected smooth monotonic progression below 1.0 (lock={lock_alpha}, ch={ch}): {below:?} vs {above:?}"
                );
                assert!(
                    (above[ch] - below[ch]) < 4e-3,
                    "white-over-black jump across 0.999989..0.999991 (lock={lock_alpha}, ch={ch}): {below:?} vs {above:?}"
                );
            }
            assert!((below[3] - 1.0).abs() < 1e-6);
            assert!((above[3] - 1.0).abs() < 1e-6);

            let opaque = composite_pigment_over_premul(
                black_premul,
                white_rgb,
                1.0,
                lock_alpha,
                1.0,
                DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
            );
            assert_eq!(opaque, [1.0, 1.0, 1.0, 1.0]);
        }
    }

    #[test]
    fn srgb_mix_identity_endpoints_symmetry_and_blue_yellow_neutral() {
        let palette = [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 0.0],
        ];
        for &c in &palette {
            for &t in &[0.0, 0.25, 0.5, 0.75, 1.0] {
                let m = mix_srgb_linear_rgb(c, c, t);
                for ch in 0..3 {
                    assert!((m[ch] - c[ch]).abs() < 1e-5);
                }
            }
        }
        for &a in &palette {
            for &b in &palette {
                let m0 = mix_srgb_linear_rgb(a, b, 0.0);
                let m1 = mix_srgb_linear_rgb(a, b, 1.0);
                for ch in 0..3 {
                    assert!((m0[ch] - a[ch]).abs() < 1e-5);
                    assert!((m1[ch] - b[ch]).abs() < 1e-5);
                }
                let ab = mix_srgb_linear_rgb(a, b, 0.35);
                let ba = mix_srgb_linear_rgb(b, a, 0.65);
                for ch in 0..3 {
                    assert!((ab[ch] - ba[ch]).abs() < 1e-5);
                }
            }
        }

        // Pure blue + pure yellow at 50% mixes to exact sRGB (0.5, 0.5, 0.5) => linear ~0.214041.
        let by = mix_srgb_linear_rgb([0.0, 0.0, 1.0], [1.0, 1.0, 0.0], 0.5);
        let expected_lin = srgb_to_linear_channel(0.5);
        for ch in 0..3 {
            assert!(
                (by[ch] - expected_lin).abs() < 1e-5,
                "expected neutral sRGB mid-grey linear {expected_lin}, got {by:?}"
            );
        }
    }

    #[test]
    fn composite_srgb_over_premul_opaque_semi_and_lock_alpha() {
        let yellow = [1.0, 1.0, 0.0, 1.0];
        let blue = [0.0, 0.0, 1.0];
        let opaque_mix = composite_srgb_over_premul(yellow, blue, 0.5, false);
        let expected_lin = srgb_to_linear_channel(0.5);
        assert!((opaque_mix[3] - 1.0).abs() < 1e-6);
        for &c in opaque_mix.iter().take(3) {
            assert!((c - expected_lin).abs() < 1e-5);
        }

        // Semi-transparent dst_a = 0.5, src_a = 0.5 => out_a = 0.75, t_srgb = 0.5 / 0.75 = 2/3.
        let semi_dst = [0.5, 0.5, 0.0, 0.5];
        let semi_out = composite_srgb_over_premul(semi_dst, blue, 0.5, false);
        assert!((semi_out[3] - 0.75).abs() < 1e-6);
        let expected_semi = mix_srgb_linear_rgb([1.0, 1.0, 0.0], blue, 0.5 / 0.75);
        for ch in 0..3 {
            assert!((semi_out[ch] - expected_semi[ch] * 0.75).abs() < 1e-5);
            assert!(semi_out[ch] <= semi_out[3] + 1e-6);
        }

        let locked = composite_srgb_over_premul(semi_dst, blue, 0.5, true);
        assert!((locked[3] - 0.5).abs() < 1e-6);
        for &c in locked.iter().take(3) {
            assert!((c - expected_lin * 0.5).abs() < 1e-5);
        }

        let locked_empty = composite_srgb_over_premul([0.0; 4], blue, 0.5, true);
        assert_eq!(locked_empty, [0.0; 4]);
    }
}
