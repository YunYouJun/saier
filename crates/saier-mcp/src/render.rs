use std::io::Cursor;

use saier_scene::{DocumentSnapshot, NodeId, RectU32, SemanticRole};

use crate::router::McpError;

/// Downscales an sRGB RGBA8 buffer if `max(src_w, src_h) > max_dim` using box/bilinear sampling.
#[must_use]
pub fn downscale_rgba(rgba: &[u8], src_w: u32, src_h: u32, max_dim: u32) -> (Vec<u8>, u32, u32) {
    let max_src = src_w.max(src_h);
    if max_dim == 0 || max_src <= max_dim || src_w == 0 || src_h == 0 {
        return (rgba.to_vec(), src_w, src_h);
    }

    let scale = (max_dim as f32) / (max_src as f32);
    let dst_w = ((src_w as f32) * scale).round().max(1.0) as u32;
    let dst_h = ((src_h as f32) * scale).round().max(1.0) as u32;
    let mut out = Vec::with_capacity((dst_w as usize) * (dst_h as usize) * 4);

    for dy in 0..dst_h {
        let sy0 = ((dy as f32) * (src_h as f32) / (dst_h as f32)).floor() as u32;
        let sy1 = (((dy + 1) as f32) * (src_h as f32) / (dst_h as f32))
            .ceil()
            .min(src_h as f32) as u32;
        let sy1 = sy1.max(sy0 + 1).min(src_h);

        for dx in 0..dst_w {
            let sx0 = ((dx as f32) * (src_w as f32) / (dst_w as f32)).floor() as u32;
            let sx1 = (((dx + 1) as f32) * (src_w as f32) / (dst_w as f32))
                .ceil()
                .min(src_w as f32) as u32;
            let sx1 = sx1.max(sx0 + 1).min(src_w);

            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let idx = ((sy * src_w + sx) as usize) * 4;
                    sum[0] += u32::from(rgba[idx]);
                    sum[1] += u32::from(rgba[idx + 1]);
                    sum[2] += u32::from(rgba[idx + 2]);
                    sum[3] += u32::from(rgba[idx + 3]);
                    count += 1;
                }
            }
            let c = count.max(1);
            out.push((sum[0] / c) as u8);
            out.push((sum[1] / c) as u8);
            out.push((sum[2] / c) as u8);
            out.push((sum[3] / c) as u8);
        }
    }

    (out, dst_w, dst_h)
}

/// Draws 1px colored layer bounding boxes over an already-rendered ROI buffer for VLM alignment.
pub fn draw_bounds_overlay(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    roi: RectU32,
    snapshot: &DocumentSnapshot,
) {
    if width == 0 || height == 0 || roi.width == 0 || roi.height == 0 {
        return;
    }
    let scale_x = (width as f32) / (roi.width as f32);
    let scale_y = (height as f32) / (roi.height as f32);

    let mut stack = vec![snapshot.root_id];
    while let Some(id) = stack.pop() {
        let Some(node) = snapshot.node(id) else {
            continue;
        };
        for &child in &node.children {
            stack.push(child);
        }
        if id == snapshot.root_id || !node.visible || node.bounds.is_empty() {
            continue;
        }
        let color = role_color(node.semantic.role, id);
        let x0 = ((node.bounds.x - roi.x as f32) * scale_x)
            .floor()
            .clamp(0.0, (width - 1) as f32) as u32;
        let y0 = ((node.bounds.y - roi.y as f32) * scale_y)
            .floor()
            .clamp(0.0, (height - 1) as f32) as u32;
        let x1 = ((node.bounds.x + node.bounds.width - roi.x as f32) * scale_x)
            .ceil()
            .clamp(0.0, (width - 1) as f32) as u32;
        let y1 = ((node.bounds.y + node.bounds.height - roi.y as f32) * scale_y)
            .ceil()
            .clamp(0.0, (height - 1) as f32) as u32;

        if x1 <= x0 || y1 <= y0 {
            continue;
        }

        for x in x0..=x1 {
            put_px(rgba, width, x, y0, color);
            put_px(rgba, width, x, y1, color);
        }
        for y in y0..=y1 {
            put_px(rgba, width, x0, y, color);
            put_px(rgba, width, x1, y, color);
        }
    }
}

/// Draws readable numeric coordinate labels along the top (`x`) and left (`y`) edges
/// of an already-rendered ROI buffer whenever `grid_step_px` is enabled.
pub fn draw_grid_labels(rgba: &mut [u8], width: u32, height: u32, roi: RectU32, grid_step_px: u32) {
    if width == 0 || height == 0 || roi.width == 0 || roi.height == 0 || grid_step_px == 0 {
        return;
    }

    let scale_x = (width as f32) / (roi.width as f32);
    let scale_y = (height as f32) / (roi.height as f32);
    let pill_h = 11u32;

    // Top-edge X coordinate labels.
    let first_x = roi.x.div_ceil(grid_step_px) * grid_step_px;
    let end_x = roi.x.saturating_add(roi.width);
    let mut last_top_right = 0u32;
    let mut doc_x = first_x;
    while doc_x < end_x {
        let sx = ((doc_x - roi.x) as f32 * scale_x).round() as u32;
        let label = doc_x.to_string();
        let pill_w = (label.len() as u32) * 6 + 3;
        let px = sx.saturating_add(2);
        if px + pill_w < width && (last_top_right == 0 || px >= last_top_right + 4) {
            draw_coord_pill(rgba, width, height, px, 2, &label);
            last_top_right = px + pill_w;
        }
        doc_x = doc_x.saturating_add(grid_step_px);
    }

    // Left-edge Y coordinate labels (offset below top label strip to avoid overlap).
    let first_y = roi.y.div_ceil(grid_step_px) * grid_step_px;
    let end_y = roi.y.saturating_add(roi.height);
    let mut last_left_bottom = pill_h + 4;
    let mut doc_y = first_y;
    while doc_y < end_y {
        let sy = ((doc_y - roi.y) as f32 * scale_y).round() as u32;
        let label = doc_y.to_string();
        let pill_w = (label.len() as u32) * 6 + 3;
        let py = sy.saturating_add(2);
        if pill_w + 4 < width && py + pill_h < height && py >= last_left_bottom + 3 {
            draw_coord_pill(rgba, width, height, 2, py, &label);
            last_left_bottom = py + pill_h;
        }
        doc_y = doc_y.saturating_add(grid_step_px);
    }
}

