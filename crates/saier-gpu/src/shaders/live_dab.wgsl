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

fn hash_grid(ix: i32, iy: i32, seed: u32) -> f32 {
    var h = (bitcast<u32>(ix) * 0x27d4eb2du)
        ^ (bitcast<u32>(iy) * 0x165667b1u)
        ^ (seed * 0x9e3779b9u);
    h = h ^ (h >> 15u);
    h = h * 0x85ebca6bu;
    h = h ^ (h >> 13u);
    h = h * 0xc2b2ae35u;
    h = h ^ (h >> 16u);
    return f32(h & 0x00ffffffu) / 16777215.0;
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let x0 = i32(floor(x));
    let y0 = i32(floor(y));
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);

    let v00 = hash_grid(x0, y0, seed);
    let v10 = hash_grid(x0 + 1, y0, seed);
    let v01 = hash_grid(x0, y0 + 1, seed);
    let v11 = hash_grid(x0 + 1, y0 + 1, seed);

    let top = v00 + (v10 - v00) * ux;
    let bot = v01 + (v11 - v01) * ux;
    return top + (bot - top) * uy;
}

fn sample_custom_tip(rx: f32, ny: f32, tip_size: vec2<u32>) -> f32 {
    if (rx < -1.0 || rx > 1.0 || ny < -1.0 || ny > 1.0 || tip_size.x == 0u || tip_size.y == 0u) {
        return 0.0;
    }
    let w = i32(tip_size.x);
    let h = i32(tip_size.y);
    let u_c = ((rx + 1.0) * 0.5) * f32(max(w - 1, 0));
    let v_c = ((ny + 1.0) * 0.5) * f32(max(h - 1, 0));
    let x0 = clamp(i32(floor(u_c)), 0, w - 1);
    let y0 = clamp(i32(floor(v_c)), 0, h - 1);
    let x1 = min(x0 + 1, w - 1);
    let y1 = min(y0 + 1, h - 1);
    let fx = clamp(u_c - f32(x0), 0.0, 1.0);
    let fy = clamp(v_c - f32(y0), 0.0, 1.0);

    let a00 = textureLoad(tip_tex, vec2<i32>(x0, y0), 0).r;
    let a10 = textureLoad(tip_tex, vec2<i32>(x1, y0), 0).r;
    let a01 = textureLoad(tip_tex, vec2<i32>(x0, y1), 0).r;
    let a11 = textureLoad(tip_tex, vec2<i32>(x1, y1), 0).r;
    let top = a00 + (a10 - a00) * fx;
    let bot = a01 + (a11 - a01) * fx;
    return clamp(top + (bot - top) * fy, 0.0, 1.0);
}

fn effective_texture_strength(base_strength: f32, edge_only: f32, rx: f32, ny: f32) -> f32 {
    let base = clamp(base_strength, 0.0, 1.0);
    let edge = clamp(edge_only, 0.0, 1.0);
    if (edge <= 1e-4) {
        return base;
    }
    let r_norm = clamp(sqrt(rx * rx + ny * ny), 0.0, 1.0);
    let edge_t = clamp((r_norm - 0.30) / 0.70, 0.0, 1.0);
    let edge_weight = (1.0 - edge) + edge * (edge_t * edge_t * (3.0 - 2.0 * edge_t));
    return clamp(base * edge_weight, 0.0, 1.0);
}

fn sample_brush_texture(
    kind: u32,
    doc_x: i32,
    doc_y: i32,
    scale: f32,
    strength: f32,
    has_paper: u32,
    paper_size: vec2<u32>,
) -> f32 {
    let str_c = clamp(strength, 0.0, 1.0);
    if (str_c <= 1e-4) {
        return 1.0;
    }
    var raw_grain = 1.0;
    if (has_paper != 0u && paper_size.x > 0u && paper_size.y > 0u) {
        let s = clamp(scale, 0.1, 16.0);
        let sx = i32(floor(f32(doc_x) / s));
        let sy = i32(floor(f32(doc_y) / s));
        let pw = i32(paper_size.x);
        let ph = i32(paper_size.y);
        let tx = ((sx % pw) + pw) % pw;
        let ty = ((sy % ph) + ph) % ph;
        raw_grain = textureLoad(paper_tex, vec2<i32>(tx, ty), 0).r;
    } else if (kind == 0u) {
        return 1.0;
    } else if (kind == 1u) {
        let s = clamp(scale, 0.25, 8.0);
        let px = f32(doc_x) / s;
        let py = f32(doc_y) / s;
        let n0 = value_noise(px * 0.38, py * 0.38, 17u);
        let n1 = value_noise(px * 0.92, py * 0.92, 53u);
        raw_grain = clamp(n0 * 0.55 + n1 * 0.45, 0.05, 1.0);
    } else if (kind == 2u) {
        let s = clamp(scale, 0.25, 8.0);
        let px = f32(doc_x) / s;
        let py = f32(doc_y) / s;
        let n0 = value_noise(px * 0.16, py * 0.16, 101u);
        let n1 = value_noise(px * 0.48, py * 0.48, 211u);
        raw_grain = clamp((n0 * 0.65 + n1 * 0.35 - 0.18) * 1.25, 0.08, 1.0);
    } else if (kind == 3u) {
        let s = clamp(scale, 0.25, 8.0);
        let px = f32(doc_x) / s;
        let py = f32(doc_y) / s;
        let warp = sin(px * 0.85) * 0.5 + 0.5;
        let weft = sin(py * 0.85) * 0.5 + 0.5;
        let weave = warp * 0.5 + weft * 0.5;
        let micro = value_noise(px * 0.6, py * 0.6, 307u);
        raw_grain = clamp(weave * 0.72 + micro * 0.28, 0.08, 1.0);
    } else {
        let s = clamp(scale, 0.25, 8.0);
        let px = f32(doc_x) / s;
        let py = f32(doc_y) / s;
        let n0 = value_noise(px * 0.24, py * 0.24, 409u);
        let n1 = hash_grid(i32(floor(px)), i32(floor(py)), 503u);
        raw_grain = clamp((n0 * 0.55 + n1 * 0.45 - 0.25) * 1.65, 0.0, 1.0);
    }
    return clamp(1.0 - str_c * (1.0 - raw_grain), 0.0, 1.0);
}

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
