const DIFFUSION_PAPER_RESISTANCE: f32 = 0.55;
const DIFFUSION_BASE_RATE: f32 = 0.045;
const GRANULATION_MOD_STRENGTH: f32 = 0.36;
const BACKRUN_EDGE_STRENGTH: f32 = 1.35;
const BACKRUN_CENTER_DILUTE: f32 = 0.08;

const NEIGHBOR_DX: array<i32, 8> = array<i32, 8>(-1, 1, 0, 0, -1, 1, -1, 1);
const NEIGHBOR_DY: array<i32, 8> = array<i32, 8>(0, 0, -1, 1, -1, -1, 1, 1);
const NEIGHBOR_W: array<f32, 8> = array<f32, 8>(1.0, 1.0, 1.0, 1.0, 0.5, 0.5, 0.5, 0.5);

struct WatercolorParams {
    width: u32,
    height: u32,
    water_diffusion: f32,
    granulation: f32,
    backrun_strength: f32,
    pigment_mix: f32,
    pigment_luminance_preserve: f32,
    lock_alpha: u32,
};

struct ImpastoShadeParams {
    width: u32,
    height: u32,
    padded_height: u32,
    padded_gloss: u32,
    light_dir: vec3<f32>,
    ndotl_flat: f32,
    half_dir: vec3<f32>,
    slope_scale: f32,
    specular: f32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0) var<uniform> wc_params: WatercolorParams;
@group(0) @binding(1) var<storage, read> wc_color_in: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> wc_wet_in: array<f32>;
@group(0) @binding(3) var<storage, read> wc_paper_height: array<f32>;
@group(0) @binding(4) var<storage, read_write> wc_color_out: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> wc_wet_out: array<f32>;

@group(0) @binding(6) var<uniform> imp_params: ImpastoShadeParams;
@group(0) @binding(7) var<storage, read> imp_color_in: array<vec4<f32>>;
@group(0) @binding(8) var<storage, read> imp_height_map: array<f32>;
@group(0) @binding(9) var<storage, read> imp_gloss_map: array<f32>;
@group(0) @binding(10) var<storage, read_write> imp_color_out: array<vec4<f32>>;

