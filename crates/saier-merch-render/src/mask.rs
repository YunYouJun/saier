//! High-resolution CPU signed-distance-field (SDF) rasterizer producing an RGBA8 contour mask
//! (`R = outer SDF`, `G = punch-hole SDF`, `B = inner edge glow`, `A = safe-zone edge band`)
//! from `saier-merch-core` template geometry and die-cut loops.

use saier_merch_core::die_cut::DieCutContourResult;
use saier_merch_core::template::{
    build_print_template_geometry, print_template_total_height_mm, print_template_total_width_mm,
    PrintGuideRole, PrintTemplateSpec,
};

/// Default resolution of the shared contour SDF mask texture.
pub const CONTOUR_MASK_SIZE: u32 = 384;

/// Full normalized distance span encoded across `[0, 1]` in the R and G SDF channels
/// (`0.5 + (signed_dist / CONTOUR_SDF_RANGE).clamp(-0.5, 0.5)`).
pub const CONTOUR_SDF_RANGE: f32 = 0.06;

#[derive(Copy, Clone)]
struct Segment {
    ax: f64,
    ay: f64,
    dx: f64,
    dy: f64,
    inv_len2: f64,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}

fn build_segments(poly: &[[f64; 2]]) -> Vec<Segment> {
    let n = poly.len();
    if n < 2 {
        return Vec::new();
    }
    let mut segs = Vec::with_capacity(n);
    for i in 0..n {
        let [ax, ay] = poly[i];
        let [bx, by] = poly[(i + 1) % n];
        let dx = bx - ax;
        let dy = by - ay;
        let len2 = dx * dx + dy * dy;
        segs.push(Segment {
            ax,
            ay,
            dx,
            dy,
            inv_len2: if len2 > 0.0 { 1.0 / len2 } else { 0.0 },
            min_x: ax.min(bx),
            max_x: ax.max(bx),
            min_y: ay.min(by),
            max_y: ay.max(by),
        });
    }
    segs
}

fn point_in_segs(segs: &[Segment], x: f64, y: f64) -> bool {
    let mut inside = false;
    for s in segs {
        if (s.ay > y) != (s.ay + s.dy > y) && s.dy.abs() > 0.0 {
            let x_int = s.ax + s.dx * (y - s.ay) / s.dy;
            if x < x_int {
                inside = !inside;
            }
        }
    }
    inside
}

