struct FilterParams {
    kind: u32,
    buf_w: u32,
    buf_h: u32,
    has_selection: u32,
    roi_origin: vec2<f32>,
    roi_size: vec2<f32>,
    canvas_size: vec2<f32>,
    out_size: vec2<f32>,
    scale_x: f32,
    has_above: u32,
    blend_mode: u32,
    layer_opacity: f32,
    atlas_grid: vec2<u32>,
    atlas_slot_count: u32,
    scale_y: f32,
    p0: vec4<f32>,
    p1: vec4<f32>,
    color_linear: vec4<f32>,
};

// Group 0: Uniform parameters + LUT buffer
@group(0) @binding(0) var<uniform> p: FilterParams;
@group(0) @binding(1) var<storage, read> lut_buf: array<f32>;

// Group 1: Compute filter passes
@group(1) @binding(0) var<storage, read> src_buf: array<vec2<u32>>;
@group(1) @binding(1) var<storage, read> sel_buf: array<u32>;
@group(1) @binding(2) var<storage, read_write> scratch_buf: array<vec2<u32>>;
@group(1) @binding(3) var<storage, read_write> dst_buf: array<vec2<u32>>;

// Group 2: Standard / Overview 2D presentation blit
@group(2) @binding(0) var<storage, read> blit_dst_ro: array<vec2<u32>>;
@group(2) @binding(1) var<storage, read> below_ro: array<u32>;
@group(2) @binding(2) var<storage, read> above_ro: array<u32>;
@group(2) @binding(3) var out_2d: texture_storage_2d<rgba8unorm, write>;

// Group 3: Tiled atlas 1:1 presentation blit
@group(3) @binding(0) var<storage, read> atlas_dst_ro: array<vec2<u32>>;
@group(3) @binding(1) var<storage, read> atlas_below_ro: array<u32>;
@group(3) @binding(2) var<storage, read> atlas_above_ro: array<u32>;
@group(3) @binding(3) var<storage, read> resident_tiles: array<vec4<u32>>;
@group(3) @binding(4) var out_atlas: texture_storage_2d_array<rgba8unorm, write>;

const PAGE_UNMAPPED: u32 = 0xffffffffu;

fn unpack_u16x4(v: vec2<u32>) -> vec4<f32> {
    let inv = 1.0 / 65535.0;
    return vec4<f32>(
        f32(v.x & 0xffffu) * inv,
        f32(v.x >> 16u) * inv,
        f32(v.y & 0xffffu) * inv,
        f32(v.y >> 16u) * inv,
    );
}

fn pack_u16x4(c: vec4<f32>) -> vec2<u32> {
    let q = vec4<u32>(clamp(c, vec4<f32>(0.0), vec4<f32>(1.0)) * 65535.0 + vec4<f32>(0.5));
    return vec2<u32>(q.r | (q.g << 16u), q.b | (q.a << 16u));
}

fn unpack_rgba8(packed: u32) -> vec4<f32> {
    return vec4<f32>(
        f32(packed & 0xffu) / 255.0,
        f32((packed >> 8u) & 0xffu) / 255.0,
        f32((packed >> 16u) & 0xffu) / 255.0,
        f32((packed >> 24u) & 0xffu) / 255.0,
    );
}

fn srgb_to_linear_ch(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    return select(pow((x + 0.055) / 1.055, 2.4), x / 12.92, x <= 0.04045);
}

fn linear_to_srgb_ch(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    return select(1.055 * pow(x, 1.0 / 2.4) - 0.055, 12.92 * x, x <= 0.0031308);
}

fn is_selected(idx: u32) -> bool {
    if (p.has_selection == 0u) {
        return true;
    }
    let word = sel_buf[idx >> 2u];
    let byte_val = (word >> ((idx & 3u) * 8u)) & 0xffu;
    return byte_val >= 128u;
}

