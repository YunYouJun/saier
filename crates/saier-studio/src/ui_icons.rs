use std::collections::HashMap;

use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Response, Shape, Stroke,
    TextureHandle, Ui, Vec2,
};

use saier_studio::controller::ActiveTool;
use saier_studio::decode_png_rgba_bytes;

const YUNHUI_FOREGROUND_ICON_PNG: &[u8] =
    include_bytes!("../assets/AppIcon.icon/Assets/brush-stroke.png");

#[inline]
fn sample_rgba_bilinear(src: &[u8], src_w: u32, src_h: u32, fx: f32, fy: f32) -> [f32; 4] {
    let x0 = (fx.floor() as u32).min(src_w - 1);
    let y0 = (fy.floor() as u32).min(src_h - 1);
    let x1 = (x0 + 1).min(src_w - 1);
    let y1 = (y0 + 1).min(src_h - 1);
    let tx = (fx - x0 as f32).clamp(0.0, 1.0);
    let ty = (fy - y0 as f32).clamp(0.0, 1.0);
    let px = |x: u32, y: u32| -> [f32; 4] {
        let i = ((y * src_w + x) as usize) * 4;
        [
            f32::from(src[i]) / 255.0,
            f32::from(src[i + 1]) / 255.0,
            f32::from(src[i + 2]) / 255.0,
            f32::from(src[i + 3]) / 255.0,
        ]
    };
    let p00 = px(x0, y0);
    let p10 = px(x1, y0);
    let p01 = px(x0, y1);
    let p11 = px(x1, y1);
    let mut out = [0.0_f32; 4];
    for c in 0..4 {
        let top = p00[c] + (p10[c] - p00[c]) * tx;
        let bot = p01[c] + (p11[c] - p01[c]) * tx;
        out[c] = top + (bot - top) * ty;
    }
    out
}

#[inline]
fn pearlescent_backdrop(nx: f32, ny: f32) -> [f32; 3] {
    let top_left_glow = (1.0 - ((nx + 0.55).hypot(ny + 0.55) * 0.70)).clamp(0.0, 1.0);
    let diag_t = ((nx + ny + 2.0) * 0.25).clamp(0.0, 1.0);
    [
        (0.985 - 0.065 * diag_t + 0.02 * top_left_glow).clamp(0.0, 1.0),
        (0.990 - 0.048 * diag_t + 0.018 * top_left_glow).clamp(0.0, 1.0),
        (1.000 - 0.018 * diag_t + 0.012 * top_left_glow).clamp(0.0, 1.0),
    ]
}

fn compose_full_bleed_icon(out_size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let (src_w, src_h, src) = decode_png_rgba_bytes(YUNHUI_FOREGROUND_ICON_PNG)?;
    if src_w < 2 || src_h < 2 || out_size < 2 {
        return None;
    }

    let denom = (out_size - 1) as f32;
    let mut out = vec![0u8; (out_size as usize) * (out_size as usize) * 4];
    for py in 0..out_size {
        let ny = (py as f32 / denom) * 2.0 - 1.0;
        for px_i in 0..out_size {
            let nx = (px_i as f32 / denom) * 2.0 - 1.0;
            let u = (nx * 0.5 + 0.5) * (src_w - 1) as f32;
            let v = (ny * 0.5 + 0.5) * (src_h - 1) as f32;
            let s = sample_rgba_bilinear(&src, src_w, src_h, u, v);
            let sv = ((ny - 0.018) * 0.5 + 0.5).clamp(0.0, 1.0) * (src_h - 1) as f32;
            let s_drop = sample_rgba_bilinear(&src, src_w, src_h, u, sv);
            let bg = pearlescent_backdrop(nx, ny);

            let drop = (s_drop[3] * 0.14).clamp(0.0, 0.14);
            let bg_r = bg[0] * (1.0 - drop);
            let bg_g = bg[1] * (1.0 - drop);
            let bg_b = bg[2] * (1.0 - drop * 0.9);

            let fg_a = s[3].clamp(0.0, 1.0);
            let r = bg_r * (1.0 - fg_a) + s[0] * fg_a;
            let g = bg_g * (1.0 - fg_a) + s[1] * fg_a;
            let b = bg_b * (1.0 - fg_a) + s[2] * fg_a;

            let idx = ((py * out_size + px_i) as usize) * 4;
            out[idx] = (r * 255.0).clamp(0.0, 255.0).round() as u8;
            out[idx + 1] = (g * 255.0).clamp(0.0, 255.0).round() as u8;
            out[idx + 2] = (b * 255.0).clamp(0.0, 255.0).round() as u8;
            out[idx + 3] = 255;
        }
    }
    Some((out_size, out_size, out))
}

