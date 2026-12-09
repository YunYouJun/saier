struct PresentUniforms {
    viewport_size: vec2<f32>,
    canvas_size: vec2<f32>,
    pan: vec2<f32>,
    zoom: f32,
    proposal_opacity: f32,
    split_x: f32,
    show_proposal: u32,
    dark_theme: u32,
    rotation_rad: f32,
    flip_h: u32,
    show_grid: u32,
    surface_is_srgb: u32,
    _pad1: u32,
};

@group(0) @binding(0) var<uniform> u: PresentUniforms;
@group(0) @binding(1) var tex_sampler: sampler;
@group(0) @binding(2) var committed_tex: texture_2d<f32>;
@group(0) @binding(3) var overlay_tex: texture_2d<f32>;
@group(0) @binding(4) var proposal_tex: texture_2d<f32>;
@group(0) @binding(5) var live_stroke_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    var out: VsOut;
    out.uv = vec2<f32>(x, y);
    out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    return out;
}

fn srgb_to_linear_channel(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    return select(
        pow((x + 0.055) / 1.055, 2.4),
        x / 12.92,
        x <= 0.04045
    );
}

fn linear_to_srgb_channel(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    return select(
        1.055 * pow(x, 1.0 / 2.4) - 0.055,
        12.92 * x,
        x <= 0.0031308
    );
}

