//! Procedural minted relief textures for size-comparison reference objects.
//!
//! Mirrors `apps/merch/src/references.ts` in pure Rust (zero font dependencies):
//! - 512×512 original workshop token relief (`2019` italic / `1999` upright `1 元` coin)
//! - 640×404 ISO/IEC 7810 ID-1 bank card with guilloché ellipses, EMV chip, and NFC arcs

const COIN_SIZE: usize = 512;
const CARD_W: usize = 640;
const CARD_H: usize = 404;

#[inline]
fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = edge1 - edge0;
    if denom.abs() < 1e-6 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = clamp01((x - edge0) / denom);
    t * t * (3.0 - 2.0 * t)
}

/// Convert logical coin coordinates `[-50, 50]` to pixel coordinates `[0, size]`.
#[inline]
fn coin_to_px(p: [f32; 2], scale: f32, half: f32) -> [f32; 2] {
    [half + p[0] * scale, half + p[1] * scale]
}

#[inline]
fn rotate_pt(p: [f32; 2], angle: f32) -> [f32; 2] {
    let (s, c) = angle.sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c]
}

#[inline]
fn dist_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 1e-8 {
        ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2
    } else {
        0.0
    }
    .clamp(0.0, 1.0);
    (p[0] - a[0] - dx * t).hypot(p[1] - a[1] - dy * t)
}

fn draw_capsule(buf: &mut [f32], w: usize, h: usize, p0: [f32; 2], p1: [f32; 2], half_w: f32) {
    let pad = half_w + 1.5;
    let min_x = (p0[0].min(p1[0]) - pad).floor().max(0.0) as usize;
    let max_x = (p0[0].max(p1[0]) + pad).ceil().min((w - 1) as f32) as usize;
    let min_y = (p0[1].min(p1[1]) - pad).floor().max(0.0) as usize;
    let max_y = (p0[1].max(p1[1]) + pad).ceil().min((h - 1) as f32) as usize;

    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let d = dist_to_segment([px, py], p0, p1) - half_w;
            let cov = clamp01(0.5 - d);
            let idx = y * w + x;
            if cov > buf[idx] {
                buf[idx] = cov;
            }
        }
    }
}

fn draw_quad_bezier(
    buf: &mut [f32],
    w: usize,
    h: usize,
    p0: [f32; 2],
    p1: [f32; 2],
    p2: [f32; 2],
    half_w: f32,
) {
    const STEPS: usize = 16;
    let mut prev = p0;
    for i in 1..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        let cur = [
            u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
            u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
        ];
        draw_capsule(buf, w, h, prev, cur, half_w);
        prev = cur;
    }
}

fn draw_disk(buf: &mut [f32], w: usize, h: usize, cx: f32, cy: f32, r: f32) {
    let pad = r + 1.5;
    let min_x = (cx - pad).floor().max(0.0) as usize;
    let max_x = (cx + pad).ceil().min((w - 1) as f32) as usize;
    let min_y = (cy - pad).floor().max(0.0) as usize;
    let max_y = (cy + pad).ceil().min((h - 1) as f32) as usize;

    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let d = (px - cx).hypot(py - cy) - r;
            let cov = clamp01(0.5 - d);
            let idx = y * w + x;
            if cov > buf[idx] {
                buf[idx] = cov;
            }
        }
    }
}

