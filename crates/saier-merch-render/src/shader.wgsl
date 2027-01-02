// Cross-platform 2D stage shader for YunMerch (云打样):
// Modes: 0=Flat, 1=Showcase, 2=Mockup3d (handled by mockup3d.wgsl), 3=Booth, 4=Compare, 5=Motion.
//
// Color-space contract:
// - `artwork_tex`, `text_tex`, and `ref_tex` are `Rgba8UnormSrgb` (hardware returns linear RGB).
// - We decode them back to sRGB via `linear_to_srgb()` so all 2D blending & graphic styles match
//   Web Canvas 2D identically, then apply `srgb_to_linear()` once at the very end when targeting
//   an sRGB surface (`u.style_extra.x > 0.5`).
//
// WGSL uniformity contract:
// - All texture fetches use `textureSampleGrad` with analytic pixel-footprint derivatives so they
//   are 100% legal inside non-uniform branches.

struct StageUniforms {
    viewport_sheet: vec4<f32>,
    art_transform: vec4<f32>,
    mode_flags: vec4<f32>,
    camera_craft: vec4<f32>,
    toggles: vec4<f32>,
    shape_params: vec4<f32>,
    safe_params: vec4<f32>,
    punch_params: vec4<f32>,
    slot_params: vec4<f32>,
    poster_params: vec4<f32>,
    dim_params: vec4<f32>,
    ref_params: vec4<f32>,
    motion_a: vec4<f32>,
    motion_b: vec4<f32>,
    tex_flags: vec4<f32>,
    extra: vec4<f32>,
    style_extra: vec4<f32>,
    shaker_beads: array<vec4<f32>, 16>,
};

@group(0) @binding(0) var<uniform> u: StageUniforms;
@group(0) @binding(1) var stage_sampler: sampler;
@group(0) @binding(2) var artwork_tex: texture_2d<f32>;
@group(0) @binding(3) var foil_mask_tex: texture_2d<f32>;
@group(0) @binding(4) var text_overlay_tex: texture_2d<f32>;
@group(0) @binding(5) var contour_mask_tex: texture_2d<f32>;
@group(0) @binding(6) var ref_tex: texture_2d<f32>;