fn compose_liquid_glass_icon(
    out_size: u32,
    half_plate: f32,
    translucent_backdrop: bool,
    with_drop_shadow: bool,
) -> Option<(u32, u32, Vec<u8>)> {
    let (src_w, src_h, src) = decode_png_rgba_bytes(YUNHUI_FOREGROUND_ICON_PNG)?;
    if src_w < 2 || src_h < 2 {
        return None;
    }

    let center = (out_size as f32 - 1.0) * 0.5;
    let scale = half_plate / 103.0;
    let squircle_dist = |dx: f32, dy: f32| -> f32 {
        let nx = (dx.abs() / half_plate).powi(5);
        let ny = (dy.abs() / half_plate).powi(5);
        (nx + ny).powf(0.2) * half_plate
    };

    let mut out = vec![0u8; (out_size as usize) * (out_size as usize) * 4];
    for py in 0..out_size {
        let dy = py as f32 - center;
        for px_i in 0..out_size {
            let dx = px_i as f32 - center;
            let d = squircle_dist(dx, dy);
            let aa = 1.35_f32;
            let mask_a = ((half_plate + aa * 0.5 - d) / aa).clamp(0.0, 1.0);

            let shadow_a = if with_drop_shadow {
                let sd = squircle_dist(dx, dy - 3.5 * scale);
                if sd <= half_plate + 18.0 * scale {
                    ((-((sd - (half_plate - 2.0 * scale)).max(0.0)) / (6.5 * scale)).exp() * 0.28)
                        .clamp(0.0, 0.28)
                } else {
                    0.0
                }
            } else {
                0.0
            };

            let (mut rgb, fg_a) = if mask_a > 0.0 {
                let nx = (dx / half_plate).clamp(-1.0, 1.0);
                let ny = (dy / half_plate).clamp(-1.0, 1.0);
                let u = ((nx * 0.49 + 0.5) * (src_w - 1) as f32).clamp(0.0, (src_w - 1) as f32);
                let v = ((ny * 0.49 + 0.5) * (src_h - 1) as f32).clamp(0.0, (src_h - 1) as f32);
                let s = sample_rgba_bilinear(&src, src_w, src_h, u, v);
                let subject_mask = s[3].clamp(0.0, 1.0);

                let [glass_r, glass_g, glass_b] = pearlescent_backdrop(nx, ny);
                let bg_alpha = if translucent_backdrop {
                    (0.86 + 0.07 * (1.0 - ny) * 0.5).clamp(0.84, 0.94)
                } else {
                    0.96
                };

                let mut r = glass_r * (1.0 - subject_mask) + s[0] * subject_mask;
                let mut g = glass_g * (1.0 - subject_mask) + s[1] * subject_mask;
                let mut b = glass_b * (1.0 - subject_mask) + s[2] * subject_mask;

                // 1. Curved Liquid Glass dome caustic sheen across upper lens
                let dome_curve = ny + 0.22 - nx * nx * 0.26;
                let dome_sheen = if dome_curve < 0.0 {
                    ((-dome_curve).min(0.85) * 0.14 * (1.0 - 0.65 * subject_mask)).clamp(0.0, 0.14)
                } else {
                    0.0
                };
                r = (r + dome_sheen).min(1.0);
                g = (g + dome_sheen * 1.02).min(1.0);
                b = (b + dome_sheen * 1.06).min(1.0);

                // 2. Inner glass bevel refraction (2..10px inside squircle edge)
                let in_dist = (half_plate - d).max(0.0);
                let radial_len = nx.hypot(ny).max(1e-4);
                let l_dot = ((-nx * 0.68 - ny * 0.73) / radial_len).clamp(-1.0, 1.0);
                if in_dist < 10.0 * scale {
                    let bevel_t = (1.0 - in_dist / (10.0 * scale)).powi(2);
                    if l_dot > 0.0 {
                        let lift = bevel_t * l_dot * 0.22;
                        r = (r + lift).min(1.0);
                        g = (g + lift).min(1.0);
                        b = (b + lift * 1.06).min(1.0);
                    } else {
                        let shade = bevel_t * (-l_dot) * 0.07;
                        r = (r - shade).max(0.0);
                        g = (g - shade * 0.9).max(0.0);
                        b = (b - shade * 0.6).max(0.0);
                    }
                }

                // 3. Fresnel specular & subtle prismatic dispersion rim along edge
                let rim_w = (1.0 - ((in_dist / (2.1 * scale)).clamp(0.0, 1.0))).powi(2);
                if rim_w > 0.0 {
                    if l_dot >= 0.0 {
                        let spec = rim_w * (0.28 + 0.72 * l_dot) * 0.85;
                        r = r * (1.0 - spec) + 1.0 * spec;
                        g = g * (1.0 - spec) + 1.0 * spec;
                        b = b * (1.0 - spec) + 1.0 * spec;
                    } else {
                        let bounce = rim_w * (-l_dot) * 0.36;
                        r = r * (1.0 - bounce) + 0.88 * bounce;
                        g = g * (1.0 - bounce) + 0.94 * bounce;
                        b = b * (1.0 - bounce) + 1.00 * bounce;
                    }
                }

                let plate_a = (bg_alpha * (1.0 - subject_mask) + subject_mask) * mask_a;
                ([r, g, b], plate_a.clamp(0.0, 1.0))
            } else {
                ([0.0, 0.0, 0.0], 0.0)
            };

            let out_a = fg_a + shadow_a * (1.0 - fg_a);
            let idx = ((py * out_size + px_i) as usize) * 4;
            if out_a > 1e-4 {
                rgb[0] = (rgb[0] * fg_a / out_a).clamp(0.0, 1.0);
                rgb[1] = (rgb[1] * fg_a / out_a).clamp(0.0, 1.0);
                rgb[2] = (rgb[2] * fg_a / out_a).clamp(0.0, 1.0);
                out[idx] = (rgb[0] * 255.0).round() as u8;
                out[idx + 1] = (rgb[1] * 255.0).round() as u8;
                out[idx + 2] = (rgb[2] * 255.0).round() as u8;
                out[idx + 3] = (out_a * 255.0).clamp(0.0, 255.0).round() as u8;
            }
        }
    }
    Some((out_size, out_size, out))
}

/// Returns the crisp 2x Retina Liquid Glass YunHui toolbar icon (`128x128` squircle lens).
#[must_use]
pub fn decode_yunhui_icon_rgba() -> Option<(u32, u32, Vec<u8>)> {
    compose_liquid_glass_icon(128, 60.0, false, false)
}

/// Returns a Dock/window icon (`512x512` full-bleed square on macOS so Tahoe clips it once;
/// `256x256` squircle on other platforms).
#[must_use]
pub fn decode_yunhui_dock_icon_rgba() -> Option<(u32, u32, Vec<u8>)> {
    #[cfg(target_os = "macos")]
    {
        compose_full_bleed_icon(512)
    }
    #[cfg(not(target_os = "macos"))]
    {
        compose_liquid_glass_icon(256, 103.0, true, true)
    }
}

/// Generates a full-bleed `1024x1024` fallback icon for macOS `.icns` packaging without `actool`.
#[must_use]
pub fn decode_yunhui_bundle_icon_rgba() -> Option<(u32, u32, Vec<u8>)> {
    compose_full_bleed_icon(1024)
}

/// Exports the `1024x1024` Liquid Glass bundle icon as an 8-bit RGBA PNG at `path`.
pub fn write_yunhui_bundle_icon_png(
    path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let (w, h, rgba) =
        decode_yunhui_bundle_icon_rgba().ok_or("failed to decode YunHui bundle icon")?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let file = std::fs::File::create(path)?;
    let writer = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header()?;
    png_writer.write_image_data(&rgba)?;
    Ok(())
}