fn draw_ring(buf: &mut [f32], w: usize, h: usize, cx: f32, cy: f32, r: f32, stroke_w: f32) {
    let half_w = stroke_w * 0.5;
    let pad = r + half_w + 1.5;
    let min_x = (cx - pad).floor().max(0.0) as usize;
    let max_x = (cx + pad).ceil().min((w - 1) as f32) as usize;
    let min_y = (cy - pad).floor().max(0.0) as usize;
    let max_y = (cy + pad).ceil().min((h - 1) as f32) as usize;

    for y in min_y..=max_y {
        let py = y as f32 + 0.5;
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let d = ((px - cx).hypot(py - cy) - r).abs() - half_w;
            let cov = clamp01(0.5 - d);
            let idx = y * w + x;
            if cov > buf[idx] {
                buf[idx] = cov;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_arc(
    buf: &mut [f32],
    w: usize,
    h: usize,
    cx: f32,
    cy: f32,
    r: f32,
    start_rad: f32,
    end_rad: f32,
    stroke_w: f32,
    steps: usize,
) {
    let half_w = stroke_w * 0.5;
    let mut prev = [cx + r * start_rad.cos(), cy + r * start_rad.sin()];
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let a = start_rad + (end_rad - start_rad) * t;
        let cur = [cx + r * a.cos(), cy + r * a.sin()];
        draw_capsule(buf, w, h, prev, cur, half_w);
        prev = cur;
    }
}

fn fill_polygon(buf: &mut [f32], w: usize, h: usize, pts: &[[f32; 2]]) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for p in pts {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    let ix0 = (min_x - 1.5).floor().max(0.0) as usize;
    let ix1 = (max_x + 1.5).ceil().min((w - 1) as f32) as usize;
    let iy0 = (min_y - 1.5).floor().max(0.0) as usize;
    let iy1 = (max_y + 1.5).ceil().min((h - 1) as f32) as usize;

    for y in iy0..=iy1 {
        let py = y as f32 + 0.5;
        for x in ix0..=ix1 {
            let px = x as f32 + 0.5;
            let mut inside = false;
            let mut min_d = f32::INFINITY;
            let mut j = n - 1;
            for i in 0..n {
                let a = pts[i];
                let b = pts[j];
                if (a[1] > py) != (b[1] > py)
                    && px < a[0] + (b[0] - a[0]) * (py - a[1]) / (b[1] - a[1])
                {
                    inside = !inside;
                }
                let d = dist_to_segment([px, py], a, b);
                if d < min_d {
                    min_d = d;
                }
                j = i;
            }
            let signed = if inside { min_d } else { -min_d };
            let cov = smoothstep(-0.6, 0.6, signed);
            let idx = y * w + x;
            if cov > buf[idx] {
                buf[idx] = cov;
            }
        }
    }
}

fn push_quad(out: &mut Vec<[f32; 2]>, p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], steps: usize) {
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        out.push([
            u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
            u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
        ]);
    }
}

