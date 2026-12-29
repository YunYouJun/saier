//! CPU sheet renderer, PNG (with `pHYs` DPI) export, and millimeter-scaled guide SVG export.
//!
//! Matches `apps/merch/src/render.ts` for print/trim/proof outputs without requiring a DOM or GPU.

use serde::{Deserialize, Serialize};

use crate::artwork::{print_artwork_scale, print_template_pixel_size, PrintArtworkTransform};
use crate::delivery::{delivery_filename, print_spec_readme, BleedFillMode, DeliveryKind};
use crate::die_cut::{build_die_cut_svg_path, DieCutContourResult};
use crate::png_meta::encode_rgba_png_with_dpi;
use crate::preflight::point_in_polygon;
use crate::project::write_zip_store;
use crate::template::{
    build_print_template_geometry, build_print_template_svg_data, mm_to_px,
    print_template_total_height_mm, print_template_total_width_mm, spec_allows_alpha_die_cut,
    PrintGuideRole, PrintTemplateCategory, PrintTemplateSpec,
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

/// Extend pixels from the inner trim rectangle outward into the bleed band in-place.
///
/// Strict no-op when `mode == BleedFillMode::None` or both bleed values are `<= 0.0`.
pub fn apply_bleed_extension_rgba(
    rgba: &mut [u8],
    width: usize,
    height: usize,
    bleed_px_x: f64,
    bleed_px_y: f64,
    mode: BleedFillMode,
) {
    if mode == BleedFillMode::None || width <= 1 || height <= 1 {
        return;
    }
    if bleed_px_x <= 0.0 && bleed_px_y <= 0.0 {
        return;
    }
    let max_x = (width / 2).saturating_sub(1);
    let max_y = (height / 2).saturating_sub(1);
    let x0 = bleed_px_x.round().max(0.0).min(max_x as f64) as usize;
    let y0 = bleed_px_y.round().max(0.0).min(max_y as f64) as usize;
    let x1 = width - 1 - x0;
    let y1 = height - 1 - y0;
    if (x0 == 0 && y0 == 0) || x0 > x1 || y0 > y1 {
        return;
    }

    let map_coord = |v: usize, lo: usize, hi: usize| -> usize {
        if v >= lo && v <= hi {
            return v;
        }
        match mode {
            BleedFillMode::Edge => {
                if v < lo {
                    lo
                } else {
                    hi
                }
            }
            BleedFillMode::Mirror => {
                let reflected = if v < lo {
                    lo as isize + (lo as isize - v as isize)
                } else {
                    hi as isize - (v as isize - hi as isize)
                };
                reflected.clamp(lo as isize, hi as isize) as usize
            }
            BleedFillMode::None => v,
        }
    };

    for y in 0..height {
        let sy = map_coord(y, y0, y1);
        let row_off = y * width;
        let src_row_off = sy * width;
        let y_outside = y < y0 || y > y1;
        if !y_outside {
            for x in (0..x0).chain((x1 + 1)..width) {
                let sx = map_coord(x, x0, x1);
                let dst = (row_off + x) * 4;
                let src = (src_row_off + sx) * 4;
                rgba.copy_within(src..src + 4, dst);
            }
        } else {
            for x in 0..width {
                let sx = map_coord(x, x0, x1);
                let dst = (row_off + x) * 4;
                let src = (src_row_off + sx) * 4;
                rgba.copy_within(src..src + 4, dst);
            }
        }
    }
}

/// Generate a choked solid white-ink spot mask (white where artwork alpha passes threshold,
/// transparent elsewhere) suitable for acrylic / UV print delivery.
#[must_use]
pub fn generate_white_ink_rgba(
    rgba: &[u8],
    width: usize,
    height: usize,
    choke_px: usize,
    alpha_threshold: u8,
) -> Vec<u8> {
    let total = width.saturating_mul(height);
    let mut base = vec![0u8; total];
    let mut base_count = 0usize;
    for (i, slot) in base.iter_mut().enumerate() {
        let off = i * 4 + 3;
        if off < rgba.len() && rgba[off] >= alpha_threshold {
            *slot = 1;
            base_count += 1;
        }
    }

    let mut mask = base;
    let r = choke_px.min(8);
    if r > 0 && base_count > 0 {
        let mut h_pass = vec![0u8; total];
        let mut prefix = vec![0i32; width + 1];
        for y in 0..height {
            let row = y * width;
            prefix[0] = 0;
            for x in 0..width {
                prefix[x + 1] = prefix[x] + i32::from(mask[row + x]);
            }
            for x in 0..width {
                let needed = (2 * r + 1) as i32;
                if x >= r && x + r < width {
                    let sum = prefix[x + r + 1] - prefix[x - r];
                    h_pass[row + x] = u8::from(sum == needed);
                }
            }
        }

        let mut v_pass = vec![0u8; total];
        let mut col_prefix = vec![0i32; height + 1];
        let mut eroded_count = 0usize;
        for x in 0..width {
            col_prefix[0] = 0;
            for y in 0..height {
                col_prefix[y + 1] = col_prefix[y] + i32::from(h_pass[y * width + x]);
            }
            for y in 0..height {
                let needed = (2 * r + 1) as i32;
                if y >= r && y + r < height {
                    let sum = col_prefix[y + r + 1] - col_prefix[y - r];
                    if sum == needed {
                        v_pass[y * width + x] = 1;
                        eroded_count += 1;
                    }
                }
            }
        }
        if eroded_count > 0 {
            mask = v_pass;
        }
    }

    let mut out = vec![0u8; total * 4];
    for (i, &covered) in mask.iter().enumerate() {
        if covered != 0 {
            let o = i * 4;
            out[o..o + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    out
}

fn draw_line_rgba(buf: &mut [u8], size: [usize; 2], p0: [f64; 2], p1: [f64; 2], color: [u8; 4]) {
    let [width, height] = size;
    let [x0, y0] = p0;
    let [x1, y1] = p1;
    let steps = (x1 - x0).hypot(y1 - y0).ceil().max(1.0) as usize;
    for s in 0..=steps {
        let t = s as f64 / steps as f64;
        let x = (x0 + (x1 - x0) * t).round() as isize;
        let y = (y0 + (y1 - y0) * t).round() as isize;
        if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
            let off = (y as usize * width + x as usize) * 4;
            buf[off..off + 4].copy_from_slice(&color);
        }
    }
}

/// Rasterize template guide lines and optional die-cut contour onto a transparent sheet buffer
/// (used as the default-hidden reference layer in layered PSD exports).
#[must_use]
pub fn render_guides_overlay_rgba(
    spec: &PrintTemplateSpec,
    contour: Option<&DieCutContourResult>,
) -> (u32, u32, Vec<u8>) {
    let [w, h] = print_template_pixel_size(spec);
    let uw = w as usize;
    let uh = h as usize;
    let mut out = vec![0u8; uw * uh * 4];
    let geom = build_print_template_geometry(spec, [w, h]);

    for g in &geom.guides {
        let color = match g.role {
            PrintGuideRole::Bleed => [239, 68, 68, 255],
            PrintGuideRole::Trim => [34, 211, 238, 255],
            PrintGuideRole::Safe => [74, 222, 128, 255],
            PrintGuideRole::Fold => [245, 158, 11, 255],
            PrintGuideRole::Punch | PrintGuideRole::Slot => [168, 85, 247, 255],
        };
        let n = g.points_doc.len();
        if n < 2 {
            continue;
        }
        let end = if g.closed { n } else { n - 1 };
        for i in 0..end {
            let a = g.points_doc[i];
            let b = g.points_doc[(i + 1) % n];
            draw_line_rgba(&mut out, [uw, uh], a, b, color);
        }
    }

    if let Some(c) = contour {
        let n = c.points_norm.len();
        if n >= 2 {
            for i in 0..n {
                let a = c.points_norm[i];
                let b = c.points_norm[(i + 1) % n];
                draw_line_rgba(
                    &mut out,
                    [uw, uh],
                    [a[0] * w as f64, a[1] * h as f64],
                    [b[0] * w as f64, b[1] * h as f64],
                    [236, 72, 153, 255],
                );
            }
        }
    }

    (w, h, out)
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
    render_sheet_rgba_with_bleed(
        spec,
        artwork_rgba,
        artwork_size,
        transform,
        kind,
        contour,
        BleedFillMode::None,
    )
}

/// Render a sheet RGBA8 buffer with optional automatic bleed extension.
pub fn render_sheet_rgba_with_bleed(
    spec: &PrintTemplateSpec,
    artwork_rgba: Option<&[u8]>,
    artwork_size: [u32; 2],
    transform: PrintArtworkTransform,
    kind: ExportKind,
    contour: Option<&DieCutContourResult>,
    bleed_fill: BleedFillMode,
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

    if bleed_fill != BleedFillMode::None
        && spec.bleed_mm > 0.0
        && !spec.transparent_background
        && !spec_allows_alpha_die_cut(spec)
        && matches!(kind, ExportKind::Print | ExportKind::Proof)
    {
        let bleed_px = mm_to_px(spec.bleed_mm, spec.dpi);
        apply_bleed_extension_rgba(
            &mut out,
            out_w as usize,
            out_h as usize,
            bleed_px,
            bleed_px,
            bleed_fill,
        );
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
    export_sheet_png_with_bleed(
        spec,
        artwork_rgba,
        artwork_size,
        transform,
        kind,
        contour,
        BleedFillMode::None,
    )
}

/// Render and encode a sheet PNG with optional automatic bleed extension.
pub fn export_sheet_png_with_bleed(
    spec: &PrintTemplateSpec,
    artwork_rgba: Option<&[u8]>,
    artwork_size: [u32; 2],
    transform: PrintArtworkTransform,
    kind: ExportKind,
    contour: Option<&DieCutContourResult>,
    bleed_fill: BleedFillMode,
) -> Result<Vec<u8>, MerchCoreError> {
    let (w, h, rgba) = render_sheet_rgba_with_bleed(
        spec,
        artwork_rgba,
        artwork_size,
        transform,
        kind,
        contour,
        bleed_fill,
    )?;
    encode_rgba_png_with_dpi(&rgba, w, h, spec.dpi)
}

/// Render the choked white-ink mask aligned to the full-bleed print sheet.
pub fn render_white_ink_sheet_rgba(
    spec: &PrintTemplateSpec,
    artwork_rgba: &[u8],
    artwork_size: [u32; 2],
    transform: PrintArtworkTransform,
) -> Result<(u32, u32, Vec<u8>), MerchCoreError> {
    let mut transparent = spec.clone();
    transparent.transparent_background = true;
    let (w, h, raw) = render_sheet_rgba(
        &transparent,
        Some(artwork_rgba),
        artwork_size,
        transform,
        ExportKind::Print,
        None,
    )?;
    let choke = (mm_to_px(0.15, spec.dpi).round() as usize).clamp(1, 8);
    let mask = generate_white_ink_rgba(&raw, w as usize, h as usize, choke, 38);
    Ok((w, h, mask))
}

/// Build a one-click UTF-8 ZIP print delivery bundle containing:
/// print PNG, trim PNG, guide SVG, optional acrylic white-ink PNG, and `送印说明.txt`.
#[allow(clippy::too_many_arguments)]
pub fn export_print_bundle_zip(
    stem: &str,
    spec: &PrintTemplateSpec,
    artwork_rgba: Option<&[u8]>,
    artwork_size: [u32; 2],
    transform: PrintArtworkTransform,
    contour: Option<&DieCutContourResult>,
    bleed_fill: BleedFillMode,
    has_transparency: bool,
) -> Result<Vec<u8>, MerchCoreError> {
    let print_name = delivery_filename(stem, spec, DeliveryKind::Print);
    let trim_name = delivery_filename(stem, spec, DeliveryKind::Trim);
    let svg_name = delivery_filename(stem, spec, DeliveryKind::Svg);

    let print_png = export_sheet_png_with_bleed(
        spec,
        artwork_rgba,
        artwork_size,
        transform,
        ExportKind::Print,
        contour,
        bleed_fill,
    )?;
    let trim_png = export_sheet_png_with_bleed(
        spec,
        artwork_rgba,
        artwork_size,
        transform,
        ExportKind::Trim,
        contour,
        BleedFillMode::None,
    )?;
    let svg_bytes = export_guide_svg(spec, contour).into_bytes();

    let mut owned: Vec<(String, Vec<u8>)> = vec![
        (print_name, print_png),
        (trim_name, trim_png),
        (svg_name, svg_bytes),
    ];

    let include_white_ink = spec.category == PrintTemplateCategory::Acrylic
        && has_transparency
        && artwork_rgba.is_some();
    if include_white_ink {
        if let Some(rgba) = artwork_rgba {
            let (w, h, mask) = render_white_ink_sheet_rgba(spec, rgba, artwork_size, transform)?;
            let white_png = encode_rgba_png_with_dpi(&mask, w, h, spec.dpi)?;
            owned.push((
                delivery_filename(stem, spec, DeliveryKind::WhiteInk),
                white_png,
            ));
        }
    }

    let readme_name = "送印说明.txt".to_owned();
    let mut file_names: Vec<String> = owned.iter().map(|(name, _)| name.clone()).collect();
    file_names.push(readme_name.clone());
    let readme = print_spec_readme(
        spec,
        bleed_fill,
        include_white_ink,
        contour.is_some(),
        &file_names,
    );
    owned.push((readme_name, readme.into_bytes()));

    let refs: Vec<(&str, &[u8])> = owned
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    write_zip_store(&refs)
}