fn rgb_to_hsl(c: vec3<f32>) -> vec3<f32> {
    let mx = max(c.r, max(c.g, c.b));
    let mn = min(c.r, min(c.g, c.b));
    let l = (mx + mn) * 0.5;
    let d = mx - mn;
    if (d <= 1e-6) {
        return vec3<f32>(0.0, 0.0, l);
    }
    let s = select(d / max(mx + mn, 1e-6), d / max(2.0 - mx - mn, 1e-6), l > 0.5);
    var h = 0.0;
    if (abs(mx - c.r) <= 1e-6) {
        var t = (c.g - c.b) / d;
        if (c.g < c.b) {
            t += 6.0;
        }
        h = t / 6.0;
    } else if (abs(mx - c.g) <= 1e-6) {
        h = ((c.b - c.r) / d + 2.0) / 6.0;
    } else {
        h = ((c.r - c.g) / d + 4.0) / 6.0;
    }
    return vec3<f32>(fract(h), clamp(s, 0.0, 1.0), clamp(l, 0.0, 1.0));
}

fn hue_to_rgb(p_v: f32, q_v: f32, t_in: f32) -> f32 {
    let t = fract(t_in);
    if (t < 1.0 / 6.0) {
        return p_v + (q_v - p_v) * 6.0 * t;
    } else if (t < 0.5) {
        return q_v;
    } else if (t < 2.0 / 3.0) {
        return p_v + (q_v - p_v) * (2.0 / 3.0 - t) * 6.0;
    }
    return p_v;
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> vec3<f32> {
    if (s <= 1e-6) {
        return vec3<f32>(l, l, l);
    }
    let q_v = select(l + s - l * s, l * (1.0 + s), l < 0.5);
    let p_v = 2.0 * l - q_v;
    return clamp(
        vec3<f32>(
            hue_to_rgb(p_v, q_v, h + 1.0 / 3.0),
            hue_to_rgb(p_v, q_v, h),
            hue_to_rgb(p_v, q_v, h - 1.0 / 3.0),
        ),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
}

fn sample_curve_lut(table_idx: u32, x_in: f32) -> f32 {
    let pos = clamp(x_in, 0.0, 1.0) * 255.0;
    let i0 = u32(floor(pos));
    let i1 = min(i0 + 1u, 255u);
    let frac = pos - f32(i0);
    let base = table_idx * 256u;
    return clamp(mix(lut_buf[base + i0], lut_buf[base + i1], frac), 0.0, 1.0);
}

fn hash_u32(x_in: u32) -> u32 {
    var x = x_in + 0x9e3779b9u;
    x = (x ^ (x >> 16u)) * 0x85ebca6bu;
    x = (x ^ (x >> 13u)) * 0xc2b2ae35u;
    return x ^ (x >> 16u);
}

fn hash_noise_signed(x: u32, y: u32, seed: u32, ch: u32) -> f32 {
    let h = hash_u32(
        (x * 73856093u) ^ (y * 19349663u) ^ (seed * 83492791u) ^ (ch * 2654435761u)
    );
    return (f32(h) / 4294967295.0) * 2.0 - 1.0;
}

fn sample_src_bilinear(fx: f32, fy: f32) -> vec4<f32> {
    let cx = clamp(fx, 0.0, f32(p.buf_w - 1u));
    let cy = clamp(fy, 0.0, f32(p.buf_h - 1u));
    let x0 = u32(floor(cx));
    let y0 = u32(floor(cy));
    let x1 = min(x0 + 1u, p.buf_w - 1u);
    let y1 = min(y0 + 1u, p.buf_h - 1u);
    let tx = cx - f32(x0);
    let ty = cy - f32(y0);
    let p00 = unpack_u16x4(src_buf[y0 * p.buf_w + x0]);
    let p10 = unpack_u16x4(src_buf[y0 * p.buf_w + x1]);
    let p01 = unpack_u16x4(src_buf[y1 * p.buf_w + x0]);
    let p11 = unpack_u16x4(src_buf[y1 * p.buf_w + x1]);
    return mix(mix(p00, p10, tx), mix(p01, p11, tx), ty);
}

@compute @workgroup_size(16, 16, 1)
fn cs_filter_point(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.buf_w || gid.y >= p.buf_h) {
        return;
    }
    let idx = gid.y * p.buf_w + gid.x;
    let raw = src_buf[idx];
    let px = unpack_u16x4(raw);
    if (!is_selected(idx)) {
        dst_buf[idx] = raw;
        return;
    }

    // Spatial filters (7=Outline, 9=Chromatic, 10=Halftone) handle zero-alpha individually
    if (p.kind == 7u) {
        let src_a = clamp(px.a, 0.0, 1.0);
        if (src_a >= 0.999) {
            dst_buf[idx] = raw;
            return;
        }
        let rx = clamp(p.p0.x * p.scale_x, 0.5, 32.0);
        let ry = clamp(p.p0.x * p.scale_y, 0.5, 32.0);
        let rx_ceil = i32(ceil(rx));
        let ry_ceil = i32(ceil(ry));
        var max_neighbor_a = 0.0;
        let y0 = max(i32(gid.y) - ry_ceil, 0);
        let y1 = min(i32(gid.y) + ry_ceil, i32(p.buf_h) - 1);
        let x0 = max(i32(gid.x) - rx_ceil, 0);
        let x1 = min(i32(gid.x) + rx_ceil, i32(p.buf_w) - 1);
        let max_axis_r = max(rx, ry);
        for (var ny = y0; ny <= y1; ny = ny + 1) {
            let dy = f32(ny - i32(gid.y));
            for (var nx = x0; nx <= x1; nx = nx + 1) {
                let dx = f32(nx - i32(gid.x));
                let dist_norm = length(vec2<f32>(dx / rx, dy / ry));
                if (dist_norm <= 1.0) {
                    let na = unpack_u16x4(src_buf[u32(ny) * p.buf_w + u32(nx)]).a;
                    if (na > 0.01) {
                        let feather = clamp((1.0 - dist_norm) * max_axis_r + 0.5, 0.0, 1.0) * na;
                        max_neighbor_a = max(max_neighbor_a, feather);
                    }
                }
            }
        }
        let halo_a = clamp(max_neighbor_a * p.color_linear.a, 0.0, 1.0);
        if (halo_a > 1e-4) {
            let inv_src_a = 1.0 - src_a;
            let bg = p.color_linear.rgb * halo_a;
            dst_buf[idx] = pack_u16x4(vec4<f32>(
                px.rgb + bg * inv_src_a,
                clamp(src_a + halo_a * inv_src_a, 0.0, 1.0),
            ));
        } else {
            dst_buf[idx] = raw;
        }
        return;
    }

    if (p.kind == 9u) {
        let base_shift = clamp(p.p0.x, -32.0, 32.0);
        let shift_x = base_shift * p.scale_x;
        let shift_y = base_shift * p.scale_y;
        if (max(abs(shift_x), abs(shift_y)) <= 1e-3) {
            dst_buf[idx] = raw;
            return;
        }
        var dx = shift_x;
        var dy = 0.0;
        if (p.p0.y > 0.5) {
            let doc_x = p.roi_origin.x + (f32(gid.x) + 0.5) / p.scale_x;
            let doc_y = p.roi_origin.y + (f32(gid.y) + 0.5) / p.scale_y;
            let cx = p.canvas_size.x * 0.5;
            let cy = p.canvas_size.y * 0.5;
            let max_r = max(length(vec2<f32>(cx, cy)), 1.0);
            let vx = doc_x - cx;
            let vy = doc_y - cy;
            let dist = length(vec2<f32>(vx, vy));
            if (dist <= 1e-4) {
                dx = 0.0;
                dy = 0.0;
            } else {
                let factor = dist / max_r;
                dx = (vx / dist) * factor * shift_x;
                dy = (vy / dist) * factor * shift_y;
            }
        }
        let pr = sample_src_bilinear(f32(gid.x) - dx, f32(gid.y) - dy);
        let pb = sample_src_bilinear(f32(gid.x) + dx, f32(gid.y) + dy);
        let a = clamp(max(px.a, max(pr.a, pb.a)), 0.0, 1.0);
        dst_buf[idx] = pack_u16x4(vec4<f32>(pr.r, px.g, pb.b, a));
        return;
    }

    let a = clamp(px.a, 0.0, 1.0);
    if (a <= 1e-6) {
        dst_buf[idx] = raw;
        return;
    }
    let inv_a = 1.0 / a;
    let srgb = vec3<f32>(
        linear_to_srgb_ch(px.r * inv_a),
        linear_to_srgb_ch(px.g * inv_a),
        linear_to_srgb_ch(px.b * inv_a),
    );
    var out_srgb = srgb;

    if (p.kind == 0u) {
        // Hue / Saturation / Lightness
        let hsl = rgb_to_hsl(srgb);
        let h = fract(hsl.x + p.p0.x / 360.0);
        let s = clamp(hsl.y + p.p0.y, 0.0, 1.0);
        let l = clamp(hsl.z + p.p0.z, 0.0, 1.0);
        out_srgb = hsl_to_rgb(h, s, l);
    } else if (p.kind == 1u) {
        // Brightness / Contrast
        let factor = clamp(1.0 + p.p0.y, 0.0, 4.0);
        out_srgb = clamp((srgb + p.p0.x - 0.5) * factor + 0.5, vec3<f32>(0.0), vec3<f32>(1.0));
    } else if (p.kind == 2u) {
        // Levels (black, gamma, white)
        let span = max(p.p0.z - p.p0.x, 1e-4);
        let inv_gamma = 1.0 / max(p.p0.y, 0.05);
        let norm = clamp((srgb - p.p0.x) / span, vec3<f32>(0.0), vec3<f32>(1.0));
        out_srgb = vec3<f32>(
            pow(norm.r, inv_gamma),
            pow(norm.g, inv_gamma),
            pow(norm.b, inv_gamma),
        );
    } else if (p.kind == 3u) {
        // Invert Colors
        out_srgb = 1.0 - srgb;
    } else if (p.kind == 4u) {
        // Tone Curves
        out_srgb = vec3<f32>(
            sample_curve_lut(1u, sample_curve_lut(0u, srgb.r)),
            sample_curve_lut(2u, sample_curve_lut(0u, srgb.g)),
            sample_curve_lut(3u, sample_curve_lut(0u, srgb.b)),
        );
    } else if (p.kind == 8u) {
        // Film Grain
        let amt = clamp(p.p0.x, 0.0, 0.5);
        let mono = p.p0.y > 0.5;
        let seed = bitcast<u32>(p.p0.z);
        let doc_x = u32(max(i32(p.roi_origin.x + (f32(gid.x) + 0.5) / p.scale_x), 0));
        let doc_y = u32(max(i32(p.roi_origin.y + (f32(gid.y) + 0.5) / p.scale_y), 0));
        let n0 = hash_noise_signed(doc_x, doc_y, seed, 0u) * amt;
        let n1 = select(hash_noise_signed(doc_x, doc_y, seed, 1u) * amt, n0, mono);
        let n2 = select(hash_noise_signed(doc_x, doc_y, seed, 2u) * amt, n0, mono);
        out_srgb = clamp(srgb + vec3<f32>(n0, n1, n2), vec3<f32>(0.0), vec3<f32>(1.0));
    } else if (p.kind == 10u) {
        // Halftone Dots
        let cell = clamp(p.p0.x, 3.0, 32.0);
        let cont = clamp(p.p0.y, 0.0, 1.0);
        let rad = radians(p.p0.z);
        let sin_a = sin(rad);
        let cos_a = cos(rad);
        let lum = clamp(0.2126 * srgb.r + 0.7152 * srgb.g + 0.0722 * srgb.b, 0.0, 1.0);
        let fx = p.roi_origin.x + (f32(gid.x) + 0.5) / p.scale_x;
        let fy = p.roi_origin.y + (f32(gid.y) + 0.5) / p.scale_y;
        let gx = (fx * cos_a + fy * sin_a) / cell;
        let gy = (-fx * sin_a + fy * cos_a) / cell;
        let dx = gx - floor(gx) - 0.5;
        let dy = gy - floor(gy) - 0.5;
        let dist = length(vec2<f32>(dx, dy));
        let ink_radius = sqrt(max(1.0 - lum, 0.0)) * 0.56;
        let edge_aa = max(1.0 / cell, 0.06);
        let in_dot = clamp((ink_radius + edge_aa - dist) / (2.0 * edge_aa), 0.0, 1.0);
        let ink = srgb * (1.0 - cont * 0.35);
        let paper = srgb + (1.0 - srgb) * cont * 0.75;
        let screened = mix(paper, ink, in_dot);
        let blend = 0.5 + 0.5 * cont;
        out_srgb = clamp(mix(srgb, screened, blend), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    dst_buf[idx] = pack_u16x4(vec4<f32>(
        srgb_to_linear_ch(out_srgb.r) * a,
        srgb_to_linear_ch(out_srgb.g) * a,
        srgb_to_linear_ch(out_srgb.b) * a,
        a,
    ));
}

@compute @workgroup_size(16, 16, 1)
fn cs_blur_horiz(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.buf_w || gid.y >= p.buf_h) {
        return;
    }
    let radius = clamp(p.p0.x * p.scale_x, 0.5, 48.0);
    let r_int = i32(ceil(radius));
    let sigma = max(radius * 0.5, 0.5);
    let inv_two_sigma2 = 1.0 / (2.0 * sigma * sigma);
    var acc = vec4<f32>(0.0);
    var w_sum = 0.0;
    let row = gid.y * p.buf_w;
    let max_x = i32(p.buf_w) - 1;
    for (var d = -r_int; d <= r_int; d = d + 1) {
        let sx = u32(clamp(i32(gid.x) + d, 0, max_x));
        let w = exp(-f32(d * d) * inv_two_sigma2);
        acc += unpack_u16x4(src_buf[row + sx]) * w;
        w_sum += w;
    }
    scratch_buf[row + gid.x] = pack_u16x4(acc / max(w_sum, 1e-6));
}

@compute @workgroup_size(16, 16, 1)
fn cs_blur_vert(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.buf_w || gid.y >= p.buf_h) {
        return;
    }
    let idx = gid.y * p.buf_w + gid.x;
    if (!is_selected(idx)) {
        dst_buf[idx] = src_buf[idx];
        return;
    }
    let radius = clamp(p.p0.x * p.scale_y, 0.5, 48.0);
    let r_int = i32(ceil(radius));
    let sigma = max(radius * 0.5, 0.5);
    let inv_two_sigma2 = 1.0 / (2.0 * sigma * sigma);
    var acc = vec4<f32>(0.0);
    var w_sum = 0.0;
    let max_y = i32(p.buf_h) - 1;
    for (var d = -r_int; d <= r_int; d = d + 1) {
        let sy = u32(clamp(i32(gid.y) + d, 0, max_y));
        let w = exp(-f32(d * d) * inv_two_sigma2);
        acc += unpack_u16x4(scratch_buf[sy * p.buf_w + gid.x]) * w;
        w_sum += w;
    }
    dst_buf[idx] = pack_u16x4(acc / max(w_sum, 1e-6));
}

fn shifted_src_alpha(x: i32, y: i32, off_x: f32, off_y: f32) -> f32 {
    let sx = f32(x) - off_x;
    let sy = f32(y) - off_y;
    if (sx < 0.0 || sx > f32(p.buf_w - 1u) || sy < 0.0 || sy > f32(p.buf_h - 1u)) {
        return 0.0;
    }
    return clamp(sample_src_bilinear(sx, sy).a, 0.0, 1.0);
}

@compute @workgroup_size(16, 16, 1)
fn cs_shadow_shift_horiz(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.buf_w || gid.y >= p.buf_h) {
        return;
    }
    let off_x = p.p0.x * p.scale_x;
    let off_y = p.p0.y * p.scale_y;
    let radius = clamp(p.p0.z * p.scale_x, 0.0, 48.0);
    let max_x = i32(p.buf_w) - 1;
    var sh_a = 0.0;
    if (radius <= 0.25) {
        sh_a = shifted_src_alpha(i32(gid.x), i32(gid.y), off_x, off_y);
    } else {
        let r_int = i32(ceil(radius));
        let sigma = max(radius * 0.5, 0.5);
        let inv_two_sigma2 = 1.0 / (2.0 * sigma * sigma);
        var acc = 0.0;
        var w_sum = 0.0;
        for (var d = -r_int; d <= r_int; d = d + 1) {
            let sx = clamp(i32(gid.x) + d, 0, max_x);
            let w = exp(-f32(d * d) * inv_two_sigma2);
            acc += shifted_src_alpha(sx, i32(gid.y), off_x, off_y) * w;
            w_sum += w;
        }
        sh_a = acc / max(w_sum, 1e-6);
    }
    scratch_buf[gid.y * p.buf_w + gid.x] = pack_u16x4(vec4<f32>(sh_a, 0.0, 0.0, sh_a));
}

