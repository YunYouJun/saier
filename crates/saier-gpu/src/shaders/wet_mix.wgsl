struct WetMixParams {
    canvas_size: vec2<u32>,
    grid_size: vec2<u32>,
    tip_size: vec2<u32>,
    paper_size: vec2<u32>,
    has_tip: u32,
    has_paper: u32,
    lock_alpha: u32,
    keep_opacity: u32,
    sample_all: u32,
    persistence: f32,
    strength: f32,
    blending: f32,
    dilution: f32,
    pigment_mix: f32,
    pigment_luminance_preserve: f32,
    has_dual_tip: u32,
    paint_load: vec4<f32>,
    dual_tip_size: vec2<u32>,
    _pad3: u32,
    _pad4: u32,
    pressure_color_load: f32,
    pressure_blending: f32,
    pressure_dilution: f32,
    _pad5: u32,
};

struct WetMixStepUniform {
    dab_index: u32,
    sample_min_x: i32,
    sample_min_y: i32,
    sample_w: u32,
    sample_h: u32,
    stamp_x0: i32,
    stamp_y0: i32,
    stamp_x1: i32,
    stamp_y1: i32,
    blit_count: u32,
    blit_base: u32,
    watercolor_fringe: f32,
};

struct WetMixDab {
    x: f32,
    y: f32,
    radius: f32,
    opacity: f32,
    hardness: f32,
    r: f32,
    g: f32,
    b: f32,
    roundness: f32,
    rotation: f32,
    wet_edge: f32,
    pressure: f32, // GpuLiveDab.dilution in ordinary stamp shaders
    texture_strength: f32,
    texture_scale: f32,
    texture_edge_only: f32,
    flags: u32,
    dual_scale: f32,
    dual_rotation: f32,
    dual_offset_x: f32,
    dual_offset_y: f32,
};