/// Minimal geometric vector icon set for SAI2 / CSP PC Studio HUD controls.
#[allow(dead_code)]
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum IconKind {
    Pen,
    BinaryPen,
    Pencil,
    Marker,
    Watercolor,
    Airbrush,
    Smudge,
    Blur,
    Liquify,
    Eraser,
    FloodFill,
    LassoFill,
    VectorEraser,
    VectorCurve,
    VectorLine,
    VectorEdit,
    VectorPressure,
    Gradient,
    Text,
    Eyedropper,
    SelectRect,
    SelectEllipse,
    SelectLasso,
    MagicWand,
    SelectionPen,
    SelectionEraser,
    Transform,
    Plugins,
    BrushStudio,
    Layers,
    Undo,
    Redo,
    FlipH,
    RotateReset,
    Grid,
    Save,
    Open,
    Timelapse,
    Sparkles,
    Sun,
    Moon,
    Immersive,
    Eye,
    EyeOff,
    Plus,
    Trash,
    MergeDown,
    ArrowUp,
    ArrowDown,
    ClipMask,
    LockAlpha,
    ClearLayer,
    TransparentChecker,
    Menu,
    Folder,
    PanelLeft,
    PanelRight,
    Cube3D,
    Perspective,
    RoundBrush,
    FlatBrush,
    PaletteKnife,
    Calligraphy,
    Charcoal,
    Crayon,
    Spray,
    Star,
    Leaf,
    Heart,
}

pub struct BrushIconPreset {
    pub id: &'static str,
    pub label_zh: &'static str,
    pub label_en: &'static str,
    pub kind: IconKind,
}

pub const BRUSH_ICON_PRESETS: &[BrushIconPreset] = &[
    BrushIconPreset {
        id: "pen",
        label_zh: "勾线笔",
        label_en: "Pen",
        kind: IconKind::Pen,
    },
    BrushIconPreset {
        id: "pencil",
        label_zh: "铅笔",
        label_en: "Pencil",
        kind: IconKind::Pencil,
    },
    BrushIconPreset {
        id: "marker",
        label_zh: "马克笔",
        label_en: "Marker",
        kind: IconKind::Marker,
    },
    BrushIconPreset {
        id: "watercolor",
        label_zh: "水彩",
        label_en: "Watercolor",
        kind: IconKind::Watercolor,
    },
    BrushIconPreset {
        id: "airbrush",
        label_zh: "喷枪",
        label_en: "Airbrush",
        kind: IconKind::Airbrush,
    },
    BrushIconPreset {
        id: "smudge",
        label_zh: "涂抹",
        label_en: "Smudge",
        kind: IconKind::Smudge,
    },
    BrushIconPreset {
        id: "blur",
        label_zh: "模糊",
        label_en: "Blur",
        kind: IconKind::Blur,
    },
    BrushIconPreset {
        id: "eraser",
        label_zh: "橡皮",
        label_en: "Eraser",
        kind: IconKind::Eraser,
    },
    BrushIconPreset {
        id: "round-brush",
        label_zh: "圆头画笔",
        label_en: "Round Brush",
        kind: IconKind::RoundBrush,
    },
    BrushIconPreset {
        id: "flat-brush",
        label_zh: "平头油画刷",
        label_en: "Flat Brush",
        kind: IconKind::FlatBrush,
    },
    BrushIconPreset {
        id: "palette-knife",
        label_zh: "油画刮刀",
        label_en: "Palette Knife",
        kind: IconKind::PaletteKnife,
    },
    BrushIconPreset {
        id: "calligraphy",
        label_zh: "书法毛笔",
        label_en: "Calligraphy",
        kind: IconKind::Calligraphy,
    },
    BrushIconPreset {
        id: "charcoal",
        label_zh: "木炭条",
        label_en: "Charcoal",
        kind: IconKind::Charcoal,
    },
    BrushIconPreset {
        id: "crayon",
        label_zh: "蜡笔",
        label_en: "Crayon",
        kind: IconKind::Crayon,
    },
    BrushIconPreset {
        id: "spray",
        label_zh: "飞溅喷点",
        label_en: "Spray",
        kind: IconKind::Spray,
    },
    BrushIconPreset {
        id: "star",
        label_zh: "星光特效",
        label_en: "Star",
        kind: IconKind::Star,
    },
    BrushIconPreset {
        id: "leaf",
        label_zh: "叶脉笔刷",
        label_en: "Leaf",
        kind: IconKind::Leaf,
    },
    BrushIconPreset {
        id: "heart",
        label_zh: "爱心印章",
        label_en: "Heart",
        kind: IconKind::Heart,
    },
];

#[must_use]
pub fn icon_kind_from_id(id: &str) -> Option<IconKind> {
    match id {
        "pen" => Some(IconKind::Pen),
        "binary-pen" => Some(IconKind::BinaryPen),
        "pencil" => Some(IconKind::Pencil),
        "marker" => Some(IconKind::Marker),
        "watercolor" => Some(IconKind::Watercolor),
        "airbrush" => Some(IconKind::Airbrush),
        "smudge" => Some(IconKind::Smudge),
        "blur" => Some(IconKind::Blur),
        "liquify" => Some(IconKind::Liquify),
        "eraser" => Some(IconKind::Eraser),
        "flood-fill" => Some(IconKind::FloodFill),
        "lasso-fill" => Some(IconKind::LassoFill),
        "vector-eraser" => Some(IconKind::VectorEraser),
        "vector-curve" => Some(IconKind::VectorCurve),
        "vector-line" => Some(IconKind::VectorLine),
        "vector-edit" => Some(IconKind::VectorEdit),
        "vector-pressure" => Some(IconKind::VectorPressure),
        "gradient" => Some(IconKind::Gradient),
        "text" => Some(IconKind::Text),
        "eyedropper" => Some(IconKind::Eyedropper),
        "select-rect" => Some(IconKind::SelectRect),
        "select-ellipse" => Some(IconKind::SelectEllipse),
        "select-lasso" => Some(IconKind::SelectLasso),
        "magic-wand" => Some(IconKind::MagicWand),
        "selection-pen" => Some(IconKind::SelectionPen),
        "selection-eraser" => Some(IconKind::SelectionEraser),
        "round-brush" => Some(IconKind::RoundBrush),
        "flat-brush" => Some(IconKind::FlatBrush),
        "palette-knife" => Some(IconKind::PaletteKnife),
        "calligraphy" => Some(IconKind::Calligraphy),
        "charcoal" => Some(IconKind::Charcoal),
        "crayon" => Some(IconKind::Crayon),
        "spray" => Some(IconKind::Spray),
        "star" => Some(IconKind::Star),
        "leaf" => Some(IconKind::Leaf),
        "heart" => Some(IconKind::Heart),
        _ => None,
    }
}

