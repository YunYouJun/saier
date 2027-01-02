//! Print-delivery naming, physical summaries, auto-bleed modes, and print-shop readme notes.
//!
//! Mirrors `packages/print/src/delivery.ts`.

use serde::{Deserialize, Serialize};

use crate::artwork::print_template_pixel_size;
use crate::template::{
    print_template_total_height_mm, print_template_total_width_mm, PrintTemplateSpec,
};

/// Optional automatic bleed extension mode applied before preview and print export.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BleedFillMode {
    #[default]
    None,
    Mirror,
    Edge,
}

impl BleedFillMode {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Mirror => "mirror",
            Self::Edge => "edge",
        }
    }
}

/// Supported print-delivery and prepress export kinds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryKind {
    Print,
    Trim,
    Proof,
    Svg,
    Mockup,
    Bundle,
    Pdf,
    PdfCmyk,
    Psd,
    PsdCmyk,
    WhiteInk,
}

impl DeliveryKind {
    #[must_use]
    pub fn from_str_name(s: &str) -> Self {
        match s {
            "trim" => Self::Trim,
            "proof" => Self::Proof,
            "svg" => Self::Svg,
            "mockup" | "mockup3d" => Self::Mockup,
            "bundle" => Self::Bundle,
            "pdf" => Self::Pdf,
            "pdf_cmyk" => Self::PdfCmyk,
            "psd" => Self::Psd,
            "psd_cmyk" => Self::PsdCmyk,
            "white_ink" => Self::WhiteInk,
            _ => Self::Print,
        }
    }
}

fn fmt_mm(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if (rounded.fract()).abs() < 1e-9 {
        format!("{}", rounded as i64)
    } else {
        let mut s = format!("{rounded:.2}");
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
        s
    }
}

fn sanitize_segment(raw: &str, fallback: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_underscore = false;
    for ch in raw.trim().chars() {
        if ch.is_whitespace() {
            continue;
        }
        let mapped = match ch {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c => c,
        };
        if mapped == '_' {
            if !prev_underscore {
                out.push('_');
            }
            prev_underscore = true;
        } else {
            out.push(mapped);
            prev_underscore = false;
        }
    }
    while out.ends_with('.') {
        out.pop();
    }
    if out.is_empty() {
        fallback.to_owned()
    } else {
        out
    }
}

fn short_template_name(spec: &PrintTemplateSpec) -> String {
    let base = spec.name_zh.split(" (").next().unwrap_or(&spec.name_zh);
    sanitize_segment(base, &spec.id)
}

fn trim_width_mm(spec: &PrintTemplateSpec) -> f64 {
    let spine = spec.spine_width_mm.filter(|&v| v > 0.0).unwrap_or(0.0);
    if spine > 0.0 {
        spec.trim_width_mm * 2.0 + spine
    } else {
        spec.trim_width_mm
    }
}

/// Human-readable one-line dimension summary (e.g. `64 × 64 mm · 756 × 756 px · 300 DPI`).
#[must_use]
pub fn delivery_summary_text(spec: &PrintTemplateSpec) -> String {
    let total_w = print_template_total_width_mm(spec);
    let total_h = print_template_total_height_mm(spec);
    let [pw, ph] = print_template_pixel_size(spec);
    let dpi = spec.dpi.round() as i64;
    format!(
        "{} × {} mm · {pw} × {ph} px · {dpi} DPI",
        fmt_mm(total_w),
        fmt_mm(total_h)
    )
}

