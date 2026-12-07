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

fn over_straight(dst: vec3<f32>, src: vec4<f32>) -> vec3<f32> {
    return src.rgb * src.a + dst * (1.0 - src.a);
}

fn linear_to_srgb_channel(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    return select(
        1.055 * pow(x, 1.0 / 2.4) - 0.055,
        12.92 * x,
        x <= 0.0031308
    );
}

fn over_live_premul(dst: vec3<f32>, live: vec4<f32>, surface_is_srgb: u32) -> vec3<f32> {
    let a = clamp(live.a, 0.0, 1.0);
    if (a <= 0.0) {
        return dst;
    }
    if (surface_is_srgb != 0u) {
        return live.rgb + dst * (1.0 - a);
    }
    let lin = clamp(live.rgb / a, vec3<f32>(0.0), vec3<f32>(1.0));
    let srgb = vec3<f32>(
        linear_to_srgb_channel(lin.r),
        linear_to_srgb_channel(lin.g),
        linear_to_srgb_channel(lin.b)
    );
    return over_straight(dst, vec4<f32>(srgb, a));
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

    var sample_uv = canvas_uv;
    if (zoom >= 2.5) {
        let f = fract(doc_px);
        let aa = clamp((f - 0.5) * zoom + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
        sample_uv = (floor(doc_px) + aa) / canvas_size;
    }

    let committed = textureSample(committed_tex, tex_sampler, sample_uv);
    let live_stroke = textureSample(live_stroke_tex, tex_sampler, sample_uv);
    let overlay = textureSample(overlay_tex, tex_sampler, sample_uv);
    let proposal = textureSample(proposal_tex, tex_sampler, sample_uv);

    if (u.show_proposal != 0u && u.split_x >= 0.0) {
        if (in.uv.x >= u.split_x) {
            color = over_straight(color, proposal);
        } else {
            color = over_straight(color, committed);
            color = over_live_premul(color, live_stroke, u.surface_is_srgb);
            color = over_straight(color, overlay);
        }
        if (abs(in.uv.x - u.split_x) * u.viewport_size.x < 1.5) {
            color = vec3<f32>(0.376, 0.647, 0.980); // #60a5fa sky accent
        }
    } else {
        color = over_straight(color, committed);
        color = over_live_premul(color, live_stroke, u.surface_is_srgb);
        color = over_straight(color, overlay);
        if (u.show_proposal != 0u && u.proposal_opacity > 0.0) {
            let prop_scaled = vec4<f32>(proposal.rgb, proposal.a * clamp(u.proposal_opacity, 0.0, 1.0));
            color = over_straight(color, prop_scaled);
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

    if (zoom >= 10.0) {
        let pf = fract(doc_px);
        let px_dist = min(min(pf.x, 1.0 - pf.x), min(pf.y, 1.0 - pf.y)) * zoom;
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