@compute @workgroup_size(16, 16, 1)
fn cs_shadow_vert_composite(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.buf_w || gid.y >= p.buf_h) {
        return;
    }
    let idx = gid.y * p.buf_w + gid.x;
    let raw = src_buf[idx];
    if (!is_selected(idx)) {
        dst_buf[idx] = raw;
        return;
    }
    let radius = clamp(p.p0.z * p.scale_y, 0.0, 48.0);
    var sh_a = 0.0;
    if (radius <= 0.25) {
        sh_a = unpack_u16x4(scratch_buf[idx]).a;
    } else {
        let r_int = i32(ceil(radius));
        let sigma = max(radius * 0.5, 0.5);
        let inv_two_sigma2 = 1.0 / (2.0 * sigma * sigma);
        var acc = 0.0;
        var w_sum = 0.0;
        let max_y = i32(p.buf_h) - 1;
        for (var d = -r_int; d <= r_int; d = d + 1) {
            let sy = u32(clamp(i32(gid.y) + d, 0, max_y));
            let w = exp(-f32(d * d) * inv_two_sigma2);
            acc += unpack_u16x4(scratch_buf[sy * p.buf_w + gid.x]).a * w;
            w_sum += w;
        }
        sh_a = acc / max(w_sum, 1e-6);
    }

    let sa = clamp(sh_a * p.color_linear.a, 0.0, 1.0);
    if (sa <= 1e-4) {
        dst_buf[idx] = raw;
        return;
    }
    let fg = unpack_u16x4(raw);
    let fg_a = clamp(fg.a, 0.0, 1.0);
    let inv_fg_a = 1.0 - fg_a;
    dst_buf[idx] = pack_u16x4(vec4<f32>(
        clamp(fg.rgb + p.color_linear.rgb * sa * inv_fg_a, vec3<f32>(0.0), vec3<f32>(1.0)),
        clamp(fg_a + sa * inv_fg_a, 0.0, 1.0),
    ));
}