const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318531;
const SDF_RANGE: f32 = 0.06;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[idx];
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped / 12.92;
    let hi = pow((clamped + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, clamped <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped * 12.92;
    let hi = 1.055 * pow(max(clamped, vec3<f32>(1e-6)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, clamped <= vec3<f32>(0.0031308));
}

fn sq(x: f32) -> f32 {
    return x * x;
}

fn over_rgba(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    let a = src.a + dst.a * (1.0 - src.a);
    if (a < 1e-5) {
        return vec4<f32>(0.0);
    }
    let rgb = (src.rgb * src.a + dst.rgb * dst.a * (1.0 - src.a)) / a;
    return vec4<f32>(rgb, a);
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn star_cov(p: vec2<f32>, r: f32, aa: f32) -> f32 {
    // Analytic 4-point sparkle diamond with pinched curves.
    let ax = abs(p.x) / max(r, 1e-5);
    let ay = abs(p.y) / max(r, 1e-5);
    let d = (pow(max(ax, 1e-6), 0.52) + pow(max(ay, 1e-6), 0.52)) - 1.0;
    return 1.0 - smoothstep(-aa / max(r, 1e-5), aa / max(r, 1e-5), d);
}

fn rot2(p: vec2<f32>, angle: f32) -> vec2<f32> {
    let c = cos(angle);
    let s = sin(angle);
    return vec2<f32>(p.x * c - p.y * s, p.x * s + p.y * c);
}

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn foil_color(f_id: f32, t: f32) -> vec3<f32> {
    let k = clamp(t, 0.0, 1.0);
    if (f_id < 1.5) {
        // Rich brushed gold gradient
        let a = vec3<f32>(0.78, 0.56, 0.19);
        let b = vec3<f32>(1.00, 0.92, 0.66);
        let c = vec3<f32>(0.82, 0.60, 0.22);
        return select(mix(b, c, (k - 0.5) * 2.0), mix(a, b, k * 2.0), k < 0.5);
    } else if (f_id < 2.5) {
        // Cool mirror silver gradient
        let a = vec3<f32>(0.64, 0.68, 0.75);
        let b = vec3<f32>(0.97, 0.98, 1.00);
        let c = vec3<f32>(0.68, 0.73, 0.80);
        return select(mix(b, c, (k - 0.5) * 2.0), mix(a, b, k * 2.0), k < 0.5);
    }
    // Rose gold gradient
    let a = vec3<f32>(0.76, 0.49, 0.46);
    let b = vec3<f32>(0.99, 0.86, 0.84);
    let c = vec3<f32>(0.80, 0.52, 0.49);
    return select(mix(b, c, (k - 0.5) * 2.0), mix(a, b, k * 2.0), k < 0.5);
}

fn rainbow(t: f32) -> vec3<f32> {
    return 0.55 + 0.45 * cos(TAU * (t + vec3<f32>(0.0, 0.33, 0.67)));
}

fn studio_backdrop(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let aspect = u.viewport_sheet.x / max(1.0, u.viewport_sheet.y);
    return studio_wall((uv - 0.5) * vec2<f32>(aspect, 1.0), is_dark);
}

fn checker_color(frag_xy: vec2<f32>) -> vec3<f32> {
    let cell = floor(frag_xy / 12.0);
    let parity = (cell.x + cell.y) - 2.0 * floor((cell.x + cell.y) * 0.5);
    return select(vec3<f32>(0.91, 0.92, 0.94), vec3<f32>(1.0, 1.0, 1.0), parity < 0.5);
}

fn sheet_to_art_uv(sheet_uv: vec2<f32>) -> vec2<f32> {
    let sheet_aspect = max(u.viewport_sheet.z, 0.05);
    let art_aspect = max(u.viewport_sheet.w, 0.05);
    let offset = u.art_transform.xy;
    let sc = max(u.art_transform.z, 0.05);
    let ang = u.art_transform.w;

    let base_w = max(1.0, art_aspect / sheet_aspect);
    let base_h = max(1.0, sheet_aspect / art_aspect);
    let half_ext = vec2<f32>(base_w, base_h) * (0.5 * sc);

    let d = sheet_uv - (vec2<f32>(0.5) + offset);
    let ds = vec2<f32>(d.x * sheet_aspect, d.y);
    let ca = cos(ang);
    let sa = sin(ang);
    let rot = vec2<f32>(ds.x * ca + ds.y * sa, -ds.x * sa + ds.y * ca);
    let art_local = vec2<f32>(rot.x / sheet_aspect, rot.y);
    return art_local / (half_ext * 2.0) + vec2<f32>(0.5);
}

fn sample_artwork(sheet_uv: vec2<f32>, sheet_step: f32) -> vec4<f32> {
    if (u.tex_flags.x < 0.5) {
        let grad = mix(vec3<f32>(0.42, 0.68, 0.94), vec3<f32>(0.96, 0.73, 0.82), sheet_uv.y);
        let ring = smoothstep(0.28, 0.27, length(sheet_uv - vec2<f32>(0.5, 0.48)));
        let col = mix(grad, vec3<f32>(1.0, 0.97, 0.98), ring * 0.35);
        return vec4<f32>(col, 1.0);
    }

    let art_uv = sheet_to_art_uv(sheet_uv);
    if (art_uv.x < 0.0 || art_uv.x > 1.0 || art_uv.y < 0.0 || art_uv.y > 1.0) {
        return vec4<f32>(0.0);
    }
    let sheet_aspect = max(u.viewport_sheet.z, 0.05);
    let art_aspect = max(u.viewport_sheet.w, 0.05);
    let sc = max(u.art_transform.z, 0.05);
    let base_w = max(1.0, art_aspect / sheet_aspect);
    let base_h = max(1.0, sheet_aspect / art_aspect);
    let ddx = vec2<f32>(sheet_step / (base_w * sc), 0.0);
    let ddy = vec2<f32>(0.0, sheet_step / (base_h * sc));
    let raw = textureSampleGrad(artwork_tex, stage_sampler, art_uv, ddx, ddy);
    // Decode hardware-linearized Rgba8UnormSrgb back to sRGB for exact 2D Canvas compositing.
    return vec4<f32>(linear_to_srgb(raw.rgb), raw.a);
}

fn sample_foil_mask(sheet_uv: vec2<f32>, sheet_step: f32) -> f32 {
    if (u.tex_flags.y < 0.5) {
        return 0.0;
    }
    let art_uv = sheet_to_art_uv(sheet_uv);
    if (art_uv.x < 0.0 || art_uv.x > 1.0 || art_uv.y < 0.0 || art_uv.y > 1.0) {
        return 0.0;
    }
    let ddx = vec2<f32>(sheet_step, 0.0);
    let ddy = vec2<f32>(0.0, sheet_step);
    return textureSampleGrad(foil_mask_tex, stage_sampler, art_uv, ddx, ddy).a;
}

fn sample_text_overlay(t_uv: vec2<f32>, uv_step: f32) -> vec4<f32> {
    if (u.tex_flags.z < 0.5 || t_uv.x < 0.0 || t_uv.x > 1.0 || t_uv.y < 0.0 || t_uv.y > 1.0) {
        return vec4<f32>(0.0);
    }
    let raw = textureSampleGrad(text_overlay_tex, stage_sampler, t_uv, vec2<f32>(uv_step, 0.0), vec2<f32>(0.0, uv_step));
    return vec4<f32>(linear_to_srgb(raw.rgb), raw.a);
}

fn sample_ref_tex(r_uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> vec4<f32> {
    let raw = textureSampleGrad(ref_tex, stage_sampler, clamp(r_uv, vec2<f32>(0.0), vec2<f32>(1.0)), ddx, ddy);
    return vec4<f32>(linear_to_srgb(raw.rgb), raw.a);
}

fn sample_contour_raw(sheet_uv: vec2<f32>, step: f32) -> vec4<f32> {
    let clamped = clamp(sheet_uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let raw = textureSampleGrad(contour_mask_tex, stage_sampler, clamped, vec2<f32>(step, 0.0), vec2<f32>(0.0, step));
    // Push SDF negative outside [0, 1]^2 sheet box.
    let box_d = max(max(-sheet_uv.x, sheet_uv.x - 1.0), max(-sheet_uv.y, sheet_uv.y - 1.0));
    if (box_d > 0.0) {
        let out_sdf = clamp(0.5 - (box_d + max(0.0, 0.5 - raw.r) * SDF_RANGE) / SDF_RANGE, 0.0, 0.5);
        return vec4<f32>(out_sdf, 1.0, 0.0, 0.0);
    }
    return raw;
}

fn contour_outer_sdf(mask: vec4<f32>) -> f32 {
    return (mask.r - 0.5) * SDF_RANGE;
}

fn contour_hole_sdf(mask: vec4<f32>) -> f32 {
    return (mask.g - 0.5) * SDF_RANGE;
}

fn contour_combined_sdf(mask: vec4<f32>) -> f32 {
    return min(contour_outer_sdf(mask), contour_hole_sdf(mask));
}

fn apply_soft_proof(col: vec3<f32>) -> vec3<f32> {
    let luma = dot(col, vec3<f32>(0.299, 0.587, 0.114));
    let desat = mix(vec3<f32>(luma), col, 0.86);
    return mix(desat, vec3<f32>(0.97, 0.955, 0.92), 0.05);
}

fn nickel_gradient(t: f32) -> vec3<f32> {
    // 11-stop horizontal brushed nickel gradient matching apps/merch/src/comparison.ts
    var stops = array<vec3<f32>, 11>(
        vec3<f32>(0.325, 0.349, 0.384), // #535962
        vec3<f32>(0.855, 0.875, 0.890), // #dadfe3
        vec3<f32>(0.549, 0.569, 0.596), // #8c9198
        vec3<f32>(0.388, 0.412, 0.463), // #636976
        vec3<f32>(0.933, 0.933, 0.941), // #eeeef0
        vec3<f32>(0.706, 0.718, 0.729), // #b4b7ba
        vec3<f32>(0.541, 0.553, 0.580), // #8a8d94
        vec3<f32>(0.333, 0.369, 0.420), // #555e6b
        vec3<f32>(0.788, 0.808, 0.824), // #c9ced2
        vec3<f32>(0.984, 0.984, 0.976), // #fbfbf9
        vec3<f32>(0.392, 0.404, 0.408), // #646768
    );
    let x = clamp(t, 0.0, 1.0) * 10.0;
    let i = min(9, i32(floor(x)));
    return mix(stops[i], stops[i + 1], x - f32(i));
}

fn acrylic_edge_gradient(t: f32) -> vec3<f32> {
    var stops = array<vec3<f32>, 8>(
        vec3<f32>(0.459, 0.580, 0.706), // #7594b4
        vec3<f32>(0.937, 0.988, 1.000), // #effcff
        vec3<f32>(0.671, 0.792, 0.890), // #abcae3
        vec3<f32>(0.431, 0.584, 0.694), // #6e95b1
        vec3<f32>(0.839, 0.945, 1.000), // #d6f1ff
        vec3<f32>(0.525, 0.694, 0.839), // #86b1d6
        vec3<f32>(0.769, 0.855, 0.937), // #c4daef
        vec3<f32>(0.380, 0.549, 0.698), // #618cb2
    );
    let x = clamp(t, 0.0, 1.0) * 7.0;
    let i = min(6, i32(floor(x)));
    return mix(stops[i], stops[i + 1], x - f32(i));
}

fn badge_edge_gradient(t: f32) -> vec3<f32> {
    var stops = array<vec3<f32>, 8>(
        vec3<f32>(0.322, 0.345, 0.396), // #525865
        vec3<f32>(0.631, 0.659, 0.702), // #a1a8b3
        vec3<f32>(0.337, 0.369, 0.439), // #565e70
        vec3<f32>(0.741, 0.769, 0.808), // #bdc4ce
        vec3<f32>(0.584, 0.624, 0.675), // #959fac
        vec3<f32>(0.376, 0.416, 0.478), // #606a7a
        vec3<f32>(0.839, 0.863, 0.886), // #d6dce2
        vec3<f32>(0.384, 0.412, 0.467), // #626977
    );
    let x = clamp(t, 0.0, 1.0) * 7.0;
    let i = min(6, i32(floor(x)));
    return mix(stops[i], stops[i + 1], x - f32(i));
}

// style_extra.w retains the die-cut guide threshold (> 0.5) for both kinds of cut.
fn production_sticker() -> bool {
    return u.style_extra.w > 1.5;
}

fn product_edge_color(u_x: f32, v_y: f32, is_nickel: bool, is_badge: bool, is_acrylic: bool, is_clear_card: bool, is_card: bool) -> vec3<f32> {
    var col: vec3<f32>;
    if (is_nickel) {
        col = nickel_gradient(u_x);
        // Subtle horizontal milled coin ridges
        let ridge = sin(v_y * 42.0) * 0.045;
        col = col * (1.0 + ridge);
    } else if (is_badge) {
        col = badge_edge_gradient(u_x);
        // Tinplate crimp band highlight/shadow
        col = mix(col, vec3<f32>(0.98, 0.985, 1.0), exp(-sq((v_y - 0.32) / 0.24)) * 0.31);
        col = mix(col, vec3<f32>(0.157, 0.184, 0.251), exp(-sq((v_y - 0.63) / 0.06)) * 0.47);
        col = mix(col, vec3<f32>(1.0), exp(-sq((v_y - 0.73) / 0.035)) * 0.53);
    } else if (is_acrylic) {
        col = acrylic_edge_gradient(u_x);
        col = mix(col, vec3<f32>(1.0), exp(-sq((v_y - 0.25) / 0.11)) * 0.58);
        col = mix(col, vec3<f32>(0.145, 0.337, 0.518), exp(-sq((v_y - 0.70) / 0.09)) * 0.34);
    } else if (is_card && production_sticker()) {
        let lip = 1.0 - smoothstep(0.0, 0.36, v_y);
        return mix(vec3<f32>(0.84, 0.817, 0.78), vec3<f32>(1.0, 0.994, 0.98), lip + 0.1 * u_x);
    } else if (is_clear_card || is_card) {
        let a = vec3<f32>(0.569, 0.651, 0.737);
        let b = vec3<f32>(0.933, 0.957, 0.988);
        let c = vec3<f32>(0.725, 0.780, 0.843);
        col = select(mix(b, c, (u_x - 0.5) * 2.0), mix(a, b, u_x * 2.0), u_x < 0.5);
    } else {
        // Warm stacked paper edge
        let a = vec3<f32>(0.702, 0.682, 0.678);
        let b = vec3<f32>(0.929, 0.918, 0.898);
        let c = vec3<f32>(0.855, 0.839, 0.808);
        col = select(mix(b, c, (u_x - 0.5) * 2.0), mix(a, b, u_x * 2.0), u_x < 0.5);
    }
    // Universal upper/lower specular bevel lips & bottom contact occlusion
    col = mix(col, vec3<f32>(1.0), exp(-sq((v_y - 0.07) / 0.06)) * 0.68);
    col = mix(col, vec3<f32>(1.0), exp(-sq((v_y - 0.89) / 0.045)) * 0.61);
    col = mix(col, vec3<f32>(0.145, 0.157, 0.200), exp(-sq((v_y - 0.98) / 0.055)) * 0.67);
    return col;
}

fn holo_sparkles(sheet_uv: vec2<f32>, sheet_step: f32, yaw_rad: f32) -> f32 {
    let cell_count = 16.0;
    let g = sheet_uv * cell_count;
    let id = floor(g);
    let f = fract(g) - 0.5;
    let h1 = hash21(id + 3.7);
    let h2 = hash21(id * 1.37 + 19.1);
    let offset = (vec2<f32>(h1, h2) - 0.5) * 0.62;
    let d = f - offset;
    let twinkle = 0.5 + 0.5 * sin(h1 * TAU + yaw_rad * 7.5 + h2 * 5.0);
    let is_lit = smoothstep(0.58, 0.85, h2);
    let r = max(0.018, (0.06 + 0.14 * h1) * twinkle);
    let cross_h = (1.0 - smoothstep(0.0, 0.025 + sheet_step * cell_count, abs(d.y))) * (1.0 - smoothstep(0.0, r, abs(d.x)));
    let cross_v = (1.0 - smoothstep(0.0, 0.025 + sheet_step * cell_count, abs(d.x))) * (1.0 - smoothstep(0.0, r, abs(d.y)));
    return max(0.0, max(cross_h, cross_v) * is_lit * twinkle);
}

fn apply_craft(base_col: vec3<f32>, sheet_uv: vec2<f32>, outer_sdf: f32, yaw_rad: f32, sheet_step: f32) -> vec3<f32> {
    let finish_id = u.mode_flags.z;
    let foil_id = u.mode_flags.w;
    let gloss = u.camera_craft.w;
    let is_badge = u.style_extra.y < 0.5;
    let is_circle = u.shape_params.x > 1.5 && u.shape_params.x < 2.5;
    var col = base_col;

    // Circular tinplate badge spherical dome shading
    if (is_badge && is_circle) {
        let r = length((sheet_uv - vec2<f32>(0.5)) * 2.0);
        let dome_hi = exp(-sq((r - 0.90) / 0.055)) * 0.42;
        let dome_rim = smoothstep(0.91, 1.02, r) * 0.44;
        col = col + vec3<f32>(1.0) * dome_hi * (0.5 + 0.5 * gloss);
        col = mix(col, vec3<f32>(0.06, 0.10, 0.22), dome_rim);
    }

    let tilt = yaw_rad * 0.85;
    let sheen_pos = (sheet_uv.x - 0.5) * cos(tilt) + (sheet_uv.y - 0.5) * sin(tilt);
    let shift = sin(yaw_rad) * 0.34;
    let bands = (vec3<f32>(sheen_pos - shift) + vec3<f32>(0.0, 0.09, -0.07)) * vec3<f32>(4.2, 14.0, 9.0);
    let response = exp(-bands * bands);
    let band_soft = response.x;
    let band_sharp1 = response.y;
    let band_sharp2 = response.z;

    if (finish_id < 0.5) {
        // Gloss studio softbox window reflection streak
        let streak = band_soft * 0.08 + band_sharp1 * 0.15 + band_sharp2 * 0.09;
        col = col + vec3<f32>(1.0) * streak * gloss;
    } else if (finish_id < 1.5) {
        // Matte satin frost + subtle fine paper grain
        col = mix(col, vec3<f32>(0.97), 0.10);
        let grain = (hash21(floor(sheet_uv * 280.0)) - 0.5) * 0.028;
        col = col + vec3<f32>(grain) + vec3<f32>(0.96) * band_soft * 0.07 * gloss;
    } else {
        // Holo iridescent rainbow wave + deterministic 4-point cross micro-sparkles
        let h_phase = sheen_pos * 2.4 + yaw_rad * 1.4 + sin(sheet_uv.y * 14.0) * 0.07;
        let holo = rainbow(h_phase);
        col = mix(col, col * 0.88 + holo * 0.58, (0.14 + 0.28 * band_soft) * (0.4 + 0.6 * gloss));
        let sp = holo_sparkles(sheet_uv, sheet_step, yaw_rad);
        col = col + vec3<f32>(1.0, 0.99, 0.96) * sp * (0.42 + 0.58 * gloss);
    }

    if (production_sticker()) {
        // Keep the laminate translucent over ink and avoid clipping the white border.
        col = mix(base_col, min(col, vec3<f32>(1.0)), 0.68);
    }

    // Independent metallic foil stamping (Gold / Silver / Rose Gold)
    if (foil_id > 0.5) {
        let diag_t = clamp(sheet_uv.x * 0.65 + sheet_uv.y * 0.35 + sin(yaw_rad) * 0.25, 0.0, 1.0);
        let metal = foil_color(foil_id, diag_t);
        if (u.tex_flags.y > 0.5) {
            let mask_val = clamp(sample_foil_mask(sheet_uv, sheet_step), 0.0, 1.0);
            col = mix(col, metal + vec3<f32>(0.24) * band_sharp1, mask_val);
        } else {
            // SDF-traced double embossed metallic border following the real die-cut contour
            let inner_d = outer_sdf;
            let border_gate = smoothstep(0.0285, 0.0255, inner_d);
            let border_outer = (1.0 - smoothstep(0.0040, 0.0062, abs(inner_d - 0.0085))) * border_gate;
            let deboss = exp(-sq((inner_d - 0.0028) / 0.0032)) * 0.36;
            let inner_hair = (1.0 - smoothstep(0.0014, 0.0030, abs(inner_d - 0.0195))) * border_gate;
            let border_cov = clamp(border_outer + inner_hair * 0.85, 0.0, 1.0);
            col = mix(col, vec3<f32>(0.26, 0.14, 0.06), deboss * (1.0 - border_cov));
            col = mix(col, metal + vec3<f32>(0.22) * band_sharp1, border_cov);
            // Tiny foil sparkle cluster near bottom-right corner inside the contour
            let st1 = star_cov(sheet_uv - vec2<f32>(0.76, 0.72), 0.034, sheet_step * 1.2);
            let st2 = star_cov(sheet_uv - vec2<f32>(0.70, 0.67), 0.018, sheet_step * 1.2);
            let st3 = star_cov(sheet_uv - vec2<f32>(0.68, 0.76), 0.012, sheet_step * 1.2);
            let inside_ok = smoothstep(0.01, 0.025, inner_d);
            col = mix(col, metal + vec3<f32>(0.25), clamp(st1 + st2 + st3, 0.0, 1.0) * inside_ok);
        }
    }

    if (u.toggles.w > 0.5) {
        col = apply_soft_proof(col);
    }
    return col;
}

fn viewport_to_sheet(uv: vec2<f32>, margin_frac: f32) -> vec2<f32> {
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let sheet_aspect = max(u.viewport_sheet.z, 0.05);
    let fit_h = min(1.0 - margin_frac, (1.0 - margin_frac) * vp_aspect / sheet_aspect) * u.camera_craft.z;
    let fit_w = fit_h * sheet_aspect / vp_aspect;
    return (uv - vec2<f32>(0.5)) / vec2<f32>(max(fit_w, 1e-4), max(fit_h, 1e-4)) + vec2<f32>(0.5);
}

fn sheet_pixel_step(margin_frac: f32) -> f32 {
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let sheet_aspect = max(u.viewport_sheet.z, 0.05);
    let fit_h = min(1.0 - margin_frac, (1.0 - margin_frac) * vp_aspect / sheet_aspect) * u.camera_craft.z;
    return 1.0 / max(fit_h * u.viewport_sheet.y, 1.0);
}

fn render_product_layer_with_cutout(s_uv: vec2<f32>, yaw_rad: f32, use_cutout: bool, sheet_step: f32) -> vec4<f32> {
    let is_acrylic = (u.style_extra.y > 1.5 && u.style_extra.y < 2.5) || u.style_extra.z > 0.5;
    let is_trans = u.extra.w > 0.5 || is_acrylic;
    let aa = max(sheet_step * 0.9, 0.0012);

    if (!use_cutout) {
        let box_d = max(max(-s_uv.x, s_uv.x - 1.0), max(-s_uv.y, s_uv.y - 1.0));
        let cov = 1.0 - smoothstep(-aa, aa, box_d);
        if (cov <= 0.002) {
            return vec4<f32>(0.0);
        }
        let art_only = sample_artwork(s_uv, sheet_step);
        let sheet_col = over_rgba(art_only, vec4<f32>(1.0, 1.0, 1.0, select(1.0, 0.45, is_trans))).rgb;
        return vec4<f32>(apply_craft(sheet_col, s_uv, -box_d, yaw_rad, sheet_step), cov);
    }

    let mask = sample_contour_raw(s_uv, sheet_step);
    let sdf = contour_combined_sdf(mask);
    let cov = smoothstep(-aa, aa, sdf);
    if (cov <= 0.002) {
        return vec4<f32>(0.0);
    }

    let base_plate = select(
        vec3<f32>(1.0),
        mix(vec3<f32>(0.85, 0.93, 0.98), vec3<f32>(0.97, 0.99, 1.0), clamp(s_uv.x * 0.5 + s_uv.y * 0.5, 0.0, 1.0)),
        is_acrylic,
    );
    let plate_alpha = select(1.0, select(0.38, 0.88, u.mode_flags.z > 0.5 && u.mode_flags.z < 1.5), is_acrylic);
    let art = sample_artwork(s_uv, sheet_step);
    let stock = select(base_plate, vec3<f32>(1.0, 0.997, 0.989), production_sticker());
    let printed = over_rgba(art, vec4<f32>(stock, plate_alpha));
    var col = printed.rgb;
    col = apply_craft(col, s_uv, sdf, yaw_rad, sheet_step);

    // Subtle multi-layer refractive acrylic rim highlight
    if (production_sticker()) {
        let lip = 1.0 - smoothstep(0.0, 0.003, sdf);
        col = mix(col, vec3<f32>(0.96, 0.948, 0.924), lip * 0.65);
    } else if (is_acrylic) {
        let rim_outer = 1.0 - smoothstep(0.003, 0.011, sdf);
        let rim_inner = 1.0 - smoothstep(0.004, 0.009, abs(sdf - 0.016));
        col = mix(col, vec3<f32>(0.92, 0.98, 1.0), rim_outer * 0.62);
        col = mix(col, vec3<f32>(0.42, 0.60, 0.78), rim_inner * 0.35);
    } else {
        let crisp = 1.0 - smoothstep(0.001, 0.006, sdf);
        col = mix(col, vec3<f32>(0.92, 0.95, 0.99), crisp * 0.28);
    }
    // Keep the studio visible through the unprinted stock of a clear card.
    return vec4<f32>(col, cov * select(1.0, printed.a, u.style_extra.z > 0.5));
}

fn render_flat(uv: vec2<f32>, frag_xy: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let bg = studio_backdrop(uv, is_dark);
    let s_uv = viewport_to_sheet(uv, 0.16);
    let step = sheet_pixel_step(0.16);
    if (s_uv.x < 0.0 || s_uv.x > 1.0 || s_uv.y < 0.0 || s_uv.y > 1.0) {
        let sd = sd_rounded_box(s_uv - vec2<f32>(0.510, 0.514), vec2<f32>(0.5), 0.0);
        let sh_a = exp(-max(sd, 0.0) * 18.0) * select(0.11, 0.28, is_dark);
        let sh_c = exp(-max(sd, 0.0) * 58.0) * select(0.10, 0.24, is_dark);
        return bg * (1.0 - clamp(sh_a + sh_c, 0.0, 0.55));
    }

    let is_trans = u.extra.w > 0.5;
    let sheet_bg = select(vec3<f32>(1.0), checker_color(frag_xy), is_trans);
    let art = sample_artwork(s_uv, step);
    var col = over_rgba(art, vec4<f32>(sheet_bg, 1.0)).rgb;

    let mask = sample_contour_raw(s_uv, step);
    let sdf = contour_outer_sdf(mask);
    let show_trim_mask = u.poster_params.w > 0.5;
    if (show_trim_mask) {
        let outside = 1.0 - smoothstep(-step, step, sdf);
        let m_alpha = u.dim_params.x;
        col = mix(col, vec3<f32>(1.0), outside * m_alpha);
    }

    if (u.poster_params.z > 0.5) {
        let hidden = u32(u.extra.z + 0.5);
        let px_step = max(step * 1.4, 0.0018);

        // Bleed guide (bit 0) — dashed red border
        if ((hidden & 1u) == 0u) {
            let edge = min(min(s_uv.x, 1.0 - s_uv.x), min(s_uv.y, 1.0 - s_uv.y));
            let dash_p = select(s_uv.y, s_uv.x, min(s_uv.y, 1.0 - s_uv.y) < min(s_uv.x, 1.0 - s_uv.x));
            let dash = step_f(0.45, fract(dash_p * 36.0));
            if (edge < px_step * 1.4 && dash > 0.5) {
                col = mix(col, vec3<f32>(0.94, 0.27, 0.27), 0.92);
            }
        }
        // Trim / die-cut guide (bit 1) — razor-sharp SDF cyan (or pink for automatic die-cut)
        if ((hidden & 2u) == 0u) {
            let trim_line = 1.0 - smoothstep(px_step * 0.65, px_step * 1.55, abs(sdf));
            let guide_col = select(vec3<f32>(0.13, 0.83, 0.93), vec3<f32>(0.93, 0.28, 0.60), u.style_extra.w > 0.5);
            col = mix(col, guide_col, trim_line * 0.96);
        }
        // Safe zone guide (bit 2) — dashed green with uniform spacing
        if ((hidden & 4u) == 0u && mask.a > 0.45) {
            let safe_rect_p = select(s_uv.y, s_uv.x, abs(s_uv.y - 0.5) > abs(s_uv.x - 0.5));
            let safe_phase = select(
                fract(safe_rect_p * 32.0),
                fract((atan2(s_uv.y - 0.5, s_uv.x - 0.5) / PI + 1.0) * 18.0),
                u.shape_params.x >= 1.5,
            );
            let dash = step_f(0.42, safe_phase);
            col = mix(col, vec3<f32>(0.29, 0.87, 0.50), smoothstep(0.45, 0.82, mask.a) * 0.85 * dash);
        }
        // Fold lines for book cover spread (bit 3) — dashed amber
        let spine_norm = u.safe_params.w;
        if ((hidden & 8u) == 0u && spine_norm > 0.001) {
            let fl = 0.5 - spine_norm * 0.5;
            let fr = 0.5 + spine_norm * 0.5;
            let df = min(min(abs(s_uv.x - fl), abs(s_uv.x - fr)), abs(s_uv.x - 0.5));
            let dash = step_f(0.45, fract(s_uv.y * 34.0));
            if (df < px_step * 1.05 && dash > 0.5) {
                col = mix(col, vec3<f32>(0.96, 0.62, 0.04), 0.92);
            }
        }
        // Punch hole (bit 4) — crisp purple SDF circle
        if ((hidden & 16u) == 0u && u.punch_params.w > 0.5) {
            let hd = contour_hole_sdf(mask);
            let h_line = 1.0 - smoothstep(px_step * 0.6, px_step * 1.5, abs(hd));
            col = mix(col, vec3<f32>(0.66, 0.33, 0.97), h_line * 0.95);
        }
        // Standee slot (bit 5) — purple
        if ((hidden & 32u) == 0u && u.slot_params.z > 0.5) {
            let sw = u.slot_params.x * 0.5;
            let sh = u.slot_params.y;
            let cy = 1.0 - u.shape_params.z - sh * 0.5;
            let sd = abs(sd_rounded_box(s_uv - vec2<f32>(0.5, cy), vec2<f32>(sw, sh * 0.5), 0.0));
            if (sd < px_step * 1.1) {
                col = mix(col, vec3<f32>(0.66, 0.33, 0.97), 0.95);
            }
        }
    }

    if (u.toggles.w > 0.5) {
        col = apply_soft_proof(col);
    }
    return col;
}

fn step_f(edge: f32, x: f32) -> f32 {
    return select(0.0, 1.0, x >= edge);
}

fn render_split_ring(s_uv: vec2<f32>, center: vec2<f32>, r_outer: f32, aspect: f32, aa: f32, front_pass: bool) -> vec4<f32> {
    let p = (s_uv - center) * vec2<f32>(aspect, 1.0);
    let ang = atan2(p.y, p.x);
    let d_ring = abs(length(p) - r_outer) - r_outer * 0.16;
    let cov = 1.0 - smoothstep(-aa, aa, d_ring);
    // Split ring overlap: upper half behind, lower-right half in front
    let on_front = (p.y > -r_outer * 0.25) && (p.x > -r_outer * 0.15);
    if (front_pass != on_front || cov <= 0.002) {
        return vec4<f32>(0.0);
    }
    let sheen = 0.5 + 0.5 * cos(ang * 3.0 - 0.8);
    let metal = mix(vec3<f32>(0.42, 0.46, 0.54), vec3<f32>(0.98, 0.99, 1.0), sheen);
    return vec4<f32>(metal, cov);
}

fn render_showcase(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let bg = studio_backdrop(uv, is_dark);
    let yaw = u.camera_craft.x;
    let s_uv = viewport_to_sheet(uv, 0.23);
    let step = sheet_pixel_step(0.23);
    let is_acrylic = (u.style_extra.y > 1.5 && u.style_extra.y < 2.5) || u.style_extra.z > 0.5;
    let is_badge = u.style_extra.y < 0.5;
    let is_clear_card = u.style_extra.z > 0.5;
    let is_card = u.style_extra.y > 2.5 && !is_clear_card;
    let aspect = u.viewport_sheet.z;

    var out_col = bg;
    let cur_sdf = contour_combined_sdf(sample_contour_raw(s_uv, step));
    let aa = max(step * 0.9, 0.0012);

    let vinyl = production_sticker();
    // Dual-layer studio ambient + contact shadow (kept outside acrylic silhouette!)
    if (u.toggles.x > 0.5) {
        let spread = select(1.0, 0.23, vinyl);
        let off_c = spread * vec2<f32>(0.020 - sin(yaw) * 0.02, 0.032 + u.slot_params.w * 0.45);
        let off_a = spread * vec2<f32>(0.032 - sin(yaw) * 0.03, 0.068 + u.slot_params.w * 0.55);
        let sdf_c = contour_combined_sdf(sample_contour_raw(s_uv - off_c, step));
        let sdf_a = contour_combined_sdf(sample_contour_raw(s_uv - off_a, step));
        let sh_c = smoothstep(-0.028 * spread, 0.006, sdf_c) * select(0.22, 0.46, is_dark);
        let sh_a = smoothstep(select(-0.055, -0.026, vinyl), 0.015, sdf_a) * select(0.14, 0.34, is_dark);
        let outside_acrylic = select(1.0, 1.0 - smoothstep(-aa, aa, cur_sdf), is_acrylic);
        out_col = out_col * (1.0 - clamp(sh_c + sh_a, 0.0, 0.60) * outside_acrylic);
    }

    // Clear oval acrylic standee base underneath
    if (u.slot_params.z > 0.5) {
        let bp = (s_uv - vec2<f32>(0.5, 0.965)) * vec2<f32>(aspect, 1.0);
        let base_d = length(bp / vec2<f32>(0.24, 0.062)) - 1.0;
        let base_edge_d = length((bp - vec2<f32>(0.0, 0.022)) / vec2<f32>(0.24, 0.062)) - 1.0;
        let base_e_cov = 1.0 - smoothstep(-aa * 2.0, aa * 2.0, base_edge_d);
        let base_t_cov = 1.0 - smoothstep(-aa * 2.0, aa * 2.0, base_d);
        let edge_c = acrylic_edge_gradient(clamp(bp.x * 2.1 + 0.5, 0.0, 1.0));
        out_col = over_rgba(vec4<f32>(edge_c, base_e_cov * 0.85), vec4<f32>(out_col, 1.0)).rgb;
        let top_c = select(vec3<f32>(0.92, 0.96, 0.97), vec3<f32>(0.26, 0.34, 0.46), is_dark);
        out_col = over_rgba(vec4<f32>(top_c, base_t_cov * 0.72), vec4<f32>(out_col, 1.0)).rgb;
        let rim = 1.0 - smoothstep(0.0, 0.09, abs(base_d));
        out_col = over_rgba(vec4<f32>(vec3<f32>(1.0), rim * 0.55), vec4<f32>(out_col, 1.0)).rgb;
    }

    // Back half of split metal jump ring
    if (u.toggles.y > 0.5 && u.punch_params.w > 0.5) {
        let ring_center = vec2<f32>(0.5, u.punch_params.y - 0.055);
        out_col = over_rgba(render_split_ring(s_uv, ring_center, 0.056, aspect, aa, false), vec4<f32>(out_col, 1.0)).rgb;
    }

    // A thin vinyl edge needs fewer samples to avoid stacking coverage at the AA fringe.
    let depth = select(u.slot_params.w, clamp(u.slot_params.w, 0.003, 0.008), vinyl);
    let thick_vec = vec2<f32>(sin(yaw) * depth * 1.15, max(select(0.012, step, vinyl), depth * 0.78));
    if (((is_acrylic && !is_clear_card) || cur_sdf <= 0.004) && s_uv.x > -0.15 && s_uv.x < 1.15 && s_uv.y > -0.15 && s_uv.y < 1.15) {
        let taps = select(10, 3, vinyl);
        for (var i = taps; i >= 1; i = i - 1) {
            let t = f32(i) / f32(taps);
            let sm = sample_contour_raw(s_uv - thick_vec * t, step);
            let cov = smoothstep(-aa, aa, contour_combined_sdf(sm));
            if (cov > 0.02) {
                let u_x = clamp(s_uv.x, 0.0, 1.0);
                let edge_c = product_edge_color(u_x, t, false, is_badge, is_acrylic, is_clear_card, is_card);
                out_col = over_rgba(vec4<f32>(edge_c, cov * 0.96), vec4<f32>(out_col, 1.0)).rgb;
            }
        }
    }

    let prod = render_product_layer_with_cutout(s_uv, yaw, true, step);
    out_col = over_rgba(prod, vec4<f32>(out_col, 1.0)).rgb;

    // Front half of split metal jump ring
    if (u.toggles.y > 0.5 && u.punch_params.w > 0.5) {
        let ring_center = vec2<f32>(0.5, u.punch_params.y - 0.055);
        out_col = over_rgba(render_split_ring(s_uv, ring_center, 0.056, aspect, aa, true), vec4<f32>(out_col, 1.0)).rgb;
    }

    return out_col;
}

fn candy_stripe(idx: i32) -> vec3<f32> {
    let m = idx - (idx / 5) * 5;
    if (m == 0) { return vec3<f32>(0.988, 0.898, 0.945); }
    if (m == 1) { return vec3<f32>(1.000, 0.929, 0.808); }
    if (m == 2) { return vec3<f32>(0.824, 0.953, 1.000); }
    if (m == 3) { return vec3<f32>(0.847, 0.847, 1.000); }
    return vec3<f32>(0.957, 0.914, 1.000);
}

fn render_booth(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let p_id = u.poster_params.y;
    let is_bag = u.poster_params.x > 0.5;
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let p = (uv - vec2<f32>(0.5)) * vec2<f32>(vp_aspect, 1.0);
    let aa = 1.5 / max(u.viewport_sheet.y, 1.0);

    var check_col = vec3<f32>(0.678, 0.443, 0.643);
    var accent_col = vec3<f32>(0.851, 0.333, 0.510);
    var ink_col = vec3<f32>(0.396, 0.337, 0.600);
    var tape_col = vec3<f32>(0.549, 0.835, 0.906);
    var cloth_mid = vec3<f32>(0.886, 0.675, 0.690);
    var cloth_dark = vec3<f32>(0.659, 0.392, 0.447);
    if (p_id >= 0.5 && p_id < 1.5) {
        check_col = vec3<f32>(0.443, 0.549, 0.733);
        accent_col = vec3<f32>(0.231, 0.596, 0.780);
        ink_col = vec3<f32>(0.208, 0.306, 0.596);
        tape_col = vec3<f32>(0.965, 0.737, 0.859);
        cloth_mid = vec3<f32>(0.471, 0.596, 0.678);
        cloth_dark = vec3<f32>(0.208, 0.290, 0.416);
    } else if (p_id >= 1.5) {
        check_col = vec3<f32>(0.776, 0.541, 0.392);
        accent_col = vec3<f32>(0.710, 0.294, 0.216);
        ink_col = vec3<f32>(0.510, 0.325, 0.263);
        tape_col = vec3<f32>(0.561, 0.812, 0.741);
        cloth_mid = vec3<f32>(0.706, 0.561, 0.404);
        cloth_dark = vec3<f32>(0.412, 0.294, 0.188);
    }

    var col = studio_wall(p, is_dark);

    if (is_bag) {
        // Subtle woven canvas tote bag tilted slightly
        let bp = rot2(p - vec2<f32>(-0.02, 0.06), -0.075);
        // Rear curved strap handle
        let hp_rear = (bp - vec2<f32>(-0.025, -0.24)) * vec2<f32>(1.18, 1.0);
        let h_rear = abs(length(hp_rear) - 0.19) - 0.030;
        let rear_m = (1.0 - smoothstep(-aa, aa, h_rear)) * step_f(hp_rear.y, 0.02);
        col = mix(col, cloth_dark * 0.82, rear_m);

        // Soft tote shadow
        let bag_sh_d = sd_rounded_box(bp - vec2<f32>(0.018, 0.032), vec2<f32>(0.34, 0.31), 0.04);
        col = col * (1.0 - exp(-max(bag_sh_d, 0.0) * 14.0) * 0.22);

        // Dark inside bag opening oval
        let opening = length((bp - vec2<f32>(0.0, -0.29)) / vec2<f32>(0.33, 0.028)) - 1.0;
        col = mix(col, vec3<f32>(0.18, 0.15, 0.20), 1.0 - smoothstep(-aa, aa, opening));

        // Woven canvas bag body
        let body_d = sd_rounded_box(bp - vec2<f32>(0.0, 0.02), vec2<f32>(0.34, 0.31), 0.045);
        let body_m = 1.0 - smoothstep(-aa, aa, body_d);
        let weave = (sin(bp.x * 260.0) * sin(bp.y * 260.0)) * 0.022;
        let shade_lr = 0.94 + 0.08 * cos((bp.x + 0.12) * 4.0);
        let canvas_c = vec3<f32>(0.96, 0.935, 0.895) * shade_lr + vec3<f32>(weave);
        col = mix(col, canvas_c, body_m);

        // Front curved strap handle + stitched strap tabs
        let hp = (bp - vec2<f32>(0.0, -0.22)) * vec2<f32>(1.18, 1.0);
        let h_front = abs(length(hp) - 0.19) - 0.030;
        let front_m = (1.0 - smoothstep(-aa, aa, h_front)) * step_f(hp.y, 0.0);
        col = mix(col, cloth_mid + vec3<f32>(weave), front_m);
        for (var side = -1; side <= 1; side = side + 2) {
            let tx = f32(side) * 0.185;
            let tab_d = sd_rounded_box(bp - vec2<f32>(tx, -0.22), vec2<f32>(0.034, 0.082), 0.008);
            let tab_m = 1.0 - smoothstep(-aa, aa, tab_d);
            col = mix(col, cloth_mid + vec3<f32>(weave * 0.8), tab_m);
            let stitch = abs(sd_rounded_box(bp - vec2<f32>(tx, -0.22), vec2<f32>(0.026, 0.072), 0.004));
            let dash = step_f(0.45, fract((bp.x + bp.y) * 90.0));
            col = mix(col, vec3<f32>(1.0, 0.97, 0.92), (1.0 - smoothstep(0.001, 0.004, stitch)) * dash * 0.78);
        }

        // Woven label patch near bottom
        let lbl_d = sd_rounded_box(bp - vec2<f32>(0.0, 0.235), vec2<f32>(0.225, 0.044), 0.008);
        let lbl_m = 1.0 - smoothstep(-aa, aa, lbl_d);
        col = mix(col, vec3<f32>(0.99, 0.975, 0.95) + vec3<f32>(weave * 0.5), lbl_m);
        let lbl_st = abs(sd_rounded_box(bp - vec2<f32>(0.0, 0.235), vec2<f32>(0.215, 0.035), 0.005));
        let lbl_dash = step_f(0.45, fract((bp.x + bp.y) * 85.0));
        col = mix(col, ink_col, (1.0 - smoothstep(0.001, 0.003, lbl_st)) * lbl_dash * 0.42);
    } else {
        // Pastel gingham tablecloth
        let gp = rot2(p, 0.087);
        let gx = step_f(0.5, fract(gp.x * 9.0));
        let gy = step_f(0.5, fract(gp.y * 9.0));
        let check_a = (gx + gy) * select(0.065, 0.09, is_dark);
        col = mix(col, check_col, check_a);

        // Tilted backing display card with multi-layer drop shadow
        let cp = rot2(p - vec2<f32>(0.0, 0.008), -0.075);
        let card_d = sd_rounded_box(cp, vec2<f32>(0.34, 0.42), 0.028);
        let sh_soft = exp(-max(sd_rounded_box(cp - vec2<f32>(0.006, 0.024), vec2<f32>(0.34, 0.42), 0.028), 0.0) * 14.0) * 0.24;
        let sh_tight = exp(-max(sd_rounded_box(cp - vec2<f32>(0.003, 0.009), vec2<f32>(0.34, 0.42), 0.028), 0.0) * 42.0) * 0.16;
        col = col * (1.0 - clamp(sh_soft + sh_tight, 0.0, 0.45));

        // Candy-striped outer backing frame
        let card_m = 1.0 - smoothstep(-aa, aa, card_d);
        let stripe_idx = i32(floor((cp.x - cp.y * 0.9 + 2.0) * 18.0));
        col = mix(col, candy_stripe(stripe_idx), card_m);

        // Cream inner printed card
        let inner_d = sd_rounded_box(cp, vec2<f32>(0.318, 0.398), 0.020);
        let inner_m = 1.0 - smoothstep(-aa, aa, inner_d);
        let paper_c = mix(vec3<f32>(1.0, 0.998, 0.992), vec3<f32>(0.995, 0.985, 0.990), uv.y);
        col = mix(col, paper_c, inner_m);
        let border = 1.0 - smoothstep(0.001, 0.004, abs(inner_d));
        col = mix(col, check_col, border * 0.45);

        // Top Euro hang-slot cutout
        let slot_d = sd_rounded_box(cp - vec2<f32>(0.0, -0.34), vec2<f32>(0.056, 0.012), 0.012);
        let slot_m = 1.0 - smoothstep(-aa, aa, slot_d);
        col = mix(col, mix(check_col, col, 0.42), slot_m);

        // Decorative sparkle stars
        col = mix(col, check_col, star_cov(cp - vec2<f32>(-0.26, 0.08), 0.024, aa) * 0.55);
        col = mix(col, accent_col, star_cov(cp - vec2<f32>(0.25, -0.14), 0.028, aa) * 0.55);
        col = mix(col, ink_col, star_cov(cp - vec2<f32>(0.285, -0.17), 0.012, aa) * 0.45);

        // Translucent polka-dot washi tape strip at top-right corner
        let tp = rot2(cp - vec2<f32>(0.24, -0.37), 0.56);
        let tape_d = sd_rounded_box(tp, vec2<f32>(0.115, 0.032), 0.002);
        let tape_m = (1.0 - smoothstep(-aa, aa, tape_d)) * 0.72;
        let dot_f = fract(tp * vec2<f32>(36.0, 36.0)) - 0.5;
        let dot_m = 1.0 - smoothstep(0.14, 0.22, length(dot_f));
        let tc = mix(tape_col, vec3<f32>(1.0), dot_m * 0.55);
        col = mix(col, tc, tape_m);
    }

    // Mounted product inside booth scene
    let prod_margin = select(0.39, 0.48, is_bag);
    let prod_uv = vec2<f32>(uv.x + 0.01, select(uv.y + 0.03, uv.y - 0.005, is_bag));
    let s_uv = viewport_to_sheet(prod_uv, prod_margin);
    let p_step = sheet_pixel_step(prod_margin);
    if (u.toggles.x > 0.5) {
        let sh = smoothstep(-0.02, 0.01, contour_combined_sdf(sample_contour_raw(s_uv - vec2<f32>(0.016, 0.028), p_step)));
        col = col * (1.0 - sh * 0.18);
    }
    let prod = render_product_layer_with_cutout(s_uv, u.camera_craft.x, true, p_step);
    col = over_rgba(prod, vec4<f32>(col, 1.0)).rgb;

    // Natively rasterized CoreText / DirectWrite title & signature overlay
    if (u.tex_flags.z > 0.5) {
        let target_y = select(0.79, 0.775, is_bag);
        let t_w = select(0.56, 0.44, is_bag);
        let t_h = select(0.14, 0.10, is_bag);
        let t_uv = (uv - vec2<f32>(0.5, target_y)) / vec2<f32>(t_w, t_h) + vec2<f32>(0.5);
        let txt = sample_text_overlay(t_uv, 1.0 / max(t_w * u.viewport_sheet.x, 1.0));
        col = over_rgba(txt, vec4<f32>(col, 1.0)).rgb;
    }
    return col;
}

fn render_compare(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    var col = studio_backdrop(uv, is_dark);
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let tilt = clamp(u.motion_a.x, 0.0, PI * 0.5);
    let is_side = tilt >= (PI * 0.5 - 0.02);
    let cos_t = max(0.0, cos(tilt));
    let sin_t = sin(tilt);

    let item_w = max(u.dim_params.y, 1.0);
    let item_h = max(u.dim_params.z, 1.0);
    let item_d = max(u.dim_params.w, 0.05);
    let ref_w = max(u.ref_params.x, 1.0);
    let ref_h = max(u.ref_params.y, 1.0);
    let ref_d = max(u.ref_params.z, 0.05);
    let is_coin = u.ref_params.w < 1.5;

    let item_proj_h = select(item_h * cos_t + item_d * sin_t, item_d, is_side);
    let ref_proj_h = select(ref_h * cos_t + ref_d * sin_t, ref_d, is_side);
    let gap_mm = max(12.0, max(item_w, ref_w) * 0.22);
    let total_mm_w = item_w + ref_w + gap_mm;
    let max_mm_h = max(item_proj_h, ref_proj_h) + 12.0;
    let mm_per_y = max(max_mm_h / 0.58, (total_mm_w / max(vp_aspect, 0.3)) / 0.78);
    let px_mm = mm_per_y / max(u.viewport_sheet.y, 1.0);

    let p_mm = (uv - vec2<f32>(0.5, 0.50)) * vec2<f32>(vp_aspect * mm_per_y, mm_per_y);
    let half_span = total_mm_w * 0.5;
    let item_cx = -half_span + item_w * 0.5;
    let ref_cx = half_span - ref_w * 0.5;

    // Shared baseline so both objects sit cleanly on the same desk plane
    let base_y = max(item_proj_h, ref_proj_h) * 0.5;
    let line_aa = px_mm * 0.9;
    let desk_rule = 1.0 - smoothstep(0.0, line_aa * 1.4, abs(p_mm.y - (base_y + 1.2)));
    col = mix(col, select(vec3<f32>(0.68, 0.71, 0.76), vec3<f32>(0.32, 0.36, 0.44), is_dark), desk_rule * 0.45);

    let is_badge = u.style_extra.y < 0.5;
    let is_acrylic = (u.style_extra.y > 1.5 && u.style_extra.y < 2.5) || u.style_extra.z > 0.5;
    let is_clear_card = u.style_extra.z > 0.5;
    let is_card = u.style_extra.y > 2.5 && !is_clear_card;

    // -------------------------------------------------------------------------
    // Left: Trimmed product (orthographic projection with SDF contour & material edge)
    // -------------------------------------------------------------------------
    let item_cy = base_y - item_proj_h * 0.5;
    let ip = p_mm - vec2<f32>(item_cx, item_cy);
    let item_front_h = select(item_h * cos_t, 0.0, is_side);
    let item_edge_h = select(item_d * sin_t, item_d, is_side);
    let item_front_top = -item_proj_h * 0.5;

    // Contact shadow beneath product
    let ish_d = length(vec2<f32>((ip.x - 0.022 * item_w) / max(item_w * 0.56, 1.0), (ip.y - (base_y - item_cy + 0.6)) / max(2.2, item_d * 0.7)));
    col *= 1.0 - exp(-ish_d * ish_d * 2.2) * select(0.14, 0.36, is_dark);

    if (is_side) {
        let d_side = sd_rounded_box(ip, vec2<f32>(item_w * 0.5, item_d * 0.5), min(item_d * 0.2, 0.35));
        let m_side = 1.0 - smoothstep(-px_mm, px_mm, d_side);
        if (m_side > 0.002) {
            let ux = clamp(ip.x / item_w + 0.5, 0.0, 1.0);
            let vy = clamp(ip.y / item_d + 0.5, 0.0, 1.0);
            let ec = product_edge_color(ux, vy, false, is_badge, is_acrylic, is_clear_card, is_card);
            col = mix(col, ec, m_side);
        }
    } else {
        // Multi-step contour-following sidewall extrusion (bounded to product AABB)
        if (item_edge_h > px_mm * 0.3 && abs(ip.x) <= item_w * 0.55 && ip.y >= item_front_top - 1.0 && ip.y <= item_proj_h * 0.5 + 1.0) {
            let steps = 10;
            for (var i = steps; i >= 1; i = i - 1) {
                let t = f32(i) / f32(steps);
                let y_off = t * item_edge_h;
                let s_uv = vec2<f32>(ip.x / item_w + 0.5, (ip.y - y_off - item_front_top) / max(item_front_h, 0.5));
                let trim_uv = vec2<f32>(
                    mix(u.shape_params.y, 1.0 - u.shape_params.y, s_uv.x),
                    mix(u.shape_params.z, 1.0 - u.shape_params.z, s_uv.y),
                );
                let sdf = contour_combined_sdf(sample_contour_raw(trim_uv, px_mm / item_w));
                let cov = smoothstep(-0.004, 0.004, sdf);
                if (cov > 0.02) {
                    let ux = clamp(s_uv.x, 0.0, 1.0);
                    let ec = product_edge_color(ux, t, false, is_badge, is_acrylic, is_clear_card, is_card);
                    col = mix(col, ec, cov);
                }
            }
        }
        // Front face
        let f_uv = vec2<f32>(ip.x / item_w + 0.5, (ip.y - item_front_top) / max(item_front_h, 0.5));
        if (f_uv.x >= -0.02 && f_uv.x <= 1.02 && f_uv.y >= -0.02 && f_uv.y <= 1.02) {
            let trim_uv = vec2<f32>(
                mix(u.shape_params.y, 1.0 - u.shape_params.y, f_uv.x),
                mix(u.shape_params.z, 1.0 - u.shape_params.z, f_uv.y),
            );
            let step_art = max(px_mm / item_w, px_mm / max(item_front_h, 1.0));
            let prod = render_product_layer_with_cutout(trim_uv, -0.10, true, step_art);
            if (prod.a > 0.002) {
                // Dynamic diagonal tilt sheen matching comparison.ts::drawPlate
                let sheen_x = 0.66 - sin_t * 0.47;
                let sheen = exp(-sq((f_uv.x - sheen_x) * 4.5 + f_uv.y * 0.6)) * sin_t * 0.13;
                let lit_prod = vec4<f32>(clamp(prod.rgb + vec3<f32>(sheen), vec3<f32>(0.0), vec3<f32>(1.0)), prod.a);
                col = over_rgba(lit_prod, vec4<f32>(col, 1.0)).rgb;
            }
        }
    }

    // -------------------------------------------------------------------------
    // Right: Minted reference object (2019/1999 ¥1 coin or ISO ID-1 bank card)
    // -------------------------------------------------------------------------
    let ref_cy = base_y - ref_proj_h * 0.5;
    let rp = p_mm - vec2<f32>(ref_cx, ref_cy);
    let ref_front_h = select(ref_h * cos_t, 0.0, is_side);
    let ref_edge_h = select(ref_d * sin_t, ref_d, is_side);
    let ref_front_top = -ref_proj_h * 0.5;

    // Contact shadow beneath reference object
    let rsh_d = length(vec2<f32>((rp.x - 0.022 * ref_w) / max(ref_w * 0.56, 1.0), (rp.y - (base_y - ref_cy + 0.6)) / max(2.2, ref_d * 0.7)));
    col *= 1.0 - exp(-rsh_d * rsh_d * 2.2) * select(0.14, 0.36, is_dark);

    if (is_side) {
        let d_rs = sd_rounded_box(rp, vec2<f32>(ref_w * 0.5, ref_d * 0.5), min(ref_d * 0.18, 0.25));
        let m_rs = 1.0 - smoothstep(-px_mm, px_mm, d_rs);
        if (m_rs > 0.002) {
            let ux = clamp(rp.x / ref_w + 0.5, 0.0, 1.0);
            let vy = clamp(rp.y / ref_d + 0.5, 0.0, 1.0);
            let rc = product_edge_color(ux, vy, is_coin, false, false, false, !is_coin);
            col = mix(col, rc, m_rs);
        }
    } else if (is_coin) {
        let rx = ref_w * 0.5;
        let ry = max(0.05, ref_front_h * 0.5);
        let front_cy = ref_front_top + ry;

        // Smooth extruded nickel coin sidewall
        if (ref_edge_h > px_mm * 0.2) {
            let e_bot = length(vec2<f32>(rp.x / rx, (rp.y - (front_cy + ref_edge_h)) / ry)) - 1.0;
            let in_band = (rp.y >= front_cy) && (rp.y <= front_cy + ref_edge_h) && (abs(rp.x) <= rx + px_mm);
            let edge_d = select(e_bot, abs(rp.x) - rx, in_band);
            let edge_aa = max(px_mm / rx, 0.002);
            let edge_cov = 1.0 - smoothstep(-edge_aa, edge_aa, edge_d);
            if (edge_cov > 0.002 && rp.y >= front_cy - px_mm) {
                let ux = clamp(rp.x / ref_w + 0.5, 0.0, 1.0);
                // Distance down from the elliptical front rim along the cylinder wall
                let rim_y = front_cy + ry * sqrt(max(0.0, 1.0 - clamp(rp.x / rx, -1.0, 1.0) * clamp(rp.x / rx, -1.0, 1.0)));
                let vy = clamp((rp.y - rim_y) / max(ref_edge_h, 0.01), 0.0, 1.0);
                let wall_col = product_edge_color(ux, vy, true, false, false, false, false);
                col = mix(col, wall_col, edge_cov);
            }
        }

        // Front minted coin relief texture with smooth AA circle edge
        let norm_x = rp.x / rx;
        let norm_y = (rp.y - front_cy) / ry;
        let ell_d = length(vec2<f32>(norm_x, norm_y)) - 1.0;
        let ell_aa = max(px_mm / min(rx, max(ry, px_mm)), 0.002);
        let face_cov = 1.0 - smoothstep(-ell_aa, ell_aa, ell_d);
        if (face_cov > 0.002) {
            let r_uv = vec2<f32>(norm_x * 0.5 + 0.5, norm_y * 0.5 + 0.5);
            let r_ddx = vec2<f32>(px_mm / ref_w, 0.0);
            let r_ddy = vec2<f32>(0.0, px_mm / max(ref_front_h, 0.5));
            let face_tex = sample_ref_tex(r_uv, r_ddx, r_ddy);
            let sheen_x = 0.66 - sin_t * 0.47;
            let glint = exp(-sq((r_uv.x - sheen_x) * 4.0 + r_uv.y * 0.5)) * sin_t * 0.15;
            let coin_col = clamp(face_tex.rgb + vec3<f32>(glint), vec3<f32>(0.0), vec3<f32>(1.0));
            col = mix(col, coin_col, face_cov * face_tex.a);
        }
    } else {
        // ISO/IEC 7810 ID-1 bank card with smooth rounded corners & extruded PVC edge
        let cr = 3.18;
        let cr_y = cr * max(cos_t, 0.01);
        let front_cy = ref_front_top + ref_front_h * 0.5;
        if (ref_edge_h > px_mm * 0.2) {
            let e_d = sd_rounded_box(rp - vec2<f32>(0.0, front_cy + ref_edge_h), vec2<f32>(ref_w * 0.5, ref_front_h * 0.5), cr_y);
            let in_rect = (rp.y >= front_cy) && (rp.y <= front_cy + ref_edge_h);
            let edge_d = select(e_d, abs(rp.x) - ref_w * 0.5, in_rect);
            let edge_cov = 1.0 - smoothstep(-px_mm, px_mm, edge_d);
            if (edge_cov > 0.002 && rp.y >= front_cy) {
                let ux = clamp(rp.x / ref_w + 0.5, 0.0, 1.0);
                let vy = clamp((rp.y - (front_cy + ref_front_h * 0.5)) / max(ref_edge_h, 0.01), 0.0, 1.0);
                let edge_col = product_edge_color(ux, vy, false, false, false, false, true);
                col = mix(col, edge_col, edge_cov);
            }
        }
        let d_card = sd_rounded_box(rp - vec2<f32>(0.0, front_cy), vec2<f32>(ref_w * 0.5, ref_front_h * 0.5), cr_y);
        let card_cov = 1.0 - smoothstep(-px_mm, px_mm, d_card);
        if (card_cov > 0.002) {
            let r_uv = vec2<f32>(rp.x / ref_w + 0.5, (rp.y - ref_front_top) / max(ref_front_h, 0.5));
            let r_ddx = vec2<f32>(px_mm / ref_w, 0.0);
            let r_ddy = vec2<f32>(0.0, px_mm / max(ref_front_h, 0.5));
            let face_tex = sample_ref_tex(r_uv, r_ddx, r_ddy);
            let sheen_x = 0.66 - sin_t * 0.47;
            let glint = exp(-sq((r_uv.x - sheen_x) * 4.2 + r_uv.y * 0.4)) * sin_t * 0.13;
            let card_col = clamp(face_tex.rgb + vec3<f32>(glint), vec3<f32>(0.0), vec3<f32>(1.0));
            col = mix(col, card_col, card_cov * face_tex.a);
        }
    }

    return col;
}

// =====================================================================================
// Motion helpers: Sticker Peel (analytic cylindrical curl) & Crystal Heart Shaker
// =====================================================================================

// Kiss-cut white vinyl border width beyond the artwork contour (sheet uv units).
const PEEL_KISS: f32 = 0.024;

// The production contour already includes the physical margin. Use the same
// boundary for the face, adhesive, liner score, fold travel and both shadows.
fn kiss_extra() -> f32 {
    return select(PEEL_KISS, 0.0, production_sticker() && u.toggles.z > 0.5);
}

// Lift angle of the tangent tail once the sheet leaves the curl cylinder (0.68 * PI).
const PEEL_PHI: f32 = 2.136283;

// Crystal heart chamber contract shared verbatim with `saier_merch_core::shaker`.
const HEART_S: f32 = 0.255;
const HEART_Y_OFFSET: f32 = 0.14;
const HEART_WALL_INSET: f32 = 0.028;
// Heart-frame Y of the visual heart center (bbox y -0.246 .. +0.036).
const HEART_CENTER_Y: f32 = -0.105;
// Outer crystal bezel thickness beyond the shell edge (heart-frame viewport units).
const HEART_BEZEL: f32 = 0.016;
// Presentation zoom of the heart frame on the gallery stage (beads stay exact relative to the wall).
const HEART_VIEW_ZOOM: f32 = 2.05;
// Schlick F0 for acrylic / crown glass IOR 1.49: ((1.49 - 1) / (1.49 + 1))^2.
const GLASS_F0: f32 = 0.03873;

const MOTION_KEY: vec3<f32> = vec3<f32>(-0.420758, -0.621119, 0.661191);
const MOTION_FILL: vec3<f32> = vec3<f32>(0.622244, -0.301086, 0.722606);
const MOTION_H1: vec3<f32> = vec3<f32>(-0.230838, -0.340761, 0.911370);
const MOTION_H2: vec3<f32> = vec3<f32>(0.335238, -0.162212, 0.928064);

const PEEL_SHADOW_TAPS: array<vec2<f32>, 9> = array<vec2<f32>, 9>(
    vec2<f32>(0.462455, 0.190094),
    vec2<f32>(0.385176, 0.922843),
    vec2<f32>(-0.190094, 0.462455),
    vec2<f32>(-0.922843, 0.385176),
    vec2<f32>(-0.462455, -0.190094),
    vec2<f32>(-0.385176, -0.922843),
    vec2<f32>(0.190094, -0.462455),
    vec2<f32>(0.922843, -0.385177),
    vec2<f32>(0.000000, 0.000000),
);

fn motion_key_light() -> vec3<f32> {
    return MOTION_KEY;
}

fn motion_fill_light() -> vec3<f32> {
    return MOTION_FILL;
}

fn fresnel_schlick(cos_t: f32) -> f32 {
    return GLASS_F0 + (1.0 - GLASS_F0) * pow(1.0 - clamp(cos_t, 0.0, 1.0), 5.0);
}

// ---------------------------------------------------------------- Sticker peel ---------

fn sticker_sdf(s_uv: vec2<f32>, step: f32, use_cutout: bool) -> f32 {
    if (use_cutout) {
        return contour_combined_sdf(sample_contour_raw(s_uv, step));
    }
    return -max(max(-s_uv.x, s_uv.x - 1.0), max(-s_uv.y, s_uv.y - 1.0));
}

fn su_to_uv(su: vec2<f32>, aspect: f32) -> vec2<f32> {
    return vec2<f32>(su.x / aspect, su.y) + vec2<f32>(0.5);
}

fn curl_radius(base: f32, axial: f32) -> f32 {
    return base * clamp(1.0 + 0.65 * axial, 0.64, 1.36);
}

// Elevation-aware cast shadow: intersect the key-light ray from the ground point with the planar
// lifted tail (z rises linearly with distance behind the fold), then test the sticker material at
// the hit point. A 9-tap penumbra widens with the hit distance (= occluder height).
fn curl_cast_shadow(g: vec2<f32>, dir: vec2<f32>, fold: f32, base_rad: f32, sa: f32, step: f32, use_cutout: bool) -> f32 {
    let axis = vec2<f32>(-dir.y, dir.x);
    let rad = curl_radius(base_rad, dot(g, axis));
    let ldir = normalize(vec2<f32>(-0.42, -0.62));
    let rise = 1.02;
    let tphi = abs(tan(PEEL_PHI));
    let d0 = dot(g, dir) - fold;
    let tail_d = rad * sin(PEEL_PHI);
    let z0 = rad * (1.0 - cos(PEEL_PHI));
    let a0 = z0 + (tail_d - d0) * tphi;
    let denom = -dot(ldir, dir) * tphi - rise;
    if (abs(denom) < 1e-3) {
        return 0.0;
    }
    // Between the crest and where the extended tail plane meets the ground the occluder is the
    // curl cylinder itself (contact shadow): clamp the hit to the crest column.
    let tc = clamp(-a0 / denom, 0.0, 2.5);
    if (d0 < 0.0 && tc <= 0.0) {
        return 0.0;
    }
    let soft = 0.014 + tc * 0.16;
    let hit = g + ldir * tc;
    var acc = 0.0;
    for (var k = 0; k < 9; k = k + 1) {
        let pos = hit + PEEL_SHADOW_TAPS[k] * soft;
        let dpos = dot(pos, dir) - fold;
        let hit_rad = curl_radius(base_rad, dot(pos, axis));
        let tq = curl_top_param(min(dpos, hit_rad), hit_rad);
        let src = pos + dir * (tq.x - dpos);
        let m = smoothstep(-0.005, 0.022, sticker_sdf(su_to_uv(src, sa), step, use_cutout) + kiss_extra());
        acc = acc + m * select(0.1, 0.2, k == 8);
    }
    return acc * (1.0 - smoothstep(0.0, 0.45, tc) * 0.72);
}

// Soft (9-tap) coverage of a flat (flying) sticker footprint.
fn flat_shadow_cov(ssu: vec2<f32>, soft: f32, sa: f32, step: f32, use_cutout: bool) -> f32 {
    var acc = 0.0;
    for (var k = 0; k < 9; k = k + 1) {
        let pos = ssu + PEEL_SHADOW_TAPS[k] * soft;
        let m = smoothstep(-0.005, 0.022, sticker_sdf(su_to_uv(pos, sa), step, use_cutout) + kiss_extra());
        acc = acc + m * select(0.1, 0.2, k == 8);
    }
    return acc;
}

// Printed face of the kiss-cut sticker: white vinyl border + artwork product layer.
fn sticker_front(s_uv: vec2<f32>, step: f32, yaw: f32, use_cutout: bool) -> vec4<f32> {
    if (production_sticker() && use_cutout) {
        return render_product_layer_with_cutout(s_uv, yaw, true, step);
    }
    let sdf = sticker_sdf(s_uv, step, use_cutout);
    let aa_s = clamp(step * 1.1, 0.0008, 0.03);
    let cov = smoothstep(-min(aa_s, 0.004), aa_s, sdf + kiss_extra());
    if (cov <= 0.002) {
        return vec4<f32>(0.0);
    }
    let lip = 1.0 - smoothstep(0.0, 0.008, sdf + kiss_extra());
    var c = vec3<f32>(0.997, 0.995, 0.99) * (1.0 - lip * 0.06);
    let prod = render_product_layer_with_cutout(s_uv, yaw, use_cutout, step);
    c = over_rgba(prod, vec4<f32>(c, 1.0)).rgb;
    return vec4<f32>(c, cov);
}

// Matte warm-white vinyl backing with diffused, mirrored artwork showing through the adhesive.
fn sticker_back(s_uv: vec2<f32>, step: f32, use_cutout: bool) -> vec4<f32> {
    let sdf = sticker_sdf(s_uv, step, use_cutout);
    let aa_s = clamp(step * 1.1, 0.0008, 0.03);
    let cov = smoothstep(-min(aa_s, 0.004), aa_s, sdf + kiss_extra());
    if (cov <= 0.002) {
        return vec4<f32>(0.0);
    }
    let art = sample_artwork(s_uv, step * 6.0);
    let inside = smoothstep(-aa_s, aa_s, sdf);
    let cream = vec3<f32>(0.974, 0.971, 0.956);
    let grain = (hash21(floor(s_uv * 380.0)) - 0.5) * 0.018;
    var c = mix(cream, art.rgb, select(0.45, 0.085, production_sticker()) * art.a * inside) + vec3<f32>(grain);
    let lip = 1.0 - smoothstep(0.0, select(0.009, 0.003, production_sticker()), sdf + kiss_extra());
    c = c * (1.0 - lip * 0.10);
    return vec4<f32>(c, cov);
}

// Top-layer (curled back) parameterization for a screen offset `d` past the fold line.
// Returns (arc length s from the fold, surface angle).
fn curl_top_param(d: f32, rad: f32) -> vec2<f32> {
    let tail_d = rad * sin(PEEL_PHI);
    if (d <= tail_d) {
        let s = rad * PEEL_PHI + (d - tail_d) / cos(PEEL_PHI);
        return vec2<f32>(s, PEEL_PHI);
    }
    let a = PI - asin(clamp(d / rad, -1.0, 1.0));
    return vec2<f32>(rad * a, a);
}

// Isotropic, top-down stage coordinates. Keep the light fixed as each object rotates.
fn studio_wall(p: vec2<f32>, dark: bool) -> vec3<f32> {
    let d = p + vec2<f32>(0.13, 0.15);
    let spot = exp(-2.2 * dot(d, d));
    let edge = select(vec3<f32>(216, 216, 210), vec3<f32>(16, 18, 22), dark);
    let center = select(vec3<f32>(230, 230, 225), vec3<f32>(46, 49, 56), dark);
    return mix(edge, center, spot) / 255.0;
}

fn coverage(d: f32, aa: f32) -> f32 {
    return 1.0 - smoothstep(-aa, aa, d);
}

fn wall_shadow(d: f32, blur: f32, dark: bool) -> f32 {
    let penumbra = 0.60 * coverage(d, blur) + 0.25 * coverage(d, blur * 2.8);
    let core = 0.15 * coverage(d + blur * 0.32, blur * 0.42);
    return u.toggles.x * select(0.27, 0.60, dark) * (penumbra + core);
}

fn paper_grain(p: vec2<f32>) -> f32 {
    return (hash21(floor(p * 930.0)) - 0.5) * 0.013
        + (hash21(floor(p * vec2<f32>(115.0, 780.0))) - 0.5) * 0.006;
}

const CARD_HALF = vec2<f32>(0.325, 0.408);
const CARD_ROT = -0.034;

fn card_fit(aspect: f32) -> f32 {
    return min(1.0, aspect * 1.26);
}

fn card_point(p: vec2<f32>) -> vec2<f32> {
    let q = rot2(p, CARD_ROT);
    return q / (1.0 + q.x * 0.055 - q.y * 0.048);
}

// Small vector series number and a stamped, interlocking double-ring maker's mark.
fn collector_marks(p: vec2<f32>, aa: f32, paper: vec3<f32>) -> vec3<f32> {
    let ink = vec3<f32>(0.245, 0.25, 0.26);
    if (p.y < -0.31) {
        let q = p + vec2<f32>(0.239, 0.356);
        let pill = sd_rounded_box(q, vec2<f32>(0.058, 0.026), 0.026);
        let zeros = abs(sd_rounded_box(vec2<f32>(abs(q.x + 0.012) - 0.0125, q.y), vec2<f32>(0.0077, 0.012), 0.0076)) - 0.0028;
        let stem = sd_rounded_box(q - vec2<f32>(0.026, 0.0), vec2<f32>(0.003, 0.0145), 0.0007);
        let flag = sd_rounded_box(rot2(q - vec2<f32>(0.022, -0.010), 0.54), vec2<f32>(0.0054, 0.0025), 0.0006);
        let stock = mix(paper, vec3<f32>(1.0), coverage(pill, aa));
        let outline = mix(stock, ink, 0.28 * coverage(abs(pill) - 0.0009, aa));
        return mix(outline, ink, coverage(min(zeros, min(stem, flag)), aa));
    }
    if (p.y > 0.31) {
        let q = p - vec2<f32>(0.255, 0.356);
        let loops = abs(length(vec2<f32>(abs(q.x) - 0.011, q.y + 0.005)) - 0.014) - 0.003;
        let rule = sd_rounded_box(q - vec2<f32>(0.0, 0.021), vec2<f32>(0.036, 0.0015), 0.001);
        return mix(paper, ink, coverage(min(loops, rule), aa) * 0.88);
    }
    return paper;
}

// Same matte card, die impression, and attached vinyl for both Open and Peel.
fn collector_card(cp: vec2<f32>, px: f32, dark: bool, wall: vec3<f32>, attached: bool) -> vec3<f32> {
    let shadow = sd_rounded_box(cp - vec2<f32>(0.057, 0.045), CARD_HALF, 0.005);
    var col = wall * (1.0 - wall_shadow(shadow, 0.017, dark));
    let d = sd_rounded_box(cp, CARD_HALF, 0.003);
    // Expose the cut stock only along the two edges facing away from the key.
    if (d > -px) {
        let back = sd_rounded_box(cp - vec2<f32>(0.0038, 0.0048), CARD_HALF, 0.003);
        let stock = vec3<f32>(0.77, 0.76, 0.74) * select(1.0, 0.63, dark);
        col = mix(col, stock, coverage(back, px));
        if (d > px) {
            return col;
        }
    }
    let bevel = coverage(-d - 0.0013, px);
    let lit = dot(cp, vec2<f32>(-0.09, -0.16)) * select(1.0, 1.6, dark);
    let fiber = paper_grain(cp) + 0.37 * lit + bevel * (lit - 0.032);
    var paper = collector_marks(cp, px, vec3<f32>(0.969, 0.969, 0.961) + fiber);
    let sa = max(u.viewport_sheet.z, 0.05);
    let hs = 0.56 / max(1.0, sa);
    let st = px / hs;
    let uv = su_to_uv(cp / hs, sa);
    let die = u.toggles.z > 0.5;
    let cut = sticker_sdf(uv, st, die) + kiss_extra();
    // The mask saturates at -0.03, leaving only 0.006 outside the kiss edge.
    let w = min(0.004, st);
    paper += 0.027 * coverage(abs(cut - 0.004) - 0.002, w);
    paper -= 0.125 * coverage(abs(cut) - 0.0016, w);
    paper -= 0.012 * smoothstep(0.0, 0.01, cut);
    if (dark) {
        let rim = coverage(min(cp.x + CARD_HALF.x, cp.y + CARD_HALF.y) - px, px * 0.65);
        paper = paper * 0.72 + vec3<f32>(0.10, 0.14, 0.18) * rim;
    }
    if (attached && cut > -0.006) {
        let f = sticker_front(uv, st, -0.2, die);
        paper = mix(paper, f.rgb, f.a);
    }
    return mix(col, paper, coverage(d, px));
}

fn render_peel_stage(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let p = (uv - 0.5) * vec2<f32>(aspect, 1.0);
    let amount = clamp(u.motion_a.z, 0.0, 1.0);
    let lift = smoothstep(0.63, 1.0, amount);
    let fit = card_fit(aspect);
    // Recompose both objects in portrait so the loose sticker stays in view.
    let scale = fit * (1.0 - mix(0.32, 0.07, smoothstep(0.72, 1.25, aspect)) * lift);
    let offset = vec2<f32>(0.115, 0.025) * fit * lift;
    let cp = card_point((p - offset) / scale);
    let px = 1.0 / (u.viewport_sheet.y * scale);
    let col = collector_card(cp, px, is_dark, studio_wall(p, is_dark), amount == 0.0);
    if (amount == 0.0) {
        return col;
    }
    let key = motion_key_light();
    let fill = motion_fill_light();
    let angle = u.motion_b.x;
    let side = u.motion_b.y;
    let use_cutout = u.toggles.z > 0.5;
    let sa = max(u.viewport_sheet.z, 0.05);
    let hs = 0.56 / max(1.0, sa);
    let s_step = px / hs;
    let glide = smoothstep(0.63, 0.96, amount);
    let fo = vec2<f32>(-0.449 * glide, -0.09 * lift - 0.036 * sin(PI * lift));
    let sc = 1.0 + 0.076 * lift;
    let ft = 0.135 * lift;
    let sheet = rot2(cp - fo, ft) / (hs * sc);
    if (abs(sheet.x) > sa * 0.53 + 0.40 || abs(sheet.y) > 0.95) {
        return col;
    }
    var cc = col;
    if (lift > 0.0 && u.toggles.x > 0.5) {
        // The same occluder is further from the wall than from the liner.
        let wall = smoothstep(-px, px, sd_rounded_box(cp, CARD_HALF, 0.003));
        let shift = vec2<f32>(0.041, 0.052) * lift + vec2<f32>(0.057, 0.045) * wall;
        let ssu = sheet - rot2(shift, ft) / (hs * sc);
        let soft = (0.003 + 0.015 * lift + 0.012 * wall) / hs;
        let occ = flat_shadow_cov(ssu, soft, sa, s_step, use_cutout);
        cc *= 1.0 - occ * 0.23 * smoothstep(0.0, 0.36, lift);
    }
    let s_uv = su_to_uv(sheet, sa);
    let dir = normalize(vec2<f32>(cos(angle) * side, sin(angle)));
    let ext = abs(dir.x) * sa * 0.5 + abs(dir.y) * 0.5 + kiss_extra() + 0.01;
    // Roll the tangent flap flat while the whole sheet lifts. No crossfade / double image.
    let pe = min(amount / 0.63, 1.0) * (1.0 - smoothstep(0.63, 0.81, amount));
    // A tapered roll shares its local radius with both surfaces and the projected shadow.
    let axial = dot(sheet, vec2<f32>(-dir.y, dir.x));
    let base_rad = mix(0.032, 0.054, pe);
    let rad = curl_radius(base_rad, axial);
    let fold = mix(ext + 0.004, -0.15 * ext, pe);
    let d = dot(sheet, dir) - fold;
    if (d < 0.0) {
        let f = sticker_front(s_uv, s_step / sc, (amount - 0.5) * 0.4, use_cutout);
        let stripe = dot(sheet, vec2<f32>(0.81, 0.59)) - mix(-0.75, 0.70, lift);
        let sheen = exp(-stripe * stripe * 96.0) * 0.085;
        // The free corner relaxes more slowly than the centre of the vinyl.
        let flex = smoothstep(0.08, 0.51, abs(dot(sheet, dir) + 0.18 * axial * axial));
        let warp = flex * (0.024 - 0.061 * flex + 0.045 * axial);
        cc = mix(cc, f.rgb * (1.0 + warp * lift) + sheen * lift, f.a);
    }
    if (pe == 0.0) {
        return cc;
    }
    if (d > -1.2 && d < rad + 0.45) {
        let occ = curl_cast_shadow(sheet, dir, fold, base_rad, sa, s_step, use_cutout);
        cc *= 1.0 - occ * select(0.24, 0.31, is_dark);
    }

    // Anti-aliased cylinder silhouette at the crest (d == rad)
    let sil = 1.0 - smoothstep(rad - 1.4 * s_step, rad, d);
    // Front-facing lower half of the curl cylinder (printed side still visible)
    if (d >= 0.0 && d <= rad) {
        let ang = asin(clamp(d / rad, 0.0, 1.0));
        let src = sheet + dir * (rad * ang - d);
        let comp = max(cos(ang), 0.2);
        let f = sticker_front(su_to_uv(src, sa), s_step / comp, (amount - 0.5) * 0.4, use_cutout);
        if (f.a > 0.002) {
            let n3 = vec3<f32>(-sin(ang) * dir, cos(ang));
            let wrap = dot(n3, key) * 0.5 + 0.5;
            var c = f.rgb * (0.66 + 0.40 * wrap);
            c = c * (1.0 - smoothstep(0.85, 1.55, ang) * 0.30);
            c = c + vec3<f32>(pow(max(dot(n3, normalize(key + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 36.0) * 0.30);
            cc = mix(cc, c, f.a * sil);
        }
    }

    // Curled-back reverse flap: upper cylinder + lifted tangent tail (vinyl backing up)
    if (d <= rad) {
        let t = curl_top_param(d, rad);
        let src = sheet + dir * (t.x - d);
        let comp = select(max(abs(cos(t.y)), 0.2), abs(cos(PEEL_PHI)), t.y >= PEEL_PHI - 1e-4);
        let b = sticker_back(su_to_uv(src, sa), s_step / comp, use_cutout);
        if (b.a > 0.002) {
            let n3 = vec3<f32>(sin(t.y) * dir, -cos(t.y));
            let wrap = max(dot(n3, key) * 0.5 + 0.5, dot(n3, fill) * 0.5 + 0.5);
            var c = b.rgb * (0.91 + 0.10 * wrap);
            // Darken toward the curl crease, lighten toward the free lifted edge
            c = c * mix(0.92, 1.03, smoothstep(rad * PI * 0.5, rad * PEEL_PHI + 0.35, t.x));
            // Broad, low-contrast reflection on the matte adhesive.
            let crest = 0.10 * coverage(abs(t.y - 2.0) - 0.076, 0.22);
            let h_fill = pow(max(dot(n3, normalize(fill + vec3<f32>(0.0, 0.0, 1.0))), 0.0), 28.0) * 0.045;
            c = c + vec3<f32>(crest + h_fill);
            // Underside pocket AO where the flap rolls over (near the vertical part of the arc)
            c = c * (1.0 - coverage(t.y - 1.85, 0.17) * 0.25);
            // Crisp free-edge definition of the lifted vinyl
            let edge_sdf = sticker_sdf(su_to_uv(src, sa), s_step / comp, use_cutout) + kiss_extra();
            c = c * (1.0 - (1.0 - smoothstep(0.0, select(0.010, 0.003, production_sticker()), edge_sdf)) * 0.14);
            cc = mix(cc, c, b.a * sil);
        }
    }
    // A narrow occlusion line on the liner immediately beneath the raised crest.
    if (d > rad - s_step && d < rad + 0.13) {
        let crease_uv = su_to_uv(sheet + dir * (rad * PI * 0.5 - d), sa);
        let crease = smoothstep(-0.004, 0.018, sticker_sdf(crease_uv, s_step, use_cutout) + kiss_extra())
            * smoothstep(rad - s_step, rad + s_step, d);
        let occlusion = crease * 0.20 * exp(-abs(d - rad) / 0.028);
        cc *= 1.0 - vec3<f32>(0.90, 0.96, 1.0) * occlusion;
    }
    return cc;
}

// ---------------------------------------------------------------- Crystal heart shaker ---

fn dot2v(v: vec2<f32>) -> f32 {
    return dot(v, v);
}

// Inigo Quilez's exact heart SDF (tip at (0, 0), lobes toward +y).
fn sd_heart_iq(hp: vec2<f32>) -> f32 {
    let px = abs(hp.x);
    let py = hp.y;
    if (py + px > 1.0) {
        return length(vec2<f32>(px - 0.25, py - 0.75)) - sqrt(2.0) / 4.0;
    }
    let m = 0.5 * max(px + py, 0.0);
    let d = sqrt(min(dot2v(vec2<f32>(px, py - 1.0)), dot2v(vec2<f32>(px - m, py - m))));
    return select(-d, d, px - py > 0.0);
}

// Outer shell edge of the crystal heart (heart frame, Y-down, `<= 0` inside).
fn heart_shell_sdf(q: vec2<f32>) -> f32 {
    let hp = vec2<f32>(abs(q.x) / HEART_S, (-q.y + HEART_Y_OFFSET * HEART_S) / HEART_S);
    return sd_heart_iq(hp) * HEART_S;
}

// Inner chamber wall (`< 0` strictly inside) — identical to `heart_chamber_sdf` in core.
fn heart_chamber_sdf(q: vec2<f32>) -> f32 {
    return heart_shell_sdf(q) + HEART_WALL_INSET * HEART_S;
}

fn heart_shell_grad(q: vec2<f32>) -> vec2<f32> {
    let e = 0.0015;
    let gx = heart_shell_sdf(q + vec2<f32>(e, 0.0)) - heart_shell_sdf(q - vec2<f32>(e, 0.0));
    let gy = heart_shell_sdf(q + vec2<f32>(0.0, e)) - heart_shell_sdf(q - vec2<f32>(0.0, e));
    let g = vec2<f32>(gx, gy);
    let l = length(g);
    return select(vec2<f32>(0.0, 1.0), g / l, l > 1e-7);
}

// Inigo Quilez's 5-point star SDF.
fn sd_star5(p_in: vec2<f32>, r: f32, rf: f32) -> f32 {
    let k1 = vec2<f32>(0.809016994, -0.587785252);
    let k2 = vec2<f32>(-k1.x, k1.y);
    var p = vec2<f32>(abs(p_in.x), p_in.y);
    p = p - 2.0 * max(dot(k1, p), 0.0) * k1;
    p = p - 2.0 * max(dot(k2, p), 0.0) * k2;
    p = vec2<f32>(abs(p.x), p.y - r);
    let ba = rf * vec2<f32>(-k1.y, k1.x) - vec2<f32>(0.0, 1.0);
    let h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
    let s = p.y * ba.x - p.x * ba.y;
    return length(p - ba * h) * select(-1.0, 1.0, s > 0.0);
}

fn mini_heart_sdf(bl: vec2<f32>, hs: f32) -> f32 {
    return sd_heart_iq(vec2<f32>(abs(bl.x) / hs, -bl.y / hs + 0.55)) * hs;
}

fn bead_palette(id: f32) -> vec3<f32> {
    if (id < 0.5) {
        return vec3<f32>(0.16, 0.38, 0.90);
    } else if (id < 1.5) {
        return vec3<f32>(1.0, 0.49, 0.35);
    } else if (id < 2.5) {
        return vec3<f32>(1.0, 0.60, 0.73);
    } else if (id < 3.5) {
        return vec3<f32>(0.40, 0.84, 0.67);
    } else if (id < 4.5) {
        return vec3<f32>(1.0, 0.82, 0.32);
    }
    return vec3<f32>(0.99, 0.965, 0.905);
}

fn bead_lit(base: vec3<f32>, n: vec3<f32>, gloss: f32, sp: f32) -> vec3<f32> {
    let ndl = dot(n, MOTION_KEY);
    let wrap = clamp(ndl * 0.5 + 0.5, 0.0, 1.0);
    var c = base * (0.235 + 0.61 * wrap + 0.24 * max(ndl, 0.0));
    c = c + base * base * 0.18 * clamp(n.y, 0.0, 1.0);
    let nh1 = max(dot(n, MOTION_H1), 0.0);
    let s1 = pow(nh1, sp) * gloss * 0.45;
    let s_dot = pow(nh1, sp * 7.0) * gloss * 0.95;
    let s2 = pow(max(dot(n, MOTION_H2), 0.0), sp * 0.6) * gloss * 0.20;
    let strip = coverage(abs(n.x + 0.41) - 0.052, 0.057) * smoothstep(0.64, 0.91, n.z);
    return c + vec3<f32>(s1 + s_dot + s2 + 0.19 * gloss * strip);
}

// Analytic 3D bead in its local frame. Returns lit rgb + coverage.
fn shade_bead(bl: vec2<f32>, r: f32, kind: f32, base: vec3<f32>, ang: f32, aa_h: f32, impact: f32) -> vec4<f32> {
    var d = 1e3;
    var n = vec3<f32>(0.0, 0.0, 1.0);
    var c = base;
    var gloss = 1.0;
    var sp = 60.0;
    var alpha = 1.0;
    var post = 0.0;
    if (kind < 0.5) {
        // Two-tone glossy capsule along local x
        let w = 0.52 * r;
        let seg = r - w;
        let cx = clamp(bl.x, -seg, seg);
        let v = vec2<f32>(bl.x - cx, bl.y) / w;
        d = (length(v) - 1.0) * w;
        if (d > aa_h) {
            return vec4<f32>(0.0);
        }
        n = vec3<f32>(v, sqrt(1.0 - min(dot(v, v), 1.0)));
        let white = vec3<f32>(0.985, 0.978, 0.96);
        c = mix(base, white, smoothstep(-aa_h * 0.7, aa_h * 0.7, bl.x));
        post = 1.0 - smoothstep(0.0, max(aa_h * 1.2, 0.07 * w), abs(bl.x));
        sp = 80.0;
        gloss = 1.1;
    } else if (kind < 1.5) {
        // Scored round tablet: flat face, rounded bevel, recessed score groove
        let rr_t = 0.88 * r;
        let l = length(bl);
        d = l - rr_t;
        if (d > aa_h) {
            return vec4<f32>(0.0);
        }
        let rr = l / rr_t;
        let dv = bl / max(l, 1e-6);
        let bev = smoothstep(0.62, 1.0, rr);
        var nxy = dv * (bev * bev * 1.6 + rr * 0.10);
        let gy = bl.y / rr_t;
        let gw = 0.5 * aa_h / rr_t;
        let gin = (1.0 - smoothstep(0.045 - gw * 0.5, 0.09 + gw, abs(gy))) * (1.0 - smoothstep(0.70, 0.86, rr));
        nxy.y = nxy.y - select(-1.0, 1.0, gy > 0.0) * gin * 0.95;
        n = normalize(vec3<f32>(nxy, 1.0));
        c = base * (1.0 - gin * 0.14);
        gloss = 0.40;
        sp = 20.0;
    } else if (kind < 2.5) {
        // Glossy iridescent pearl
        let rp = 0.85 * r;
        let v = bl / rp;
        d = (length(v) - 1.0) * rp;
        if (d > aa_h) {
            return vec4<f32>(0.0);
        }
        n = vec3<f32>(v, sqrt(1.0 - min(dot(v, v), 1.0)));
        c = mix(base, vec3<f32>(1.0), 0.25);
        gloss = 1.2;
        sp = 90.0;
        post = 2.0;
    } else if (kind < 3.5) {
        // Faceted 5-point mini star (pyramidal facets from the straight-skeleton SDF)
        let rs = 0.95 * r;
        d = sd_star5(bl, rs * 0.92, 0.50) - rs * 0.07;
        if (d > aa_h) {
            return vec4<f32>(0.0);
        }
        let e = rs * 0.03;
        let gx = sd_star5(bl + vec2<f32>(e, 0.0), rs * 0.92, 0.50) - sd_star5(bl - vec2<f32>(e, 0.0), rs * 0.92, 0.50);
        let gy = sd_star5(bl + vec2<f32>(0.0, e), rs * 0.92, 0.50) - sd_star5(bl - vec2<f32>(0.0, e), rs * 0.92, 0.50);
        n = normalize(vec3<f32>(vec2<f32>(gx, gy) / (2.0 * e) * 0.80, 1.0));
        c = mix(base, vec3<f32>(1.0, 0.97, 0.86), 0.12);
        gloss = 1.0;
        sp = 44.0;
    } else {
        // Plump translucent mini heart
        let hs = 1.62 * r;
        d = mini_heart_sdf(bl, hs);
        if (d > aa_h) {
            return vec4<f32>(0.0);
        }
        let e = hs * 0.02;
        let gx = mini_heart_sdf(bl + vec2<f32>(e, 0.0), hs) - mini_heart_sdf(bl - vec2<f32>(e, 0.0), hs);
        let gy = mini_heart_sdf(bl + vec2<f32>(0.0, e), hs) - mini_heart_sdf(bl - vec2<f32>(0.0, e), hs);
        let g = vec2<f32>(gx, gy) / max(length(vec2<f32>(gx, gy)), 1e-6);
        let e1 = clamp(1.0 + d / (0.32 * hs), 0.0, 1.0);
        n = normalize(vec3<f32>(g * e1 * 1.15, sqrt(max(1.0 - e1 * e1, 0.0)) + 0.10));
        alpha = 0.90;
        gloss = 1.15;
        sp = 70.0;
        post = 4.0 + (1.0 - e1);
    }
    let cov = 1.0 - smoothstep(-aa_h, aa_h, d);
    if (cov <= 0.002) {
        return vec4<f32>(0.0);
    }
    let ns = vec3<f32>(rot2(n.xy, ang), n.z);
    var lit = bead_lit(c, ns, gloss * (1.0 + impact * 0.5), sp);
    if (kind < 0.5) {
        lit = lit * (1.0 - post * 0.30);
    } else if (kind > 1.5 && kind < 2.5) {
        let iri = rainbow(ns.x * 0.55 + ns.y * 0.75 + 0.35);
        lit = lit + iri * 0.16 * (1.0 - ns.z * 0.6);
    } else if (kind > 3.5) {
        let deep = post - 4.0;
        lit = lit + base * 0.30 * deep;
        lit = lit + base * 0.22 * smoothstep(0.0, 0.6, ns.y) * (1.0 - deep);
    }
    let rim = smoothstep(-2.4 * aa_h - 0.05 * r, 0.0, d);
    lit = mix(lit, lit * 0.62, rim * 0.55);
    return vec4<f32>(lit, cov * alpha);
}

fn render_shaker(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let p_id = u.poster_params.y;
    let amount = u.motion_a.z;
    let impact = clamp(u.motion_b.w, 0.0, 1.0);
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let vh = max(u.viewport_sheet.y, 1.0);
    let zoom = min(HEART_VIEW_ZOOM, vp_aspect * 2.45);
    let p = (uv - vec2<f32>(0.5)) * vec2<f32>(vp_aspect, 1.0);
    let heart_screen = vec2<f32>(0.0, -0.035);
    let pv = (p - heart_screen) / zoom;
    let px_h = 1.0 / (vh * zoom);
    let aa_h = px_h * 1.1;
    let tilt = amount * 0.52;

    var deep = vec3<f32>(1.0, 0.42, 0.39);
    var light = vec3<f32>(1.0, 0.83, 0.816);
    if (p_id >= 0.5 && p_id < 1.5) {
        deep = vec3<f32>(0.28, 0.70, 0.88);
        light = vec3<f32>(0.82, 0.95, 1.0);
    } else if (p_id >= 1.5) {
        deep = vec3<f32>(0.92, 0.60, 0.20);
        light = vec3<f32>(1.0, 0.91, 0.74);
    }

    var col = studio_wall(p, is_dark);

    // ---------------- Crystal heart (heart frame, rotated by the tilt) ----------------
    let q = rot2(pv, -tilt) + vec2<f32>(0.0, HEART_CENTER_Y);
    let shell = heart_shell_sdf(q);
    if (shell > HEART_BEZEL + 0.06) {
        return col;
    }
    // Project a second copy of the tilted silhouette onto the wall. Evaluate
    // only on the visible side of the bezel and within the existing SDF bound.
    if (shell > HEART_BEZEL - aa_h && u.toggles.x > 0.5) {
        let sh = heart_shell_sdf(q - rot2(vec2<f32>(0.029, 0.025), -tilt));
        col *= 1.0 - wall_shadow(sh - 0.009, 0.012, is_dark);
        col += light * 0.046 * exp(-abs(sh - 0.012) * 190.0);
    }
    // Project the back edge of the 5 mm wall toward the low side of the tilt.
    let side_shift = vec2<f32>(0.004 * sin(tilt), 0.006);
    if (shell > HEART_BEZEL + 0.008 + aa_h) {
        return col;
    }
    if (shell > HEART_BEZEL - aa_h) {
        let rear = heart_shell_sdf(q - side_shift) - HEART_BEZEL;
        let side = col * (0.42 + deep * 0.38) + light * (0.09 + 0.14 * coverage(abs(rear) - px_h, aa_h));
        col = mix(col, side, coverage(rear, aa_h));
        if (shell > HEART_BEZEL + aa_h) {
            return col;
        }
    }
    let bg = col;
    let wall_w = HEART_WALL_INSET * HEART_S;
    let chamber = shell + wall_w;
    let e_d = clamp(-shell / 0.085, 0.0, 1.0);
    var bead_q = q;
    var g_s = vec2<f32>(0.0);
    if (shell > -0.09) {
        let grad = heart_shell_grad(q);
        g_s = rot2(grad, tilt);
        // The SDF normal flips at the V's medial axis. Blend the two sides
        // there so a capsule crossing the tip keeps a continuous silhouette.
        let across = smoothstep(0.0, 0.038, abs(q.x));
        let optical_grad = vec2<f32>(grad.x * across, grad.y * mix(0.70, 1.0, across));
        bead_q += optical_grad * 0.012 * (1.0 - e_d);
    }
    let screen_y = rot2(q - vec2<f32>(0.0, HEART_CENTER_Y), tilt).y;

    // Chamber contents: mounted artwork, bead shadows, beads
    var inner = light;
    if (chamber < aa_h * 3.0) {
        let sa = max(u.viewport_sheet.z, 0.05);
        let art_h = max(0.30, 0.33 / sa);
        let art_w = art_h * sa;
        let qa = q + vec2<f32>(sin(tilt) * 0.006, 0.0);
        let s_uv = vec2<f32>(qa.x / art_w + 0.5, (qa.y - HEART_CENTER_Y) / art_h + 0.5);
        let s_step = px_h / art_h;
        let dots = 1.0 - smoothstep(0.16, 0.24, length(fract(qa * 60.0) - vec2<f32>(0.5)));
        let backing = mix(mix(light, vec3<f32>(1.0), 0.35), light, dots * 0.5);
        let art = sample_artwork(s_uv, s_step);
        inner = over_rgba(art, vec4<f32>(backing, 1.0)).rgb;
        inner = mix(inner, inner * light, 0.14);
        if (is_dark) {
            inner = inner * 0.92;
        }
        // Inner rim thickness AO (colored) + caustic bounce light pooling at the bottom
        let ao = smoothstep(-0.021, 0.0, chamber);
        inner = inner * mix(vec3<f32>(1.0), deep * 0.55 + vec3<f32>(0.28), ao * 0.86);
        let bottom_w = smoothstep(-0.10, 0.12, screen_y);
        inner = inner + light * exp(-sq((chamber + 0.0068) / 0.0032)) * (0.10 + 0.40 * bottom_w);

        // Soft colored bead drop shadows on the artwork
        let sh_off = rot2(vec2<f32>(0.0045, 0.0085), -tilt);
        for (var i = 0; i < 14; i = i + 1) {
            let b = u.shaker_beads[i];
            if (b.w <= 0.0) {
                continue;
            }
            let r = fract(b.w);
            let dv = bead_q - b.xy - sh_off;
            let max_r = r * 1.48;
            let d2 = dot(dv, dv);
            if (d2 >= max_r * max_r) {
                continue;
            }
            var dd = sqrt(d2) - r * 0.82;
            if (floor(b.w) % 10.0 == 0.0) {
                let local = rot2(dv, -b.z);
                dd = length(local - vec2<f32>(clamp(local.x, -0.48 * r, 0.48 * r), 0.0)) - 0.52 * r;
            }
            let bsh = 1.0 - smoothstep(-r * 0.45, r * 0.65, dd);
            if (bsh > 0.001) {
                let bc = bead_palette(floor(b.w / 10.0));
                inner = inner * mix(vec3<f32>(1.0), bc * 0.41 + vec3<f32>(0.23), bsh * 0.66);
            }
        }

        // 14 analytic 3D beads
        let chamber_cov = 1.0 - smoothstep(-aa_h, aa_h, chamber);
        for (var i = 0; i < 14; i = i + 1) {
            let b = u.shaker_beads[i];
            if (b.w <= 0.0) {
                continue;
            }
            let r = fract(b.w);
            let dv = bead_q - b.xy;
            let max_r = r * 1.3 + aa_h * 2.0;
            if (dot(dv, dv) > max_r * max_r) {
                continue;
            }
            let cid = floor(b.w / 10.0);
            let kind = floor(b.w - cid * 10.0);
            let bl = rot2(dv, -b.z);
            let hit = shade_bead(bl, r, kind, bead_palette(cid), b.z + tilt, aa_h, impact);
            let contact = 1.0 - smoothstep(0.24, 1.0, length(dv - 0.28 * sh_off) / r);
            let through_glass = mix(hit.rgb, light, 0.25 * (1.0 - e_d));
            inner = mix(inner * (1.0 - contact * 0.28), through_glass, hit.a * chamber_cov);
        }

        // Front curved glass dome over the chamber
        let slope = pow(max(1.0 - e_d, 1e-6), 2.2) * 2.4 + 0.05 * (1.0 - smoothstep(0.080, 0.090, -shell));
        let n_d = normalize(vec3<f32>(g_s * slope, 1.0));
        let fres = fresnel_schlick(n_d.z);
        inner = mix(inner, mix(vec3<f32>(1.0), light, 0.35), clamp(fres * 1.65, 0.0, 0.75));
        // Soft rectangular reflection, occluded by the flag on the fill side.
        let window = abs(n_d.xy - MOTION_H1.xy) - vec2<f32>(0.14, 0.055);
        let box = coverage(max(window.x, window.y), 0.043);
        let key_weight = 1.0 - 0.75 * smoothstep(-0.10, 0.05, pv.x);
        inner += vec3<f32>(box * key_weight * 0.42 * smoothstep(0.020, 0.056, abs(q.x)));
    }

    var heart = inner;
    if (chamber > -aa_h) {
        let t = clamp(chamber / (wall_w + HEART_BEZEL), 0.0, 1.0);
        let nb = normalize(vec3<f32>(g_s * (-cos(PI * t)) * 1.2, max(sin(PI * t), 0.0) + 0.22));
        let reflection = fresnel_schlick(nb.z);
        let aa_t = aa_h / (wall_w + HEART_BEZEL);
        let rail = coverage(abs(t - 0.81) - 0.008, aa_t);
        let return_line = coverage(abs(t - 0.68) - 0.017, aa_t);
        let transmitted = studio_wall(p + g_s * 0.035 * (1.0 - nb.z), is_dark);
        let absorption = exp(-(1.0 - deep) * 0.9 / max(nb.z, 0.25));
        var gl = linear_to_srgb(srgb_to_linear(transmitted) * absorption);
        gl *= 1.0 - 0.10 * return_line;
        gl += light * (0.37 * reflection + 0.10 * rail);
        if (is_dark) {
            gl += deep * (0.055 + 0.20 * (1.0 - nb.z));
        }
        gl += vec3<f32>(pow(max(dot(nb, MOTION_H1), 0.0), 87.0) * 0.83);
        gl += vec3<f32>(pow(max(dot(nb, MOTION_H2), 0.0), 46.0) * 0.26);
        heart = mix(inner, gl, smoothstep(-aa_h, aa_h, chamber));
    }

    // Crisp sweeping diagonal studio softbox ribbon across the whole glass (screen-fixed light)
    let bdir = normalize(vec2<f32>(0.78, 0.62));
    let n_off = g_s * (1.0 - e_d);
    let bc = dot(pv + n_off * 0.018, bdir);
    let b0 = -0.088;
    let along = dot(pv, vec2<f32>(-bdir.y, bdir.x));
    let rib_fade = exp(-sq(along / 0.11));
    let rib = (1.0 - smoothstep(0.008, 0.013, abs(bc - b0))) * 0.20 + (1.0 - smoothstep(0.0022, 0.0042, abs(bc - b0 + 0.026))) * 0.22;
    heart = heart + vec3<f32>(rib * rib_fade * (1.0 + impact * 0.6));

    let cov = 1.0 - smoothstep(-aa_h, aa_h, shell - HEART_BEZEL);
    return mix(bg, heart, cov);
}

// ---------------------------------------------------------------- Glassine blind bag ---
const BAG_HALF = vec2<f32>(0.328, 0.414);
const RIP_Y = -0.343;

fn tear_noise(x: f32) -> f32 {
    let k = floor(x);
    let a = hash21(vec2<f32>(k, 7.0));
    let b = hash21(vec2<f32>(k + 1.0, 7.0));
    return 2.0 * mix(a, b, smoothstep(0.0, 1.0, fract(x))) - 1.0;
}

fn ripped_edge(x: f32) -> f32 {
    let fiber = hash21(vec2<f32>(floor(x * 540.0), 4.0));
    let wander = 0.004 * tear_noise(x * 35.0) + 0.0015 * tear_noise(x * 110.0);
    return RIP_Y + wander + (fiber - 0.5) * 0.002 - 0.003 * smoothstep(0.94, 1.0, fiber);
}

// Embossed orthogonal welds fade out before the grid crosses Nyquist.
fn seal_texture(p: vec2<f32>, px: f32) -> f32 {
    let weave = cos(p * (TAU / 0.007));
    return (weave.x + weave.y + weave.x * weave.y) * 0.014 * coverage(px - 0.003, 0.0015);
}

fn reverse_print(q: vec2<f32>, px: f32) -> f32 {
    let form = abs(sd_rounded_box(q, vec2<f32>(0.311, 0.393), 0.005)) - 0.001;
    let line = abs(fract(q.y * 21.0 + 0.5) - 0.5) / 21.0 - 0.00085;
    let grid = min(line, abs(abs(q.x) - 0.289) - 0.0008);
    return coverage(min(form, max(grid, max(abs(q.x) - 0.311, abs(q.y) - 0.393))), px);
}

fn glassine(q: vec2<f32>, px: f32, under: vec3<f32>, dark: bool) -> vec3<f32> {
    let side = BAG_HALF - abs(q);
    let rim = min(side.x, side.y);
    let inset = min(side.x, 0.390 - abs(q.y - 0.024));
    let puff = smoothstep(0.034, 0.070, inset);
    let paper = vec3<f32>(0.975, 0.971, 0.950);
    let weld = 1.0 - smoothstep(0.033, 0.04, inset);
    let gray = dot(under, vec3<f32>(0.213, 0.715, 0.072));
    let frosted = mix(mix(under, vec3<f32>(gray), 0.40), paper, 0.10);
    let sealed = mix(paper, under, select(0.085, 0.22, dark));
    var c = mix(mix(paper, frosted, 0.08 + 0.27 * puff), sealed, weld);
    c += paper_grain(q) * 1.9 + seal_texture(q, px) * weld;
    c = mix(c, vec3<f32>(0.68, 0.245, 0.316), reverse_print(q, px) * (0.013 + 0.127 * weld));
    // The side and end bevels meet along a diagonal gusset at each corner.
    let facing = mix(-sign(q.y), -sign(q.x), smoothstep(-0.004, 0.004, 0.390 - abs(q.y - 0.024) - side.x));
    let bevel = exp(-abs(inset - 0.051) * 128.0);
    c += bevel * (0.21 * facing - 0.066) + coverage(rim - 0.0012, px) * 0.045;
    let diag = q.y + 0.57 * q.x + 0.009 * sin(q.x * 26.0 + q.y * 10.0);
    let folds = sin(diag * 41.0) * 0.010 + sin(diag * 88.0 + q.x * 11.0) * 0.005;
    let crease = diag - 0.124 + 0.024 * sin(q.y * 9.0);
    let spec = 0.045 * exp(-abs(crease) * 78.0) - 0.032 * exp(-abs(crease - 0.016) * 61.0);
    c += puff * (folds + spec + 0.036 * exp(-abs(diag + 0.24) * 22.0) - 0.048 * q.y);
    if (dark) {
        let lit = dot(q, vec2<f32>(-0.09, -0.16));
        c += 1.6 * lit + vec3<f32>(0.14, 0.19, 0.24) * coverage(min(q.x + BAG_HALF.x, q.y + BAG_HALF.y) - px, px * 0.65);
    }
    // Rose seal: a punched disk beside two clean typesetting rules.
    let mark = q - vec2<f32>(0.0, 0.018);
    let disk = length(mark + vec2<f32>(0.119, 0.0));
    let icon = max(disk - 0.026, 0.010 - disk);
    let top = sd_rounded_box(mark - vec2<f32>(0.036, -0.011), vec2<f32>(0.109, 0.009), 0.009);
    let bottom = sd_rounded_box(mark - vec2<f32>(0.005, 0.013), vec2<f32>(0.078, 0.005), 0.005);
    c = mix(c, vec3<f32>(0.827, 0.305, 0.435), coverage(min(icon, min(top, bottom)), px));
    return c * select(1.0, 0.72, dark);
}

fn render_open(uv: vec2<f32>, dark: bool) -> vec3<f32> {
    let aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let p = (uv - 0.5) * vec2<f32>(aspect, 1.0);
    let fit = card_fit(aspect);
    let px = 1.0 / (u.viewport_sheet.y * fit);
    let amount = clamp(u.motion_a.z, 0.0, 1.0);
    let tear = smoothstep(0.0, 0.48, amount);
    let slide = smoothstep(0.48, 1.0, amount);
    let reveal = smoothstep(0.69, 1.0, amount);
    let scale = mix(0.814, 1.0, reveal);
    let rise = 0.135 * sin(PI * slide);
    let cp = card_point((p / fit - vec2<f32>(0.0, 0.054 * (1.0 - slide) - rise)) / scale);
    let wall = studio_wall(p, dark);
    if (amount >= 1.0) {
        return collector_card(card_point(p / fit), px, dark, wall, true);
    }
    let q = card_point(p / fit) - vec2<f32>(0.0, 0.028 + 0.954 * slide);
    let cursor = mix(BAG_HALF.x + px, -BAG_HALF.x - 2.0 * px, tear);
    let torn = smoothstep(cursor - px, cursor + px, q.x);
    var edge = RIP_Y;
    if (tear > 0.0 && q.y < RIP_Y + 0.02 && abs(q.x) < BAG_HALF.x + px) {
        edge = ripped_edge(q.x);
    }
    let notch = 0.012 - (BAG_HALF.x - abs(q.x)) - abs(q.y - RIP_Y) * 1.40;
    let d = max(max(sd_rounded_box(q, BAG_HALF, 0.001), notch), min(q.x - cursor, edge - q.y));
    let opacity = 1.0 - smoothstep(0.77, 0.97, amount);
    let sp = q - vec2<f32>(0.064, 0.052);
    let shadow = max(sd_rounded_box(sp, BAG_HALF, 0.006), min(sp.x - cursor, RIP_Y - sp.y));
    let bag_shadow = opacity * wall_shadow(shadow, 0.020, dark);
    var col = collector_card(cp, px / scale, dark, wall, true);
    if (sd_rounded_box(cp, CARD_HALF, 0.003) > px) {
        col = min(col, wall * (1.0 - bag_shadow));
    }
    if (d < px) {
        var bag = glassine(q, px, col, dark);
        let lip = (q.y - edge) / px;
        bag += torn * (0.125 * coverage(lip - 1.35, 0.68) - 0.049 * coverage(abs(lip - 2.0) - 0.52, 0.62));
        col = mix(col, bag, coverage(d, px) * opacity);
    }
    // A stiff laminate rotates out of plane at the travelling tear. Keep its
    // root fixed to the packet until the last weld breaks.
    if (tear > 0.0 && amount < 0.56 && q.y < RIP_Y + 0.08) {
        let away = smoothstep(0.48, 0.56, amount);
        let x = q.x - cursor + away * 0.075;
        let end = 0.135 * (1.0 - exp(-4.8 * tear));
        let t = clamp(x, 0.0, end);
        let lift = 0.94 * (1.0 - exp(-t * 22.0));
        let arch = t * (0.88 - 1.52 * t) + 0.18 * away;
        let width = (BAG_HALF.y + RIP_Y) * cos(lift);
        let y = q.y - RIP_Y + arch;
        let strip = max(max(-x - px, x - end), max(-y - width, y - (edge - RIP_Y)));
        let offset = arch * vec2<f32>(0.28, 0.44);
        let sh = max(max(-x + offset.x, x - end - offset.x), abs(y + width * 0.5 - offset.y) - width * 0.48);
        col *= 1.0 - 0.18 * u.toggles.x * coverage(sh, px + 0.27 * arch) * smoothstep(0.0, 0.024, t);
        if (strip < px) {
            let local = vec2<f32>(cursor + t, RIP_Y + y / cos(lift));
            let ridge = 0.13 * exp(-abs(t - 0.014) * 105.0);
            let tone = 0.985 - 0.135 * sin(lift) + ridge;
            var band = vec3<f32>(0.990, 0.982, 0.965) * tone;
            band += seal_texture(local, px) + paper_grain(local) + 0.095 * coverage(-strip - px, px);
            band -= vec3<f32>(0.028, 0.134, 0.104) * reverse_print(local, px);
            col = mix(col, band * select(1.0, 0.72, dark), coverage(strip, px));
        }
    }
    return col;
}

// ---------------------------------------------------------------- Hanging hardware ---
// Reflect a white sweep, two strip lights and a dark flag in polished steel.
fn chrome(nxy: vec2<f32>, angle: f32) -> vec3<f32> {
    let n = vec3<f32>(rot2(nxy, angle), sqrt(max(0.0, 1.0 - dot(nxy, nxy))));
    let r = 2.0 * n.xy * n.z;
    let horizon = r.y + 0.19 * r.x;
    var c = mix(vec3<f32>(0.82, 0.86, 0.91), vec3<f32>(0.43, 0.415, 0.4), smoothstep(-0.46, 0.5, horizon));
    c *= 1.0 - 0.77 * coverage(abs(horizon - 0.06) - 0.17, 0.075);
    c *= 1.0 - 0.67 * coverage(abs(r.x - 0.47) - 0.11, 0.085);
    c += coverage(abs(r.x + r.y * 0.28 + 0.62) - 0.14, 0.088) * 0.72;
    c += 0.44 * coverage(abs(horizon + 0.68) - 0.135, 0.105);
    return mix(vec3<f32>(0.19, 0.18, 0.175), c, smoothstep(0.0, 0.52, n.z));
}

// Repetition in strand space keeps the cost independent of the bead count.
fn ball_chain(col: vec3<f32>, p: vec2<f32>, pitch: f32, angle: f32, px: f32) -> vec3<f32> {
    let bead = vec2<f32>(p.x, p.y - round(p.y / pitch) * pitch);
    let radius = pitch * 0.404;
    let d = length(bead) - radius;
    let wire = mix(col, vec3<f32>(0.33, 0.32, 0.31), coverage(abs(p.x) - pitch * 0.091, px));
    return mix(wire, chrome(bead / radius, angle), coverage(d, px));
}

fn swing_hardware(p: vec2<f32>, angle: f32, px: f32, bg: vec3<f32>) -> vec3<f32> {
    var c = bg;
    let ring = p * vec2<f32>(1.29, 1.0);
    let radial = length(ring);
    let clasp = p + vec2<f32>(0.0, 0.069);
    if (abs(p.x) < 0.042 && p.y < -0.092) {
        let pitch = 0.029;
        let phase = select(0.0, 0.5 * pitch, p.x > 0.0);
        let strand = vec2<f32>(abs(p.x) - 0.014, p.y + 0.105 + phase);
        c = ball_chain(c, strand, pitch, angle, px);
    }
    if (abs(p.x) < 0.04 && abs(clasp.y) < 0.042) {
        let d = sd_rounded_box(clasp, vec2<f32>(0.0185, 0.034), 0.009);
        let n = vec2<f32>(clasp.x / 0.0185, sign(clasp.y) * smoothstep(0.023, 0.035, abs(clasp.y)));
        let groove = coverage(abs(abs(clasp.y) - 0.023) - 0.0013, px);
        c = mix(c, chrome(n, angle) * (1.0 - groove * 0.65), coverage(d, px));
    }
    if (radial > 0.024 && radial < 0.056) {
        let overlap = radial - select(0.04, 0.032, p.x < 0.004 && p.y < 0.023 && radial < 0.036);
        let n = ring / radial * (overlap / 0.0058);
        let split = coverage(abs(overlap) - 0.0058, px);
        c = mix(c, chrome(n, angle), split);
    }
    return c;
}

fn swing_star(p: vec2<f32>, bob: vec2<f32>, px: f32, bg: vec3<f32>) -> vec3<f32> {
    let axis = normalize(bob);
    let chain = vec2<f32>(dot(p, vec2<f32>(axis.y, -axis.x)), dot(p, axis));
    let delta = p - bob;
    var col = bg;
    if (abs(chain.x) < 0.012 && chain.y > 0.012 && chain.y < length(bob)) {
        col = ball_chain(col, chain, 0.016, -axis.x, px);
    }
    let jump = chain - vec2<f32>(0.0, 0.006);
    let link = length(jump) - 0.0095;
    if (abs(link) < 0.0032 + px) {
        let normal = jump * (link / (0.0032 * max(0.0001, length(jump))));
        col = mix(col, chrome(normal, -axis.x), coverage(abs(link) - 0.0032, px));
    }
    if (dot(delta, delta) > 0.004) {
        return col;
    }
    let angle = -0.47 * axis.x + PI;
    let q = rot2(delta, -angle);
    let d = sd_star5(q, 0.045, 0.49) - 0.002;
    col *= 1.0 - 0.21 * coverage(d - 0.001, 0.009);
    if (d < px) {
        // Facet normals from the straight skeleton, with a steeper outer bevel.
        let e = vec2<f32>(0.0015, 0.0);
        let grad = vec2<f32>(
            sd_star5(q + e.xy, 0.045, 0.49) - sd_star5(q - e.xy, 0.045, 0.49),
            sd_star5(q + e.yx, 0.045, 0.49) - sd_star5(q - e.yx, 0.045, 0.49)
        ) / (2.0 * e.x);
        let n = rot2(grad, angle) * (0.41 + 0.45 * smoothstep(-0.006, 0.0, d));
        let light = dot(n, vec2<f32>(-0.6, -0.8));
        let gold = vec3<f32>(1.0, 0.755, 0.36) * (0.51 + light * 0.4 + 0.63 * chrome(n, 0.0));
        let spec = pow(max(0.0, dot(normalize(vec3<f32>(n, 1.0)), MOTION_H1)), 60.0);
        col = mix(col, gold + spec * (0.63 + 0.25 * u.extra.x), coverage(d, px));
    }
    return col;
}

fn render_swing(p: vec2<f32>, aspect: f32, dark: bool) -> vec3<f32> {
    let angle = -u.motion_a.z * 0.42;
    let scale = min(1.0, aspect * 0.98);
    let px = 1.0 / (u.viewport_sheet.y * scale);
    let pivot = vec2<f32>(0.0, -0.49);
    let local = rot2(p / scale - pivot, -angle);
    let sa = max(u.viewport_sheet.z, 0.05);
    let hs = 0.655 / max(1.0, sa);
    let die = u.toggles.z > 0.5;
    let center = vec2<f32>(0.0, 0.588);
    let art = (local - center) / hs;
    let st = px / hs;
    let uv = su_to_uv(art, sa);
    let punched = u.punch_params.w > 0.5 && die;
    let anchor = select(select(0.0, u.shape_params.z, die) + 0.023, u.punch_params.y, punched);
    let hole = center + vec2<f32>(0.0, (anchor - 0.5) * hs);
    let ring = hole - vec2<f32>(0.0, 0.040);
    let hinge = rot2(ring + vec2<f32>(0.0, 0.040), angle);
    let from_ring = p / scale - pivot - hinge;
    let bob = rot2(vec2<f32>(0.0, 0.126), -angle * 0.55 - u.motion_b.w * 0.62);
    var c = studio_wall(p, dark);
    if (u.toggles.x > 0.5) {
        let shift = vec2<f32>(0.068, 0.056);
        let sh = local - rot2(shift, -angle);
        let sd = sticker_sdf(su_to_uv((sh - center) / hs, sa), st, die);
        let chain = length(sh - vec2<f32>(0.0, min(sh.y, ring.y)));
        let charm = sd_star5(bob + shift - from_ring, 0.043, 0.52);
        let shadow = max(0.237 * smoothstep(-0.029, 0.029, sd), 0.165 * coverage(charm, 0.023));
        c *= 1.0 - max(shadow, 0.155 * coverage(chain - 0.023, 0.026));
    }
    let sdf = sticker_sdf(uv, st, die);
    let hole_d = length(local - hole) - select(0.012, u.punch_params.z * min(1.0, sa) * hs, punched);
    if (sdf > -0.026) {
        if (sdf < st) {
            let n = rot2(art, angle) / max(length(art), 0.001);
            let transmitted = studio_wall(p + n * 0.01, dark) * 0.92;
            let highlight = coverage(abs(sdf + 0.004) - 0.0017, st);
            let inner = coverage(abs(sdf + 0.022) - 0.0019, st);
            let rim = mix(transmitted * (1.0 - 0.27 * inner), vec3<f32>(1.0), highlight);
            c = mix(c, rim, smoothstep(-0.025 - st, -0.025 + st, sdf));
        }
        let prod = render_product_layer_with_cutout(uv, angle * 1.4, die, st);
        c = mix(c, prod.rgb, prod.a * smoothstep(-px, px, hole_d));
    }
    let eye = coverage(abs(hole_d) - 0.004, px);
    c = mix(c, vec3<f32>(0.65, 0.66, 0.67) + 0.32 * sign(local.y - hole.y), eye);
    // Thread the far side behind the top edge, leaving the near arc visible.
    if (abs(local.x) < 0.06 && (local.x > 0.0 || hole_d < 0.0 || sdf < -0.021)) {
        c = swing_hardware(local - ring, angle, px, c);
    }
    if (all(abs(from_ring - 0.5 * bob) < abs(0.5 * bob) + 0.066)) {
        c = swing_star(from_ring, bob, px, c);
    }
    return c;
}

// Open, Peel and Shaker are dispatched to their own fragment pipelines by the renderer.
fn render_motion(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let p = (uv - vec2<f32>(0.5)) * vec2<f32>(vp_aspect, 1.0);
    if (u.motion_a.y > 2.5) {
        return render_swing(p, vp_aspect, is_dark);
    }
    let p_id = u.poster_params.y;
    let amount = u.motion_a.z;
    let side = u.motion_b.y;
    let use_cutout = u.toggles.z > 0.5;
    let step = sheet_pixel_step(0.28);
    var col = studio_wall(p, is_dark);
    var ink = vec3<f32>(0.40, 0.34, 0.60);
    if (p_id >= 0.5 && p_id < 1.5) {
        ink = vec3<f32>(0.21, 0.31, 0.60);
    } else if (p_id >= 1.5) {
        ink = vec3<f32>(0.51, 0.33, 0.26);
    }

    // 2: Tear perforated ticket card along jagged vertical fiber edge
    let tear = clamp(amount, 0.0, 1.0);
    let split_x = mix(0.5, 0.64, step_f(0.0, side));
    let sep = tear * 0.085 * side;
    let jag = (sin(uv.y * 210.0) * 0.006 + sin(uv.y * 470.0) * 0.003);
    let s_left = viewport_to_sheet(uv + vec2<f32>(sep * 0.28, 0.0), 0.28);
    let s_right = viewport_to_sheet(uv - vec2<f32>(sep, tear * 0.045), 0.28);
    if (u.toggles.x > 0.5) {
        // Clip the projected silhouette at the perforation. Only the visible
        // half on either side of the gap needs a contour lookup.
        let shift = vec2<f32>(0.032 / max(u.viewport_sheet.z, 0.05), 0.042);
        let left = s_left - shift;
        let right = s_right - shift;
        let seam = split_x + jag;
        let gap = min(left.x - seam, seam - right.x) - 0.024 * (1.0 - smoothstep(0.0, 0.15, tear));
        let cast_uv = select(right, left, left.x - seam < seam - right.x);
        let outline = -sticker_sdf(cast_uv, step, use_cutout);
        col *= 1.0 - wall_shadow(max(outline, gap), 0.018, is_dark);
    }
    if (s_left.x < split_x + jag) {
        let p_l = render_product_layer_with_cutout(s_left, -0.15, use_cutout, step);
        col = over_rgba(p_l, vec4<f32>(col, 1.0)).rgb;
    }
    if (s_right.x >= split_x + jag) {
        let p_r = render_product_layer_with_cutout(s_right, tear * 0.55, use_cutout, step);
        col = over_rgba(p_r, vec4<f32>(col, 1.0)).rgb;
    }
    // Dashed perforation line before tear completes
    if (tear < 0.25 && abs(s_left.x - split_x) < 0.006) {
        let dash = step_f(0.45, fract(s_left.y * 26.0));
        col = mix(col, ink, dash * 0.62 * (1.0 - tear * 4.0));
    }
    return col;
}

fn finalize_stage_color(rgb_in: vec3<f32>, pos_xy: vec2<f32>) -> vec4<f32> {
    // Subtle 1/255 anti-banding dither on smooth studio gradients.
    let rgb = clamp(rgb_in + vec3<f32>((hash21(pos_xy) - 0.5) / 255.0), vec3<f32>(0.0), vec3<f32>(1.0));
    if (u.style_extra.x > 0.5) {
        return vec4<f32>(srgb_to_linear(rgb), 1.0);
    }
    return vec4<f32>(rgb, 1.0);
}

@fragment
fn fs_shaker(in: VsOut) -> @location(0) vec4<f32> {
    return finalize_stage_color(render_shaker(in.uv, u.mode_flags.y > 0.5), in.pos.xy);
}

@fragment
fn fs_peel(in: VsOut) -> @location(0) vec4<f32> {
    return finalize_stage_color(render_peel_stage(in.uv, u.mode_flags.y > 0.5), in.pos.xy);
}

@fragment
fn fs_open(in: VsOut) -> @location(0) vec4<f32> {
    return finalize_stage_color(render_open(in.uv, u.mode_flags.y > 0.5), in.pos.xy);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let mode = u.mode_flags.x;
    let is_dark = u.mode_flags.y > 0.5;
    var rgb: vec3<f32>;

    if (mode < 0.5) {
        rgb = render_flat(in.uv, in.pos.xy, is_dark);
    } else if (mode < 1.5) {
        rgb = render_showcase(in.uv, is_dark);
    } else if (mode < 2.5) {
        // Fallback if invoked directly; live rendering uses mockup3d.wgsl MSAA pipeline.
        rgb = studio_backdrop(in.uv, is_dark);
    } else if (mode < 3.5) {
        rgb = render_booth(in.uv, is_dark);
    } else if (mode < 4.5) {
        rgb = render_compare(in.uv, is_dark);
    } else {
        rgb = render_motion(in.uv, is_dark);
    }

    return finalize_stage_color(rgb, in.pos.xy);
}
