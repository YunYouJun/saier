const REFLECTANCE_EPS: f32 = 0.005;
const SPEC_R_LO: vec3<f32> = vec3<f32>(0.01, 0.01, 0.02);
const SPEC_R_HI: vec3<f32> = vec3<f32>(0.08, 0.70, 0.95);
const SPEC_G_LO: vec3<f32> = vec3<f32>(0.03, 0.11, 0.56);
const SPEC_G_HI: vec3<f32> = vec3<f32>(0.78, 0.28, 0.04);
const SPEC_B_LO: vec3<f32> = vec3<f32>(0.96, 0.88, 0.42);
const SPEC_B_HI: vec3<f32> = vec3<f32>(0.14, 0.02, 0.01);

const SPEC_TO_R_LO: vec3<f32> = vec3<f32>(0.036989745, 0.01376092, -0.10960037);
const SPEC_TO_R_HI: vec3<f32> = vec3<f32>(-0.12967454, 0.46815827, 0.720366);
const SPEC_TO_G_LO: vec3<f32> = vec3<f32>(-0.248321, -0.128872, 0.5434443);
const SPEC_TO_G_HI: vec3<f32> = vec3<f32>(0.8744232, 0.15364005, -0.19431458);
const SPEC_TO_B_LO: vec3<f32> = vec3<f32>(0.56852096, 0.49695998, 0.08880366);
const SPEC_TO_B_HI: vec3<f32> = vec3<f32>(-0.14174397, -0.04328898, 0.03074834);

struct Spec6 {
    lo: vec3<f32>,
    hi: vec3<f32>,
};

fn rgb_to_spec_clamped(rgb: vec3<f32>) -> Spec6 {
    let lo = clamp(
        rgb.r * SPEC_R_LO + rgb.g * SPEC_G_LO + rgb.b * SPEC_B_LO,
        vec3<f32>(REFLECTANCE_EPS),
        vec3<f32>(1.0),
    );
    let hi = clamp(
        rgb.r * SPEC_R_HI + rgb.g * SPEC_G_HI + rgb.b * SPEC_B_HI,
        vec3<f32>(REFLECTANCE_EPS),
        vec3<f32>(1.0),
    );
    return Spec6(lo, hi);
}

fn spec_to_rgb(s: Spec6) -> vec3<f32> {
    return vec3<f32>(
        dot(SPEC_TO_R_LO, s.lo) + dot(SPEC_TO_R_HI, s.hi),
        dot(SPEC_TO_G_LO, s.lo) + dot(SPEC_TO_G_HI, s.hi),
        dot(SPEC_TO_B_LO, s.lo) + dot(SPEC_TO_B_HI, s.hi),
    );
}

fn ks_from_reflectance_v3(r: vec3<f32>) -> vec3<f32> {
    let one_minus_r = vec3<f32>(1.0) - r;
    return (one_minus_r * one_minus_r) / (2.0 * r);
}

