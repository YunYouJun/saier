//! CPU sheet renderer, PNG (with `pHYs` DPI) export, and millimeter-scaled guide SVG export.
//!
//! Matches `apps/merch/src/render.ts` for print/trim/proof outputs without requiring a DOM or GPU.

use serde::{Deserialize, Serialize};

use crate::artwork::{print_artwork_scale, print_template_pixel_size, PrintArtworkTransform};
use crate::die_cut::{build_die_cut_svg_path, DieCutContourResult};
use crate::png_meta::encode_rgba_png_with_dpi;
use crate::preflight::point_in_polygon;
use crate::template::{
    build_print_template_geometry, build_print_template_svg_data, print_template_total_height_mm,
    print_template_total_width_mm, PrintGuideRole, PrintTemplateSpec,
};
use crate::MerchCoreError;

/// Raster sheet output variants.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportKind {
    /// Full rectangular sheet including bleed, strictly free of guides or masks.
    Print,
    /// Cropped to the finished trim contour (or die-cut contour) with punch holes cleared.
    Trim,
    /// Full sheet including semi-transparent white trim mask when enabled.
    Proof,
}

fn guide_color(role: PrintGuideRole) -> &'static str {
    match role {
        PrintGuideRole::Bleed => "#ef4444",
        PrintGuideRole::Trim => "#22d3ee",
        PrintGuideRole::Safe => "#4ade80",
        PrintGuideRole::Fold => "#f59e0b",
        PrintGuideRole::Punch | PrintGuideRole::Slot => "#a855f7",
    }
}

fn guide_role_name(role: PrintGuideRole) -> &'static str {
    match role {
        PrintGuideRole::Bleed => "bleed",
        PrintGuideRole::Trim => "trim",
        PrintGuideRole::Safe => "safe",
        PrintGuideRole::Fold => "fold",
        PrintGuideRole::Punch => "punch",
        PrintGuideRole::Slot => "slot",
    }
}

/// Output pixel dimensions for the requested sheet variant.
#[must_use]
pub fn output_pixel_size(spec: &PrintTemplateSpec, kind: ExportKind) -> [u32; 2] {
    if kind == ExportKind::Trim {
        let mut trimmed = spec.clone();
        trimmed.bleed_mm = 0.0;
        print_template_pixel_size(&trimmed)
    } else {
        print_template_pixel_size(spec)
    }
}

/// Export a physical-millimeter SVG containing all template guide lines and optional die-cut loop.
#[must_use]
pub fn export_guide_svg(spec: &PrintTemplateSpec, contour: Option<&DieCutContourResult>) -> String {
    let size = print_template_pixel_size(spec);
    let svg = build_print_template_svg_data(spec, size);
    let mut paths: Vec<String> = svg
        .guides
        .into_iter()
        .map(|g| {
            format!(
                "<path data-role=\"{}\" stroke=\"{}\" d=\"{}\"/>",
                guide_role_name(g.role),
                guide_color(g.role),
                g.d
            )
        })
        .collect();
    if let Some(c) = contour {
        let die = build_die_cut_svg_path(&c.points_norm, size);
        if !die.is_empty() {
            paths.push(format!(
                "<path data-role=\"contour\" stroke=\"#ec4899\" d=\"{die}\"/>"
            ));
        }
    }
    let width_mm = print_template_total_width_mm(spec);
    let height_mm = print_template_total_height_mm(spec);
    let stroke_width = spec.dpi / 254.0;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width_mm}mm\" height=\"{height_mm}mm\" viewBox=\"0 0 {} {}\" fill=\"none\" stroke-width=\"{stroke_width}\">{}</svg>",
        size[0],
        size[1],
        paths.join("")
    )
}

fn validate_artwork_buffer(rgba: &[u8], size: [u32; 2]) -> Result<(), MerchCoreError> {
    if size[0] == 0 || size[1] == 0 {
        return Err(MerchCoreError::InvalidInput(
            "Artwork dimensions must be non-zero".to_owned(),
        ));
    }
    let expected = (size[0] as usize)
        .checked_mul(size[1] as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| MerchCoreError::InvalidInput("Artwork size overflow".to_owned()))?;
    if rgba.len() < expected {
        return Err(MerchCoreError::InvalidInput(format!(
            "Artwork RGBA buffer too small: expected {expected}, got {}",
            rgba.len()
        )));
    }
    Ok(())
}

