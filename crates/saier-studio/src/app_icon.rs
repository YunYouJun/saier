use std::io::BufWriter;
use std::path::Path;

const YUNHUI_FOREGROUND_ICON_PNG: &[u8] =
    include_bytes!("../assets/AppIcon.icon/Assets/brush-stroke.png");

/// Decodes raw PNG bytes into straight RGBA8 `(width, height, pixels)`.
#[must_use]
pub fn decode_png_rgba_bytes(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let buf_size = reader.output_buffer_size()?;
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => raw
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

/// Encodes straight RGBA8 pixels into an 8-bit RGBA PNG buffer.
pub fn encode_rgba_to_png_bytes(w: u32, h: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let writer = BufWriter::new(&mut out);
        let mut encoder = png::Encoder::new(writer, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut png_writer = encoder
            .write_header()
            .map_err(|e| format!("PNG header write failed: {e}"))?;
        png_writer
            .write_image_data(rgba)
            .map_err(|e| format!("PNG data write failed: {e}"))?;
    }
    Ok(out)
}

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

#[allow(dead_code)]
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
#[allow(dead_code)]
#[must_use]
pub fn decode_yunhui_icon_rgba() -> Option<(u32, u32, Vec<u8>)> {
    compose_liquid_glass_icon(128, 60.0, false, false)
}

/// Returns a Dock/window icon (`512x512` full-bleed square on macOS so Tahoe clips it once;
/// `256x256` squircle on other platforms).
#[allow(dead_code)]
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
#[allow(dead_code)]
#[must_use]
pub fn decode_yunhui_bundle_icon_rgba() -> Option<(u32, u32, Vec<u8>)> {
    compose_full_bleed_icon(1024)
}

/// Exports the `1024x1024` Liquid Glass bundle icon as an 8-bit RGBA PNG at `path`.
#[allow(dead_code)]
pub fn write_yunhui_bundle_icon_png(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let (w, h, rgba) =
        decode_yunhui_bundle_icon_rgba().ok_or("failed to decode YunHui bundle icon")?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let png_bytes = encode_rgba_to_png_bytes(w, h, &rgba)?;
    std::fs::write(path, png_bytes)?;
    Ok(())
}

/// Builds a multi-resolution Windows `.ico` containing PNG-encoded frames `[16, 24, 32, 48, 64, 128, 256]`.
pub fn build_yunhui_ico_bytes() -> Result<Vec<u8>, String> {
    const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(SIZES.len());
    for size in SIZES {
        let half_plate = if size <= 32 {
            (size as f32) * 0.455
        } else {
            (size as f32) * (103.0 / 256.0)
        };
        let with_shadow = size >= 48;
        let translucent = size >= 48;
        let (w, h, rgba) = compose_liquid_glass_icon(size, half_plate, translucent, with_shadow)
            .ok_or_else(|| format!("failed to compose {size}x{size} YunHui icon frame"))?;
        let png_bytes = encode_rgba_to_png_bytes(w, h, &rgba)?;
        frames.push((size, png_bytes));
    }

    let count = frames.len() as u16;
    let header_len = 6usize + 16usize * frames.len();
    let total_len = header_len + frames.iter().map(|(_, p)| p.len()).sum::<usize>();
    let mut ico = Vec::with_capacity(total_len);

    // ICONDIR (6 bytes)
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for (size, png_bytes) in &frames {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        let byte_len = u32::try_from(png_bytes.len())
            .map_err(|_| "icon frame exceeds u32 length".to_owned())?;
        // ICONDIRENTRY (16 bytes)
        ico.push(dim);
        ico.push(dim);
        ico.push(0); // color count
        ico.push(0); // reserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // planes
        ico.extend_from_slice(&32u16.to_le_bytes()); // bit count
        ico.extend_from_slice(&byte_len.to_le_bytes());
        ico.extend_from_slice(&offset.to_le_bytes());
        offset = offset
            .checked_add(byte_len)
            .ok_or_else(|| "ICO total size overflow".to_owned())?;
    }

    for (_, png_bytes) in frames {
        ico.extend_from_slice(&png_bytes);
    }
    Ok(ico)
}

/// Exports the multi-resolution YunHui `.ico` file to `path`.
#[allow(dead_code)]
pub fn write_yunhui_ico(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let ico_bytes = build_yunhui_ico_bytes()?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, ico_bytes)?;
    Ok(())
}
