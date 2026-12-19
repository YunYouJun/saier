struct TileDispatchParams {
    origin_x: i32,
    origin_y: i32,
    dab_count: u32,
    flags: u32,
    tip_size: vec2<u32>,
    paper_size: vec2<u32>,
    has_tip: u32,
    has_paper: u32,
    tile_count: u32,
    _pad: u32,
    dual_tip_size: vec2<u32>,
    has_dual_tip: u32,
    _pad2: u32,
};

struct GpuDab {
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
    dilution: f32,
    texture_strength: f32,
    texture_scale: f32,
    texture_edge_only: f32,
    flags: u32,
    dual_scale: f32,
    dual_rotation: f32,
    dual_offset_x: f32,
    dual_offset_y: f32,
};

@group(0) @binding(0) var<uniform> params: TileDispatchParams;
@group(0) @binding(1) var<storage, read> dabs: array<GpuDab>;
@group(0) @binding(2) var<storage, read_write> pixels: array<vec4<f32>>;
@group(0) @binding(3) var tip_tex: texture_2d<f32>;
@group(0) @binding(4) var paper_tex: texture_2d<f32>;
@group(0) @binding(5) var<storage, read> tile_origins: array<vec4<i32>>;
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

@compute @workgroup_size(16, 16, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let lx = gid.x;
    let ly = gid.y;
    let tile_idx = gid.z;
    if (lx >= 256u || ly >= 256u || tile_idx >= max(params.tile_count, 1u)) {
        return;
    }

    let tile_info = tile_origins[tile_idx];
    let tile_origin = tile_info.xy;
    let dab_start = u32(max(tile_info.z, 0));
    let dab_end = dab_start + u32(max(tile_info.w, 0));

    let idx = tile_idx * 65536u + ly * 256u + lx;
    var dst = pixels[idx];

    let doc_ix = tile_origin.x + i32(lx);
    let doc_iy = tile_origin.y + i32(ly);
    let doc_x = f32(doc_ix) + 0.5;
    let doc_y = f32(doc_iy) + 0.5;
    let is_erase = (params.flags & 1u) != 0u;
    let lock_alpha = (params.flags & 2u) != 0u;

    for (var i = dab_start; i < dab_end; i = i + 1u) {
        let dab = dabs[i];
        if (dab.radius <= 0.0) {
            continue;
        }
        let binary_mode = (dab.flags & 0x10u) != 0u;
        let subpixel_scale = select(clamp(dab.radius / 0.5, 0.0, 1.0), 1.0, binary_mode);
        let eff_opacity = dab.opacity * (1.0 - clamp(dab.dilution, 0.0, 1.0)) * subpixel_scale;
        if (eff_opacity <= 0.0) {
            continue;
        }
        let r = max(dab.radius, 0.5);
        let pad_mul = select(1.0, 1.45, params.has_tip != 0u && abs(dab.rotation) > 1e-4);
        let pad = ceil(r * pad_mul) + 1.0;
        let dx = doc_x - dab.x;
        let dy = doc_y - dab.y;
        if (abs(dx) > pad || abs(dy) > pad) {
            continue;
        }

        let inv_r = 1.0 / r;
        let inv_roundness = 1.0 / clamp(dab.roundness, 0.05, 1.0);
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
        let binary_single_pixel = binary_mode && (dab.radius < 0.75);
        if (binary_single_pixel) {
            let anchor_x = i32(floor(dab.x));
            let anchor_y = i32(floor(dab.y));
            if (doc_ix == anchor_x && doc_iy == anchor_y) {
                falloff = 1.0;
            } else {
                continue;
            }
        } else if (params.has_tip != 0u) {
            falloff = sample_custom_tip(rx, ny, params.tip_size);
        } else {
            let d2 = rx * rx + ny * ny;
            let outer = 1.0 + 0.5 * inv_r;
            if (d2 >= outer * outer) {
                continue;
            }
            let inner_norm = min(clamp(dab.hardness, 0.0, 0.99), max(1.0 - 0.5 * inv_r, 0.0));
            if (d2 <= inner_norm * inner_norm) {
                falloff = 1.0;
            } else {
                let inv_edge = 1.0 / max(outer - inner_norm, 0.01);
                let t = clamp((sqrt(d2) - inner_norm) * inv_edge, 0.0, 1.0);
                falloff = 1.0 - t * t * (3.0 - 2.0 * t);
            }
        }
        if (falloff <= 0.0) {
            continue;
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
                continue;
            }
        }

        let wet_edge = clamp(dab.wet_edge, 0.0, 1.0);
        if (wet_edge > 0.0) {
            let center_wash = falloff * (1.0 - wet_edge * 0.5);
            let edge_deposit = falloff * (1.0 - falloff) * wet_edge * 1.3;
            falloff = clamp(center_wash + edge_deposit, 0.0, 1.0);
        }

        let tex_kind = dab.flags & 0x0fu;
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
                    doc_ix,
                    doc_iy,
                    dab.texture_scale,
                    eff_str,
                    params.has_paper,
                    params.paper_size,
                );
            }
        }

        let cov_raw = clamp(falloff * tex_mul, 0.0, 1.0);
        let cov = select(cov_raw, select(0.0, 1.0, cov_raw >= 0.5), binary_mode);
        let alpha = clamp(eff_opacity * cov, 0.0, 1.0);
        if (alpha <= 0.0) {
            continue;
        }

        let pm_u8 = (dab.flags >> 8u) & 0xffu;
        let srgb_mix = (dab.flags & 0x80u) != 0u;
        if (is_erase) {
            let keep = 1.0 - alpha;
            dst = dst * keep;
        } else if (pm_u8 != 0u) {
            let pigment_mix = f32(pm_u8) / 255.0;
            let lum_preserve = f32((dab.flags >> 16u) & 0xffu) / 255.0;
            if (lock_alpha && dst.a <= 0.0) {
                continue;
            }
            dst = composite_pigment_over_premul(
                dst,
                vec3<f32>(dab.r, dab.g, dab.b),
                alpha,
                lock_alpha,
                pigment_mix,
                lum_preserve,
            );
        } else if (srgb_mix) {
            if (lock_alpha && dst.a <= 0.0) {
                continue;
            }
            dst = composite_srgb_over_premul(
                dst,
                vec3<f32>(dab.r, dab.g, dab.b),
                alpha,
                lock_alpha,
            );
        } else {
            let src_rgb = clamp(vec3<f32>(dab.r, dab.g, dab.b), vec3<f32>(0.0), vec3<f32>(1.0)) * alpha;
            let inv_a = 1.0 - alpha;
            if (lock_alpha) {
                if (dst.a > 0.0) {
                    let out_rgb = src_rgb * dst.a + dst.rgb * inv_a;
                    dst = vec4<f32>(out_rgb, dst.a);
                }
            } else {
                let out_rgb = src_rgb + dst.rgb * inv_a;
                let out_a = alpha + dst.a * inv_a;
                dst = vec4<f32>(out_rgb, out_a);
            }
        }
    }

    pixels[idx] = clamp(dst, vec4<f32>(0.0), vec4<f32>(1.0));
}
