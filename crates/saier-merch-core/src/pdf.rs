//! Print-ready PDF 1.4 encoder with physical `MediaBox`, `BleedBox`, and `TrimBox` (in points),
//! RGB/CMYK image streams compressed via FlateDecode, and optional vector cut-line page 2.
//!
//! Mirrors `packages/print/src/pdf.ts`.

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;

use crate::cmyk::rgba_to_cmyk_bytes;
use crate::die_cut::DieCutContourResult;
use crate::template::{
    build_print_template_geometry, print_template_total_height_mm, print_template_total_width_mm,
    PrintGuideRole, PrintTemplateCategory, PrintTemplateSpec,
};
use crate::MerchCoreError;

const PT_PER_MM: f64 = 72.0 / 25.4;

fn fmt_num(v: f64) -> String {
    let rounded = (v * 10_000.0).round() / 10_000.0;
    let mut s = format!("{rounded:.4}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        "0".to_owned()
    } else {
        s
    }
}

fn zlib_compress(raw: &[u8]) -> Result<Vec<u8>, MerchCoreError> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder
        .write_all(raw)
        .map_err(|e| MerchCoreError::Archive(format!("PDF deflate error: {e}")))?;
    encoder
        .finish()
        .map_err(|e| MerchCoreError::Archive(format!("PDF deflate finish error: {e}")))
}

fn build_rgb_bytes(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let total = width * height;
    let mut rgb = vec![0u8; total * 3];
    for i in 0..total {
        let s = i * 4;
        let d = i * 3;
        let a = rgba[s + 3];
        if a == 255 {
            rgb[d] = rgba[s];
            rgb[d + 1] = rgba[s + 1];
            rgb[d + 2] = rgba[s + 2];
        } else {
            let af = f64::from(a) / 255.0;
            let inv = 1.0 - af;
            rgb[d] = (f64::from(rgba[s]) * af + 255.0 * inv).round() as u8;
            rgb[d + 1] = (f64::from(rgba[s + 1]) * af + 255.0 * inv).round() as u8;
            rgb[d + 2] = (f64::from(rgba[s + 2]) * af + 255.0 * inv).round() as u8;
        }
    }
    rgb
}

fn append_loop_path(lines: &mut Vec<String>, points: &[[f64; 2]], total_h_pt: f64, closed: bool) {
    if points.is_empty() {
        return;
    }
    lines.push(format!(
        "{} {} m",
        fmt_num(points[0][0]),
        fmt_num(total_h_pt - points[0][1])
    ));
    for p in &points[1..] {
        lines.push(format!(
            "{} {} l",
            fmt_num(p[0]),
            fmt_num(total_h_pt - p[1])
        ));
    }
    if closed {
        lines.push("h".to_owned());
    }
    lines.push("S".to_owned());
}

fn build_cut_page_content(
    spec: &PrintTemplateSpec,
    total_w_pt: f64,
    total_h_pt: f64,
    contour: Option<&DieCutContourResult>,
) -> String {
    let mut lines = vec!["q".to_owned(), "0.5 w".to_owned()];
    let gw = (total_w_pt * 100.0).round().max(1.0) as u32;
    let gh = (total_h_pt * 100.0).round().max(1.0) as u32;
    let sx = total_w_pt / f64::from(gw);
    let sy = total_h_pt / f64::from(gh);
    let scale_pts = |pts: &[[f64; 2]]| -> Vec<[f64; 2]> {
        pts.iter().map(|&[x, y]| [x * sx, y * sy]).collect()
    };
    let geom = build_print_template_geometry(spec, [gw, gh]);

    if let Some(c) = contour {
        if c.points_norm.len() >= 3 {
            lines.push("0 1 0 0 K".to_owned());
            let pts: Vec<[f64; 2]> = c
                .points_norm
                .iter()
                .map(|&[u, v]| [u * total_w_pt, v * total_h_pt])
                .collect();
            append_loop_path(&mut lines, &pts, total_h_pt, true);
        } else {
            lines.push("0 1 0 0 K".to_owned());
            append_loop_path(
                &mut lines,
                &scale_pts(&geom.trim_mask_loop_doc),
                total_h_pt,
                true,
            );
        }
    } else {
        lines.push("0 1 0 0 K".to_owned());
        append_loop_path(
            &mut lines,
            &scale_pts(&geom.trim_mask_loop_doc),
            total_h_pt,
            true,
        );
    }

    for g in &geom.guides {
        match g.role {
            PrintGuideRole::Punch | PrintGuideRole::Slot => {
                lines.push("0.45 0.9 0 0 K".to_owned());
                append_loop_path(&mut lines, &scale_pts(&g.points_doc), total_h_pt, g.closed);
            }
            PrintGuideRole::Fold => {
                lines.push("[3 2] 0 d".to_owned());
                lines.push("0 0.45 0.95 0 K".to_owned());
                append_loop_path(&mut lines, &scale_pts(&g.points_doc), total_h_pt, g.closed);
                lines.push("[] 0 d".to_owned());
            }
            _ => {}
        }
    }
    lines.push("Q".to_owned());
    lines.join("\n")
}

struct PdfBuilder {
    buf: Vec<u8>,
    offsets: Vec<usize>,
}