/// Draw a vector glyph mapped via a transform closure `xf(lx, ly) -> px_pos`.
fn stroke_letter<F>(buf: &mut [f32], w: usize, h: usize, ch: char, stroke_half: f32, xf: F)
where
    F: Fn([f32; 2]) -> [f32; 2],
{
    let cap = |buf: &mut [f32], a: [f32; 2], b: [f32; 2], hw: f32| {
        draw_capsule(buf, w, h, xf(a), xf(b), hw);
    };
    let qbez = |buf: &mut [f32], a: [f32; 2], c: [f32; 2], b: [f32; 2], hw: f32| {
        draw_quad_bezier(buf, w, h, xf(a), xf(c), xf(b), hw);
    };

    // Normalized glyph box: x in [-1, 1], y in [-1.35, 1.35] (up is negative y).
    match ch {
        'S' => {
            qbez(
                buf,
                [0.75, -0.95],
                [0.10, -1.50],
                [-0.65, -0.95],
                stroke_half,
            );
            qbez(
                buf,
                [-0.65, -0.95],
                [-0.95, -0.45],
                [0.0, -0.05],
                stroke_half,
            );
            qbez(buf, [0.0, -0.05], [0.95, 0.35], [0.68, 0.92], stroke_half);
            qbez(buf, [0.68, 0.92], [0.05, 1.50], [-0.78, 0.90], stroke_half);
            // Tiny serif terminals
            cap(buf, [0.75, -0.95], [0.80, -1.25], stroke_half * 0.65);
            cap(buf, [-0.78, 0.90], [-0.82, 1.24], stroke_half * 0.65);
        }
        'A' => {
            cap(buf, [0.0, -1.25], [-0.82, 1.20], stroke_half);
            cap(buf, [0.0, -1.25], [0.82, 1.20], stroke_half);
            cap(buf, [-0.46, 0.32], [0.46, 0.32], stroke_half * 0.85);
            // Serif feet
            cap(buf, [-1.05, 1.22], [-0.52, 1.22], stroke_half * 0.65);
            cap(buf, [0.52, 1.22], [1.05, 1.22], stroke_half * 0.65);
        }
        'I' => {
            cap(buf, [0.0, -1.20], [0.0, 1.20], stroke_half);
            cap(buf, [-0.52, -1.22], [0.52, -1.22], stroke_half * 0.72);
            cap(buf, [-0.52, 1.22], [0.52, 1.22], stroke_half * 0.72);
        }
        'E' => {
            cap(buf, [-0.62, -1.20], [-0.62, 1.20], stroke_half);
            cap(buf, [-0.82, -1.20], [0.70, -1.20], stroke_half * 0.86);
            cap(buf, [-0.62, -0.02], [0.48, -0.02], stroke_half * 0.82);
            cap(buf, [-0.82, 1.20], [0.74, 1.20], stroke_half * 0.86);
            cap(buf, [0.70, -1.20], [0.70, -0.82], stroke_half * 0.62);
            cap(buf, [0.74, 1.20], [0.74, 0.80], stroke_half * 0.62);
        }
        'R' => {
            cap(buf, [-0.68, -1.20], [-0.68, 1.20], stroke_half);
            cap(buf, [-0.86, -1.20], [0.18, -1.20], stroke_half * 0.85);
            qbez(
                buf,
                [0.18, -1.20],
                [0.85, -1.16],
                [0.82, -0.58],
                stroke_half * 0.85,
            );
            qbez(
                buf,
                [0.82, -0.58],
                [0.78, -0.02],
                [0.12, -0.02],
                stroke_half * 0.85,
            );
            cap(buf, [-0.68, -0.02], [0.14, -0.02], stroke_half * 0.82);
            cap(buf, [0.06, 0.02], [0.82, 1.20], stroke_half * 0.92);
            cap(buf, [-0.88, 1.22], [-0.42, 1.22], stroke_half * 0.65);
            cap(buf, [0.58, 1.22], [1.02, 1.22], stroke_half * 0.65);
        }
        '1' => {
            cap(buf, [-0.45, -0.80], [0.06, -1.24], stroke_half * 0.85);
            cap(buf, [0.06, -1.24], [0.06, 1.20], stroke_half);
            cap(buf, [-0.52, 1.22], [0.58, 1.22], stroke_half * 0.72);
        }
        '2' => {
            qbez(
                buf,
                [-0.68, -0.78],
                [-0.30, -1.45],
                [0.46, -1.12],
                stroke_half * 0.9,
            );
            qbez(
                buf,
                [0.46, -1.12],
                [0.86, -0.68],
                [0.36, 0.02],
                stroke_half * 0.9,
            );
            qbez(
                buf,
                [0.36, 0.02],
                [-0.18, 0.62],
                [-0.74, 1.20],
                stroke_half * 0.92,
            );
            cap(buf, [-0.76, 1.20], [0.74, 1.20], stroke_half * 0.92);
            cap(buf, [0.74, 1.20], [0.82, 0.82], stroke_half * 0.65);
        }
        '0' => {
            qbez(
                buf,
                [0.0, -1.24],
                [0.88, -1.24],
                [0.82, 0.0],
                stroke_half * 0.92,
            );
            qbez(
                buf,
                [0.82, 0.0],
                [0.88, 1.24],
                [0.0, 1.24],
                stroke_half * 0.92,
            );
            qbez(
                buf,
                [0.0, 1.24],
                [-0.88, 1.24],
                [-0.82, 0.0],
                stroke_half * 0.92,
            );
            qbez(
                buf,
                [-0.82, 0.0],
                [-0.88, -1.24],
                [0.0, -1.24],
                stroke_half * 0.92,
            );
        }
        '9' => {
            qbez(
                buf,
                [0.72, -0.30],
                [0.72, -1.28],
                [0.0, -1.26],
                stroke_half * 0.90,
            );
            qbez(
                buf,
                [0.0, -1.26],
                [-0.78, -1.24],
                [-0.74, -0.38],
                stroke_half * 0.90,
            );
            qbez(
                buf,
                [-0.74, -0.38],
                [-0.70, 0.28],
                [0.08, 0.26],
                stroke_half * 0.88,
            );
            qbez(
                buf,
                [0.08, 0.26],
                [0.58, 0.24],
                [0.72, -0.30],
                stroke_half * 0.88,
            );
            qbez(
                buf,
                [0.72, -0.30],
                [0.78, 0.66],
                [0.22, 1.08],
                stroke_half * 0.90,
            );
            qbez(
                buf,
                [0.22, 1.08],
                [-0.18, 1.32],
                [-0.62, 1.18],
                stroke_half * 0.88,
            );
        }
        _ => {}
    }
}

