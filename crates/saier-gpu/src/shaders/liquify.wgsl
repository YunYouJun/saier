struct LiquifyParams {
    canvas_size: vec2<u32>,
    grid_size: vec2<u32>,
    overview_size: vec2<u32>,
    has_selection: u32,
    lock_alpha: u32,
    has_above: u32,
    blend_mode: u32,
    layer_opacity: f32,
    atlas_slot_count: u32,
    dab_count: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

struct LiquifyStepUniform {
    center: vec2<f32>,
    delta: vec2<f32>,
    mode: u32,
    radius: f32,
    strength: f32,
    blit_count: u32,
    win_origin: vec2<i32>,
    win_size: vec2<u32>,
};

const PAGE_UNMAPPED: u32 = 0xffffffffu;

// Group 0: Common uniforms & page table
@group(0) @binding(0) var<uniform> params: LiquifyParams;
@group(0) @binding(1) var<uniform> step: LiquifyStepUniform;
@group(0) @binding(2) var<storage, read> page_table: array<u32>;
@group(0) @binding(3) var<storage, read> sel_tiles: array<u32>;

// Group 1: Dab warp (cs_liquify_dab & cs_liquify_copy_back)
@group(1) @binding(0) var<storage, read_write> working_tiles: array<vec2<u32>>;
@group(1) @binding(1) var<storage, read_write> scratch_tiles: array<vec2<u32>>;

// Group 2: 2D / Overview blit
@group(2) @binding(0) var<storage, read> work_blit_ro: array<vec2<u32>>;
@group(2) @binding(1) var<storage, read> below_tiles_ro: array<u32>;
@group(2) @binding(2) var<storage, read> above_tiles_ro: array<u32>;
@group(2) @binding(3) var<storage, read> blit_list_ro: array<vec4<u32>>;
@group(2) @binding(4) var committed_out: texture_storage_2d<rgba8unorm, write>;

// Group 3: Tiled Atlas 1:1 blit
@group(3) @binding(0) var<storage, read> atlas_work_ro: array<vec2<u32>>;
@group(3) @binding(1) var<storage, read> atlas_below_ro: array<u32>;
@group(3) @binding(2) var<storage, read> atlas_above_ro: array<u32>;
@group(3) @binding(3) var<storage, read> atlas_list_ro: array<vec4<u32>>;
@group(3) @binding(4) var<storage, read> atlas_pt_ro: array<u32>;
@group(3) @binding(5) var atlas_out: texture_storage_2d_array<rgba8unorm, write>;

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

fn srgb_to_linear_ch(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    return select(pow((x + 0.055) / 1.055, 2.4), x / 12.92, x <= 0.04045);
}

fn linear_to_srgb_ch(c: f32) -> f32 {
    let x = clamp(c, 0.0, 1.0);
    return select(1.055 * pow(x, 1.0 / 2.4) - 0.055, 12.92 * x, x <= 0.0031308);
}

fn unpack_rgba8(packed: u32) -> vec4<f32> {
    return vec4<f32>(
        f32(packed & 0xffu) / 255.0,
        f32((packed >> 8u) & 0xffu) / 255.0,
        f32((packed >> 16u) & 0xffu) / 255.0,
        f32((packed >> 24u) & 0xffu) / 255.0,
    );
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

fn slot_for_doc_px(ix: i32, iy: i32) -> u32 {
    if (ix < 0 || iy < 0 || ix >= i32(params.canvas_size.x) || iy >= i32(params.canvas_size.y)) {
        return PAGE_UNMAPPED;
    }
    let tx = u32(ix) >> 8u;
    let ty = u32(iy) >> 8u;
    if (tx >= params.grid_size.x || ty >= params.grid_size.y) {
        return PAGE_UNMAPPED;
    }
    return page_table[ty * params.grid_size.x + tx];
}

fn read_working_px(ix: i32, iy: i32) -> vec4<f32> {
    let slot = slot_for_doc_px(ix, iy);
    if (slot == PAGE_UNMAPPED) {
        return vec4<f32>(0.0);
    }
    let lx = u32(ix) & 255u;
    let ly = u32(iy) & 255u;
    return unpack_u16x4(working_tiles[slot * 65536u + ly * 256u + lx]);
}

fn sample_working_bilinear(fx: f32, fy: f32) -> vec4<f32> {
    let cx = clamp(fx, 0.0, f32(i32(params.canvas_size.x) - 1));
    let cy = clamp(fy, 0.0, f32(i32(params.canvas_size.y) - 1));
    let x0 = i32(floor(cx));
    let y0 = i32(floor(cy));
    let x1 = min(x0 + 1, i32(params.canvas_size.x) - 1);
    let y1 = min(y0 + 1, i32(params.canvas_size.y) - 1);
    let tx = cx - f32(x0);
    let ty = cy - f32(y0);
    let p00 = read_working_px(x0, y0);
    let p10 = read_working_px(x1, y0);
    let p01 = read_working_px(x0, y1);
    let p11 = read_working_px(x1, y1);
    return clamp(mix(mix(p00, p10, tx), mix(p01, p11, tx), ty), vec4<f32>(0.0), vec4<f32>(1.0));
}

fn read_selection_alpha(slot: u32, lx: u32, ly: u32) -> f32 {
    if (params.has_selection == 0u) {
        return 1.0;
    }
    let idx = slot * 65536u + ly * 256u + lx;
    let word = sel_tiles[idx >> 2u];
    let byte_val = (word >> ((idx & 3u) * 8u)) & 0xffu;
    return f32(byte_val) / 255.0;
}

@compute @workgroup_size(16, 16, 1)
fn cs_liquify_dab(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= step.win_size.x || gid.y >= step.win_size.y) {
        return;
    }
    let px = step.win_origin.x + i32(gid.x);
    let py = step.win_origin.y + i32(gid.y);
    let slot = slot_for_doc_px(px, py);
    if (slot == PAGE_UNMAPPED) {
        return;
    }
    let lx = u32(px) & 255u;
    let ly = u32(py) & 255u;
    let tidx = slot * 65536u + ly * 256u + lx;
    let orig_raw = working_tiles[tidx];

    let radius = max(step.radius, 2.0);
    let dx = (f32(px) + 0.5) - step.center.x;
    let dy = (f32(py) + 0.5) - step.center.y;
    let dist = length(vec2<f32>(dx, dy));
    if (dist >= radius) {
        scratch_tiles[tidx] = orig_raw;
        return;
    }

    let sel_w = read_selection_alpha(slot, lx, ly);
    if (sel_w <= 0.0) {
        scratch_tiles[tidx] = orig_raw;
        return;
    }

    let strength = clamp(step.strength, 0.01, 1.0);
    let t = dist / radius;
    let w_falloff = (1.0 - t * t) * (1.0 - t * t) * sel_w;
    var src_pos = vec2<f32>(f32(px), f32(py));
    if (step.mode == 0u) {
        // Push
        let clamped_d = clamp(step.delta, vec2<f32>(-radius * 0.65), vec2<f32>(radius * 0.65));
        src_pos = vec2<f32>(f32(px) - clamped_d.x * w_falloff * strength, f32(py) - clamped_d.y * w_falloff * strength);
    } else if (step.mode == 1u) {
        // Bloat
        let s = 1.0 - 0.35 * strength * w_falloff;
        src_pos = vec2<f32>(step.center.x + dx * s - 0.5, step.center.y + dy * s - 0.5);
    } else if (step.mode == 2u) {
        // Pinch
        let s = 1.0 + 0.45 * strength * w_falloff;
        src_pos = vec2<f32>(step.center.x + dx * s - 0.5, step.center.y + dy * s - 0.5);
    } else {
        // TwirlCw (3) / TwirlCcw (4)
        let dir = select(1.0, -1.0, step.mode == 3u);
        let angle = dir * strength * 0.55 * w_falloff;
        let sa = sin(angle);
        let ca = cos(angle);
        let rx = dx * ca - dy * sa;
        let ry = dx * sa + dy * ca;
        src_pos = vec2<f32>(step.center.x + rx - 0.5, step.center.y + ry - 0.5);
    }

    let sampled = sample_working_bilinear(src_pos.x, src_pos.y);
    if (params.lock_alpha != 0u) {
        let orig = unpack_u16x4(orig_raw);
        if (orig.a <= 1e-6) {
            scratch_tiles[tidx] = orig_raw;
            return;
        }
        let s_a = max(sampled.a, 1e-5);
        scratch_tiles[tidx] = pack_u16x4(vec4<f32>((sampled.rgb / s_a) * orig.a, orig.a));
    } else {
        scratch_tiles[tidx] = pack_u16x4(sampled);
    }
}

@compute @workgroup_size(16, 16, 1)
fn cs_liquify_copy_back(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= step.win_size.x || gid.y >= step.win_size.y) {
        return;
    }
    let px = step.win_origin.x + i32(gid.x);
    let py = step.win_origin.y + i32(gid.y);
    let slot = slot_for_doc_px(px, py);
    if (slot == PAGE_UNMAPPED) {
        return;
    }
    let lx = u32(px) & 255u;
    let ly = u32(py) & 255u;
    let tidx = slot * 65536u + ly * 256u + lx;
    working_tiles[tidx] = scratch_tiles[tidx];
}

