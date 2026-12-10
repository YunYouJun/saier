struct TransformParams {
    mode: u32,
    mesh_cols: u32,
    mesh_rows: u32,
    _pad0: u32,
    orig_bounds: vec4<u32>,   // x, y, width, height
    canvas_size: vec2<u32>,
    overlay_size: vec2<u32>,
    dirty_rect: vec4<u32>,    // x, y, width, height in overlay_tex coords
    center: vec2<f32>,
    scale: vec2<f32>,
    rot_sin_cos: vec2<f32>,
    _pad1: vec2<f32>,
    // Packed column-major or row-major 3x3: row0=xyz, row1=xyz, row2=xyz
    inv_h0: vec4<f32>,
    inv_h1: vec4<f32>,
    inv_h2: vec4<f32>,
    has_inv_h: u32,
    _pad2a: u32,
    _pad2b: u32,
    _pad2c: u32,
    mesh_points: array<vec4<f32>, 64>,
    // Up to 49 cells * 3 rows = 147 vec4<f32> (w unused; row 0..2 per cell, or z unused? row2.w = valid flag)
    mesh_inv_h: array<vec4<f32>, 147>,
};

@group(0) @binding(0) var<uniform> t: TransformParams;
@group(0) @binding(1) var<storage, read> src_buf: array<vec2<u32>>;
@group(0) @binding(2) var overlay_out: texture_storage_2d<rgba8unorm, write>;

fn unpack_u16x4(v: vec2<u32>) -> vec4<f32> {
    let inv = 1.0 / 65535.0;
    return vec4<f32>(
        f32(v.x & 0xffffu) * inv,
        f32(v.x >> 16u) * inv,
        f32(v.y & 0xffffu) * inv,
        f32(v.y >> 16u) * inv,
    );
}

fn linear_to_srgb_ch(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    return select(1.055 * pow(x, 1.0 / 2.4) - 0.055, 12.92 * x, x <= 0.0031308);
}

fn sample_src_bilinear_linear(u: f32, v: f32) -> vec4<f32> {
    let w = t.orig_bounds.z;
    let h = t.orig_bounds.w;
    if (w == 0u || h == 0u) {
        return vec4<f32>(0.0);
    }
    if (u < -0.5 || v < -0.5 || u > f32(w) - 0.5 || v > f32(h) - 0.5) {
        return vec4<f32>(0.0);
    }
    let sx = clamp(u, 0.0, f32(w - 1u));
    let sy = clamp(v, 0.0, f32(h - 1u));
    let x0 = u32(floor(sx));
    let y0 = u32(floor(sy));
    let x1 = min(x0 + 1u, w - 1u);
    let y1 = min(y0 + 1u, h - 1u);
    let fx = sx - f32(x0);
    let fy = sy - f32(y0);
    let p00 = unpack_u16x4(src_buf[y0 * w + x0]);
    let p10 = unpack_u16x4(src_buf[y0 * w + x1]);
    let p01 = unpack_u16x4(src_buf[y1 * w + x0]);
    let p11 = unpack_u16x4(src_buf[y1 * w + x1]);
    return mix(mix(p00, p10, fx), mix(p01, p11, fx), fy);
}