fn draw_coord_pill(rgba: &mut [u8], width: u32, height: u32, x0: u32, y0: u32, text: &str) {
    let char_count = text.len() as u32;
    if char_count == 0 {
        return;
    }
    let pill_w = char_count * 6 + 3;
    let pill_h = 11u32;
    let bg = [16, 20, 28, 215];
    for dy in 0..pill_h {
        let py = y0 + dy;
        if py >= height {
            break;
        }
        for dx in 0..pill_w {
            let px = x0 + dx;
            if px >= width {
                break;
            }
            // Round corners by skipping the 4 outer corners of the pill.
            let is_corner = (dx == 0 || dx + 1 == pill_w) && (dy == 0 || dy + 1 == pill_h);
            if !is_corner {
                blend_px_over(rgba, width, px, py, bg);
            }
        }
    }

    for (ci, b) in text.bytes().enumerate() {
        let Some(glyph) = digit_glyph_5x7(b) else {
            continue;
        };
        let gx = x0 + 2 + (ci as u32) * 6;
        let gy = y0 + 2;
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5u32 {
                if (bits & (1 << (4 - col))) != 0 {
                    put_px(
                        rgba,
                        width,
                        gx + col,
                        gy + (row as u32),
                        [255, 255, 255, 255],
                    );
                }
            }
        }
    }
}

const fn digit_glyph_5x7(ch: u8) -> Option<[u8; 7]> {
    match ch {
        b'0' => Some([
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ]),
        b'1' => Some([
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ]),
        b'2' => Some([
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ]),
        b'3' => Some([
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ]),
        b'4' => Some([
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ]),
        b'5' => Some([
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ]),
        b'6' => Some([
            0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
        ]),
        b'7' => Some([
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ]),
        b'8' => Some([
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ]),
        b'9' => Some([
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ]),
        _ => None,
    }
}

fn blend_px_over(rgba: &mut [u8], width: u32, x: u32, y: u32, color: [u8; 4]) {
    let idx = ((y * width + x) as usize) * 4;
    if idx + 3 < rgba.len() {
        let sa = f32::from(color[3]) / 255.0;
        let inv = 1.0 - sa;
        rgba[idx] = (f32::from(color[0]) * sa + f32::from(rgba[idx]) * inv).round() as u8;
        rgba[idx + 1] = (f32::from(color[1]) * sa + f32::from(rgba[idx + 1]) * inv).round() as u8;
        rgba[idx + 2] = (f32::from(color[2]) * sa + f32::from(rgba[idx + 2]) * inv).round() as u8;
        rgba[idx + 3] = 255;
    }
}

fn put_px(rgba: &mut [u8], width: u32, x: u32, y: u32, color: [u8; 4]) {
    let idx = ((y * width + x) as usize) * 4;
    if idx + 3 < rgba.len() {
        rgba[idx] = color[0];
        rgba[idx + 1] = color[1];
        rgba[idx + 2] = color[2];
        rgba[idx + 3] = color[3];
    }
}

const fn role_color(role: SemanticRole, id: NodeId) -> [u8; 4] {
    match role {
        SemanticRole::LineArt => [40, 140, 255, 255],
        SemanticRole::BaseColor => [60, 200, 110, 255],
        SemanticRole::Shadow => [180, 90, 255, 255],
        SemanticRole::Highlight => [255, 220, 60, 255],
        SemanticRole::AiDraft => [255, 80, 160, 255],
        _ => {
            let hue = ((id.0 * 73) % 200) as u8 + 50;
            [hue, 180, 255 - hue / 2, 255]
        }
    }
}

/// Encodes straight RGBA8 pixels to a PNG byte vector.
pub fn encode_rgba_to_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, McpError> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(Cursor::new(&mut bytes), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| McpError::Validation(format!("png header error: {e}")))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| McpError::Validation(format!("png encode error: {e}")))?;
    }
    Ok(bytes)
}

/// Decodes a PNG byte slice into straight RGBA8 pixels `(rgba, width, height)`.
pub fn decode_png_to_rgba(png_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), McpError> {
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder
        .read_info()
        .map_err(|e| McpError::Validation(format!("png decode error: {e}")))?;
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| McpError::Validation(format!("png frame error: {e}")))?;
    buf.truncate(info.buffer_size());

    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in buf.as_chunks::<3>().0 {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in buf.as_chunks::<2>().0 {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in &buf {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => {
            return Err(McpError::Validation(format!(
                "unsupported PNG color type: {other:?}"
            )));
        }
    };

    Ok((rgba, info.width, info.height))
}