/// Renders either a built-in vector icon, a `glyph:<text>` badge, or a loaded `custom:<id>` PNG texture.
pub fn paint_brush_icon(
    painter: &Painter,
    rect: Rect,
    icon_id: &str,
    custom_textures: &HashMap<String, TextureHandle>,
    color: Color32,
    stroke_w: f32,
) {
    if icon_id.starts_with("custom:") {
        if let Some(tex) = custom_textures.get(icon_id) {
            let icon_rect = rect.shrink(3.0);
            painter.image(
                tex.id(),
                icon_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            return;
        }
    }
    if let Some(raw_glyph) = icon_id.strip_prefix("glyph:") {
        let trimmed: String = raw_glyph.trim().chars().take(2).collect();
        if !trimmed.is_empty() {
            let font_sz = (rect.height() * 0.56).clamp(10.0, 20.0);
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                trimmed,
                FontId::proportional(font_sz),
                color,
            );
            return;
        }
    }
    let kind = icon_kind_from_id(icon_id).unwrap_or(IconKind::Pen);
    paint_icon(painter, rect, kind, color, stroke_w);
}

#[allow(dead_code)]
#[must_use]
pub const fn tool_icon(tool: ActiveTool) -> IconKind {
    match tool {
        ActiveTool::Pen => IconKind::Pen,
        ActiveTool::BinaryPen => IconKind::BinaryPen,
        ActiveTool::Pencil => IconKind::Pencil,
        ActiveTool::Marker => IconKind::Marker,
        ActiveTool::Watercolor => IconKind::Watercolor,
        ActiveTool::Airbrush => IconKind::Airbrush,
        ActiveTool::Smudge => IconKind::Smudge,
        ActiveTool::Blur => IconKind::Blur,
        ActiveTool::Liquify => IconKind::Liquify,
        ActiveTool::Eraser => IconKind::Eraser,
        ActiveTool::FloodFill => IconKind::FloodFill,
        ActiveTool::LassoFill => IconKind::LassoFill,
        ActiveTool::VectorIntersectionEraser => IconKind::VectorEraser,
        ActiveTool::VectorCurve => IconKind::VectorCurve,
        ActiveTool::VectorLine => IconKind::VectorLine,
        ActiveTool::VectorEdit => IconKind::VectorEdit,
        ActiveTool::VectorPressure => IconKind::VectorPressure,
        ActiveTool::Gradient => IconKind::Gradient,
        ActiveTool::Text => IconKind::Text,
        ActiveTool::Eyedropper => IconKind::Eyedropper,
        ActiveTool::SelectRect => IconKind::SelectRect,
        ActiveTool::SelectEllipse => IconKind::SelectEllipse,
        ActiveTool::SelectLasso => IconKind::SelectLasso,
        ActiveTool::MagicWand => IconKind::MagicWand,
        ActiveTool::SelectionPen => IconKind::SelectionPen,
        ActiveTool::SelectionEraser => IconKind::SelectionEraser,
    }
}