struct WetMixState {
    bucket_rgba: vec4<f32>,
    mixed_dab_rgba: vec4<f32>,
    initialized: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

const PAGE_UNMAPPED: u32 = 0xffffffffu;

// Common read-only resources (@group(0))
@group(0) @binding(0) var<uniform> params: WetMixParams;
@group(0) @binding(1) var<uniform> step: WetMixStepUniform;
@group(0) @binding(2) var<storage, read> dabs: array<WetMixDab>;
@group(0) @binding(3) var<storage, read> page_table: array<u32>;
@group(0) @binding(4) var tip_tex: texture_2d<f32>;
@group(0) @binding(5) var paper_tex: texture_2d<f32>;
@group(0) @binding(6) var dual_tip_tex: texture_2d<f32>;

fn sample_dual_tip(
    dx: f32,
    dy: f32,
    radius: f32,
    dual_scale: f32,
    dual_rotation: f32,
    dual_offset: vec2<f32>,
    dual_tip_size: vec2<u32>,
) -> f32 {
    let w = i32(dual_tip_size.x);
    let h = i32(dual_tip_size.y);
    if (w <= 0 || h <= 0) {
        return 0.0;
    }
    if (w == 1 && h == 1) {
        return textureLoad(dual_tip_tex, vec2<i32>(0, 0), 0).r;
    }
    let period = max(2.0 * radius * clamp(dual_scale, 0.1, 4.0), 1.0);
    let sin_r = sin(dual_rotation);
    let cos_r = cos(dual_rotation);
    let rx = dx * cos_r + dy * sin_r;
    let ry = -dx * sin_r + dy * cos_r;
    let u = fract(rx / period + 0.5 + dual_offset.x);
    let v = fract(ry / period + 0.5 + dual_offset.y);
    let fu = u * f32(w) - 0.5;
    let fv = v * f32(h) - 0.5;
    let ix0 = i32(floor(fu));
    let iy0 = i32(floor(fv));
    let fx = clamp(fu - f32(ix0), 0.0, 1.0);
    let fy = clamp(fv - f32(iy0), 0.0, 1.0);
    let x0 = ((ix0 % w) + w) % w;
    let y0 = ((iy0 % h) + h) % h;
    let x1 = (x0 + 1) % w;
    let y1 = (y0 + 1) % h;

    let a00 = textureLoad(dual_tip_tex, vec2<i32>(x0, y0), 0).r;
    let a10 = textureLoad(dual_tip_tex, vec2<i32>(x1, y0), 0).r;
    let a01 = textureLoad(dual_tip_tex, vec2<i32>(x0, y1), 0).r;
    let a11 = textureLoad(dual_tip_tex, vec2<i32>(x1, y1), 0).r;
    let top = a00 + (a10 - a00) * fx;
    let bot = a01 + (a11 - a01) * fx;
    return clamp(top + (bot - top) * fy, 0.0, 1.0);
}

fn combine_dual_brush_alpha(primary: f32, secondary: f32, strength: f32, mode: u32) -> f32 {
    let s = clamp(strength, 0.0, 1.0);
    if (s <= 1e-4) {
        return primary;
    }
    if (mode == 0u) {
        return primary * (1.0 - s + s * secondary);
    } else if (mode == 1u) {
        return clamp(primary - secondary * s, 0.0, 1.0);
    } else if (mode == 2u) {
        return primary + (min(primary, secondary) - primary) * s;
    } else {
        var ov: f32;
        if (primary < 0.5) {
            ov = 2.0 * primary * secondary;
        } else {
            ov = 1.0 - 2.0 * (1.0 - primary) * (1.0 - secondary);
        }
        return clamp(primary + (ov - primary) * s, 0.0, 1.0);
    }
}

// Pass A resources (@group(1) bindings 0..=1)
@group(1) @binding(0) var<storage, read> sample_src_tiles: array<vec2<u32>>;
@group(1) @binding(1) var<storage, read_write> wet_state_rw: WetMixState;

// Pass B resources (@group(1) bindings 2..=3)
@group(1) @binding(2) var<storage, read> wet_state_ro: WetMixState;
@group(1) @binding(3) var<storage, read_write> working_tiles_rw: array<vec2<u32>>;

// Pass C resources (@group(1) bindings 4..=7)
@group(1) @binding(4) var<storage, read> blit_list: array<vec4<u32>>;
@group(1) @binding(5) var<storage, read> working_tiles_ro: array<vec2<u32>>;
@group(1) @binding(6) var<storage, read> below_tiles_ro: array<u32>;
@group(1) @binding(7) var committed_out: texture_storage_2d<rgba8unorm, write>;

var<workgroup> wg_sum: array<vec4<f32>, 256>;
var<workgroup> wg_count: array<u32, 256>;

fn unpack_u16x4(p: vec2<u32>) -> vec4<f32> {
    let inv = 1.0 / 65535.0;
    return vec4<f32>(
        f32(p.x & 0xffffu) * inv,
        f32(p.x >> 16u) * inv,
        f32(p.y & 0xffffu) * inv,
        f32(p.y >> 16u) * inv,
    );
}

fn pack_u16x4(c: vec4<f32>) -> vec2<u32> {
    let q = vec4<u32>(clamp(c, vec4<f32>(0.0), vec4<f32>(1.0)) * 65535.0 + vec4<f32>(0.5));
    return vec2<u32>(q.r | (q.g << 16u), q.b | (q.a << 16u));
}

@compute @workgroup_size(16, 16, 1)
fn sample_and_mix_bucket(@builtin(local_invocation_index) tid: u32) {
    let dab = dabs[step.dab_index];
    let sample_r = max(dab.radius * 0.75, 1.0);
    let r2 = sample_r * sample_r;
    let total = step.sample_w * step.sample_h;

    var local_sum = vec4<f32>(0.0);
    var local_count = 0u;
    var i = tid;
    while (i < total) {
        let gx = i32(i % step.sample_w);
        let gy = i32(i / step.sample_w);
        let doc_x = step.sample_min_x + gx;
        let doc_y = step.sample_min_y + gy;
        let dx = (f32(doc_x) + 0.5) - dab.x;
        let dy = (f32(doc_y) + 0.5) - dab.y;
        if (dx * dx + dy * dy <= r2) {
            local_count = local_count + 1u;
            if (doc_x >= 0 && doc_y >= 0) {
                let tx = u32(doc_x) >> 8u;
                let ty = u32(doc_y) >> 8u;
                if (tx < params.grid_size.x && ty < params.grid_size.y) {
                    let pt_idx = ty * params.grid_size.x + tx;
                    let slot = page_table[pt_idx];
                    if (slot != PAGE_UNMAPPED) {
                        let lx = u32(doc_x) & 255u;
                        let ly = u32(doc_y) & 255u;
                        let px_idx = slot * 65536u + ly * 256u + lx;
                        let px = unpack_u16x4(sample_src_tiles[px_idx]);
                        if (px.a > 0.0) {
                            local_sum = local_sum + px;
                        }
                    }
                }
            }
        }
        i = i + 256u;
    }

    wg_sum[tid] = local_sum;
    wg_count[tid] = local_count;
    workgroupBarrier();

    var stride = 128u;
    while (stride > 0u) {
        if (tid < stride) {
            wg_sum[tid] = wg_sum[tid] + wg_sum[tid + stride];
            wg_count[tid] = wg_count[tid] + wg_count[tid + stride];
        }
        workgroupBarrier();
        stride = stride >> 1u;
    }

    if (tid != 0u) {
        return;
    }

    let total_count = wg_count[0];
    let total_sum = wg_sum[0];
    var sampled = vec4<f32>(0.0);
    if (total_count > 0u && total_sum.a > 1e-6) {
        let avg_a = clamp(total_sum.a / f32(total_count), 0.0, 1.0);
        let inv_a = 1.0 / total_sum.a;
        sampled = vec4<f32>(clamp(total_sum.rgb * inv_a, vec3<f32>(0.0), vec3<f32>(1.0)), avg_a);
    }

    let p = clamp(params.persistence, 0.0, 0.99);
    // Mirrors SmudgeConfig::effective_mixing. Only lane zero runs this per dab.
    var blending = clamp(params.blending, 0.0, 1.0);
    var dilution = clamp(params.dilution, 0.0, 1.0);
    var load = clamp(params.paint_load.a, 0.0, 1.0);
    let pressure_enabled = params.pressure_color_load > 0.0 || params.pressure_blending > 0.0 || params.pressure_dilution > 0.0;
    if (pressure_enabled) {
        let light = 1.0 - dab.pressure;
        load *= 1.0 - light * params.pressure_color_load;
        blending += (1.0 - blending) * (light * params.pressure_blending);
        dilution += (1.0 - dilution) * (light * params.pressure_dilution);
    }
    let load_alpha = load * (1.0 - dilution * 0.65);
    let load_rgb = select(params.paint_load.rgb, vec3<f32>(dab.r, dab.g, dab.b), params.paint_load.a > 1e-4);

    var bucket = wet_state_rw.bucket_rgba;
    if (wet_state_rw.initialized == 0u) {
        if (load_alpha > 0.0) {
            let pickup_w = (1.0 - load_alpha) * blending;
            let total_w = max(load_alpha + pickup_w * sampled.a, 1e-6);
            if (params.pigment_mix <= 1e-4) {
                bucket = vec4<f32>(
                    clamp((load_rgb * load_alpha + sampled.rgb * sampled.a * pickup_w) / total_w, vec3<f32>(0.0), vec3<f32>(1.0)),
                    clamp(load_alpha + sampled.a * pickup_w, 0.0, 1.0),
                );
            } else {
                let w_b = pickup_w * sampled.a;
                let t = clamp(w_b / total_w, 0.0, 1.0);
                let rgb = mix_linear_rgb_with_pigment(
                    load_rgb,
                    sampled.rgb,
                    t,
                    params.pigment_mix,
                    params.pigment_luminance_preserve,
                );
                bucket = vec4<f32>(
                    rgb,
                    clamp(load_alpha + sampled.a * pickup_w, 0.0, 1.0),
                );
            }
        } else {
            bucket = sampled;
        }
        wet_state_rw.initialized = 1u;
    } else {
        let pickup_ratio = (1.0 - p) * blending;
        let keep_ratio = 1.0 - pickup_ratio;
        if (params.pigment_mix <= 1e-4) {
            let prev_p = vec4<f32>(bucket.rgb * bucket.a, bucket.a);
            let samp_p = vec4<f32>(sampled.rgb * sampled.a, sampled.a);
            let mix_a = prev_p.a * keep_ratio + samp_p.a * pickup_ratio;
            if (mix_a > 1e-6) {
                bucket = vec4<f32>(
                    clamp((prev_p.rgb * keep_ratio + samp_p.rgb * pickup_ratio) / mix_a, vec3<f32>(0.0), vec3<f32>(1.0)),
                    clamp(mix_a, 0.0, 1.0),
                );
            } else {
                bucket = vec4<f32>(0.0);
            }
        } else {
            let w_a = bucket.a * keep_ratio;
            let w_b = sampled.a * pickup_ratio;
            let mix_a = w_a + w_b;
            if (mix_a > 1e-6) {
                let t = clamp(w_b / mix_a, 0.0, 1.0);
                let rgb = mix_linear_rgb_with_pigment(
                    bucket.rgb,
                    sampled.rgb,
                    t,
                    params.pigment_mix,
                    params.pigment_luminance_preserve,
                );
                bucket = vec4<f32>(
                    rgb,
                    clamp(mix_a, 0.0, 1.0),
                );
            } else {
                bucket = vec4<f32>(0.0);
            }
        }

        if (load_alpha > 0.0) {
            let inject_w = clamp(load_alpha * (1.0 - blending * 0.65), 0.05, 0.85);
            let cur_a = bucket.a;
            let out_a = clamp(max(cur_a * (1.0 - inject_w) + load_alpha * inject_w, load_alpha * (1.0 - dilution * 0.5)), 0.0, 1.0);
            let denom = max(cur_a * (1.0 - inject_w) + load_alpha * inject_w, 1e-6);
            if (params.pigment_mix <= 1e-4) {
                bucket = vec4<f32>(
                    clamp((bucket.rgb * cur_a * (1.0 - inject_w) + load_rgb * load_alpha * inject_w) / denom, vec3<f32>(0.0), vec3<f32>(1.0)),
                    out_a,
                );
            } else {
                let w_b_inj = load_alpha * inject_w;
                let t = clamp(w_b_inj / denom, 0.0, 1.0);
                let rgb = mix_linear_rgb_with_pigment(
                    bucket.rgb,
                    load_rgb,
                    t,
                    params.pigment_mix,
                    params.pigment_luminance_preserve,
                );
                bucket = vec4<f32>(rgb, out_a);
            }
        }
    }

    wet_state_rw.bucket_rgba = bucket;
    if (bucket.a <= 1e-4) {
        wet_state_rw.mixed_dab_rgba = vec4<f32>(bucket.rgb, 0.0);
    } else {
        let str_c = clamp(params.strength, 0.0, 1.0);
        let mixed_op = select(
            clamp(bucket.a * str_c * max(dab.opacity, select(0.01, 0.0, pressure_enabled)), 0.0, 1.0),
            clamp(bucket.a * str_c, 0.0, 1.0),
            params.paint_load.a <= 0.0,
        );
        wet_state_rw.mixed_dab_rgba = vec4<f32>(bucket.rgb, mixed_op);
    }
}

@compute @workgroup_size(16, 16, 1)
fn stamp_mixed_dab(@builtin(global_invocation_id) gid: vec3<u32>) {
    let mixed = wet_state_ro.mixed_dab_rgba;
    if (mixed.a <= 0.0) {
        return;
    }
    let doc_x = step.stamp_x0 + i32(gid.x);
    let doc_y = step.stamp_y0 + i32(gid.y);
    if (doc_x > step.stamp_x1 || doc_y > step.stamp_y1) {
        return;
    }
    if (doc_x < 0 || doc_y < 0) {
        return;
    }

    let tx = u32(doc_x) >> 8u;
    let ty = u32(doc_y) >> 8u;
    if (tx >= params.grid_size.x || ty >= params.grid_size.y) {
        return;
    }
    let slot = page_table[ty * params.grid_size.x + tx];
    if (slot == PAGE_UNMAPPED) {
        return;
    }

    let dab = dabs[step.dab_index];
    if (dab.radius <= 0.0) {
        return;
    }
    let r = max(dab.radius, 0.5);
    let inv_r = 1.0 / r;
    let inv_roundness = 1.0 / clamp(dab.roundness, 0.05, 1.0);
    let dx = (f32(doc_x) + 0.5) - dab.x;
    let dy = (f32(doc_y) + 0.5) - dab.y;

    var rx: f32;
    var ry: f32;
    if (abs(dab.rotation) > 1e-4) {
        let sin_r = sin(-dab.rotation);
        let cos_r = cos(-dab.rotation);
        rx = (dx * cos_r - dy * sin_r) * inv_r;
        ry = (dx * sin_r + dy * cos_r) * inv_r;
    } else {
        rx = dx * inv_r;
        ry = dy * inv_r;
    }
    let ny = ry * inv_roundness;

    var falloff = 0.0;
    if (params.has_tip != 0u) {
        falloff = sample_custom_tip(rx, ny, params.tip_size);
    } else {
        let d2 = rx * rx + ny * ny;
        let outer = 1.0 + 0.5 * inv_r;
        if (d2 >= outer * outer) {
            return;
        }
        let inner_norm = clamp(dab.hardness, 0.0, 0.99);
        if (d2 <= inner_norm * inner_norm) {
            falloff = 1.0;
        } else {
            let inv_edge = 1.0 / max(outer - inner_norm, 0.01);
            let t = clamp((sqrt(d2) - inner_norm) * inv_edge, 0.0, 1.0);
            falloff = 1.0 - t * t * (3.0 - 2.0 * t);
        }
    }
    if (falloff <= 0.0) {
        return;
    }

    let dual_strength = f32((dab.flags >> 24u) & 0xffu) / 255.0;
    if (params.has_dual_tip != 0u && dual_strength > 1e-4) {
        let dual_blend = (dab.flags >> 5u) & 0x3u;
        let sec_a = sample_dual_tip(
            dx,
            dy,
            r,
            dab.dual_scale,
            dab.dual_rotation,
            vec2<f32>(dab.dual_offset_x, dab.dual_offset_y),
            params.dual_tip_size,
        );
        falloff = combine_dual_brush_alpha(falloff, sec_a, dual_strength, dual_blend);
        if (falloff <= 0.0) {
            return;
        }
    }

    let wet_edge = clamp(dab.wet_edge, 0.0, 1.0);
    if (wet_edge > 0.0) {
        let center_wash = falloff * (1.0 - wet_edge * 0.5);
        let edge_deposit = falloff * (1.0 - falloff) * wet_edge * 1.3;
        falloff = clamp(center_wash + edge_deposit, 0.0, 1.0);
    }

    let tex_kind = dab.flags & 0x0fu;
    let binary_mode = (dab.flags & 0x10u) != 0u;
    let has_tex = (params.has_paper != 0u) || (tex_kind != 0u && dab.texture_strength > 1e-4);
    var tex_mul = 1.0;
    if (has_tex) {
        let eff_str = effective_texture_strength(
            dab.texture_strength,
            dab.texture_edge_only,
            rx,
            ny,
        );
        if (eff_str > 1e-4 || params.has_paper != 0u) {
            tex_mul = sample_brush_texture(
                tex_kind,
                doc_x,
                doc_y,
                dab.texture_scale,
                eff_str,
                params.has_paper,
                params.paper_size,
            );
        }
    }

    // Dilution is already folded into wet_state.mixed_dab_rgba.a in Pass A.
    let raw_alpha = clamp(mixed.a * falloff * tex_mul, 0.0, 1.0);
    let alpha = select(raw_alpha, select(0.0, 1.0, raw_alpha >= 0.5), binary_mode);
    if (alpha <= 0.0) {
        return;
    }

    let lx = u32(doc_x) & 255u;
    let ly = u32(doc_y) & 255u;
    let px_idx = slot * 65536u + ly * 256u + lx;
    let dst = unpack_u16x4(working_tiles_rw[px_idx]);

    let eff_lock = (params.lock_alpha != 0u) || (params.keep_opacity != 0u);
    var out_px: vec4<f32>;
    if (params.pigment_mix > 1e-4) {
        if (eff_lock && dst.a <= 0.0) {
            return;
        }
        out_px = composite_pigment_over_premul(
            dst,
            mixed.rgb,
            alpha,
            eff_lock,
            params.pigment_mix,
            params.pigment_luminance_preserve,
        );
    } else {
        let src_rgb = clamp(mixed.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * alpha;
        let inv_a = 1.0 - alpha;
        if (eff_lock) {
            if (dst.a <= 0.0) {
                return;
            }
            out_px = vec4<f32>(src_rgb * dst.a + dst.rgb * inv_a, dst.a);
        } else {
            out_px = vec4<f32>(src_rgb + dst.rgb * inv_a, alpha + dst.a * inv_a);
        }
    }
    working_tiles_rw[px_idx] = pack_u16x4(out_px);
}

// A missing page is outside the dab and its one-pixel damage border. Preserve
// the committed pixel there, since an unseeded neighbour need not be empty.
fn fringe_alpha(x: u32, y: u32) -> f32 {
    let slot = page_table[(y >> 8u) * params.grid_size.x + (x >> 8u)];
    if (slot == PAGE_UNMAPPED) {
        return -1.0;
    }
    let idx = slot * 65536u + (y & 255u) * 256u + (x & 255u);
    return f32(working_tiles_ro[idx].y >> 16u) * (1.0 / 65535.0);
}

@compute @workgroup_size(16, 16, 1)
fn blit_wet_mix_to_committed(@builtin(global_invocation_id) gid: vec3<u32>) {
    let list_idx = gid.z;
    if (list_idx >= step.blit_count) {
        return;
    }
    let entry = blit_list[step.blit_base + list_idx];
    let tx = entry.x;
    let ty = entry.y;
    let slot = entry.z;
    let bounds = entry.w;
    if (gid.x > ((bounds >> 16u) & 255u) || gid.y > (bounds >> 24u)) {
        return;
    }
    let lx = (bounds & 255u) + gid.x;
    let ly = ((bounds >> 8u) & 255u) + gid.y;
    let doc_x = tx * 256u + lx;
    let doc_y = ty * 256u + ly;
    if (doc_x >= params.canvas_size.x || doc_y >= params.canvas_size.y) {
        return;
    }

    let px_idx = slot * 65536u + ly * 256u + lx;
    var work = unpack_u16x4(working_tiles_ro[px_idx]);
    if (step.watercolor_fringe > 0.001 && work.a > 1e-4) {
        var n: f32;
        if (lx > 0u && ly > 0u && lx < 255u && ly < 255u &&
            doc_x + 1u < params.canvas_size.x && doc_y + 1u < params.canvas_size.y) {
            // Alpha occupies the upper half-word. Interior pixels need no page lookups.
            let packed = min(
                min(working_tiles_ro[px_idx - 1u].y, working_tiles_ro[px_idx + 1u].y),
                min(working_tiles_ro[px_idx - 256u].y, working_tiles_ro[px_idx + 256u].y)
            );
            n = f32(packed >> 16u) * (1.0 / 65535.0);
        } else {
            n = min(
                min(fringe_alpha(max(doc_x, 1u) - 1u, doc_y),
                    fringe_alpha(min(doc_x + 1u, params.canvas_size.x - 1u), doc_y)),
                min(fringe_alpha(doc_x, max(doc_y, 1u) - 1u),
                    fringe_alpha(doc_x, min(doc_y + 1u, params.canvas_size.y - 1u)))
            );
            if (n < 0.0) {
                return;
            }
        }
        let edge = work.a - n;
        if (edge > 1e-4) {
            work = vec4<f32>(work.rgb * (1.0 - edge * (step.watercolor_fringe * 0.65)), work.a);
        }
    }
    let below_packed = below_tiles_ro[px_idx];
    let below_a = f32((below_packed >> 24u) & 0xffu) / 255.0;
    var below_lin = vec3<f32>(0.0);
    if (below_a > 0.0) {
        let br = srgb_to_linear_channel(f32(below_packed & 0xffu) / 255.0);
        let bg = srgb_to_linear_channel(f32((below_packed >> 8u) & 0xffu) / 255.0);
        let bb = srgb_to_linear_channel(f32((below_packed >> 16u) & 0xffu) / 255.0);
        below_lin = vec3<f32>(br, bg, bb) * below_a;
    }

    let inv_wa = 1.0 - clamp(work.a, 0.0, 1.0);
    let out_lin_rgb = clamp(work.rgb + below_lin * inv_wa, vec3<f32>(0.0), vec3<f32>(1.0));
    let out_a = clamp(work.a + below_a * inv_wa, 0.0, 1.0);

    let out_srgb = vec4<f32>(
        linear_to_srgb_channel(out_lin_rgb.r),
        linear_to_srgb_channel(out_lin_rgb.g),
        linear_to_srgb_channel(out_lin_rgb.b),
        out_a,
    );
    textureStore(committed_out, vec2<i32>(i32(doc_x), i32(doc_y)), out_srgb);
}