@compute @workgroup_size(16, 16)
fn watercolor_diffuse_step(@builtin(global_invocation_id) gid: vec3<u32>) {
    let x = gid.x;
    let y = gid.y;
    if (x >= wc_params.width || y >= wc_params.height) {
        return;
    }

    let idx = y * wc_params.width + x;
    let w_p = wc_wet_in[idx];
    let ph_p = clamp(wc_paper_height[idx], 0.0, 1.0);
    let wd = clamp(wc_params.water_diffusion, 0.0, 1.0);
    let lock_alpha = wc_params.lock_alpha != 0u;
    let use_km = wc_params.pigment_mix > 1e-4;

    var raw_out_sum = 0.0;
    var in_wet_sum = 0.0;
    var in_c = vec4<f32>(0.0);
    var in_straight_km = vec3<f32>(0.0);

    for (var n = 0u; n < 8u; n = n + 1u) {
        let nx = i32(x) + NEIGHBOR_DX[n];
        let ny = i32(y) + NEIGHBOR_DY[n];
        if (nx < 0 || ny < 0 || nx >= i32(wc_params.width) || ny >= i32(wc_params.height)) {
            continue;
        }
        let w_dir = NEIGHBOR_W[n];
        let q_idx = u32(ny) * wc_params.width + u32(nx);
        let ph_q = clamp(wc_paper_height[q_idx], 0.0, 1.0);
        let w_q = wc_wet_in[q_idx];

        let out_rate = max(1.0 - DIFFUSION_PAPER_RESISTANCE * ph_q, 0.0)
            * w_dir
            * DIFFUSION_BASE_RATE
            * wd;
        raw_out_sum = raw_out_sum + out_rate;

        if (w_q > 1e-5) {
            let in_rate = max(1.0 - DIFFUSION_PAPER_RESISTANCE * ph_p, 0.0)
                * w_dir
                * DIFFUSION_BASE_RATE
                * wd;
            let inflow = w_q * in_rate;
            in_wet_sum = in_wet_sum + inflow;

            let c_q = wc_color_in[q_idx];
            if (c_q.a > 1e-5) {
                if (use_km) {
                    let q_a = c_q.a;
                    let q_inv_a = 1.0 / q_a;
                    let q_straight = clamp(c_q.rgb * q_inv_a, vec3<f32>(0.0), vec3<f32>(1.0));
                    let w_c = q_a * inflow;
                    if (in_c.a <= 1e-6) {
                        in_straight_km = q_straight;
                        in_c.a = w_c;
                    } else {
                        let new_a = in_c.a + w_c;
                        let t = clamp(w_c / max(new_a, 1e-6), 0.0, 1.0);
                        in_straight_km = mix_linear_rgb_with_pigment(
                            in_straight_km,
                            q_straight,
                            t,
                            wc_params.pigment_mix,
                            wc_params.pigment_luminance_preserve,
                        );
                        in_c.a = new_a;
                    }
                } else {
                    in_c = in_c + c_q * inflow;
                }
            }
        }
    }

    let out_sum = min(raw_out_sum, 0.45);
    wc_wet_out[idx] = clamp(w_p * (1.0 - out_sum) + in_wet_sum, 0.0, 1.0);

    let cur = wc_color_in[idx];
    let out_c = min(w_p * out_sum, 0.45);
    if (in_c.a > 1e-5) {
        if (use_km) {
            let in_straight = in_straight_km;
            let stay_a = cur.a * (1.0 - out_c);
            var mixed: vec3<f32>;
            if (cur.a > 1e-5) {
                let cur_inv_a = 1.0 / cur.a;
                let cur_straight = clamp(cur.rgb * cur_inv_a, vec3<f32>(0.0), vec3<f32>(1.0));
                let mix_t = clamp(in_c.a / max(stay_a + in_c.a, 1e-5), 0.0, 1.0);
                mixed = mix_linear_rgb_with_pigment(
                    cur_straight,
                    in_straight,
                    mix_t,
                    wc_params.pigment_mix,
                    wc_params.pigment_luminance_preserve,
                );
            } else {
                mixed = in_straight;
            }
            var next_a = cur.a;
            if (!lock_alpha) {
                next_a = clamp(stay_a + in_c.a, 0.0, 1.0);
            }
            wc_color_out[idx] = vec4<f32>(
                clamp(mixed * next_a, vec3<f32>(0.0), vec3<f32>(next_a)),
                next_a,
            );
        } else if (lock_alpha) {
            if (cur.a <= 1e-5) {
                wc_color_out[idx] = cur;
            } else {
                let keep = 1.0 - out_c;
                let denom = max(cur.a * keep + in_c.a, 1e-5);
                let scale = cur.a / denom;
                wc_color_out[idx] = vec4<f32>(
                    clamp((cur.rgb * keep + in_c.rgb) * scale, vec3<f32>(0.0), vec3<f32>(cur.a)),
                    cur.a,
                );
            }
        } else {
            let keep = 1.0 - out_c;
            let raw_a = cur.a * keep + in_c.a;
            let next_a = clamp(raw_a, 0.0, 1.0);
            var norm = 1.0;
            if (raw_a > 1.0) {
                norm = next_a / raw_a;
            }
            wc_color_out[idx] = vec4<f32>(
                clamp((cur.rgb * keep + in_c.rgb) * norm, vec3<f32>(0.0), vec3<f32>(next_a)),
                next_a,
            );
        }
    } else if (!lock_alpha && cur.a > 1e-5) {
        let keep = 1.0 - out_c;
        let next_a = clamp(cur.a * keep, 0.0, 1.0);
        wc_color_out[idx] = vec4<f32>(
            clamp(cur.rgb * keep, vec3<f32>(0.0), vec3<f32>(next_a)),
            next_a,
        );
    } else {
        wc_color_out[idx] = cur;
    }
}

