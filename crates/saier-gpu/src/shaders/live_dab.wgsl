struct LiveDabUniforms {
    canvas_size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> u: LiveDabUniforms;

struct DabInstance {
    @location(0) pos_rad: vec4<f32>,  // x, y, radius, opacity
    @location(1) hard_rgb: vec4<f32>, // hardness, r, g, b
};

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) doc_pos: vec2<f32>,
    @location(1) pos_rad: vec4<f32>,
    @location(2) hard_rgb: vec4<f32>,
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
    let extent = max(inst.pos_rad.z, 0.5) + 1.0;
    let doc_pos = inst.pos_rad.xy + corner * extent;
    let canvas = max(u.canvas_size, vec2<f32>(1.0));
    let ndc_x = (doc_pos.x / canvas.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (doc_pos.y / canvas.y) * 2.0;

    var out: VsOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.doc_pos = doc_pos;
    out.pos_rad = inst.pos_rad;
    out.hard_rgb = inst.hard_rgb;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let opacity = clamp(in.pos_rad.w, 0.0, 1.0);
    if (opacity <= 0.0 || in.pos_rad.z <= 0.0) {
        discard;
    }
    let r = max(in.pos_rad.z, 0.5);
    let dist = length(in.doc_pos - in.pos_rad.xy);
    let outer = r + 0.5;
    if (dist >= outer) {
        discard;
    }

    let inner = r * clamp(in.hard_rgb.x, 0.0, 0.99);
    var falloff = 1.0;
    if (dist > inner) {
        let t = clamp((dist - inner) / max(outer - inner, 1e-4), 0.0, 1.0);
        falloff = 1.0 - t * t * (3.0 - 2.0 * t);
    }

    let alpha = clamp(opacity * falloff, 0.0, 1.0);
    if (alpha <= 0.0) {
        discard;
    }
    let rgb = clamp(in.hard_rgb.yzw, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb * alpha, alpha);
}