impl PdfBuilder {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(65_536),
            offsets: vec![0],
        }
    }

    fn begin_obj(&mut self, id: usize) {
        if self.offsets.len() <= id {
            self.offsets.resize(id + 1, 0);
        }
        self.offsets[id] = self.buf.len();
        self.buf
            .extend_from_slice(format!("{id} 0 obj\n").as_bytes());
    }

    fn end_obj(&mut self) {
        self.buf.extend_from_slice(b"\nendobj\n");
    }

    fn finish(mut self, root_id: usize, obj_count: usize) -> Vec<u8> {
        let xref_offset = self.buf.len();
        self.buf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", obj_count + 1).as_bytes(),
        );
        for i in 1..=obj_count {
            let off = self.offsets.get(i).copied().unwrap_or(0);
            self.buf
                .extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        self.buf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root {root_id} 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                obj_count + 1
            )
            .as_bytes(),
        );
        self.buf
    }
}

/// Encode a print-ready PDF 1.4 containing the full-bleed sheet image on Page 1 and an optional
/// vector cut-line sheet on Page 2.
pub fn export_print_pdf(
    spec: &PrintTemplateSpec,
    rgba: &[u8],
    width: u32,
    height: u32,
    cmyk: bool,
    contour: Option<&DieCutContourResult>,
    include_cut_page: Option<bool>,
) -> Result<Vec<u8>, MerchCoreError> {
    if width == 0 || height == 0 {
        return Err(MerchCoreError::InvalidInput(
            "PDF image dimensions must be non-zero".to_owned(),
        ));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| MerchCoreError::InvalidInput("PDF buffer size overflow".to_owned()))?;
    if rgba.len() < expected {
        return Err(MerchCoreError::InvalidInput(
            "PDF RGBA buffer too small".to_owned(),
        ));
    }

    let total_w_pt = print_template_total_width_mm(spec) * PT_PER_MM;
    let total_h_pt = print_template_total_height_mm(spec) * PT_PER_MM;
    let bleed_pt = spec.bleed_mm.max(0.0) * PT_PER_MM;
    let has_cut_page = include_cut_page
        .unwrap_or(spec.category == PrintTemplateCategory::Acrylic || contour.is_some());

    let raw_pixels = if cmyk {
        rgba_to_cmyk_bytes(rgba, width as usize, height as usize, true)
    } else {
        build_rgb_bytes(rgba, width as usize, height as usize)
    };
    let compressed = zlib_compress(&raw_pixels)?;
    let color_space = if cmyk { "/DeviceCMYK" } else { "/DeviceRGB" };

    let media_box = format!("[0 0 {} {}]", fmt_num(total_w_pt), fmt_num(total_h_pt));
    let trim_box = format!(
        "[{} {} {} {}]",
        fmt_num(bleed_pt),
        fmt_num(bleed_pt),
        fmt_num((total_w_pt - bleed_pt).max(bleed_pt)),
        fmt_num((total_h_pt - bleed_pt).max(bleed_pt))
    );

    let page1_content = format!(
        "q\n{} 0 0 {} 0 0 cm\n/Im1 Do\nQ\n",
        fmt_num(total_w_pt),
        fmt_num(total_h_pt)
    );
    let kids = if has_cut_page {
        "[5 0 R 7 0 R]"
    } else {
        "[5 0 R]"
    };
    let page_count = if has_cut_page { 2 } else { 1 };

    let mut pdf = PdfBuilder::new();
    pdf.buf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    pdf.begin_obj(1);
    pdf.buf
        .extend_from_slice(b"<< /Type /Catalog /Pages 2 0 R >>");
    pdf.end_obj();

    pdf.begin_obj(2);
    pdf.buf.extend_from_slice(
        format!("<< /Type /Pages /Kids {kids} /Count {page_count} >>").as_bytes(),
    );
    pdf.end_obj();

    pdf.begin_obj(3);
    pdf.buf.extend_from_slice(
        format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace {color_space} /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            compressed.len()
        )
        .as_bytes(),
    );
    pdf.buf.extend_from_slice(&compressed);
    pdf.buf.extend_from_slice(b"\nendstream");
    pdf.end_obj();

    pdf.begin_obj(4);
    pdf.buf
        .extend_from_slice(format!("<< /Length {} >>\nstream\n", page1_content.len()).as_bytes());
    pdf.buf.extend_from_slice(page1_content.as_bytes());
    pdf.buf.extend_from_slice(b"\nendstream");
    pdf.end_obj();

    pdf.begin_obj(5);
    pdf.buf.extend_from_slice(
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox {media_box} /BleedBox {media_box} /TrimBox {trim_box} /Resources << /XObject << /Im1 3 0 R >> >> /Contents 4 0 R >>"
        )
        .as_bytes(),
    );
    pdf.end_obj();

    let mut obj_count = 5;
    if has_cut_page {
        let cut_content = build_cut_page_content(spec, total_w_pt, total_h_pt, contour);
        pdf.begin_obj(6);
        pdf.buf
            .extend_from_slice(format!("<< /Length {} >>\nstream\n", cut_content.len()).as_bytes());
        pdf.buf.extend_from_slice(cut_content.as_bytes());
        pdf.buf.extend_from_slice(b"\nendstream");
        pdf.end_obj();

        pdf.begin_obj(7);
        pdf.buf.extend_from_slice(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox {media_box} /BleedBox {media_box} /TrimBox {trim_box} /Resources << >> /Contents 6 0 R >>"
            )
            .as_bytes(),
        );
        pdf.end_obj();
        obj_count = 7;
    }

    Ok(pdf.finish(1, obj_count))
}