fn draw_coin_relief(buf: &mut [f32], size: usize, modern: bool) {
    let scale = size as f32 / 100.0;
    let half = size as f32 * 0.5;
    let pt = |p: [f32; 2]| coin_to_px(p, scale, half);

    // Outer stepped coin rim & inner ring
    draw_ring(buf, size, size, half, half, 47.7 * scale, 3.1 * scale);
    draw_ring(buf, size, size, half, half, 44.9 * scale, 0.65 * scale);

    // 96 pearl beads around the inner rim
    let bead_r = (if modern { 0.59 } else { 0.80 }) * scale;
    for i in 0..96 {
        let theta = i as f32 * std::f32::consts::PI / 48.0;
        let p = pt([42.6 * theta.cos(), 42.6 * theta.sin()]);
        draw_disk(buf, size, size, p[0], p[1], bead_r);
    }

    // Curved "SAIER" serif lettering across the upper arc
    let letters = ['S', 'A', 'I', 'E', 'R'];
    let letter_hw = 0.52 * scale;
    for (i, ch) in letters.into_iter().enumerate() {
        let rot = (i as f32 - 2.0) * 0.19;
        stroke_letter(buf, size, size, ch, letter_hw, |lp| {
            let local = [lp[0] * 2.05, lp[1] * 2.05 - 33.0];
            let rotated = rotate_pt(local, rot);
            coin_to_px(rotated, scale, half)
        });
    }

    // Sculpted serif "1" (exact silhouette from apps/merch/src/references.ts)
    let mut one_pts = vec![[-19.0, -18.0], [-3.0, -26.0], [2.0, -26.0], [2.0, 14.0]];
    push_quad(&mut one_pts, [2.0, 14.0], [2.0, 17.0], [9.0, 17.0], 8);
    one_pts.push([9.0, 20.0]);
    one_pts.push([-20.0, 20.0]);
    one_pts.push([-20.0, 17.0]);
    push_quad(&mut one_pts, [-20.0, 17.0], [-11.0, 17.0], [-11.0, 14.0], 8);
    one_pts.push([-11.0, -15.0]);
    one_pts.push([-19.0, -13.0]);
    let one_px: Vec<[f32; 2]> = one_pts
        .into_iter()
        .map(|[x, y]| {
            let sx = if modern { x - 0.13 * y } else { x };
            pt([sx, y])
        })
        .collect();
    fill_polygon(buf, size, size, &one_px);

    // Crisp Chinese character "元" centered near (16, 2)
    let yh = 1.08 * scale;
    // Upper horizontal bar
    draw_capsule(
        buf,
        size,
        size,
        pt([10.5, -4.2]),
        pt([21.5, -4.2]),
        yh * 0.92,
    );
    // Wider middle horizontal bar
    draw_capsule(buf, size, size, pt([7.8, 0.8]), pt([24.2, 0.8]), yh * 0.95);
    // Left sweeping curved stroke (撇)
    draw_quad_bezier(
        buf,
        size,
        size,
        pt([13.5, 0.8]),
        pt([13.0, 7.2]),
        pt([7.8, 10.6]),
        yh * 0.92,
    );
    // Right stroke (竖弯钩)
    draw_quad_bezier(
        buf,
        size,
        size,
        pt([18.4, 0.8]),
        pt([18.4, 6.2]),
        pt([19.2, 8.6]),
        yh * 0.92,
    );
    draw_quad_bezier(
        buf,
        size,
        size,
        pt([19.2, 8.6]),
        pt([20.2, 10.2]),
        pt([23.0, 10.1]),
        yh * 0.92,
    );
    draw_capsule(
        buf,
        size,
        size,
        pt([23.0, 10.1]),
        pt([24.0, 7.6]),
        yh * 0.72,
    );

    // Year digits "2019" / "1999" along bottom
    let year_chars = if modern {
        ['2', '0', '1', '9']
    } else {
        ['1', '9', '9', '9']
    };
    let digit_hw = 0.56 * scale;
    for (i, ch) in year_chars.into_iter().enumerate() {
        let cx = (i as f32 - 1.5) * 5.2;
        stroke_letter(buf, size, size, ch, digit_hw, |lp| {
            pt([cx + lp[0] * 2.15, 32.8 + lp[1] * 2.55])
        });
    }

    // Symmetrical left & right curved wheat ears
    for side in [-1.0f32, 1.0f32] {
        // Arc stem at r = 34.5, angles -0.48..1.18
        let mut prev = rotate_pt([34.5 * (-0.48f32).cos(), 34.5 * (-0.48f32).sin()], 0.0);
        prev[0] *= side;
        let steps = 28;
        for s in 1..=steps {
            let t = s as f32 / steps as f32;
            let a = -0.48 + (1.18 - (-0.48)) * t;
            let cur = [side * 34.5 * a.cos(), 34.5 * a.sin()];
            draw_capsule(buf, size, size, pt(prev), pt(cur), 0.36 * scale);
            prev = cur;
        }

        // 9 pairs of pointed leaves along each stem
        for i in 0..9 {
            let rot = 1.07 - i as f32 * 0.19;
            let mut inner_leaf = vec![[34.5, 2.0]];
            push_quad(&mut inner_leaf, [34.5, 2.0], [28.0, 0.0], [29.0, -5.0], 8);
            push_quad(&mut inner_leaf, [29.0, -5.0], [34.0, -3.0], [34.5, 2.0], 8);
            let inner_px: Vec<[f32; 2]> = inner_leaf
                .into_iter()
                .map(|p| {
                    let r = rotate_pt(p, rot);
                    pt([side * r[0], r[1]])
                })
                .collect();
            fill_polygon(buf, size, size, &inner_px);

            let mut outer_leaf = vec![[34.5, 2.0]];
            push_quad(&mut outer_leaf, [34.5, 2.0], [35.0, -4.0], [39.0, -6.0], 8);
            push_quad(&mut outer_leaf, [39.0, -6.0], [40.0, 0.0], [34.5, 2.0], 8);
            let outer_px: Vec<[f32; 2]> = outer_leaf
                .into_iter()
                .map(|p| {
                    let r = rotate_pt(p, rot);
                    pt([side * r[0], r[1]])
                })
                .collect();
            fill_polygon(buf, size, size, &outer_px);
        }

        // Flanking top pearl beads
        let bead = pt([side * 23.0, -26.0]);
        draw_disk(buf, size, size, bead[0], bead[1], 1.25 * scale);
    }
}