/// Build a print-shop-friendly filename that communicates size, bleed, and DPI at a glance.
#[must_use]
pub fn delivery_filename(stem: &str, spec: &PrintTemplateSpec, kind: DeliveryKind) -> String {
    let stripped = match stem.rsplit_once('.') {
        Some((prefix, _)) if !prefix.is_empty() => prefix,
        _ => stem,
    };
    let safe_stem = sanitize_segment(stripped, "saier");
    let name = short_template_name(spec);
    let total_w = print_template_total_width_mm(spec);
    let total_h = print_template_total_height_mm(spec);
    let trim_w = trim_width_mm(spec);
    let trim_h = spec.trim_height_mm;
    let total_tag = format!("{}x{}mm", fmt_mm(total_w), fmt_mm(total_h));
    let trim_tag = format!("{}x{}mm", fmt_mm(trim_w), fmt_mm(trim_h));
    let bleed_tag = if spec.bleed_mm > 0.0 {
        "含出血"
    } else {
        "无出血"
    };
    let dpi = spec.dpi.round() as i64;

    match kind {
        DeliveryKind::Print => {
            format!("{safe_stem}-{name}-送印稿-{bleed_tag}-{total_tag}-{dpi}DPI.png")
        }
        DeliveryKind::Trim => format!("{safe_stem}-{name}-成品图-{trim_tag}-{dpi}DPI.png"),
        DeliveryKind::Proof => format!("{safe_stem}-{name}-校对图-{total_tag}-{dpi}DPI.png"),
        DeliveryKind::Svg => format!("{safe_stem}-{name}-刀模参考线-{total_tag}.svg"),
        DeliveryKind::Mockup => format!("{safe_stem}-{name}-3D样机.png"),
        DeliveryKind::Bundle => format!("{safe_stem}-{name}-送印包-{total_tag}-{dpi}DPI.zip"),
        DeliveryKind::Pdf => format!("{safe_stem}-{name}-送印稿-RGB-{total_tag}-{dpi}DPI.pdf"),
        DeliveryKind::PdfCmyk => {
            format!("{safe_stem}-{name}-送印稿-CMYK-{total_tag}-{dpi}DPI.pdf")
        }
        DeliveryKind::Psd => {
            format!("{safe_stem}-{name}-分层送印稿-RGB-{total_tag}-{dpi}DPI.psd")
        }
        DeliveryKind::PsdCmyk => {
            format!("{safe_stem}-{name}-分层送印稿-CMYK-{total_tag}-{dpi}DPI.psd")
        }
        DeliveryKind::WhiteInk => format!("{safe_stem}-{name}-白墨层-{total_tag}-{dpi}DPI.png"),
    }
}

/// Generate a UTF-8 BOM Chinese specification note bundled inside the delivery ZIP for print shops.
#[must_use]
pub fn print_spec_readme(
    spec: &PrintTemplateSpec,
    bleed_fill: BleedFillMode,
    has_white_ink: bool,
    has_contour: bool,
    files: &[String],
) -> String {
    let total_w = print_template_total_width_mm(spec);
    let total_h = print_template_total_height_mm(spec);
    let trim_w = trim_width_mm(spec);
    let trim_h = spec.trim_height_mm;
    let [pw, ph] = print_template_pixel_size(spec);
    let dpi = spec.dpi.round() as i64;
    let bleed_fill_label = match bleed_fill {
        BleedFillMode::Mirror => "已启用镜像自动补出血",
        BleedFillMode::Edge => "已启用边缘自动补出血",
        BleedFillMode::None => "未启用（按原图构图裁切）",
    };

    let mut lines = vec![
        "云打样制品工坊 · 送印规格说明".to_owned(),
        "================================".to_owned(),
        format!("制品模板：{}（{}）", spec.name_zh, spec.id),
        format!("成品尺寸：{} × {} mm", fmt_mm(trim_w), fmt_mm(trim_h)),
        if spec.bleed_mm > 0.0 {
            format!("出血设置：每侧 {} mm", fmt_mm(spec.bleed_mm))
        } else {
            "出血设置：无出血".to_owned()
        },
        format!("含出血总尺寸：{} × {} mm", fmt_mm(total_w), fmt_mm(total_h)),
        format!("送印像素尺寸：{pw} × {ph} px"),
        format!("分辨率元数据：{dpi} DPI（已写入 PNG pHYs）"),
        "色彩空间：sRGB（如需 CMYK 印刷，请按印厂 ICC 复核或导出 CMYK PDF/PSD）".to_owned(),
        format!(
            "背景模式：{}",
            if spec.transparent_background {
                "透明背景"
            } else {
                "白色不透明背景"
            }
        ),
        format!("自动补出血：{bleed_fill_label}"),
    ];
    if has_white_ink {
        lines.push(
            "白墨说明：已附带自动内缩约 0.15 mm 的白墨参考层 PNG，请印厂按工艺复核。".to_owned(),
        );
    }
    if has_contour {
        lines.push(
            "刀线说明：SVG 文件内含物理毫米尺寸的参考线与透明轮廓刀模线（data-role=\"contour\"）。"
                .to_owned(),
        );
    }
    if !files.is_empty() {
        lines.push(String::new());
        lines.push("压缩包文件清单：".to_owned());
        for f in files {
            lines.push(format!("- {f}"));
        }
    }
    lines.push(String::new());
    lines.push(
        "提示：送印前请与印厂确认裁切误差、材质厚度、挂孔/插槽公差与专色白墨规范。".to_owned(),
    );
    format!("\u{FEFF}{}\r\n", lines.join("\r\n"))
}