fn srgb_rgba8_to_premul_linear(packed: u32) -> vec4<f32> {
    let c = unpack_rgba8(packed);
    if (c.a <= 0.0) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(
        srgb_to_linear_ch(c.r) * c.a,
        srgb_to_linear_ch(c.g) * c.a,
        srgb_to_linear_ch(c.b) * c.a,
        c.a,
    );
}

fn blend_channel(mode: u32, b: f32, s: f32) -> f32 {
    switch (mode) {
        case 1u: { return b * s; } // Multiply
        case 2u: { return 1.0 - (1.0 - b) * (1.0 - s); } // Screen
        case 3u: { return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, b < 0.5); } // Overlay
        case 5u: { return min(b, s); } // Darken
        case 6u: { return max(b, s); } // Lighten
        case 7u: { return select(min(b / max(1.0 - s, 1e-5), 1.0), 1.0, s >= 0.9999); } // ColorDodge
        case 8u: { return select(max(1.0 - (1.0 - b) / max(s, 1e-5), 0.0), 0.0, s <= 0.0001); } // ColorBurn
        case 9u: { return max(b + s - 1.0, 0.0); } // LinearBurn
        case 10u: { return clamp((1.0 - 2.0 * s) * b * b + 2.0 * s * b, 0.0, 1.0); } // SoftLight
        case 11u: { return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, s < 0.5); } // HardLight
        case 12u: { return clamp(b * s * 0.75 + (b - (1.0 - s) * 0.25) * 0.25, 0.0, 1.0); } // Shade
        case 13u: { return clamp(b + s * 0.85 * (1.0 - b * 0.65), 0.0, 1.0); } // Shine
        case 14u: { return select(max(b * (2.0 * s), 0.0), min(b + (2.0 * s - 1.0), 1.0), s >= 0.5); } // ShadeShine
        default: { return s; }
    }
}