fn blend_channel(mode: u32, b: f32, s: f32) -> f32 {
    switch (mode) {
        case 1u: { return b * s; }
        case 2u: { return 1.0 - (1.0 - b) * (1.0 - s); }
        case 3u: { return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, b < 0.5); }
        case 5u: { return min(b, s); }
        case 6u: { return max(b, s); }
        case 7u: { return select(min(b / max(1.0 - s, 1e-5), 1.0), 1.0, s >= 0.9999); }
        case 8u: { return select(max(1.0 - (1.0 - b) / max(s, 1e-5), 0.0), 0.0, s <= 0.0001); }
        case 9u: { return max(b + s - 1.0, 0.0); }
        case 10u: { return clamp((1.0 - 2.0 * s) * b * b + 2.0 * s * b, 0.0, 1.0); }
        case 11u: { return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, s < 0.5); }
        case 12u: { return clamp(b * s * 0.75 + (b - (1.0 - s) * 0.25) * 0.25, 0.0, 1.0); }
        case 13u: { return clamp(b + s * 0.85 * (1.0 - b * 0.65), 0.0, 1.0); }
        case 14u: { return select(max(b * (2.0 * s), 0.0), min(b + (2.0 * s - 1.0), 1.0), s >= 0.5); }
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

@compute @workgroup_size(16, 16, 1)
fn cs_liquify_blit_2d(@builtin(global_invocation_id) gid: vec3<u32>) {
    let lx = gid.x;
    let ly = gid.y;
    if (lx >= 256u || ly >= 256u || gid.z >= step.blit_count) {
        return;
    }
    let entry = blit_list_ro[gid.z];
    let tx = entry.x;
    let ty = entry.y;
    let slot = entry.z;
    let doc_x = tx * 256u + lx;
    let doc_y = ty * 256u + ly;
    if (doc_x >= params.canvas_size.x || doc_y >= params.canvas_size.y) {
        return;
    }
    let cw_f = max(f32(params.canvas_size.x), 1.0);
    let ch_f = max(f32(params.canvas_size.y), 1.0);
    let ow_f = max(f32(params.overview_size.x), 1.0);
    let oh_f = max(f32(params.overview_size.y), 1.0);
    let ox = u32((f32(doc_x) + 0.5) * ow_f / cw_f);
    let oy = u32((f32(doc_y) + 0.5) * oh_f / ch_f);
    if (ox >= params.overview_size.x || oy >= params.overview_size.y) {
        return;
    }
    // Guarantee at most one writer per overview texel when overview_size < canvas_size.
    let canon_x = u32(max(ceil(f32(ox) * cw_f / ow_f - 0.5), 0.0));
    let canon_y = u32(max(ceil(f32(oy) * ch_f / oh_f - 0.5), 0.0));
    if (doc_x != canon_x || doc_y != canon_y) {
        return;
    }
    let tidx = slot * 65536u + ly * 256u + lx;
    let work = unpack_u16x4(work_blit_ro[tidx]);
    let below = srgb_rgba8_to_premul_linear(below_tiles_ro[tidx]);
    var comp = blend_premul(below, work, params.layer_opacity, params.blend_mode);
    if (params.has_above != 0u) {
        let above = srgb_rgba8_to_premul_linear(above_tiles_ro[tidx]);
        if (above.a > 1e-6) {
            comp = blend_premul(comp, above, 1.0, 0u);
        }
    }
    let out_a = clamp(comp.a, 0.0, 1.0);
    var out_srgb = vec4<f32>(0.0);
    if (out_a > 1e-6) {
        let out_rgb = min(max(comp.rgb, vec3<f32>(0.0)), vec3<f32>(out_a));
        out_srgb = vec4<f32>(
            linear_to_srgb_ch(out_rgb.r),
            linear_to_srgb_ch(out_rgb.g),
            linear_to_srgb_ch(out_rgb.b),
            out_a,
        );
    }
    textureStore(committed_out, vec2<i32>(i32(ox), i32(oy)), out_srgb);
}