/// Renders a crisp 18-24px geometric vector icon centered inside `rect`.
pub fn paint_icon(painter: &Painter, rect: Rect, kind: IconKind, color: Color32, stroke_w: f32) {
    let s = rect.width().min(rect.height()) * 0.38;
    let c = rect.center();
    let stroke = Stroke::new(stroke_w, color);
    let pt = |nx: f32, ny: f32| Pos2::new(c.x + nx * s, c.y + ny * s);

    match kind {
        IconKind::Pen | IconKind::BrushStudio => {
            // Fountain nib pointing bottom-left -> top-right
            let tip = pt(-0.85, 0.85);
            let left = pt(-0.35, -0.05);
            let top = pt(0.75, -0.75);
            let right = pt(0.05, 0.35);
            painter.add(Shape::closed_line(vec![tip, left, top, right], stroke));
            painter.line_segment([tip, pt(-0.15, 0.15)], stroke);
            painter.circle_filled(pt(-0.12, 0.12), stroke_w * 0.9, color);
        }
        IconKind::BinaryPen => {
            // Pixel-crisp staircase pen
            painter.rect_filled(
                Rect::from_center_size(pt(-0.45, 0.45), Vec2::splat(s * 0.45)),
                CornerRadius::ZERO,
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(pt(0.0, 0.0), Vec2::splat(s * 0.45)),
                CornerRadius::ZERO,
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(pt(0.45, -0.45), Vec2::splat(s * 0.45)),
                CornerRadius::ZERO,
                color,
            );
        }
        IconKind::Pencil => {
            // Sharp diagonal graphite pencil
            let tip = pt(-0.85, 0.85);
            let a = pt(-0.45, 0.15);
            let b = pt(0.55, -0.85);
            let d = pt(0.85, -0.55);
            let e = pt(-0.15, 0.45);
            painter.add(Shape::closed_line(vec![tip, a, b, d, e], stroke));
            painter.line_segment([a, e], stroke);
        }
        IconKind::Marker => {
            // Chisel tip marker
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.75, 0.85),
                    pt(-0.75, 0.45),
                    pt(0.35, -0.75),
                    pt(0.80, -0.30),
                    pt(-0.30, 0.85),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.48, 0.22), pt(-0.08, 0.62)], stroke);
        }
        IconKind::Watercolor => {
            // Water droplet + soft tip wave
            painter.add(Shape::closed_line(
                vec![
                    pt(0.0, -0.88),
                    pt(0.62, 0.05),
                    pt(0.50, 0.62),
                    pt(0.0, 0.82),
                    pt(-0.50, 0.62),
                    pt(-0.62, 0.05),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.22, 0.25), pt(0.22, 0.40)], stroke);
        }
        IconKind::Airbrush => {
            // Nozzle + spray mist dots
            painter.line_segment([pt(-0.8, 0.7), pt(-0.15, 0.05)], stroke);
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.35, -0.15), pt(-0.02, 0.18)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            for (dx, dy, r) in [
                (0.25, -0.25, 1.4),
                (0.55, -0.50, 1.2),
                (0.60, -0.10, 1.3),
                (0.35, 0.15, 1.1),
                (0.75, -0.35, 1.0),
            ] {
                painter.circle_filled(pt(dx, dy), r, color);
            }
        }
        IconKind::Smudge => {
            // Finger/blending curve trail
            painter.add(Shape::line(
                vec![
                    pt(-0.75, 0.65),
                    pt(-0.25, -0.15),
                    pt(0.20, 0.30),
                    pt(0.75, -0.55),
                ],
                stroke,
            ));
            painter.circle_stroke(pt(0.75, -0.55), s * 0.20, stroke);
        }
        IconKind::Blur => {
            // Soft water-drop blur lens
            painter.add(Shape::closed_line(
                vec![
                    pt(0.0, -0.82),
                    pt(0.58, 0.08),
                    pt(0.45, 0.62),
                    pt(0.0, 0.80),
                    pt(-0.45, 0.62),
                    pt(-0.58, 0.08),
                ],
                stroke,
            ));
            painter.circle_stroke(pt(0.0, 0.25), s * 0.24, stroke);
        }
        IconKind::Liquify => {
            painter.circle_stroke(c, s * 0.72, stroke);
            painter.add(Shape::line(
                vec![
                    pt(-0.45, 0.25),
                    pt(-0.15, -0.35),
                    pt(0.20, 0.25),
                    pt(0.50, -0.25),
                ],
                stroke,
            ));
        }
        IconKind::Eraser => {
            // Tilted beveled eraser block
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.80, 0.35),
                    pt(0.15, -0.75),
                    pt(0.80, -0.15),
                    pt(-0.15, 0.80),
                    pt(-0.65, 0.80),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.32, 0.05), pt(0.25, 0.50)], stroke);
        }
        IconKind::FloodFill => {
            // Paint bucket pouring drop
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.65, 0.05),
                    pt(-0.05, -0.65),
                    pt(0.65, 0.05),
                    pt(0.05, 0.72),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.78, 0.05), pt(0.55, 0.05)], stroke);
            painter.circle_filled(pt(0.68, 0.58), stroke_w * 1.4, color);
        }
        IconKind::VectorEraser => {
            // Intersecting lines + cut mark
            painter.line_segment([pt(-0.75, -0.35), pt(0.75, -0.35)], stroke);
            painter.line_segment([pt(0.15, -0.80), pt(0.15, 0.15)], stroke);
            painter.line_segment([pt(-0.15, 0.30), pt(0.45, 0.80)], stroke);
            painter.line_segment([pt(0.45, 0.30), pt(-0.15, 0.80)], stroke);
        }
        IconKind::VectorCurve => {
            painter.add(Shape::line(
                vec![
                    pt(-0.75, 0.60),
                    pt(-0.20, -0.60),
                    pt(0.35, 0.45),
                    pt(0.78, -0.45),
                ],
                stroke,
            ));
            painter.circle_filled(pt(-0.75, 0.60), stroke_w * 1.3, color);
            painter.circle_filled(pt(0.78, -0.45), stroke_w * 1.3, color);
        }
        IconKind::VectorLine => {
            painter.line_segment([pt(-0.75, 0.55), pt(-0.15, -0.55)], stroke);
            painter.line_segment([pt(-0.15, -0.55), pt(0.30, 0.35)], stroke);
            painter.line_segment([pt(0.30, 0.35), pt(0.78, -0.45)], stroke);
            for p in [
                pt(-0.75, 0.55),
                pt(-0.15, -0.55),
                pt(0.30, 0.35),
                pt(0.78, -0.45),
            ] {
                painter.rect_filled(
                    Rect::from_center_size(p, Vec2::splat(s * 0.32)),
                    CornerRadius::ZERO,
                    color,
                );
            }
        }
        IconKind::VectorEdit => {
            painter.line_segment([pt(-0.75, 0.55), pt(0.0, -0.45)], stroke);
            painter.line_segment([pt(0.0, -0.45), pt(0.75, 0.35)], stroke);
            painter.rect_filled(
                Rect::from_center_size(pt(0.0, -0.45), Vec2::splat(s * 0.48)),
                CornerRadius::same(1),
                color,
            );
        }
        IconKind::VectorPressure => {
            painter.line_segment(
                [pt(-0.75, 0.45), pt(0.75, -0.45)],
                Stroke::new(stroke_w * 0.8, color),
            );
            painter.line_segment(
                [pt(-0.20, 0.12), pt(0.35, -0.21)],
                Stroke::new(stroke_w * 2.6, color),
            );
            painter.circle_stroke(pt(0.08, -0.05), s * 0.30, stroke);
        }
        IconKind::Gradient => {
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.75, -0.55), pt(0.75, 0.55)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_filled(
                Rect::from_min_max(pt(-0.72, -0.52), pt(0.0, 0.52)),
                CornerRadius::ZERO,
                color.gamma_multiply(0.5),
            );
        }
        IconKind::Text => {
            painter.line_segment([pt(-0.65, -0.65), pt(0.65, -0.65)], stroke);
            painter.line_segment([pt(0.0, -0.65), pt(0.0, 0.72)], stroke);
            painter.line_segment([pt(-0.28, 0.72), pt(0.28, 0.72)], stroke);
        }
        IconKind::SelectionPen => {
            painter.circle_stroke(c, s * 0.58, stroke);
            painter.line_segment([pt(-0.3, 0.0), pt(0.3, 0.0)], stroke);
            painter.line_segment([pt(0.0, -0.3), pt(0.0, 0.3)], stroke);
        }
        IconKind::SelectionEraser => {
            painter.circle_stroke(c, s * 0.58, stroke);
            painter.line_segment([pt(-0.3, 0.0), pt(0.3, 0.0)], stroke);
        }
        IconKind::Eyedropper => {
            // Pipette diagonal
            painter.line_segment([pt(-0.80, 0.80), pt(-0.35, 0.65)], stroke);
            painter.line_segment([pt(-0.35, 0.65), pt(0.40, -0.10)], stroke);
            painter.line_segment([pt(-0.80, 0.80), pt(-0.65, 0.35)], stroke);
            painter.line_segment([pt(-0.65, 0.35), pt(0.10, -0.40)], stroke);
            painter.line_segment([pt(-0.05, -0.55), pt(0.55, 0.05)], stroke);
            painter.circle_stroke(pt(0.52, -0.52), s * 0.28, stroke);
        }
        IconKind::Layers => {
            // 3 stacked diamonds
            for (oy, fill) in [(-0.42, true), (0.0, false), (0.42, false)] {
                let pts = vec![
                    pt(0.0, oy - 0.32),
                    pt(0.82, oy),
                    pt(0.0, oy + 0.32),
                    pt(-0.82, oy),
                ];
                if fill {
                    painter.add(Shape::closed_line(pts, stroke));
                } else {
                    painter.add(Shape::line(vec![pts[3], pts[2], pts[1]], stroke));
                }
            }
        }
        IconKind::Undo => {
            painter.add(Shape::line(
                vec![
                    pt(-0.75, -0.20),
                    pt(0.35, -0.20),
                    pt(0.75, 0.15),
                    pt(0.45, 0.55),
                    pt(-0.20, 0.55),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.75, -0.20), pt(-0.35, -0.58)], stroke);
            painter.line_segment([pt(-0.75, -0.20), pt(-0.35, 0.18)], stroke);
        }
        IconKind::Redo => {
            painter.add(Shape::line(
                vec![
                    pt(0.75, -0.20),
                    pt(-0.35, -0.20),
                    pt(-0.75, 0.15),
                    pt(-0.45, 0.55),
                    pt(0.20, 0.55),
                ],
                stroke,
            ));
            painter.line_segment([pt(0.75, -0.20), pt(0.35, -0.58)], stroke);
            painter.line_segment([pt(0.75, -0.20), pt(0.35, 0.18)], stroke);
        }
        IconKind::FlipH => {
            painter.line_segment([pt(0.0, -0.82), pt(0.0, 0.82)], stroke);
            painter.add(Shape::closed_line(
                vec![pt(-0.25, -0.50), pt(-0.82, 0.45), pt(-0.25, 0.45)],
                stroke,
            ));
            painter.add(Shape::closed_line(
                vec![pt(0.25, -0.50), pt(0.82, 0.45), pt(0.25, 0.45)],
                stroke,
            ));
        }
        IconKind::RotateReset => {
            painter.circle_stroke(c, s * 0.65, stroke);
            painter.line_segment([pt(0.35, -0.80), pt(0.68, -0.42)], stroke);
            painter.line_segment([pt(0.30, -0.30), pt(0.68, -0.42)], stroke);
        }
        IconKind::Grid => {
            for v in [-0.32, 0.32] {
                painter.line_segment([pt(v, -0.78), pt(v, 0.78)], stroke);
                painter.line_segment([pt(-0.78, v), pt(0.78, v)], stroke);
            }
        }
        IconKind::Save => {
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.72, -0.72), pt(0.72, 0.72)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.38, -0.72), pt(0.38, -0.18)),
                CornerRadius::same(1),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        IconKind::Open | IconKind::Folder => {
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.80, -0.55),
                    pt(-0.15, -0.55),
                    pt(0.05, -0.32),
                    pt(0.80, -0.32),
                    pt(0.80, 0.62),
                    pt(-0.80, 0.62),
                ],
                stroke,
            ));
        }
        IconKind::Timelapse => {
            painter.circle_stroke(c, s * 0.72, stroke);
            painter.circle_filled(c, s * 0.28, color);
        }
        IconKind::Sparkles => {
            painter.line_segment([pt(0.0, -0.82), pt(0.0, 0.82)], stroke);
            painter.line_segment([pt(-0.82, 0.0), pt(0.82, 0.0)], stroke);
            painter.line_segment([pt(0.45, -0.65), pt(0.65, -0.45)], stroke);
            painter.line_segment([pt(0.65, -0.65), pt(0.45, -0.45)], stroke);
        }
        IconKind::Sun => {
            painter.circle_stroke(c, s * 0.36, stroke);
            for (dx, dy) in [
                (0.0, -1.0),
                (0.0, 1.0),
                (-1.0, 0.0),
                (1.0, 0.0),
                (0.7, 0.7),
                (-0.7, -0.7),
                (0.7, -0.7),
                (-0.7, 0.7),
            ] {
                painter.line_segment([pt(dx * 0.56, dy * 0.56), pt(dx * 0.84, dy * 0.84)], stroke);
            }
        }
        IconKind::Moon => {
            painter.add(Shape::line(
                vec![
                    pt(0.15, -0.75),
                    pt(-0.45, -0.45),
                    pt(-0.62, 0.15),
                    pt(-0.20, 0.68),
                    pt(0.48, 0.68),
                    pt(0.75, 0.25),
                    pt(0.20, 0.12),
                    pt(0.08, -0.32),
                    pt(0.15, -0.75),
                ],
                stroke,
            ));
        }
        IconKind::Immersive => {
            // Four outward corners
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                painter.line_segment([pt(sx * 0.75, sy * 0.32), pt(sx * 0.75, sy * 0.75)], stroke);
                painter.line_segment([pt(sx * 0.32, sy * 0.75), pt(sx * 0.75, sy * 0.75)], stroke);
            }
        }
        IconKind::Eye => {
            painter.add(Shape::line(
                vec![
                    pt(-0.82, 0.0),
                    pt(0.0, -0.52),
                    pt(0.82, 0.0),
                    pt(0.0, 0.52),
                    pt(-0.82, 0.0),
                ],
                stroke,
            ));
            painter.circle_filled(c, s * 0.24, color);
        }
        IconKind::EyeOff => {
            painter.add(Shape::line(
                vec![pt(-0.75, -0.05), pt(0.0, 0.35), pt(0.75, -0.05)],
                stroke,
            ));
            painter.line_segment([pt(-0.70, 0.60), pt(0.70, -0.60)], stroke);
        }
        IconKind::Plus => {
            painter.line_segment([pt(-0.65, 0.0), pt(0.65, 0.0)], stroke);
            painter.line_segment([pt(0.0, -0.65), pt(0.0, 0.65)], stroke);
        }
        IconKind::Trash => {
            painter.line_segment([pt(-0.68, -0.45), pt(0.68, -0.45)], stroke);
            painter.line_segment([pt(-0.28, -0.72), pt(0.28, -0.72)], stroke);
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.50, -0.45), pt(0.50, 0.72)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        IconKind::MergeDown => {
            painter.line_segment([pt(0.0, -0.75), pt(0.0, 0.30)], stroke);
            painter.line_segment([pt(-0.38, -0.08), pt(0.0, 0.30)], stroke);
            painter.line_segment([pt(0.38, -0.08), pt(0.0, 0.30)], stroke);
            painter.line_segment([pt(-0.68, 0.65), pt(0.68, 0.65)], stroke);
        }
        IconKind::ArrowUp => {
            painter.line_segment([pt(0.0, 0.68), pt(0.0, -0.62)], stroke);
            painter.line_segment([pt(-0.45, -0.15), pt(0.0, -0.62)], stroke);
            painter.line_segment([pt(0.45, -0.15), pt(0.0, -0.62)], stroke);
        }
        IconKind::ArrowDown => {
            painter.line_segment([pt(0.0, -0.68), pt(0.0, 0.62)], stroke);
            painter.line_segment([pt(-0.45, 0.15), pt(0.0, 0.62)], stroke);
            painter.line_segment([pt(0.45, 0.15), pt(0.0, 0.62)], stroke);
        }
        IconKind::ClipMask => {
            painter.add(Shape::line(
                vec![pt(-0.55, -0.60), pt(-0.55, 0.25), pt(0.55, 0.25)],
                stroke,
            ));
            painter.line_segment([pt(0.22, -0.08), pt(0.55, 0.25)], stroke);
            painter.line_segment([pt(0.22, 0.58), pt(0.55, 0.25)], stroke);
        }
        IconKind::LockAlpha => {
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.55, -0.10), pt(0.55, 0.72)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.add(Shape::line(
                vec![
                    pt(-0.32, -0.10),
                    pt(-0.32, -0.52),
                    pt(0.0, -0.72),
                    pt(0.32, -0.52),
                    pt(0.32, -0.10),
                ],
                stroke,
            ));
        }
        IconKind::ClearLayer => {
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.68, -0.68), pt(0.68, 0.68)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pt(-0.35, -0.35), pt(0.35, 0.35)], stroke);
            painter.line_segment([pt(0.35, -0.35), pt(-0.35, 0.35)], stroke);
        }
        IconKind::TransparentChecker => {
            paint_checker_circle(painter, c, s * 0.76, color);
        }
        IconKind::Menu => {
            for y in [-0.48, 0.0, 0.48] {
                painter.line_segment([pt(-0.68, y), pt(0.68, y)], stroke);
            }
        }
        IconKind::PanelLeft => {
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.78, -0.68), pt(0.78, 0.68)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pt(-0.24, -0.68), pt(-0.24, 0.68)], stroke);
        }
        IconKind::SelectRect => {
            // Dashed selection rectangle
            for &x in &[-0.65_f32, 0.0, 0.40] {
                let x_end = (x + 0.30).min(0.68);
                painter.line_segment([pt(x, -0.68), pt(x_end, -0.68)], stroke);
                painter.line_segment([pt(x, 0.68), pt(x_end, 0.68)], stroke);
            }
            for &y in &[-0.65_f32, 0.0, 0.40] {
                let y_end = (y + 0.30).min(0.68);
                painter.line_segment([pt(-0.68, y), pt(-0.68, y_end)], stroke);
                painter.line_segment([pt(0.68, y), pt(0.68, y_end)], stroke);
            }
        }
        IconKind::SelectEllipse => {
            // Dashed elliptical selection ring
            for i in 0..8usize {
                let a0 = (i as f32) * std::f32::consts::TAU / 8.0;
                let a1 = a0 + std::f32::consts::TAU / 14.0;
                painter.line_segment(
                    [
                        pt(a0.cos() * 0.72, a0.sin() * 0.56),
                        pt(a1.cos() * 0.72, a1.sin() * 0.56),
                    ],
                    stroke,
                );
            }
        }
        IconKind::LassoFill => {
            let loop_pts = vec![
                pt(-0.72, -0.10),
                pt(-0.42, -0.68),
                pt(0.32, -0.72),
                pt(0.75, -0.20),
                pt(0.55, 0.38),
                pt(-0.20, 0.45),
            ];
            let fill = Color32::from_rgba_unmultiplied(
                color.r(),
                color.g(),
                color.b(),
                (u16::from(color.a()) * 90 / 255) as u8,
            );
            painter.add(Shape::convex_polygon(loop_pts, fill, stroke));
            painter.circle_filled(pt(-0.22, 0.55), s * 0.16, color);
            painter.line_segment([pt(-0.22, 0.71), pt(-0.22, 0.90)], stroke);
        }
        IconKind::SelectLasso => {
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.72, -0.10),
                    pt(-0.42, -0.68),
                    pt(0.32, -0.72),
                    pt(0.75, -0.20),
                    pt(0.55, 0.38),
                    pt(-0.20, 0.45),
                ],
                stroke,
            ));
            painter.circle_stroke(pt(-0.22, 0.55), s * 0.16, stroke);
            painter.line_segment([pt(-0.22, 0.71), pt(-0.22, 0.90)], stroke);
        }
        IconKind::MagicWand => {
            painter.line_segment([pt(-0.75, 0.75), pt(0.28, -0.28)], stroke);
            painter.line_segment([pt(0.45, -0.82), pt(0.45, -0.22)], stroke);
            painter.line_segment([pt(0.15, -0.52), pt(0.75, -0.52)], stroke);
            painter.line_segment([pt(0.24, -0.73), pt(0.66, -0.31)], stroke);
            painter.line_segment([pt(0.66, -0.73), pt(0.24, -0.31)], stroke);
        }
        IconKind::Transform => {
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.62, -0.62), pt(0.62, 0.62)),
                CornerRadius::ZERO,
                stroke,
                egui::StrokeKind::Inside,
            );
            for (hx, hy) in [(-0.62, -0.62), (0.62, -0.62), (0.62, 0.62), (-0.62, 0.62)] {
                painter.rect_filled(
                    Rect::from_center_size(pt(hx, hy), Vec2::splat(s * 0.34)),
                    CornerRadius::same(1),
                    color,
                );
            }
        }
        IconKind::Plugins => {
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.72, -0.25), pt(0.18, 0.65)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.18, -0.65), pt(0.72, 0.25)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        IconKind::PanelRight => {
            painter.rect_stroke(
                Rect::from_min_max(pt(-0.78, -0.68), pt(0.78, 0.68)),
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([pt(0.24, -0.68), pt(0.24, 0.68)], stroke);
        }
        IconKind::Cube3D => {
            // Isometric wireframe cube representing 3D studio & Blender bridge.
            let top = pt(0.0, -0.82);
            let tr = pt(0.72, -0.40);
            let br = pt(0.72, 0.42);
            let bot = pt(0.0, 0.84);
            let bl = pt(-0.72, 0.42);
            let tl = pt(-0.72, -0.40);
            let mid = pt(0.0, 0.02);
            painter.add(Shape::closed_line(vec![top, tr, br, bot, bl, tl], stroke));
            painter.line_segment([tl, mid], stroke);
            painter.line_segment([tr, mid], stroke);
            painter.line_segment([mid, bot], stroke);
        }
        IconKind::Perspective => {
            // Horizon line + vanishing point convergence rays.
            let vp = pt(0.0, -0.35);
            painter.line_segment([pt(-0.82, -0.35), pt(0.82, -0.35)], stroke);
            painter.line_segment([vp, pt(-0.78, 0.72)], stroke);
            painter.line_segment([vp, pt(0.78, 0.72)], stroke);
            painter.line_segment([vp, pt(0.0, 0.76)], stroke);
            painter.circle_filled(vp, s * 0.14, color);
        }
        IconKind::RoundBrush => {
            // Tapered bristle brush
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.75, 0.80),
                    pt(-0.68, 0.25),
                    pt(-0.20, -0.15),
                    pt(0.08, 0.12),
                    pt(-0.25, 0.65),
                ],
                stroke,
            ));
            painter.line_segment([pt(0.0, 0.0), pt(0.75, -0.75)], stroke);
        }
        IconKind::FlatBrush => {
            // Chisel flat oil brush + ferrule
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.68, 0.25),
                    pt(-0.25, -0.18),
                    pt(0.18, 0.25),
                    pt(-0.25, 0.68),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.04, 0.04), pt(0.72, -0.72)], stroke);
            painter.line_segment([pt(-0.55, 0.55), pt(-0.42, 0.68)], stroke);
        }
        IconKind::PaletteKnife => {
            // Cranked offset palette knife trowel blade + handle
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.78, 0.72),
                    pt(-0.46, 0.08),
                    pt(0.06, -0.06),
                    pt(-0.08, 0.46),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.02, 0.02), pt(0.24, -0.24)], stroke);
            painter.line_segment(
                [pt(0.24, -0.24), pt(0.76, -0.76)],
                Stroke::new(stroke_w * 1.45, color),
            );
        }
        IconKind::Calligraphy => {
            // Vertical sumi brush silhouette
            painter.add(Shape::closed_line(
                vec![
                    pt(0.0, 0.88),
                    pt(-0.34, 0.30),
                    pt(-0.18, -0.15),
                    pt(0.18, -0.15),
                    pt(0.34, 0.30),
                ],
                stroke,
            ));
            painter.line_segment([pt(0.0, -0.15), pt(0.0, -0.85)], stroke);
        }
        IconKind::Charcoal => {
            // Rough chamfered charcoal stick
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.75, 0.55),
                    pt(0.35, -0.75),
                    pt(0.75, -0.45),
                    pt(-0.35, 0.80),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.35, 0.35), pt(0.0, 0.15)], stroke);
            painter.circle_filled(pt(-0.65, 0.72), 1.3, color);
        }
        IconKind::Crayon => {
            // Wax crayon with paper wrapper bands
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.80, 0.80),
                    pt(-0.55, 0.25),
                    pt(0.45, -0.75),
                    pt(0.75, -0.45),
                    pt(-0.25, 0.55),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.35, 0.05), pt(-0.05, 0.35)], stroke);
            painter.line_segment([pt(0.15, -0.45), pt(0.45, -0.15)], stroke);
        }
        IconKind::Spray => {
            // Scatter splatter dots
            for (dx, dy, r) in [
                (-0.48, -0.35, 2.0),
                (0.12, -0.58, 1.6),
                (0.55, -0.22, 1.4),
                (-0.12, 0.05, 2.2),
                (0.42, 0.38, 1.8),
                (-0.52, 0.45, 1.5),
                (0.0, 0.68, 1.3),
            ] {
                painter.circle_filled(pt(dx, dy), r, color);
            }
        }
        IconKind::Star => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let ang = -std::f32::consts::FRAC_PI_2 + (i as f32) * (std::f32::consts::PI / 5.0);
                let rad = if i % 2 == 0 { 0.82 } else { 0.36 };
                pts.push(pt(ang.cos() * rad, ang.sin() * rad));
            }
            painter.add(Shape::closed_line(pts, stroke));
        }
        IconKind::Leaf => {
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.68, 0.68),
                    pt(-0.62, -0.18),
                    pt(0.0, -0.68),
                    pt(0.72, -0.72),
                    pt(0.68, 0.0),
                    pt(0.18, 0.62),
                ],
                stroke,
            ));
            painter.line_segment([pt(-0.78, 0.78), pt(0.42, -0.42)], stroke);
        }
        IconKind::Heart => {
            painter.add(Shape::closed_line(
                vec![
                    pt(0.0, 0.78),
                    pt(-0.76, 0.05),
                    pt(-0.68, -0.50),
                    pt(-0.25, -0.68),
                    pt(0.0, -0.38),
                    pt(0.25, -0.68),
                    pt(0.68, -0.50),
                    pt(0.76, 0.05),
                ],
                stroke,
            ));
        }
    }
}