fn reflectance_from_ks_v3(ks: vec3<f32>) -> vec3<f32> {
    let k = max(ks, vec3<f32>(0.0));
    return clamp(vec3<f32>(1.0) + k - sqrt(k * k + 2.0 * k), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn rec709_luminance(rgb: vec3<f32>) -> f32 {
    return 0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b;
}

fn mix_pigment_linear_rgb(a_in: vec3<f32>, b_in: vec3<f32>, t_in: f32, lum_preserve: f32) -> vec3<f32> {
    let a = clamp(a_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let b = clamp(b_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let t = clamp(t_in, 0.0, 1.0);
    if (t <= 0.0) {
        return a;
    }
    if (t >= 1.0) {
        return b;
    }
    let inv_t = 1.0 - t;

    let spec_a = rgb_to_spec_clamped(a);
    let spec_b = rgb_to_spec_clamped(b);
    let recon_a = spec_to_rgb(spec_a);
    let recon_b = spec_to_rgb(spec_b);

    let res_a = a - recon_a;
    let res_b = b - recon_b;

    let ks_mix_lo = ks_from_reflectance_v3(spec_a.lo) * inv_t + ks_from_reflectance_v3(spec_b.lo) * t;
    let ks_mix_hi = ks_from_reflectance_v3(spec_a.hi) * inv_t + ks_from_reflectance_v3(spec_b.hi) * t;
    let r_mix = Spec6(reflectance_from_ks_v3(ks_mix_lo), reflectance_from_ks_v3(ks_mix_hi));

    let base_rgb = spec_to_rgb(r_mix);
    var km_rgb = clamp(base_rgb + res_a * inv_t + res_b * t, vec3<f32>(0.0), vec3<f32>(1.0));

    let lum_p = clamp(lum_preserve, 0.0, 1.0);
    if (lum_p > 1e-4) {
        let rgb_lin = a * inv_t + b * t;
        let y_lin = rec709_luminance(rgb_lin);
        let y_km = rec709_luminance(km_rgb);
        if (y_km > 1e-5) {
            let y_target = y_km + (y_lin - y_km) * lum_p;
            let scale = clamp(y_target / y_km, 0.5, 2.0);
            let scaled = km_rgb * scale;
            let peak = max(scaled.r, max(scaled.g, scaled.b));
            if (peak > 1.0) {
                let y_clip = clamp(y_target, 0.0, 1.0);
                let alpha = clamp((1.0 - y_clip) / max(peak - y_clip, 1e-5), 0.0, 1.0);
                km_rgb = clamp(
                    vec3<f32>(y_clip) + alpha * (scaled - vec3<f32>(y_clip)),
                    vec3<f32>(0.0),
                    vec3<f32>(1.0),
                );
            } else {
                km_rgb = clamp(scaled, vec3<f32>(0.0), vec3<f32>(1.0));
            }
        }
    }

    return km_rgb;
}

fn mix_linear_rgb_with_pigment(
    a: vec3<f32>,
    b: vec3<f32>,
    t_in: f32,
    pigment_mix: f32,
    lum_preserve: f32,
) -> vec3<f32> {
    let t = clamp(t_in, 0.0, 1.0);
    let inv_t = 1.0 - t;
    let lin = clamp(
        clamp(a, vec3<f32>(0.0), vec3<f32>(1.0)) * inv_t + clamp(b, vec3<f32>(0.0), vec3<f32>(1.0)) * t,
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    let pm = clamp(pigment_mix, 0.0, 1.0);
    if (pm <= 1e-4) {
        return lin;
    }
    let km = mix_pigment_linear_rgb(a, b, t, lum_preserve);
    if (pm >= 1.0 - 1e-4) {
        return km;
    }
    let inv_pm = 1.0 - pm;
    return clamp(lin * inv_pm + km * pm, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn composite_pigment_over_premul(
    dst_premul: vec4<f32>,
    src_straight_rgb: vec3<f32>,
    src_alpha: f32,
    lock_alpha: bool,
    pigment_mix: f32,
    lum_preserve: f32,
) -> vec4<f32> {
    let sa = clamp(src_alpha, 0.0, 1.0);
    if (sa <= 0.0) {
        return dst_premul;
    }
    let dst_a = clamp(dst_premul.a, 0.0, 1.0);
    let src_rgb = clamp(src_straight_rgb, vec3<f32>(0.0), vec3<f32>(1.0));

    if (lock_alpha && dst_a <= 1e-5) {
        return dst_premul;
    }

    if (pigment_mix <= 1e-4 || dst_a <= 1e-5 || sa >= 1.0) {
        let inv_sa = 1.0 - sa;
        if (lock_alpha) {
            return vec4<f32>(
                clamp(src_rgb * (sa * dst_a) + dst_premul.rgb * inv_sa, vec3<f32>(0.0), vec3<f32>(1.0)),
                dst_premul.a,
            );
        }
        return vec4<f32>(
            clamp(src_rgb * sa + dst_premul.rgb * inv_sa, vec3<f32>(0.0), vec3<f32>(1.0)),
            clamp(sa + dst_a * inv_sa, 0.0, 1.0),
        );
    }

    let inv_dst_a = 1.0 / dst_a;
    let dst_straight = clamp(dst_premul.rgb * inv_dst_a, vec3<f32>(0.0), vec3<f32>(1.0));
    let mixed = mix_linear_rgb_with_pigment(dst_straight, src_rgb, sa, pigment_mix, lum_preserve);

    if (lock_alpha) {
        return vec4<f32>(
            clamp(mixed * dst_a, vec3<f32>(0.0), vec3<f32>(1.0)),
            dst_premul.a,
        );
    }

    let src_only_a = sa * (1.0 - dst_a);
    let out_a = clamp(sa + dst_a * (1.0 - sa), 0.0, 1.0);
    return vec4<f32>(
        clamp(mixed * dst_a + src_rgb * src_only_a, vec3<f32>(0.0), vec3<f32>(1.0)),
        out_a,
    );
}

fn mix_srgb_linear_rgb(a_in: vec3<f32>, b_in: vec3<f32>, t_in: f32) -> vec3<f32> {
    let a = clamp(a_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let b = clamp(b_in, vec3<f32>(0.0), vec3<f32>(1.0));
    let t = clamp(t_in, 0.0, 1.0);
    if (t <= 0.0) {
        return a;
    }
    if (t >= 1.0) {
        return b;
    }
    let inv_t = 1.0 - t;
    let sr = linear_to_srgb_channel(a.r) * inv_t + linear_to_srgb_channel(b.r) * t;
    let sg = linear_to_srgb_channel(a.g) * inv_t + linear_to_srgb_channel(b.g) * t;
    let sb = linear_to_srgb_channel(a.b) * inv_t + linear_to_srgb_channel(b.b) * t;
    return clamp(
        vec3<f32>(
            srgb_to_linear_channel(sr),
            srgb_to_linear_channel(sg),
            srgb_to_linear_channel(sb),
        ),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
}

fn composite_srgb_over_premul(
    dst_premul: vec4<f32>,
    src_straight_rgb: vec3<f32>,
    src_alpha: f32,
    lock_alpha: bool,
) -> vec4<f32> {
    let sa = clamp(src_alpha, 0.0, 1.0);
    if (sa <= 0.0) {
        return dst_premul;
    }
    let dst_a = clamp(dst_premul.a, 0.0, 1.0);
    if (lock_alpha && dst_a <= 1e-5) {
        return dst_premul;
    }
    let src_rgb = clamp(src_straight_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (dst_a <= 1e-5 || sa >= 1.0) {
        let inv_sa = 1.0 - sa;
        if (lock_alpha) {
            return vec4<f32>(
                clamp(src_rgb * (sa * dst_a) + dst_premul.rgb * inv_sa, vec3<f32>(0.0), vec3<f32>(1.0)),
                dst_premul.a,
            );
        }
        return vec4<f32>(
            clamp(src_rgb * sa + dst_premul.rgb * inv_sa, vec3<f32>(0.0), vec3<f32>(1.0)),
            clamp(sa + dst_a * inv_sa, 0.0, 1.0),
        );
    }

    let inv_dst_a = 1.0 / dst_a;
    let dst_straight = clamp(dst_premul.rgb * inv_dst_a, vec3<f32>(0.0), vec3<f32>(1.0));
    if (lock_alpha) {
        let mixed = mix_srgb_linear_rgb(dst_straight, src_rgb, sa);
        return vec4<f32>(
            clamp(mixed * dst_a, vec3<f32>(0.0), vec3<f32>(1.0)),
            dst_premul.a,
        );
    }

    let out_a = clamp(sa + dst_a * (1.0 - sa), 0.0, 1.0);
    let t_srgb = clamp(sa / out_a, 0.0, 1.0);
    let mixed = mix_srgb_linear_rgb(dst_straight, src_rgb, t_srgb);
    return vec4<f32>(
        clamp(mixed * out_a, vec3<f32>(0.0), vec3<f32>(1.0)),
        out_a,
    );
}