@compute @workgroup_size(16, 16, 1)
fn cs_liquify_blit_atlas(@builtin(global_invocation_id) gid: vec3<u32>) {
    let lx = gid.x;
    let ly = gid.y;
    if (lx >= 256u || ly >= 256u || gid.z >= step.blit_count) {
        return;
    }
    let entry = atlas_list_ro[gid.z];
    let tx = entry.x;
    let ty = entry.y;
    let work_slot = entry.z;
    if (tx >= params.grid_size.x || ty >= params.grid_size.y) {
        return;
    }
    let atlas_slot = atlas_pt_ro[ty * params.grid_size.x + tx];
    if (atlas_slot == PAGE_UNMAPPED || atlas_slot >= params.atlas_slot_count) {
        return;
    }
    let doc_x = tx * 256u + lx;
    let doc_y = ty * 256u + ly;
    if (doc_x >= params.canvas_size.x || doc_y >= params.canvas_size.y) {
        return;
    }
    let tidx = work_slot * 65536u + ly * 256u + lx;
    let work = unpack_u16x4(atlas_work_ro[tidx]);
    let below = srgb_rgba8_to_premul_linear(atlas_below_ro[tidx]);
    var comp = blend_premul(below, work, params.layer_opacity, params.blend_mode);
    if (params.has_above != 0u) {
        let above = srgb_rgba8_to_premul_linear(atlas_above_ro[tidx]);
        if (above.a > 1e-6) {
            comp = blend_premul(comp, above, 1.0, 0u);
        }
    }
    let out_a = clamp(comp.a, 0.0, 1.0);
    var out_srgb = vec4<f32>(0.0);
    if (out_a > 1e-6) {
        let out_rgb = min(max(comp.rgb, vec3<f32>(0.0)), vec3<f32>(out_a));
        out_srgb = vec4<f32>(
            linear_to_srgb_ch(out_rgb.r),
            linear_to_srgb_ch(out_rgb.g),
            linear_to_srgb_ch(out_rgb.b),
            out_a,
        );
    }
    textureStore(atlas_out, vec2<i32>(i32(lx), i32(ly)), i32(atlas_slot), out_srgb);
}
