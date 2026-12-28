//! CPU rasterizer producing a 256×256 RGBA8 contour mask texture (`R = inside`, `G = edge`,
//! `B = punch_hole`, `A = 255`) from `saier-merch-core` template geometry and die-cut loops.

use saier_merch_core::die_cut::DieCutContourResult;
use saier_merch_core::template::{
    build_print_template_geometry, print_template_total_height_mm, print_template_total_width_mm,
    PrintGuideRole, PrintTemplateSpec,
};

/// Default resolution of the shared contour mask texture.
pub const CONTOUR_MASK_SIZE: u32 = 256;

fn point_in_poly(poly: &[[f64; 2]], x: f64, y: f64) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let [a, b] = poly[i];
        let [c, d] = poly[j];
        if (b > y) != (d > y) && x < a + (c - a) * (y - b) / (d - b) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dist_to_poly(poly: &[[f64; 2]], x: f64, y: f64) -> f64 {
    let n = poly.len();
    if n < 2 {
        return 1.0;
    }
    let mut best = f64::INFINITY;
    for i in 0..n {
        let [a, b] = poly[i];
        let [c, d] = poly[(i + 1) % n];
        let dx = c - a;
        let dy = d - b;
        let len2 = dx * dx + dy * dy;
        let t = if len2 > 0.0 {
            (((x - a) * dx + (y - b) * dy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let dist = (x - a - dx * t).hypot(y - b - dy * t);
        if dist < best {
            best = dist;
        }
    }
    best
}

/// Rasterize the active trim loop (or automatic die-cut contour) plus any punch holes into an
/// RGBA8 mask texture in normalized sheet space `[0, 1] x [0, 1]`.
#[must_use]
pub fn rasterize_contour_mask(
    spec: &PrintTemplateSpec,
    contour: Option<&DieCutContourResult>,
    size: u32,
) -> Vec<u8> {
    let s = size.max(16) as usize;
    let mut out = vec![0u8; s * s * 4];

    let geom = build_print_template_geometry(spec, [1000, 1000]);
    let trim_norm: Vec<[f64; 2]> = geom
        .trim_mask_loop_doc
        .iter()
        .map(|&[x, y]| [x / 1000.0, y / 1000.0])
        .collect();
    let die_norm: Option<&[[f64; 2]]> = contour.map(|c| c.points_norm.as_slice());
    let poly = die_norm.unwrap_or(&trim_norm);

    let total_w = print_template_total_width_mm(spec).max(1.0);
    let total_h = print_template_total_height_mm(spec).max(1.0);
    let punch_hole = spec.punch_hole_mm.map(|h| {
        (
            0.5,
            (spec.bleed_mm + h.offset_top_mm) / total_h,
            h.diameter_mm * 0.5 / total_w,
            h.diameter_mm * 0.5 / total_h,
        )
    });
    let safe_loops: Vec<Vec<[f64; 2]>> = geom
        .guides
        .iter()
        .filter(|g| g.role == PrintGuideRole::Safe)
        .map(|g| {
            g.points_doc
                .iter()
                .map(|&[x, y]| [x / 1000.0, y / 1000.0])
                .collect()
        })
        .collect();

    for row in 0..s {
        let ny = (row as f64 + 0.5) / s as f64;
        for col in 0..s {
            let nx = (col as f64 + 0.5) / s as f64;
            let inside = point_in_poly(poly, nx, ny);
            let dist = dist_to_poly(poly, nx, ny);
            // Smooth edge coverage over ~1.5 texels for crisp anti-aliased silhouettes.
            let feather = 1.5 / s as f64;
            let signed = if inside { dist } else { -dist };
            let cov = ((signed / feather) * 0.5 + 0.5).clamp(0.0, 1.0);
            let edge_band = (1.0 - (dist / 0.025)).clamp(0.0, 1.0);
            let in_hole = match punch_hole {
                Some((cx, cy, rx, ry)) => {
                    let dx = (nx - cx) / rx.max(1e-5);
                    let dy = (ny - cy) / ry.max(1e-5);
                    dx * dx + dy * dy <= 1.0
                }
                None => false,
            };
            let on_safe_edge = safe_loops
                .iter()
                .map(|z| dist_to_poly(z, nx, ny))
                .fold(f64::INFINITY, f64::min);
            let safe_band = (1.0 - (on_safe_edge / 0.008)).clamp(0.0, 1.0);

            let off = (row * s + col) * 4;
            out[off] = (cov * 255.0).round() as u8;
            out[off + 1] = (edge_band * 255.0).round() as u8;
            out[off + 2] = if in_hole { 255 } else { 0 };
            out[off + 3] = (safe_band * 255.0).round() as u8;
        }
    }

    out
}