/// Bilinearly sample straight RGBA8 artwork at fractional pixel coordinates `(u, v)`.
/// Returns `[0, 0, 0, 0]` outside image bounds.
fn sample_bilinear(rgba: &[u8], width: usize, height: usize, u: f64, v: f64) -> [f64; 4] {
    let sx = u - 0.5;
    let sy = v - 0.5;
    if sx < -0.5 || sy < -0.5 || sx > width as f64 - 0.5 || sy > height as f64 - 0.5 {
        return [0.0; 4];
    }
    let x0_i = sx.floor() as isize;
    let y0_i = sy.floor() as isize;
    let fx = sx - x0_i as f64;
    let fy = sy - y0_i as f64;

    let fetch = |xi: isize, yi: isize| -> [f64; 4] {
        if xi < 0 || yi < 0 || xi >= width as isize || yi >= height as isize {
            return [0.0; 4];
        }
        let off = (yi as usize * width + xi as usize) * 4;
        let a = rgba[off + 3] as f64 / 255.0;
        // Interpolate in premultiplied space to prevent dark halos on transparent artwork.
        [
            rgba[off] as f64 / 255.0 * a,
            rgba[off + 1] as f64 / 255.0 * a,
            rgba[off + 2] as f64 / 255.0 * a,
            a,
        ]
    };

    let p00 = fetch(x0_i, y0_i);
    let p10 = fetch(x0_i + 1, y0_i);
    let p01 = fetch(x0_i, y0_i + 1);
    let p11 = fetch(x0_i + 1, y0_i + 1);

    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;

    [
        p00[0] * w00 + p10[0] * w10 + p01[0] * w01 + p11[0] * w11,
        p00[1] * w00 + p10[1] * w10 + p01[1] * w01 + p11[1] * w11,
        p00[2] * w00 + p10[2] * w10 + p01[2] * w01 + p11[2] * w11,
        p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11,
    ]
}

fn premul_over(src: [f64; 4], dst: [f64; 4]) -> [f64; 4] {
    let inv = 1.0 - src[3];
    [
        src[0] + dst[0] * inv,
        src[1] + dst[1] * inv,
        src[2] + dst[2] * inv,
        src[3] + dst[3] * inv,
    ]
}

fn to_straight_u8(premul: [f64; 4]) -> [u8; 4] {
    let a = premul[3].clamp(0.0, 1.0);
    if a <= 1e-6 {
        return [0, 0, 0, 0];
    }
    let to_u8 = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [
        to_u8(premul[0] / a),
        to_u8(premul[1] / a),
        to_u8(premul[2] / a),
        to_u8(a),
    ]
}

struct InversePlacement {
    sheet_w: f64,
    sheet_h: f64,
    offset_x: f64,
    offset_y: f64,
    cos_r: f64,
    sin_r: f64,
    inv_scale: f64,
    half_art_w: f64,
    half_art_h: f64,
}

impl InversePlacement {
    fn new(
        sheet_size: [u32; 2],
        art_size: [u32; 2],
        transform: PrintArtworkTransform,
    ) -> Result<Self, MerchCoreError> {
        let sheet_w = sheet_size[0] as f64;
        let sheet_h = sheet_size[1] as f64;
        let k = print_artwork_scale(
            [sheet_w, sheet_h],
            [art_size[0] as f64, art_size[1] as f64],
            transform.scale,
        )?;
        let radians = transform.rotation.to_radians();
        Ok(Self {
            sheet_w,
            sheet_h,
            offset_x: transform.offset_x,
            offset_y: transform.offset_y,
            cos_r: radians.cos(),
            sin_r: radians.sin(),
            inv_scale: 1.0 / k,
            half_art_w: art_size[0] as f64 * 0.5,
            half_art_h: art_size[1] as f64 * 0.5,
        })
    }

    #[inline]
    fn sheet_to_artwork(&self, sx: f64, sy: f64) -> (f64, f64) {
        let dx = sx - self.sheet_w * (0.5 + self.offset_x);
        let dy = sy - self.sheet_h * (0.5 + self.offset_y);
        let lx = dx * self.cos_r + dy * self.sin_r;
        let ly = -dx * self.sin_r + dy * self.cos_r;
        (
            lx * self.inv_scale + self.half_art_w,
            ly * self.inv_scale + self.half_art_h,
        )
    }
}

/// Render just the placed artwork into a square transparent sample buffer (typically 192×192)
/// suitable for [`crate::die_cut::extract_die_cut_contour`] and [`crate::preflight::preflight_print`].
pub fn render_artwork_sample_rgba(
    spec: &PrintTemplateSpec,
    artwork_rgba: &[u8],
    artwork_size: [u32; 2],
    transform: PrintArtworkTransform,
    side: u32,
) -> Result<Vec<u8>, MerchCoreError> {
    if side == 0 {
        return Err(MerchCoreError::InvalidInput(
            "Sample side must be non-zero".to_owned(),
        ));
    }
    validate_artwork_buffer(artwork_rgba, artwork_size)?;
    let sheet = print_template_pixel_size(spec);
    let inv = InversePlacement::new(sheet, artwork_size, transform)?;
    let side_usize = side as usize;
    let mut out = vec![0u8; side_usize * side_usize * 4];
    let sx_scale = sheet[0] as f64 / side as f64;
    let sy_scale = sheet[1] as f64 / side as f64;

    for row in 0..side_usize {
        let sheet_y = (row as f64 + 0.5) * sy_scale;
        for col in 0..side_usize {
            let sheet_x = (col as f64 + 0.5) * sx_scale;
            let (u, v) = inv.sheet_to_artwork(sheet_x, sheet_y);
            let px = sample_bilinear(
                artwork_rgba,
                artwork_size[0] as usize,
                artwork_size[1] as usize,
                u,
                v,
            );
            let off = (row * side_usize + col) * 4;
            out[off..off + 4].copy_from_slice(&to_straight_u8(px));
        }
    }
    Ok(out)
}

