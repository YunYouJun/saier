struct LiveDabUniforms {
    canvas_size: vec2<f32>,
    tip_size: vec2<u32>,
    paper_size: vec2<u32>,
    has_tip: u32,
    has_paper: u32,
};

@group(0) @binding(0) var<uniform> u: LiveDabUniforms;
@group(0) @binding(1) var tip_tex: texture_2d<f32>;
@group(0) @binding(2) var paper_tex: texture_2d<f32>;

struct DabInstance {
    @location(0) pos_rad: vec4<f32>,  // x, y, radius, opacity
    @location(1) hard_rgb: vec4<f32>, // hardness, r, g, b
    @location(2) shape_wet: vec4<f32>, // roundness, rotation, wet_edge, dilution
    @location(3) tex_params: vec3<f32>, // texture_strength, texture_scale, texture_edge_only
    @location(4) flags: u32,
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) doc_pos: vec2<f32>,
    @location(1) pos_rad: vec4<f32>,
    @location(2) hard_rgb: vec4<f32>,
    @location(3) shape_wet: vec4<f32>,
    @location(4) tex_params: vec3<f32>,
    @location(5) @interpolate(flat) flags: u32,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32, inst: DabInstance) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let corner = corners[vid];
    let has_rot = abs(inst.shape_wet.y) > 1e-4;
    let mul = select(1.0, 1.45, u.has_tip != 0u && has_rot);
    let extent = max(inst.pos_rad.z, 0.5) * mul + 1.5;
    let doc_pos = inst.pos_rad.xy + corner * extent;
    let canvas = max(u.canvas_size, vec2<f32>(1.0));
    let ndc_x = (doc_pos.x / canvas.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (doc_pos.y / canvas.y) * 2.0;

    var out: VsOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.doc_pos = doc_pos;
    out.pos_rad = inst.pos_rad;
    out.hard_rgb = inst.hard_rgb;
    out.shape_wet = inst.shape_wet;
    out.tex_params = inst.tex_params;
    out.flags = inst.flags;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let eff_opacity = clamp(in.pos_rad.w, 0.0, 1.0) * (1.0 - clamp(in.shape_wet.w, 0.0, 1.0));
    if (eff_opacity <= 0.0 || in.pos_rad.z <= 0.0) {
        discard;
    }
    let r = max(in.pos_rad.z, 0.5);
    let inv_r = 1.0 / r;
    let inv_roundness = 1.0 / clamp(in.shape_wet.x, 0.05, 1.0);
    let d = in.doc_pos - in.pos_rad.xy;
    var rx: f32;
    var ry: f32;
    if (abs(in.shape_wet.y) > 1e-4) {
        let sin_r = sin(-in.shape_wet.y);
        let cos_r = cos(-in.shape_wet.y);
        rx = (d.x * cos_r - d.y * sin_r) * inv_r;
        ry = (d.x * sin_r + d.y * cos_r) * inv_r;
    } else {
        rx = d.x * inv_r;
        ry = d.y * inv_r;
    }
    let ny = ry * inv_roundness;

    var falloff = 0.0;
    if (u.has_tip != 0u) {
        falloff = sample_custom_tip(rx, ny, u.tip_size);
    } else {
        let d2 = rx * rx + ny * ny;
        let outer = 1.0 + 0.5 * inv_r;
        if (d2 >= outer * outer) {
            discard;
        }
        let inner = clamp(in.hard_rgb.x, 0.0, 0.99);
        if (d2 <= inner * inner) {
            falloff = 1.0;
        } else {
            let inv_edge = 1.0 / max(outer - inner, 0.01);
            let t = clamp((sqrt(d2) - inner) * inv_edge, 0.0, 1.0);
            falloff = 1.0 - t * t * (3.0 - 2.0 * t);
        }
    }
    if (falloff <= 0.0) {
        discard;
    }

    let wet_edge = clamp(in.shape_wet.z, 0.0, 1.0);
    if (wet_edge > 0.0) {
        let center_wash = falloff * (1.0 - wet_edge * 0.5);
        let edge_deposit = falloff * (1.0 - falloff) * wet_edge * 1.3;
        falloff = clamp(center_wash + edge_deposit, 0.0, 1.0);
    }

    let doc_ix = i32(floor(in.doc_pos.x));
    let doc_iy = i32(floor(in.doc_pos.y));
    let tex_kind = in.flags & 0x0fu;
    let binary_mode = (in.flags & 0x10u) != 0u;
    let has_tex = (u.has_paper != 0u) || (tex_kind != 0u && in.tex_params.x > 1e-4);
    var tex_mul = 1.0;
    if (has_tex) {
        let eff_str = effective_texture_strength(
            in.tex_params.x,
            in.tex_params.z,
            rx,
            ny,
        );
        if (eff_str > 1e-4 || u.has_paper != 0u) {
            tex_mul = sample_brush_texture(
                tex_kind,
                doc_ix,
                doc_iy,
                in.tex_params.y,
                eff_str,
                u.has_paper,
                u.paper_size,
            );
        }
    }

    let raw_alpha = clamp(eff_opacity * falloff * tex_mul, 0.0, 1.0);
    let alpha = select(raw_alpha, select(0.0, 1.0, raw_alpha >= 0.5), binary_mode);
    if (alpha <= 0.0) {
        discard;
    }
    let rgb = clamp(in.hard_rgb.yzw, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb * alpha, alpha);
}