fn doc_to_source_uv(dx: f32, dy: f32) -> vec2<f32> {
    if (t.mode == 2u) {
        // MeshWarp
        let cols = clamp(t.mesh_cols, 2u, 8u);
        let rows = clamp(t.mesh_rows, 2u, 8u);
        let cell_cols = cols - 1u;
        let cell_rows = rows - 1u;
        let cell_w = max(max(f32(t.orig_bounds.z), 1.0) / f32(cell_cols), 1e-4);
        let cell_h = max(max(f32(t.orig_bounds.w), 1.0) / f32(cell_rows), 1e-4);
        for (var cy = 0u; cy < cell_rows; cy = cy + 1u) {
            for (var cx = 0u; cx < cell_cols; cx = cx + 1u) {
                let p00 = t.mesh_points[cy * cols + cx].xy;
                let p10 = t.mesh_points[cy * cols + cx + 1u].xy;
                let p11 = t.mesh_points[(cy + 1u) * cols + cx + 1u].xy;
                let p01 = t.mesh_points[(cy + 1u) * cols + cx].xy;
                let mn_x = min(min(p00.x, p10.x), min(p11.x, p01.x)) - 1.0;
                let mx_x = max(max(p00.x, p10.x), max(p11.x, p01.x)) + 1.0;
                let mn_y = min(min(p00.y, p10.y), min(p11.y, p01.y)) - 1.0;
                let mx_y = max(max(p00.y, p10.y), max(p11.y, p01.y)) + 1.0;
                if (dx < mn_x || dx > mx_x || dy < mn_y || dy > mx_y) {
                    continue;
                }
                let cell_idx = cy * cell_cols + cx;
                let h0 = t.mesh_inv_h[cell_idx * 3u + 0u];
                let h1 = t.mesh_inv_h[cell_idx * 3u + 1u];
                let h2 = t.mesh_inv_h[cell_idx * 3u + 2u];
                if (h2.w > 0.5) {
                    let denom = h2.x * dx + h2.y * dy + h2.z;
                    if (abs(denom) > 1e-6) {
                        let ul = (h0.x * dx + h0.y * dy + h0.z) / denom;
                        let vl = (h1.x * dx + h1.y * dy + h1.z) / denom;
                        if (ul >= -0.25 && ul <= cell_w + 0.25 && vl >= -0.25 && vl <= cell_h + 0.25) {
                            return vec2<f32>(f32(cx) * cell_w + ul, f32(cy) * cell_h + vl);
                        }
                    }
                }
            }
        }
        return vec2<f32>(-100.0, -100.0);
    }

    if (t.mode == 1u) {
        // PerspectiveDeform
        if (t.has_inv_h != 0u) {
            let denom = t.inv_h2.x * dx + t.inv_h2.y * dy + t.inv_h2.z;
            if (abs(denom) > 1e-6) {
                return vec2<f32>(
                    (t.inv_h0.x * dx + t.inv_h0.y * dy + t.inv_h0.z) / denom,
                    (t.inv_h1.x * dx + t.inv_h1.y * dy + t.inv_h1.z) / denom,
                );
            }
        }
        return vec2<f32>(-100.0, -100.0);
    }

    // ScaleRotate
    let vx = dx - t.center.x;
    let vy = dy - t.center.y;
    let s = t.rot_sin_cos.x;
    let c = t.rot_sin_cos.y;
    let rx = vx * c + vy * s;
    let ry = -vx * s + vy * c;
    let sx = select(rx, rx / t.scale.x, abs(t.scale.x) > 1e-3);
    let sy = select(ry, ry / t.scale.y, abs(t.scale.y) > 1e-3);
    return vec2<f32>(
        sx + f32(t.orig_bounds.z) * 0.5,
        sy + f32(t.orig_bounds.w) * 0.5,
    );
}

@compute @workgroup_size(16, 16, 1)
fn cs_transform_preview(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= t.dirty_rect.z || gid.y >= t.dirty_rect.w) {
        return;
    }
    let ox = t.dirty_rect.x + gid.x;
    let oy = t.dirty_rect.y + gid.y;
    if (ox >= t.overlay_size.x || oy >= t.overlay_size.y) {
        return;
    }
    if (t.mode == 3u) {
        textureStore(overlay_out, vec2<i32>(i32(ox), i32(oy)), vec4<f32>(0.0));
        return;
    }
    let scale_x = max(f32(t.canvas_size.x), 1.0) / max(f32(t.overlay_size.x), 1.0);
    let scale_y = max(f32(t.canvas_size.y), 1.0) / max(f32(t.overlay_size.y), 1.0);
    let doc_x = (f32(ox) + 0.5) * scale_x;
    let doc_y = (f32(oy) + 0.5) * scale_y;

    let uv = doc_to_source_uv(doc_x, doc_y);
    let lin = sample_src_bilinear_linear(uv.x, uv.y);
    let a = clamp(lin.a, 0.0, 1.0);
    if (a <= 1e-4) {
        textureStore(overlay_out, vec2<i32>(i32(ox), i32(oy)), vec4<f32>(0.0));
        return;
    }
    let out_srgb = vec4<f32>(
        linear_to_srgb_ch(lin.r),
        linear_to_srgb_ch(lin.g),
        linear_to_srgb_ch(lin.b),
        a,
    );
    textureStore(overlay_out, vec2<i32>(i32(ox), i32(oy)), out_srgb);
}