fn smooth_height_separable(buf: &mut [f32], size: usize) {
    let mut tmp = vec![0.0f32; buf.len()];
    // Horizontal 3-tap [0.25, 0.5, 0.25]
    for y in 0..size {
        let row = y * size;
        for x in 0..size {
            let l = buf[row + x.saturating_sub(1)];
            let c = buf[row + x];
            let r = buf[row + (x + 1).min(size - 1)];
            tmp[row + x] = l * 0.25 + c * 0.5 + r * 0.25;
        }
    }
    // Vertical 3-tap [0.25, 0.5, 0.25]
    for y in 0..size {
        let ym = y.saturating_sub(1) * size;
        let yc = y * size;
        let yp = (y + 1).min(size - 1) * size;
        for x in 0..size {
            buf[yc + x] = tmp[ym + x] * 0.25 + tmp[yc + x] * 0.5 + tmp[yp + x] * 0.25;
        }
    }
}

/// Mint a 512×512 straight-RGBA8 sRGB workshop coin face matching `apps/merch/src/references.ts`.
#[must_use]
pub fn mint_coin_rgba(modern: bool) -> (u32, u32, Vec<u8>) {
    let size = COIN_SIZE;
    let mut height = vec![0.0f32; size * size];
    draw_coin_relief(&mut height, size, modern);
    smooth_height_separable(&mut height, size);

    let mut out = vec![0u8; size * size * 4];
    let inv_size = 1.0 / size as f32;
    let edge_aa = 2.0 * inv_size;
    let band = |a: f32| (-a * a).exp();
    let sample_h = |ix: isize, iy: isize| -> f32 {
        let cx = ix.clamp(0, size as isize - 1) as usize;
        let cy = iy.clamp(0, size as isize - 1) as usize;
        height[cy * size + cx]
    };

    let mut seed: u32 = 123;
    for iy in 0..size {
        let y = (iy as f32 + 0.5) * inv_size * 2.0 - 1.0;
        for ix in 0..size {
            let x = (ix as f32 + 0.5) * inv_size * 2.0 - 1.0;
            let r = x.hypot(y);
            let alpha = smoothstep(1.0, 1.0 - edge_aa, r);
            if alpha <= 0.0 {
                continue;
            }
            let xi = ix as isize;
            let yi = iy as isize;
            let slope_x = (sample_h(xi + 1, yi) - sample_h(xi - 1, yi)) * 0.62
                + (sample_h(xi + 3, yi) - sample_h(xi - 3, yi)) * 0.38;
            let slope_y = (sample_h(xi, yi + 1) - sample_h(xi, yi - 1)) * 0.62
                + (sample_h(xi, yi + 3) - sample_h(xi, yi - 3)) * 0.38;
            let light = 0.57 * slope_x + 0.84 * slope_y;

            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let grain = (seed as f32 / 4_294_967_296.0 - 0.5) * 15.0 + 1.7 * (570.0 * r).sin();
            let diagonal = x * 0.66 + y * 0.75;
            let reflection = 48.0 * band(3.2 * (diagonal + 0.43))
                - 40.0 * band(4.4 * (diagonal - 0.17))
                + 54.0 * band(4.2 * (diagonal - 0.72));
            let rim = 58.0 * (5.0 * y.atan2(x) - 0.4).sin();
            let base = if r > 0.91 {
                178.0 + rim
            } else {
                183.0 + reflection
            };
            let h_val = height[iy * size + ix];
            let shade =
                base + grain + 14.0 * h_val + 118.0 * light - 50.0 * band((r - 0.993) * 145.0);

            let off = (iy * size + ix) * 4;
            out[off] = (shade - 3.0).round().clamp(0.0, 255.0) as u8;
            out[off + 1] = (shade + 1.0).round().clamp(0.0, 255.0) as u8;
            out[off + 2] = (shade + 7.0).round().clamp(0.0, 255.0) as u8;
            out[off + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    (size as u32, size as u32, out)
}

#[inline]
fn sd_round_rect(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[inline]
fn blend_over_u8(out: &mut [u8], off: usize, sr: f32, sg: f32, sb: f32, sa: f32) {
    let a = clamp01(sa);
    if a <= 0.0 {
        return;
    }
    let inv = 1.0 - a;
    out[off] = (out[off] as f32 * inv + sr * a).round().clamp(0.0, 255.0) as u8;
    out[off + 1] = (out[off + 1] as f32 * inv + sg * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    out[off + 2] = (out[off + 2] as f32 * inv + sb * a)
        .round()
        .clamp(0.0, 255.0) as u8;
}

/// Mint a 640×404 straight-RGBA8 sRGB ISO/IEC 7810 ID-1 bank card face matching `references.ts`.
#[must_use]
pub fn mint_bank_card_rgba() -> (u32, u32, Vec<u8>) {
    let w = CARD_W;
    let h = CARD_H;
    let sx = w as f32 / 856.0;
    let sy = h as f32 / 540.0;
    let corner_r = 3.18 / 85.6 * w as f32;

    let mut out = vec![0u8; w * h * 4];

    // Base sapphire-to-sky diagonal gradient + guilloché concentric ellipses
    let g_dx = 800.0 * sx;
    let g_dy = -540.0 * sy;
    let g_len2 = g_dx * g_dx + g_dy * g_dy;

    let e_cx = 1010.0 * sx;
    let e_cy = 780.0 * sy;
    let (e_sin, e_cos) = (0.6f32).sin_cos();

    for iy in 0..h {
        let py = iy as f32 + 0.5;
        for ix in 0..w {
            let px = ix as f32 + 0.5;
            let d_card = sd_round_rect(
                px,
                py,
                w as f32 * 0.5,
                h as f32 * 0.5,
                w as f32 * 0.5,
                h as f32 * 0.5,
                corner_r,
            );
            let card_alpha = clamp01(0.5 - d_card);
            if card_alpha <= 0.0 {
                continue;
            }

            let t = ((px * g_dx + (py - 540.0 * sy) * g_dy) / g_len2).clamp(0.0, 1.0);
            let (mut r, mut g, mut b) = if t < 0.5 {
                let k = t * 2.0;
                (
                    41.0 + (53.0 - 41.0) * k,
                    51.0 + (104.0 - 51.0) * k,
                    140.0 + (168.0 - 140.0) * k,
                )
            } else {
                let k = (t - 0.5) * 2.0;
                (
                    53.0 + (148.0 - 53.0) * k,
                    104.0 + (212.0 - 104.0) * k,
                    168.0 + (255.0 - 168.0) * k,
                )
            };

            // Guilloché concentric translucent white ellipses
            let ex = px - e_cx;
            let ey = py - e_cy;
            let rx = (ex * e_cos - ey * e_sin) / sx;
            let ry = (ex * e_sin + ey * e_cos) / (sy * 0.8);
            let er = rx.hypot(ry);
            if (228.0..1302.0).contains(&er) {
                let phase = ((er - 230.0) / 32.0).fract();
                let dist_ring = phase.min(1.0 - phase) * 32.0 * sx;
                let ring_cov = clamp01(1.0 - dist_ring) * 0.27;
                r = r * (1.0 - ring_cov) + 255.0 * ring_cov;
                g = g * (1.0 - ring_cov) + 255.0 * ring_cov;
                b = b * (1.0 - ring_cov) + 255.0 * ring_cov;
            }

            let off = (iy * w + ix) * 4;
            out[off] = r.round().clamp(0.0, 255.0) as u8;
            out[off + 1] = g.round().clamp(0.0, 255.0) as u8;
            out[off + 2] = b.round().clamp(0.0, 255.0) as u8;
            out[off + 3] = (card_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    // Crisp white "SAIER" wordmark in top-left
    let mut text_mask = vec![0.0f32; w * h];
    let word = ['S', 'A', 'I', 'E', 'R'];
    let word_hw = 4.6 * sx;
    for (i, ch) in word.into_iter().enumerate() {
        let base_x = (88.0 + i as f32 * 48.0) * sx;
        let base_y = 88.0 * sy;
        stroke_letter(&mut text_mask, w, h, ch, word_hw, |lp| {
            [base_x + lp[0] * 19.5 * sx, base_y + lp[1] * 24.5 * sy]
        });
    }
    for (i, &m) in text_mask.iter().enumerate() {
        if m > 0.0 {
            blend_over_u8(&mut out, i * 4, 255.0, 255.0, 255.0, m * 0.96);
        }
    }

    // Metallic brushed-gold EMV chip
    let chip_x0 = 68.0 * sx;
    let chip_y0 = 217.0 * sy;
    let chip_w = 126.0 * sx;
    let chip_h = 95.0 * sy;
    let chip_cx = chip_x0 + chip_w * 0.5;
    let chip_cy = chip_y0 + chip_h * 0.5;
    let chip_r = 15.0 * sx;
    for iy in (chip_y0.floor() as usize).saturating_sub(2)
        ..=((chip_y0 + chip_h).ceil() as usize + 2).min(h - 1)
    {
        let py = iy as f32 + 0.5;
        for ix in (chip_x0.floor() as usize).saturating_sub(2)
            ..=((chip_x0 + chip_w).ceil() as usize + 2).min(w - 1)
        {
            let px = ix as f32 + 0.5;
            let d = sd_round_rect(px, py, chip_cx, chip_cy, chip_w * 0.5, chip_h * 0.5, chip_r);
            let cov = clamp01(0.5 - d);
            if cov <= 0.0 {
                continue;
            }
            let gt =
                (((px - chip_x0) / chip_w) * 0.5 + ((py - chip_y0) / chip_h) * 0.5).clamp(0.0, 1.0);
            let (cr, cg, cb) = if gt < 0.5 {
                let k = gt * 2.0;
                (
                    214.0 + (255.0 - 214.0) * k,
                    174.0 + (242.0 - 174.0) * k,
                    97.0 + (206.0 - 97.0) * k,
                )
            } else {
                let k = (gt - 0.5) * 2.0;
                (
                    255.0 + (212.0 - 255.0) * k,
                    242.0 + (161.0 - 242.0) * k,
                    206.0 + (91.0 - 206.0) * k,
                )
            };
            let off = (iy * w + ix) * 4;
            blend_over_u8(&mut out, off, cr, cg, cb, cov);

            // Contact pad divider lines (#8c671d99)
            let line_d = (py - 264.0 * sy)
                .abs()
                .min((px - 104.0 * sx).abs())
                .min((px - 158.0 * sx).abs());
            let l_cov = clamp01(1.1 * sx - line_d) * cov * 0.6;
            if l_cov > 0.0 {
                blend_over_u8(&mut out, off, 140.0, 103.0, 29.0, l_cov);
            }
        }
    }

    // NFC contactless wave arcs beside the chip
    let mut nfc_mask = vec![0.0f32; w * h];
    let nfc_cx = 208.0 * sx;
    let nfc_cy = 264.0 * sy;
    for r in [25.0f32, 42.0, 59.0, 76.0] {
        draw_arc(
            &mut nfc_mask,
            w,
            h,
            nfc_cx,
            nfc_cy,
            r * sx,
            -0.53,
            0.53,
            6.0 * sx,
            18,
        );
    }
    for (i, &m) in nfc_mask.iter().enumerate() {
        if m > 0.0 {
            blend_over_u8(&mut out, i * 4, 255.0, 255.0, 255.0, m * 0.94);
        }
    }

    (w as u32, h as u32, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coin_variants_differ_and_have_relief_and_transparent_corners() {
        let (w1, h1, modern) = mint_coin_rgba(true);
        let (w2, h2, classic) = mint_coin_rgba(false);
        assert_eq!((w1, h1), (512, 512));
        assert_eq!((w2, h2), (512, 512));
        assert_ne!(modern, classic);

        // Corner outside circular rim must be transparent.
        assert_eq!(modern[3], 0);
        // Center pixel must be opaque.
        let center = (256 * 512 + 256) * 4;
        assert_eq!(modern[center + 3], 255);

        // Check substantial luminance relief contrast inside the coin disk.
        let mut min_l = 255u8;
        let mut max_l = 0u8;
        for y in 64..448 {
            for x in 64..448 {
                let off = (y * 512 + x) * 4;
                if modern[off + 3] == 255 {
                    let l = modern[off];
                    min_l = min_l.min(l);
                    max_l = max_l.max(l);
                }
            }
        }
        assert!(
            max_l.saturating_sub(min_l) > 80,
            "expected high coin relief contrast, got min={min_l} max={max_l}"
        );
    }

    #[test]
    fn bank_card_has_rounded_corners_blue_gradient_and_gold_chip() {
        let (w, h, rgba) = mint_bank_card_rgba();
        assert_eq!((w, h), (640, 404));
        // Rounded corner pixel is transparent.
        assert_eq!(rgba[3], 0);
        // Center is opaque blue-ish gradient.
        let c = ((h / 2) * w + (w / 2)) as usize * 4;
        assert_eq!(rgba[c + 3], 255);
        assert!(
            rgba[c + 2] > rgba[c],
            "expected blue > red on bank card center"
        );
        // Gold EMV chip center around (131, 264) in 856x540 space.
        let cx = (131.0 / 856.0 * w as f32) as usize;
        let cy = (264.0 / 540.0 * h as f32) as usize;
        let chip = (cy * w as usize + cx) * 4;
        assert!(
            rgba[chip] > rgba[chip + 2] + 40,
            "expected warm gold EMV chip, got {:?}",
            &rgba[chip..chip + 4]
        );
    }
}