/// Paints a crisp mini checkerboard circle with diagonal accent representing SAI2 transparent color.
pub fn paint_checker_circle(painter: &Painter, center: Pos2, radius: f32, border: Color32) {
    painter.circle_filled(center, radius, Color32::from_rgb(230, 232, 238));
    let q = radius * 0.42;
    let dark = Color32::from_rgb(138, 144, 156);
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(center.x - q, center.y - q), Vec2::splat(q)),
        CornerRadius::ZERO,
        dark,
    );
    painter.rect_filled(
        Rect::from_min_size(Pos2::new(center.x, center.y), Vec2::splat(q)),
        CornerRadius::ZERO,
        dark,
    );
    painter.circle_stroke(center, radius, Stroke::new(1.3, border));
}

/// Crisp hoverable vector icon pill button used across the Procreate floating islands.
#[allow(clippy::too_many_arguments)]
pub fn icon_pill_button(
    ui: &mut Ui,
    size: Vec2,
    kind: IconKind,
    active: bool,
    fg: Color32,
    hover_fill: Color32,
    active_fill: Color32,
    active_border: Color32,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover_t = ui.ctx().animate_bool(resp.id, resp.hovered());
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), active_fill);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(1.0, active_border.gamma_multiply(0.55)),
            egui::StrokeKind::Inside,
        );
    } else if hover_t > 0.01 {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(7),
            hover_fill.gamma_multiply(hover_t),
        );
    }
    let icon_color = if active { active_border } else { fg };
    paint_icon(ui.painter(), rect, kind, icon_color, 1.6);
    if !tooltip.is_empty() {
        resp.on_hover_text(tooltip)
    } else {
        resp
    }
}