fn dist_to_segs(segs: &[Segment], x: f64, y: f64) -> f64 {
    let mut best = f64::INFINITY;
    let mut best_sq = f64::INFINITY;
    for s in segs {
        if x < s.min_x - best || x > s.max_x + best || y < s.min_y - best || y > s.max_y + best {
            continue;
        }
        let t = if s.inv_len2 > 0.0 {
            (((x - s.ax) * s.dx + (y - s.ay) * s.dy) * s.inv_len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let px = x - s.ax - s.dx * t;
        let py = y - s.ay - s.dy * t;
        let d_sq = px * px + py * py;
        if d_sq < best_sq {
            best_sq = d_sq;
            best = d_sq.sqrt();
        }
    }
    best
}

/// Rasterize the active trim loop (or automatic die-cut contour) plus any punch holes into a
/// linear RGBA8 SDF texture in normalized sheet space `[0, 1] x [0, 1]`:
/// - `R`: outer contour SDF (`> 0.5` inside, `0.5` boundary, `< 0.5` outside)
/// - `G`: punch-hole SDF (`> 0.5` valid material outside hole, `< 0.5` inside hole; `255` if none)
/// - `B`: smooth inner-edge band for foil borders & glass rim glow
/// - `A`: safe-margin loop guide band
#[must_use]
pub fn rasterize_contour_mask(
    spec: &PrintTemplateSpec,
    contour: Option<&DieCutContourResult>,
    size: u32,
) -> Vec<u8> {
    let s = size.max(16) as usize;
    let mut out = vec![0u8; s * s * 4];
    let sdf_range = f64::from(CONTOUR_SDF_RANGE);

    let geom = build_print_template_geometry(spec, [1000, 1000]);
    let trim_norm: Vec<[f64; 2]> = geom
        .trim_mask_loop_doc
        .iter()
        .map(|&[x, y]| [x / 1000.0, y / 1000.0])
        .collect();
    let die_norm: Option<&[[f64; 2]]> = contour.map(|c| c.points_norm.as_slice());
    let poly = die_norm.unwrap_or(&trim_norm);
    let poly_segs = build_segments(poly);

    let total_w = print_template_total_width_mm(spec).max(1.0);
    let total_h = print_template_total_height_mm(spec).max(1.0);
    let aspect_x = total_w / total_h;
    let punch_hole = spec.punch_hole_mm.map(|h| {
        (
            0.5,
            (spec.bleed_mm + h.offset_top_mm) / total_h,
            h.diameter_mm * 0.5 / total_h,
        )
    });
    let safe_segs_list: Vec<Vec<Segment>> = geom
        .guides
        .iter()
        .filter(|g| g.role == PrintGuideRole::Safe)
        .map(|g| {
            let pts: Vec<[f64; 2]> = g
                .points_doc
                .iter()
                .map(|&[x, y]| [x / 1000.0, y / 1000.0])
                .collect();
            build_segments(&pts)
        })
        .collect();

    for row in 0..s {
        let ny = (row as f64 + 0.5) / s as f64;
        for col in 0..s {
            let nx = (col as f64 + 0.5) / s as f64;
            let inside = point_in_segs(&poly_segs, nx, ny);
            let dist = dist_to_segs(&poly_segs, nx, ny);
            let signed = if inside { dist } else { -dist };
            let outer_sdf = (0.5 + signed / sdf_range).clamp(0.0, 1.0);

            let hole_sdf = match punch_hole {
                Some((cx, cy, r_h)) => {
                    // Signed distance outside hole (positive = solid material, negative = cutout).
                    let dx = (nx - cx) * aspect_x;
                    let dy = ny - cy;
                    let hd = dx.hypot(dy) - r_h;
                    (0.5 + hd / sdf_range).clamp(0.0, 1.0)
                }
                None => 1.0,
            };

            let edge_band = if inside {
                (1.0 - (dist / 0.04)).clamp(0.0, 1.0)
            } else {
                0.0
            };

            let mut on_safe_edge = f64::INFINITY;
            for segs in &safe_segs_list {
                let d = dist_to_segs(segs, nx, ny);
                if d < on_safe_edge {
                    on_safe_edge = d;
                }
            }
            let safe_band = (1.0 - (on_safe_edge / 0.012)).clamp(0.0, 1.0);

            let off = (row * s + col) * 4;
            out[off] = (outer_sdf * 255.0).round() as u8;
            out[off + 1] = (hole_sdf * 255.0).round() as u8;
            out[off + 2] = (edge_band * 255.0).round() as u8;
            out[off + 3] = (safe_band * 255.0).round() as u8;
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use saier_merch_core::template::find_builtin_template;

    #[test]
    fn sdf_mask_encodes_inside_boundary_and_punch_hole() {
        let spec = find_builtin_template("acrylic_keychain_6cm").unwrap();
        let mask = rasterize_contour_mask(&spec, None, 128);
        assert_eq!(mask.len(), 128 * 128 * 4);
        // Outer corner is outside contour (R < 128).
        assert!(mask[0] < 128);
        // Center is inside contour (R > 128) and outside punch hole (G > 128).
        let c = (64 * 128 + 64) * 4;
        assert!(mask[c] > 128);
        assert!(mask[c + 1] > 128);
        // Punch hole center near top has G < 128.
        let total_h = print_template_total_height_mm(&spec);
        let hole = spec.punch_hole_mm.unwrap();
        let hy = (((spec.bleed_mm + hole.offset_top_mm) / total_h) * 128.0) as usize;
        let hc = (hy * 128 + 64) * 4;
        assert!(
            mask[hc + 1] < 128,
            "expected punch hole center G < 128, got {}",
            mask[hc + 1]
        );
    }
}