fn blend_premul(dst: vec4<f32>, src_in: vec4<f32>, opacity: f32, mode: u32) -> vec4<f32> {
    let op = clamp(opacity, 0.0, 1.0);
    let src = src_in * op;
    let sa = clamp(src.a, 0.0, 1.0);
    if (sa <= 1e-6) {
        return dst;
    }
    let da = clamp(dst.a, 0.0, 1.0);
    if (mode == 0u) {
        let inv_sa = 1.0 - sa;
        return vec4<f32>(
            clamp(src.rgb + dst.rgb * inv_sa, vec3<f32>(0.0), vec3<f32>(1.0)),
            clamp(sa + da * inv_sa, 0.0, 1.0),
        );
    }
    if (mode == 4u) {
        return vec4<f32>(
            clamp(dst.rgb + src.rgb, vec3<f32>(0.0), vec3<f32>(1.0)),
            clamp(da + sa * (1.0 - da), 0.0, 1.0),
        );
    }
    let s_str = clamp(src.rgb / sa, vec3<f32>(0.0), vec3<f32>(1.0));
    var b_str = s_str;
    if (da > 1e-6) {
        b_str = clamp(dst.rgb / da, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let br = blend_channel(mode, b_str.r, s_str.r);
    let bg = blend_channel(mode, b_str.g, s_str.g);
    let bb = blend_channel(mode, b_str.b, s_str.b);
    let inv_sa = 1.0 - sa;
    let inv_da = 1.0 - da;
    return vec4<f32>(
        clamp(src.rgb * inv_da + dst.rgb * inv_sa + sa * da * vec3<f32>(br, bg, bb), vec3<f32>(0.0), vec3<f32>(1.0)),
        clamp(sa + da * inv_sa, 0.0, 1.0),
    );
}

fn finish_composite_to_srgb(
    below_lin: vec4<f32>,
    layer_lin: vec4<f32>,
    above_lin: vec4<f32>,
) -> vec4<f32> {
    var comp = blend_premul(below_lin, layer_lin, p.layer_opacity, p.blend_mode);
    if (p.has_above != 0u && above_lin.a > 1e-6) {
        comp = blend_premul(comp, above_lin, 1.0, 0u);
    }
    let out_a = clamp(comp.a, 0.0, 1.0);
    if (out_a <= 1e-6) {
        return vec4<f32>(0.0);
    }
    let out_rgb = min(max(comp.rgb, vec3<f32>(0.0)), vec3<f32>(out_a));
    return vec4<f32>(
        linear_to_srgb_ch(out_rgb.r),
        linear_to_srgb_ch(out_rgb.g),
        linear_to_srgb_ch(out_rgb.b),
        out_a,
    );
}

fn composite_preview_2d(bx: f32, by: f32) -> vec4<f32> {
    let cx = clamp(bx, 0.0, f32(p.buf_w - 1u));
    let cy = clamp(by, 0.0, f32(p.buf_h - 1u));
    let x0 = u32(floor(cx));
    let y0 = u32(floor(cy));
    let x1 = min(x0 + 1u, p.buf_w - 1u);
    let y1 = min(y0 + 1u, p.buf_h - 1u);
    let tx = cx - f32(x0);
    let ty = cy - f32(y0);
    let i00 = y0 * p.buf_w + x0;
    let i10 = y0 * p.buf_w + x1;
    let i01 = y1 * p.buf_w + x0;
    let i11 = y1 * p.buf_w + x1;

    let layer_lin = mix(
        mix(unpack_u16x4(blit_dst_ro[i00]), unpack_u16x4(blit_dst_ro[i10]), tx),
        mix(unpack_u16x4(blit_dst_ro[i01]), unpack_u16x4(blit_dst_ro[i11]), tx),
        ty,
    );
    let below_lin = mix(
        mix(srgb_rgba8_to_premul_linear(below_ro[i00]), srgb_rgba8_to_premul_linear(below_ro[i10]), tx),
        mix(srgb_rgba8_to_premul_linear(below_ro[i01]), srgb_rgba8_to_premul_linear(below_ro[i11]), tx),
        ty,
    );
    var above_lin = vec4<f32>(0.0);
    if (p.has_above != 0u) {
        above_lin = mix(
            mix(srgb_rgba8_to_premul_linear(above_ro[i00]), srgb_rgba8_to_premul_linear(above_ro[i10]), tx),
            mix(srgb_rgba8_to_premul_linear(above_ro[i01]), srgb_rgba8_to_premul_linear(above_ro[i11]), tx),
            ty,
        );
    }
    return finish_composite_to_srgb(below_lin, layer_lin, above_lin);
}

fn composite_preview_atlas(bx: f32, by: f32) -> vec4<f32> {
    let cx = clamp(bx, 0.0, f32(p.buf_w - 1u));
    let cy = clamp(by, 0.0, f32(p.buf_h - 1u));
    let x0 = u32(floor(cx));
    let y0 = u32(floor(cy));
    let x1 = min(x0 + 1u, p.buf_w - 1u);
    let y1 = min(y0 + 1u, p.buf_h - 1u);
    let tx = cx - f32(x0);
    let ty = cy - f32(y0);
    let i00 = y0 * p.buf_w + x0;
    let i10 = y0 * p.buf_w + x1;
    let i01 = y1 * p.buf_w + x0;
    let i11 = y1 * p.buf_w + x1;

    let layer_lin = mix(
        mix(unpack_u16x4(atlas_dst_ro[i00]), unpack_u16x4(atlas_dst_ro[i10]), tx),
        mix(unpack_u16x4(atlas_dst_ro[i01]), unpack_u16x4(atlas_dst_ro[i11]), tx),
        ty,
    );
    let below_lin = mix(
        mix(srgb_rgba8_to_premul_linear(atlas_below_ro[i00]), srgb_rgba8_to_premul_linear(atlas_below_ro[i10]), tx),
        mix(srgb_rgba8_to_premul_linear(atlas_below_ro[i01]), srgb_rgba8_to_premul_linear(atlas_below_ro[i11]), tx),
        ty,
    );
    var above_lin = vec4<f32>(0.0);
    if (p.has_above != 0u) {
        above_lin = mix(
            mix(srgb_rgba8_to_premul_linear(atlas_above_ro[i00]), srgb_rgba8_to_premul_linear(atlas_above_ro[i10]), tx),
            mix(srgb_rgba8_to_premul_linear(atlas_above_ro[i01]), srgb_rgba8_to_premul_linear(atlas_above_ro[i11]), tx),
            ty,
        );
    }
    return finish_composite_to_srgb(below_lin, layer_lin, above_lin);
}

@compute @workgroup_size(16, 16, 1)
fn cs_blit_preview_to_2d(@builtin(global_invocation_id) gid: vec3<u32>) {
    let out_w = u32(p.out_size.x);
    let out_h = u32(p.out_size.y);
    if (gid.x >= out_w || gid.y >= out_h) {
        return;
    }
    // Map output texture pixel center to doc coordinates
    let doc_x = ((f32(gid.x) + 0.5) / p.out_size.x) * p.canvas_size.x;
    let doc_y = ((f32(gid.y) + 0.5) / p.out_size.y) * p.canvas_size.y;
    if (doc_x < p.roi_origin.x || doc_y < p.roi_origin.y
        || doc_x >= p.roi_origin.x + p.roi_size.x
        || doc_y >= p.roi_origin.y + p.roi_size.y) {
        return;
    }
    let bx = (doc_x - p.roi_origin.x) * p.scale_x - 0.5;
    let by = (doc_y - p.roi_origin.y) * p.scale_y - 0.5;
    let out_srgb = composite_preview_2d(bx, by);
    textureStore(out_2d, vec2<i32>(i32(gid.x), i32(gid.y)), out_srgb);
}

@compute @workgroup_size(16, 16, 1)
fn cs_blit_preview_to_atlas(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
) {
    let lx = gid.x;
    let ly = gid.y;
    if (lx >= 256u || ly >= 256u) {
        return;
    }
    let total_tiles = arrayLength(&resident_tiles);
    let stride_z = max(nwg.z, 1u);
    for (var ridx = gid.z; ridx < total_tiles; ridx = ridx + stride_z) {
        let entry = resident_tiles[ridx];
        let tx = entry.x;
        let ty = entry.y;
        let slot = entry.z;
        if (slot == PAGE_UNMAPPED || slot >= p.atlas_slot_count) {
            continue;
        }
        let doc_x = f32(tx * 256u + lx) + 0.5;
        let doc_y = f32(ty * 256u + ly) + 0.5;
        if (doc_x >= p.canvas_size.x + 0.5 || doc_y >= p.canvas_size.y + 0.5) {
            continue;
        }
        if (doc_x < p.roi_origin.x || doc_y < p.roi_origin.y
            || doc_x >= p.roi_origin.x + p.roi_size.x
            || doc_y >= p.roi_origin.y + p.roi_size.y) {
            continue;
        }
        let bx = (doc_x - p.roi_origin.x) * p.scale_x - 0.5;
        let by = (doc_y - p.roi_origin.y) * p.scale_y - 0.5;
        let out_srgb = composite_preview_atlas(bx, by);
        textureStore(out_atlas, vec2<i32>(i32(lx), i32(ly)), i32(slot), out_srgb);
    }
}
