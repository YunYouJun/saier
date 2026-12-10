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
};

@group(0) @binding(0) var<uniform> params: TileDispatchParams;
@group(0) @binding(1) var<storage, read> dabs: array<GpuDab>;
@group(0) @binding(2) var<storage, read_write> pixels: array<vec4<f32>>;
@group(0) @binding(3) var tip_tex: texture_2d<f32>;
@group(0) @binding(4) var paper_tex: texture_2d<f32>;
@group(0) @binding(5) var<storage, read> tile_origins: array<vec4<i32>>;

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
        let eff_opacity = dab.opacity * (1.0 - clamp(dab.dilution, 0.0, 1.0));
        if (eff_opacity <= 0.0 || dab.radius <= 0.0) {
            continue;
        }
        let r = max(dab.radius, 0.5);
        let pad_mul = select(1.0, 1.45, params.has_tip != 0u && abs(dab.rotation) > 1e-4);
        let pad = ceil(dab.radius * pad_mul) + 1.0;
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
        if (params.has_tip != 0u) {
            falloff = sample_custom_tip(rx, ny, params.tip_size);
        } else {
            let d2 = rx * rx + ny * ny;
            let outer = 1.0 + 0.5 * inv_r;
            if (d2 >= outer * outer) {
                continue;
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
            continue;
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
                    doc_ix,
                    doc_iy,
                    dab.texture_scale,
                    eff_str,
                    params.has_paper,
                    params.paper_size,
                );
            }
        }

        let raw_alpha = clamp(eff_opacity * falloff * tex_mul, 0.0, 1.0);
        let alpha = select(raw_alpha, select(0.0, 1.0, raw_alpha >= 0.5), binary_mode);
        if (alpha <= 0.0) {
            continue;
        }

        let pm_u8 = (dab.flags >> 8u) & 0xffu;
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