/// Render a full `Print`, clipped `Trim`, or masked `Proof` sheet into a straight RGBA8 buffer.
pub fn render_sheet_rgba(
    spec: &PrintTemplateSpec,
    artwork_rgba: Option<&[u8]>,
    artwork_size: [u32; 2],
    transform: PrintArtworkTransform,
    kind: ExportKind,
    contour: Option<&DieCutContourResult>,
) -> Result<(u32, u32, Vec<u8>), MerchCoreError> {
    if let Some(bytes) = artwork_rgba {
        validate_artwork_buffer(bytes, artwork_size)?;
    }

    let sheet = print_template_pixel_size(spec);
    let [out_w, out_h] = output_pixel_size(spec, kind);
    let total_px = (out_w as usize)
        .checked_mul(out_h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| MerchCoreError::InvalidInput("Output buffer size overflow".to_owned()))?;
    let mut out = vec![0u8; total_px];

    let inv = if artwork_rgba.is_some() {
        Some(InversePlacement::new(sheet, artwork_size, transform)?)
    } else {
        None
    };

    let geom = build_print_template_geometry(spec, sheet);
    let auto_loop: Option<Vec<[f64; 2]>> = contour.map(|c| {
        c.points_norm
            .iter()
            .map(|&[u, v]| [u * sheet[0] as f64, v * sheet[1] as f64])
            .collect()
    });
    let clip_loop = if kind == ExportKind::Print {
        None
    } else {
        Some(auto_loop.as_deref().unwrap_or(&geom.trim_mask_loop_doc))
    };
    let punch_loops: Vec<&[[f64; 2]]> = if kind == ExportKind::Trim {
        geom.guides
            .iter()
            .filter(|g| g.role == PrintGuideRole::Punch)
            .map(|g| g.points_doc.as_slice())
            .collect()
    } else {
        Vec::new()
    };

    let shift_x = (out_w as f64 - sheet[0] as f64) * 0.5;
    let shift_y = (out_h as f64 - sheet[1] as f64) * 0.5;
    let bg = if spec.transparent_background {
        [0.0, 0.0, 0.0, 0.0]
    } else {
        [1.0, 1.0, 1.0, 1.0]
    };
    let apply_proof_mask = kind == ExportKind::Proof && spec.show_trim_mask;
    let mask_alpha = spec.mask_opacity.clamp(0.0, 0.95);

    for row in 0..out_h as usize {
        let sheet_y = (row as f64 + 0.5) - shift_y;
        for col in 0..out_w as usize {
            let sheet_x = (col as f64 + 0.5) - shift_x;
            let inside_clip = match clip_loop {
                Some(loop_pts) => point_in_polygon(loop_pts, sheet_x, sheet_y),
                None => true,
            };

            if kind == ExportKind::Trim
                && (!inside_clip
                    || punch_loops
                        .iter()
                        .any(|hole| point_in_polygon(hole, sheet_x, sheet_y)))
            {
                continue;
            }

            let mut pixel = bg;
            if let (Some(bytes), Some(inv_p)) = (artwork_rgba, inv.as_ref()) {
                let (u, v) = inv_p.sheet_to_artwork(sheet_x, sheet_y);
                let sampled = sample_bilinear(
                    bytes,
                    artwork_size[0] as usize,
                    artwork_size[1] as usize,
                    u,
                    v,
                );
                pixel = premul_over(sampled, pixel);
            }

            if apply_proof_mask && !inside_clip {
                pixel = premul_over([mask_alpha, mask_alpha, mask_alpha, mask_alpha], pixel);
            }

            let off = (row * out_w as usize + col) * 4;
            out[off..off + 4].copy_from_slice(&to_straight_u8(pixel));
        }
    }

    Ok((out_w, out_h, out))
}

/// Render and encode a `Print`, `Trim`, or `Proof` sheet as a PNG with embedded `pHYs` DPI.
pub fn export_sheet_png(
    spec: &PrintTemplateSpec,
    artwork_rgba: Option<&[u8]>,
    artwork_size: [u32; 2],
    transform: PrintArtworkTransform,
    kind: ExportKind,
    contour: Option<&DieCutContourResult>,
) -> Result<Vec<u8>, MerchCoreError> {
    let (w, h, rgba) =
        render_sheet_rgba(spec, artwork_rgba, artwork_size, transform, kind, contour)?;
    encode_rgba_png_with_dpi(&rgba, w, h, spec.dpi)
}
