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