fn over_linear_premul(dst: vec3<f32>, src: vec4<f32>, surface_is_srgb: u32) -> vec3<f32> {
    let a = clamp(src.a, 0.0, 1.0);
    if (a <= 0.0) {
        return dst;
    }
    if (surface_is_srgb != 0u) {
        return clamp(src.rgb + dst * (1.0 - a), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let dst_lin = vec3<f32>(
        srgb_to_linear_channel(dst.r),
        srgb_to_linear_channel(dst.g),
        srgb_to_linear_channel(dst.b)
    );
    let out_lin = clamp(src.rgb + dst_lin * (1.0 - a), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec3<f32>(
        linear_to_srgb_channel(out_lin.r),
        linear_to_srgb_channel(out_lin.g),
        linear_to_srgb_channel(out_lin.b)
    );
}

fn magnified_pixel_aa_uv(doc_px: vec2<f32>, canvas_size: vec2<f32>, phys_zoom: f32) -> vec2<f32> {
    let shifted = doc_px - vec2<f32>(0.5);
    let f = fract(shifted);
    let aa = clamp((f - 0.5) * phys_zoom + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let min_uv = vec2<f32>(0.5) / canvas_size;
    let max_uv = vec2<f32>(1.0) - min_uv;
    return clamp(
        (floor(shifted) + vec2<f32>(0.5) + aa) / canvas_size,
        min_uv,
        max_uv
    );
}

fn sample_mipmapped_layer(
    tex: texture_2d<f32>,
    doc_px: vec2<f32>,
    canvas_size: vec2<f32>,
    ddx_doc: vec2<f32>,
    ddy_doc: vec2<f32>,
    texels_per_phys_px: f32,
    phys_zoom: f32,
    sin_r: f32,
) -> vec4<f32> {
    if (phys_zoom >= 2.5) {
        let uv = magnified_pixel_aa_uv(doc_px, canvas_size, phys_zoom);
        return textureSampleLevel(tex, tex_sampler, uv, 0.0);
    }

    if (abs(phys_zoom - 1.0) < 1e-3 && abs(sin_r) < 1e-4) {
        let uv = clamp(doc_px / canvas_size, vec2<f32>(0.0), vec2<f32>(1.0));
        return textureSampleLevel(tex, tex_sampler, uv, 0.0);
    }

    if (phys_zoom < 0.999 || abs(sin_r) >= 1e-4) {
        let lod = max(0.0, log2(max(texels_per_phys_px, 1e-4)) - 0.65);
        let min_uv = vec2<f32>(0.5) / canvas_size;
        let max_uv = vec2<f32>(1.0) - min_uv;
        let offsets = array<vec2<f32>, 4>(
            vec2<f32>(-0.125, -0.375),
            vec2<f32>(0.375, -0.125),
            vec2<f32>(-0.375, 0.125),
            vec2<f32>(0.125, 0.375)
        );
        var acc = vec4<f32>(0.0);
        for (var i = 0u; i < 4u; i = i + 1u) {
            let sample_doc = doc_px + ddx_doc * offsets[i].x + ddy_doc * offsets[i].y;
            let sample_uv = clamp(sample_doc / canvas_size, min_uv, max_uv);
            acc += textureSampleLevel(tex, tex_sampler, sample_uv, lod);
        }
        return acc * 0.25;
    }

    let uv = clamp(doc_px / canvas_size, vec2<f32>(0.0), vec2<f32>(1.0));
    return textureSampleLevel(tex, tex_sampler, uv, 0.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let screen_px = in.uv * u.viewport_size;
    let zoom = max(u.zoom, 0.05);
    let canvas_center_doc = u.canvas_size * 0.5;
    let canvas_center_screen = u.pan + canvas_center_doc * zoom;
    let d = (screen_px - canvas_center_screen) / zoom;
    let c = cos(u.rotation_rad);
    let s = sin(u.rotation_rad);
    var ux = d.x * c + d.y * s;
    let uy = -d.x * s + d.y * c;
    if (u.flip_h != 0u) {
        ux = -ux;
    }
    let doc_px = vec2<f32>(ux, uy) + canvas_center_doc;
    let ddx_doc = dpdx(doc_px);
    let ddy_doc = dpdy(doc_px);
    let texels_per_phys_px = max(length(ddx_doc), length(ddy_doc));
    let phys_zoom = 1.0 / max(texels_per_phys_px, 1e-4);

    let canvas_size = max(u.canvas_size, vec2<f32>(1.0));
    let canvas_uv = doc_px / canvas_size;

    if (canvas_uv.x < 0.0 || canvas_uv.y < 0.0 || canvas_uv.x > 1.0 || canvas_uv.y > 1.0) {
        let backdrop = select(
            vec3<f32>(0.863, 0.867, 0.886), // #dcdde2 Procreate Soft Light
            vec3<f32>(0.098, 0.102, 0.118), // #191a1e Procreate Obsidian Dark
            u.dark_theme != 0u
        );
        let clamped_doc = clamp(doc_px, vec2<f32>(0.0), u.canvas_size);
        let dist = length(doc_px - clamped_doc) * zoom;
        let shadow = exp(-dist * 0.075) * select(0.20, 0.50, u.dark_theme != 0u);
        return vec4<f32>(backdrop * (1.0 - shadow), 1.0);
    }

    let check_x = u32(floor(doc_px.x / 16.0));
    let check_y = u32(floor(doc_px.y / 16.0));
    let is_light = ((check_x + check_y) & 1u) == 0u;
    var color = select(vec3<f32>(0.84, 0.85, 0.88), vec3<f32>(0.91, 0.92, 0.94), is_light);

    let committed = sample_mipmapped_layer(
        committed_tex, doc_px, canvas_size, ddx_doc, ddy_doc, texels_per_phys_px, phys_zoom, s
    );
    let live_stroke = sample_mipmapped_layer(
        live_stroke_tex, doc_px, canvas_size, ddx_doc, ddy_doc, texels_per_phys_px, phys_zoom, s
    );
    let overlay = sample_mipmapped_layer(
        overlay_tex, doc_px, canvas_size, ddx_doc, ddy_doc, texels_per_phys_px, phys_zoom, s
    );
    let proposal = sample_mipmapped_layer(
        proposal_tex, doc_px, canvas_size, ddx_doc, ddy_doc, texels_per_phys_px, phys_zoom, s
    );

    if (u.show_proposal != 0u && u.split_x >= 0.0) {
        if (in.uv.x >= u.split_x) {
            color = over_linear_premul(color, proposal, u.surface_is_srgb);
        } else {
            color = over_linear_premul(color, committed, u.surface_is_srgb);
            color = over_linear_premul(color, live_stroke, u.surface_is_srgb);
            color = over_linear_premul(color, overlay, u.surface_is_srgb);
        }
        if (abs(in.uv.x - u.split_x) * u.viewport_size.x < 1.5) {
            color = vec3<f32>(0.376, 0.647, 0.980); // #60a5fa sky accent
        }
    } else {
        color = over_linear_premul(color, committed, u.surface_is_srgb);
        color = over_linear_premul(color, live_stroke, u.surface_is_srgb);
        color = over_linear_premul(color, overlay, u.surface_is_srgb);
        if (u.show_proposal != 0u && u.proposal_opacity > 0.0) {
            let prop_scaled = proposal * clamp(u.proposal_opacity, 0.0, 1.0);
            color = over_linear_premul(color, prop_scaled, u.surface_is_srgb);
        }
    }

    if (u.show_grid != 0u) {
        let gx = abs(fract(doc_px.x / 64.0) * 64.0);
        let gy = abs(fract(doc_px.y / 64.0) * 64.0);
        let grid_line = min(min(gx, 64.0 - gx), min(gy, 64.0 - gy)) * zoom;
        if (grid_line < 0.75) {
            let grid_col = select(vec3<f32>(0.35, 0.45, 0.65), vec3<f32>(0.38, 0.65, 0.98), u.dark_theme != 0u);
            color = mix(color, grid_col, 0.22);
        }
    }

    if (phys_zoom >= 10.0) {
        let pf = fract(doc_px);
        let px_dist = min(min(pf.x, 1.0 - pf.x), min(pf.y, 1.0 - pf.y)) * phys_zoom;
        if (px_dist < 0.55) {
            let pixel_grid_col = select(vec3<f32>(0.45, 0.48, 0.55), vec3<f32>(0.55, 0.60, 0.70), u.dark_theme != 0u);
            color = mix(color, pixel_grid_col, 0.12);
        }
    }

    let edge_px = min(
        min(doc_px.x, u.canvas_size.x - doc_px.x),
        min(doc_px.y, u.canvas_size.y - doc_px.y)
    ) * zoom;
    if (edge_px < 1.0) {
        let border = select(vec3<f32>(0.65, 0.67, 0.72), vec3<f32>(0.28, 0.30, 0.34), u.dark_theme != 0u);
        color = mix(color, border, 0.65);
    }

    return vec4<f32>(color, 1.0);
}