@compute @workgroup_size(16, 16)
fn watercolor_granulation_and_backrun(@builtin(global_invocation_id) gid: vec3<u32>) {
    let x = gid.x;
    let y = gid.y;
    if (x >= wc_params.width || y >= wc_params.height) {
        return;
    }

    let idx = y * wc_params.width + x;
    let w = wc_wet_in[idx];
    var cur = wc_color_in[idx];
    let lock_alpha = wc_params.lock_alpha != 0u;

    // 2. Paper-valley granulation pass.
    let gran = clamp(wc_params.granulation, 0.0, 1.0);
    if (gran > 1e-4 && w > 0.02 && cur.a > 1e-4) {
        let valley = 1.0 - clamp(wc_paper_height[idx], 0.0, 1.0);
        let mod_g = clamp(1.0 + gran * GRANULATION_MOD_STRENGTH * (valley - 0.5), 0.65, 1.32);
        let shade = clamp(1.0 - gran * 0.16 * (valley - 0.5), 0.75, 1.15);
        let inv_a = 1.0 / cur.a;
        let straight = clamp(cur.rgb * inv_a * shade, vec3<f32>(0.0), vec3<f32>(1.0));
        var next_a = cur.a;
        if (!lock_alpha) {
            next_a = clamp(cur.a * mod_g, 0.0, 1.0);
        }
        cur = vec4<f32>(
            clamp(straight * next_a, vec3<f32>(0.0), vec3<f32>(next_a)),
            next_a,
        );
    }

    // 3. Backrun / coffee-ring pigment rim pass.
    let backrun = clamp(wc_params.backrun_strength, 0.0, 1.0);
    if (backrun > 1e-4 && cur.a > 1e-4) {
        let a = cur.a;
        var left = w;
        if (x > 0u) {
            left = wc_wet_in[idx - 1u];
        }
        var right = w;
        if (x + 1u < wc_params.width) {
            right = wc_wet_in[idx + 1u];
        }
        var up = w;
        if (y > 0u) {
            up = wc_wet_in[idx - wc_params.width];
        }
        var down = w;
        if (y + 1u < wc_params.height) {
            down = wc_wet_in[idx + wc_params.width];
        }
        let min_neighbor_wet = min(min(left, right), min(up, down));
        let dry_edge = clamp(w - min_neighbor_wet, 0.0, 1.0);

        if (w > 0.04 && dry_edge > 0.05) {
            let edge_f = clamp(dry_edge * backrun * BACKRUN_EDGE_STRENGTH, 0.0, 0.72);
            let inv_a = 1.0 / a;
            let dark_mul = 1.0 - edge_f * 0.42;
            let straight = clamp(cur.rgb * inv_a * dark_mul, vec3<f32>(0.0), vec3<f32>(1.0));
            var next_a = a;
            if (!lock_alpha) {
                next_a = clamp(a + (1.0 - a) * edge_f * 0.28, 0.0, 1.0);
            }
            cur = vec4<f32>(
                clamp(straight * next_a, vec3<f32>(0.0), vec3<f32>(next_a)),
                next_a,
            );
        } else if (w > 0.25 && dry_edge < 0.02 && !lock_alpha) {
            let center_f = clamp(1.0 - BACKRUN_CENTER_DILUTE * backrun * w, 0.85, 1.0);
            let next_a = clamp(a * center_f, 0.0, 1.0);
            cur = vec4<f32>(
                clamp(cur.rgb * center_f, vec3<f32>(0.0), vec3<f32>(next_a)),
                next_a,
            );
        }
    }

    wc_color_out[idx] = cur;
}

fn normalize3(v: vec3<f32>) -> vec3<f32> {
    let len = length(v);
    if (len <= 1e-6) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return v / len;
}

