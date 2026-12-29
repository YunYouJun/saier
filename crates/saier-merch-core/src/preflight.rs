//! Print preflight checks mirroring `packages/print/src/preflight.ts`.

use serde::{Deserialize, Serialize};

use crate::artwork::{print_artwork_scale, print_template_pixel_size, PrintArtworkTransform};
use crate::delivery::BleedFillMode;
use crate::die_cut::{polygon_has_self_intersection, DieCutContourResult};
use crate::template::{
    build_print_template_geometry, find_builtin_template, print_template_total_height_mm,
    print_template_total_width_mm, PrintGuideRole, PrintTemplateCategory, PrintTemplateSpec,
    MM_PER_INCH,
};
use crate::MerchCoreError;

/// Small RGBA rendering of the full sheet (excluding backgrounds, masks, and guides).
pub struct PrintSheetSample<'a> {
    pub width: usize,
    pub height: usize,
    pub data: &'a [u8],
}

/// Optional contour state passed to preflight.
pub enum PreflightContour<'a> {
    /// Deliberate template cut (no automatic contour requested).
    Template,
    /// Automatic contour extraction was attempted and fell back to template.
    Fallback,
    /// Automatic contour succeeded.
    Automatic(&'a DieCutContourResult),
}

/// Inputs for [`preflight_print`].
pub struct PrintPreflightInput<'a> {
    pub spec: &'a PrintTemplateSpec,
    pub source: [f64; 2],
    pub transform: PrintArtworkTransform,
    pub sample: PrintSheetSample<'a>,
    pub contour: PreflightContour<'a>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ResolutionIssue {
    Upsampled,
    LowOutputDpi,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintResolution {
    pub effective_ppi: f64,
    pub target_dpi: f64,
    pub recommended_dpi: f64,
    pub required_pixels: [u32; 2],
    pub issues: Vec<ResolutionIssue>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BleedIssue {
    Missing,
    Small,
    Uncovered,
    TransparentEdge,
    Empty,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BleedReport {
    pub mm: f64,
    pub recommended_mm: f64,
    pub full_bleed: bool,
    pub issues: Vec<BleedIssue>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SafeIssue {
    Missing,
    Small,
    SmallBottom,
    Outside,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeReport {
    pub mm: f64,
    pub bottom_mm: f64,
    pub recommended_mm: f64,
    pub recommended_bottom_mm: f64,
    pub checked_silhouette: bool,
    pub issues: Vec<SafeIssue>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CutKind {
    Automatic,
    Template,
    Fallback,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CutIssue {
    NoContour,
    Invalid,
    OutsideSheet,
    OutsideTrim,
    Hole,
    Slot,
    Overlap,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CutReport {
    pub kind: CutKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab_width_mm: Option<f64>,
    pub issues: Vec<CutIssue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintPreflight {
    pub resolution: PrintResolution,
    pub bleed: BleedReport,
    pub safe: SafeReport,
    pub cut: CutReport,
}

/// Compute effective source PPI and upsampling diagnostics independently of viewport zoom.
pub fn print_resolution(
    spec: &PrintTemplateSpec,
    source: [f64; 2],
    scale: f64,
) -> Result<PrintResolution, MerchCoreError> {
    let mm_per_pixel = print_artwork_scale(
        [
            print_template_total_width_mm(spec),
            print_template_total_height_mm(spec),
        ],
        source,
        scale,
    )?;
    let px = print_template_pixel_size(spec);
    let ratio = print_artwork_scale([px[0] as f64, px[1] as f64], source, scale)?;
    let recommended_dpi = find_builtin_template(&spec.id).map_or(spec.dpi, |s| s.dpi);
    let mut issues = Vec::new();
    if ratio > 1.0 + 1e-9 {
        issues.push(ResolutionIssue::Upsampled);
    }
    if spec.dpi < recommended_dpi {
        issues.push(ResolutionIssue::LowOutputDpi);
    }
    let need = |v: f64| (v * ratio - 1e-8).ceil() as u32;
    Ok(PrintResolution {
        effective_ppi: MM_PER_INCH / mm_per_pixel,
        required_pixels: [need(source[0]), need(source[1])],
        target_dpi: spec.dpi,
        recommended_dpi,
        issues,
    })
}

pub(crate) fn point_in_polygon(loop_pts: &[[f64; 2]], x: f64, y: f64) -> bool {
    let mut inside = false;
    let n = loop_pts.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let [a, b] = loop_pts[i];
        let [c, d] = loop_pts[j];
        if (b > y) != (d > y) && x < a + (c - a) * (y - b) / (d - b) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn tab_width(loop_pts: &[[f64; 2]], x: f64, y: f64) -> f64 {
    if !point_in_polygon(loop_pts, x, y) {
        return 0.0;
    }
    let mut left = f64::NEG_INFINITY;
    let mut right = f64::INFINITY;
    let n = loop_pts.len();
    for i in 0..n {
        let [a, b] = loop_pts[i];
        let [c, d] = loop_pts[(i + 1) % n];
        if (b > y) == (d > y) {
            continue;
        }
        let crossing = a + (c - a) * (y - b) / (d - b);
        if crossing <= x {
            left = left.max(crossing);
        }
        if crossing >= x {
            right = right.min(crossing);
        }
    }
    right - left
}

fn distance_to_edge(loop_pts: &[[f64; 2]], x: f64, y: f64) -> f64 {
    let mut distance = f64::INFINITY;
    let n = loop_pts.len();
    for i in 0..n {
        let [a, b] = loop_pts[i];
        let [c, d] = loop_pts[(i + 1) % n];
        let dx = c - a;
        let dy = d - b;
        let len2 = dx * dx + dy * dy;
        let denom = if len2 == 0.0 { 1.0 } else { len2 };
        let t = (((x - a) * dx + (y - b) * dy) / denom).clamp(0.0, 1.0);
        distance = distance.min((x - a - dx * t).hypot(y - b - dy * t));
    }
    distance
}

fn check_cut(
    spec: &PrintTemplateSpec,
    contour: &PreflightContour<'_>,
    trim_mm: &[[f64; 2]],
) -> CutReport {
    let mut issues = Vec::new();
    let kind = match contour {
        PreflightContour::Automatic(_) => CutKind::Automatic,
        PreflightContour::Fallback => CutKind::Fallback,
        PreflightContour::Template => CutKind::Template,
    };
    if kind == CutKind::Fallback {
        issues.push(CutIssue::NoContour);
    }
    let w = print_template_total_width_mm(spec);
    let h = print_template_total_height_mm(spec);
    let auto_loop: Option<Vec<[f64; 2]>> = match contour {
        PreflightContour::Automatic(c) => {
            Some(c.points_norm.iter().map(|&[x, y]| [x * w, y * h]).collect())
        }
        _ => None,
    };
    let loop_pts = auto_loop.as_deref().unwrap_or(trim_mm);

    let area: f64 = (0..loop_pts.len())
        .map(|i| {
            let [x, y] = loop_pts[i];
            let [a, b] = loop_pts[(i + 1) % loop_pts.len()];
            x * b - y * a
        })
        .sum();
    if loop_pts.len() < 3
        || !area.is_finite()
        || area.abs() < 1e-6
        || polygon_has_self_intersection(loop_pts)
    {
        issues.push(CutIssue::Invalid);
    }

    let outside = |margin: f64| {
        loop_pts
            .iter()
            .any(|&[x, y]| x < margin || y < margin || x > w - margin || y > h - margin)
    };
    if outside(-1e-6) {
        issues.push(CutIssue::OutsideSheet);
    } else if matches!(contour, PreflightContour::Automatic(_))
        && outside(spec.bleed_mm - MM_PER_INCH / (2.0 * spec.dpi))
    {
        issues.push(CutIssue::OutsideTrim);
    }

    if let Some(hole) = spec.punch_hole_mm {
        let y = spec.bleed_mm + hole.offset_top_mm;
        let radius = hole.diameter_mm * 0.5;
        if hole.offset_top_mm <= radius
            || spec.trim_width_mm <= hole.diameter_mm
            || !point_in_polygon(loop_pts, w * 0.5, y)
            || distance_to_edge(loop_pts, w * 0.5, y) <= radius
        {
            issues.push(CutIssue::Hole);
        }
    }

    let mut tab_width_mm = None;
    if let Some(slot) = spec.standee_slot_mm {
        let y = h - spec.bleed_mm - slot.height_mm * 0.5;
        if let PreflightContour::Automatic(c) = contour {
            if c.has_tab && !issues.contains(&CutIssue::Invalid) {
                tab_width_mm = Some(tab_width(loop_pts, w * 0.5, y));
            }
        }
        let slot_mismatch = if matches!(contour, PreflightContour::Automatic(_)) {
            match tab_width_mm {
                Some(tw) => tw == 0.0 || (tw - slot.width_mm).abs() > 2.0 * w / 128.0,
                None => true,
            }
        } else {
            false
        };
        if slot.width_mm >= spec.trim_width_mm
            || slot.height_mm >= spec.trim_height_mm
            || slot_mismatch
        {
            issues.push(CutIssue::Slot);
        }
    }

    CutReport {
        kind,
        tab_width_mm,
        issues,
    }
}

fn has_transparent_edge(loop_pts: &[[f64; 2]], sample: &PrintSheetSample<'_>) -> bool {
    let n = loop_pts.len();
    for i in 0..n {
        let [x, y] = loop_pts[i];
        let [a, b] = loop_pts[(i + 1) % n];
        let steps = (a - x).hypot(b - y).ceil().max(1.0) as usize;
        for step in 0..steps {
            let t = step as f64 / steps as f64;
            let col = ((x + (a - x) * t).floor().max(0.0) as usize).min(sample.width - 1);
            let row = ((y + (b - y) * t).floor().max(0.0) as usize).min(sample.height - 1);
            if sample.data[(row * sample.width + col) * 4 + 3] < 38 {
                return true;
            }
        }
    }
    false
}

/// Run full resolution, bleed, safe-zone, and cut-line preflight diagnostics.
pub fn preflight_print(input: PrintPreflightInput<'_>) -> Result<PrintPreflight, MerchCoreError> {
    preflight_print_with_bleed_fill(input, BleedFillMode::None)
}

/// Run full resolution, bleed, safe-zone, and cut-line preflight diagnostics with active auto-bleed.
pub fn preflight_print_with_bleed_fill(
    input: PrintPreflightInput<'_>,
    bleed_fill: BleedFillMode,
) -> Result<PrintPreflight, MerchCoreError> {
    let PrintPreflightInput {
        spec,
        source,
        transform,
        sample,
        contour,
    } = input;

    let needed = sample
        .width
        .checked_mul(sample.height)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| MerchCoreError::InvalidInput("Invalid print sheet sample".to_owned()))?;
    if sample.width == 0 || sample.height == 0 || sample.data.len() < needed {
        return Err(MerchCoreError::InvalidInput(
            "Invalid print sheet sample".to_owned(),
        ));
    }

    let preset = find_builtin_template(&spec.id).unwrap_or_else(|| spec.clone());
    let mut bleed = BleedReport {
        mm: spec.bleed_mm,
        recommended_mm: preset.bleed_mm,
        full_bleed: !spec.transparent_background && spec.category != PrintTemplateCategory::Acrylic,
        issues: Vec::new(),
    };
    let mut safe = SafeReport {
        mm: spec.safe_margin_mm,
        bottom_mm: spec.safe_margin_bottom_mm.unwrap_or(spec.safe_margin_mm),
        recommended_mm: preset.safe_margin_mm,
        recommended_bottom_mm: preset
            .safe_margin_bottom_mm
            .unwrap_or(preset.safe_margin_mm),
        checked_silhouette: false,
        issues: Vec::new(),
    };

    if bleed.mm == 0.0 {
        bleed.issues.push(BleedIssue::Missing);
    } else if bleed.mm < bleed.recommended_mm {
        bleed.issues.push(BleedIssue::Small);
    }

    let sheet = print_template_pixel_size(spec);
    let w = sheet[0] as f64;
    let h = sheet[1] as f64;
    let geom = build_print_template_geometry(spec, sheet);
    let sample_points = |pts: &[[f64; 2]]| -> Vec<[f64; 2]> {
        pts.iter()
            .map(|&[x, y]| [x * sample.width as f64 / w, y * sample.height as f64 / h])
            .collect()
    };

    let boundary = &geom
        .guides
        .iter()
        .find(|g| g.role == PrintGuideRole::Bleed)
        .ok_or_else(|| MerchCoreError::InvalidInput("Missing bleed guide".to_owned()))?
        .points_doc;
    let trimmed = sample_points(&geom.trim_mask_loop_doc);
    let zones: Vec<Vec<[f64; 2]>> = geom
        .guides
        .iter()
        .filter(|g| g.role == PrintGuideRole::Safe)
        .map(|g| sample_points(&g.points_doc))
        .collect();
    let holes: Vec<Vec<[f64; 2]>> = geom
        .guides
        .iter()
        .filter(|g| g.role == PrintGuideRole::Punch || g.role == PrintGuideRole::Slot)
        .map(|g| sample_points(&g.points_doc))
        .collect();

    if safe.mm == 0.0 || zones.is_empty() {
        safe.issues.push(SafeIssue::Missing);
    } else if safe.mm < safe.recommended_mm {
        safe.issues.push(SafeIssue::Small);
    }
    if spec.safe_margin_bottom_mm.is_some() && safe.bottom_mm < safe.recommended_bottom_mm {
        safe.issues.push(SafeIssue::SmallBottom);
    }

    let k = print_artwork_scale([w, h], source, transform.scale)?;
    let radians = transform.rotation.to_radians();
    let c = radians.cos();
    let s = radians.sin();
    let covers = |x: f64, y: f64, inset: f64| {
        let dx = x - w * (0.5 + transform.offset_x);
        let dy = y - h * (0.5 + transform.offset_y);
        (dx * c + dy * s).abs() + inset <= source[0] * k * 0.5 + 1e-6
            && (dy * c - dx * s).abs() + inset <= source[1] * k * 0.5 + 1e-6
    };

    let mm_w = print_template_total_width_mm(spec);
    let mm_h = print_template_total_height_mm(spec);
    let trim_mm: Vec<[f64; 2]> = geom
        .trim_mask_loop_doc
        .iter()
        .map(|&[x, y]| [x * mm_w / w, y * mm_h / h])
        .collect();
    let mut cut = check_cut(spec, &contour, &trim_mm);

    let mut empty = true;
    let mut outside = false;
    let mut overlap = false;
    let inset = (w / sample.width as f64).max(h / sample.height as f64);

    for row in 0..sample.height {
        for col in 0..sample.width {
            let x = col as f64 + 0.5;
            let y = row as f64 + 0.5;
            if sample.data[(row * sample.width + col) * 4 + 3] < 38 {
                if !safe.checked_silhouette
                    && covers(
                        x * w / sample.width as f64,
                        y * h / sample.height as f64,
                        inset,
                    )
                {
                    safe.checked_silhouette = true;
                }
                continue;
            }
            if empty && point_in_polygon(&trimmed, x, y) {
                empty = false;
            }
            if !outside && !zones.is_empty() && !zones.iter().any(|z| point_in_polygon(z, x, y)) {
                outside = true;
            }
            if !overlap && holes.iter().any(|z| point_in_polygon(z, x, y)) {
                overlap = true;
            }
        }
    }

    let auto_bleed_active =
        bleed_fill != BleedFillMode::None && spec.bleed_mm > 0.0 && bleed.full_bleed;
    let uncovered = if auto_bleed_active {
        geom.trim_mask_loop_doc
            .iter()
            .any(|&[x, y]| !covers(x, y, 0.0))
    } else {
        bleed.full_bleed && boundary.iter().any(|&[x, y]| !covers(x, y, 0.0))
    };
    if empty {
        bleed.issues.push(BleedIssue::Empty);
    } else if uncovered {
        bleed.issues.push(BleedIssue::Uncovered);
    } else if bleed.full_bleed
        && !auto_bleed_active
        && has_transparent_edge(&sample_points(boundary), &sample)
    {
        bleed.issues.push(BleedIssue::TransparentEdge);
    }

    safe.checked_silhouette = safe.checked_silhouette && !empty && !zones.is_empty();
    if safe.checked_silhouette && outside {
        safe.issues.push(SafeIssue::Outside);
    }
    if overlap {
        cut.issues.push(CutIssue::Overlap);
    }

    Ok(PrintPreflight {
        resolution: print_resolution(spec, source, transform.scale)?,
        bleed,
        safe,
        cut,
    })
}
