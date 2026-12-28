//! Artwork placement math mirroring `packages/print/src/artwork.ts`.

use serde::{Deserialize, Serialize};

use crate::template::{
    js_round, mm_to_px, print_template_total_height_mm, print_template_total_width_mm,
    sanitize_print_template_spec, PrintTemplateSpec,
};
use crate::MerchCoreError;

/// Fit mode when centering an image onto a sheet.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitMode {
    Cover,
    Contain,
}

/// Resolution-independent placement of artwork on the full sheet (including bleed).
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintArtworkTransform {
    /// Center horizontal offset as a fraction of full sheet width.
    pub offset_x: f64,
    /// Center vertical offset as a fraction of full sheet height.
    pub offset_y: f64,
    /// Relative scale where `1.0` fills the unrotated sheet without stretching.
    pub scale: f64,
    /// Clockwise rotation in degrees.
    pub rotation: f64,
}

impl Default for PrintArtworkTransform {
    fn default() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            scale: 1.0,
            rotation: 0.0,
        }
    }
}

/// Exact physical output pixel dimensions (never silently downsampled).
#[must_use]
pub fn print_template_pixel_size(spec: &PrintTemplateSpec) -> [u32; 2] {
    let s = sanitize_print_template_spec(spec);
    [
        js_round(mm_to_px(print_template_total_width_mm(&s), s.dpi)) as u32,
        js_round(mm_to_px(print_template_total_height_mm(&s), s.dpi)) as u32,
    ]
}

/// Sheet units per original artwork pixel at the specified placement scale.
pub fn print_artwork_scale(
    sheet: [f64; 2],
    image: [f64; 2],
    scale: f64,
) -> Result<f64, MerchCoreError> {
    let vals = [sheet[0], sheet[1], image[0], image[1], scale];
    if !vals.iter().all(|v| v.is_finite() && *v > 0.0) {
        return Err(MerchCoreError::InvalidInput(
            "Invalid sheet or artwork dimensions".to_owned(),
        ));
    }
    Ok((sheet[0] / image[0]).max(sheet[1] / image[1]) * scale)
}

/// Compute a centered transform that fits a rotated image inside or covering the sheet.
pub fn fit_print_artwork(
    sheet: [f64; 2],
    image: [f64; 2],
    fit: FitMode,
    rotation: f64,
) -> Result<PrintArtworkTransform, MerchCoreError> {
    let [w, h] = sheet;
    let [iw, ih] = image;
    let base_scale = print_artwork_scale(sheet, image, 1.0)?;
    let radians = rotation.to_radians();
    let c = radians.cos().abs();
    let s = radians.sin().abs();
    let ratio = match fit {
        FitMode::Contain => (w / (iw * c + ih * s)).min(h / (iw * s + ih * c)),
        FitMode::Cover => ((w * c + h * s) / iw).max((w * s + h * c) / ih),
    };
    Ok(PrintArtworkTransform {
        offset_x: 0.0,
        offset_y: 0.0,
        scale: ratio / base_scale,
        rotation,
    })
}