@compute @workgroup_size(16, 16)
fn impasto_relief_shade(@builtin(global_invocation_id) gid: vec3<u32>) {
    let x = gid.x;
    let y = gid.y;
    let w = imp_params.width;
    let h = imp_params.height;
    if (x >= w || y >= h) {
        return;
    }

    let idx = y * w + x;
    let px = imp_color_in[idx];
    let a = clamp(px.a, 0.0, 1.0);
    if (a <= 1e-4) {
        imp_color_out[idx] = px;
        return;
    }

    let padded_w = w + 2u;
    var h_tl: f32;
    var h_t: f32;
    var h_tr: f32;
    var h_l: f32;
    var h_c: f32;
    var h_r: f32;
    var h_bl: f32;
    var h_b: f32;
    var h_br: f32;

    if (imp_params.padded_height != 0u) {
        let px_pad = x + 1u;
        let py_pad = y + 1u;
        let row0 = (py_pad - 1u) * padded_w;
        let row1 = py_pad * padded_w;
        let row2 = (py_pad + 1u) * padded_w;
        h_tl = imp_height_map[row0 + px_pad - 1u];
        h_t = imp_height_map[row0 + px_pad];
        h_tr = imp_height_map[row0 + px_pad + 1u];
        h_l = imp_height_map[row1 + px_pad - 1u];
        h_c = imp_height_map[row1 + px_pad];
        h_r = imp_height_map[row1 + px_pad + 1u];
        h_bl = imp_height_map[row2 + px_pad - 1u];
        h_b = imp_height_map[row2 + px_pad];
        h_br = imp_height_map[row2 + px_pad + 1u];
    } else {
        var x0 = 0u;
        if (x > 0u) {
            x0 = x - 1u;
        }
        let x1 = min(x + 1u, w - 1u);
        var y0 = 0u;
        if (y > 0u) {
            y0 = y - 1u;
        }
        let y1 = min(y + 1u, h - 1u);
        let row0 = y0 * w;
        let row1 = y * w;
        let row2 = y1 * w;
        h_tl = imp_height_map[row0 + x0];
        h_t = imp_height_map[row0 + x];
        h_tr = imp_height_map[row0 + x1];
        h_l = imp_height_map[row1 + x0];
        h_c = imp_height_map[row1 + x];
        h_r = imp_height_map[row1 + x1];
        h_bl = imp_height_map[row2 + x0];
        h_b = imp_height_map[row2 + x];
        h_br = imp_height_map[row2 + x1];
    }

    if (h_tl <= 1e-4 && h_t <= 1e-4 && h_tr <= 1e-4
        && h_l <= 1e-4 && h_c <= 1e-4 && h_r <= 1e-4
        && h_bl <= 1e-4 && h_b <= 1e-4 && h_br <= 1e-4) {
        imp_color_out[idx] = px;
        return;
    }

    let gx = (h_tr + 2.0 * h_r + h_br) - (h_tl + 2.0 * h_l + h_bl);
    let gy = (h_bl + 2.0 * h_b + h_br) - (h_tl + 2.0 * h_t + h_tr);

    if (abs(gx) <= 1e-7 && abs(gy) <= 1e-7) {
        imp_color_out[idx] = px;
        return;
    }

    let n = normalize3(vec3<f32>(
        -gx * imp_params.slope_scale,
        -gy * imp_params.slope_scale,
        1.0,
    ));
    let ndotl = max(dot(n, imp_params.light_dir), 0.0);
    let diffuse_delta = (ndotl - imp_params.ndotl_flat) / imp_params.ndotl_flat;
    let diffuse_mod = clamp(1.0 + diffuse_delta * 0.48, 0.45, 1.55);

    let ndoth = max(dot(n, imp_params.half_dir), 0.0);
    let slope_mag = min(sqrt(gx * gx + gy * gy), 1.0);
    var gloss_raw: f32;
    if (imp_params.padded_gloss != 0u) {
        gloss_raw = imp_gloss_map[(y + 1u) * padded_w + (x + 1u)];
    } else {
        gloss_raw = imp_gloss_map[idx];
    }
    let gloss = clamp(gloss_raw, 0.0, 1.0);
    let shininess = 12.0 + gloss * 52.0;
    var ndoth_pow = 0.0;
    if (ndoth > 0.0) {
        ndoth_pow = pow(ndoth, shininess);
    }
    let spec_raw = ndoth_pow
        * imp_params.specular
        * (0.20 + 0.80 * gloss)
        * min(slope_mag * 2.5, 1.0);

    imp_color_out[idx] = vec4<f32>(
        clamp(px.rgb * diffuse_mod + vec3<f32>(spec_raw * 0.42 * a), vec3<f32>(0.0), vec3<f32>(a)),
        px.a,
    );
}
