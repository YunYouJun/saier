//! PNG physical DPI (`pHYs`), `tEXt` metadata chunks, and RGBA encoding.
//!
//! Mirrors `packages/print/src/png.ts` and provides the shared CRC-32 helper reused by `.saiermerch`
//! ZIP archive read/write.

use std::io::Cursor;

use crate::template::js_round;
use crate::MerchCoreError;

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
const CHUNK_TEXT: u32 = 0x7445_5874; // tEXt
const CHUNK_PHYS: u32 = 0x7048_5973; // pHYs
const CHUNK_IDAT: u32 = 0x4944_4154; // IDAT

/// Compute standard IEEE CRC-32 (matching PNG chunks and ZIP archives).
#[must_use]
pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFF_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = if crc & 1 != 0 { 0xEDB8_8320 } else { 0 };
            crc = (crc >> 1) ^ mask;
        }
    }
    crc ^ 0xFFFF_FFFF
}

/// Encode a single printable ASCII PNG `tEXt` chunk ready for insertion after `IHDR`.
pub fn create_print_png_text_chunk(keyword: &str, value: &str) -> Result<Vec<u8>, MerchCoreError> {
    if keyword.is_empty()
        || keyword.len() > 79
        || keyword.trim() != keyword
        || keyword.contains("  ")
    {
        return Err(MerchCoreError::InvalidInput(
            "Invalid PNG keyword".to_owned(),
        ));
    }
    for b in keyword.bytes() {
        if !(32..=126).contains(&b) {
            return Err(MerchCoreError::InvalidInput(
                "Expected printable ASCII in PNG keyword".to_owned(),
            ));
        }
    }
    for b in value.bytes() {
        if !(32..=126).contains(&b) {
            return Err(MerchCoreError::InvalidInput(
                "Expected printable ASCII in PNG text field".to_owned(),
            ));
        }
    }
    let payload_len = keyword.len() + 1 + value.len();
    let mut chunk = Vec::with_capacity(payload_len + 12);
    chunk.extend_from_slice(&(payload_len as u32).to_be_bytes());
    chunk.extend_from_slice(&CHUNK_TEXT.to_be_bytes());
    chunk.extend_from_slice(keyword.as_bytes());
    chunk.push(0);
    chunk.extend_from_slice(value.as_bytes());
    let checksum = crc32(&chunk[4..]);
    chunk.extend_from_slice(&checksum.to_be_bytes());
    Ok(chunk)
}

/// Set or replace the `pHYs` physical pixel density chunk without re-encoding image data.
pub fn set_print_png_dpi(png: &[u8], dpi: f64) -> Result<Vec<u8>, MerchCoreError> {
    if !dpi.is_finite() || !(1.0..=2400.0).contains(&dpi) {
        return Err(MerchCoreError::InvalidInput(
            "Invalid print resolution".to_owned(),
        ));
    }
    if png.len() < PNG_SIGNATURE.len() || png[..PNG_SIGNATURE.len()] != PNG_SIGNATURE {
        return Err(MerchCoreError::Png("Invalid PNG signature".to_owned()));
    }

    let ppm = js_round(dpi / 0.0254) as u32;
    let mut chunk = [0u8; 21];
    chunk[0..4].copy_from_slice(&9u32.to_be_bytes());
    chunk[4..8].copy_from_slice(&CHUNK_PHYS.to_be_bytes());
    chunk[8..12].copy_from_slice(&ppm.to_be_bytes());
    chunk[12..16].copy_from_slice(&ppm.to_be_bytes());
    chunk[16] = 1; // unit specifier: meter
    let checksum = crc32(&chunk[4..17]);
    chunk[17..21].copy_from_slice(&checksum.to_be_bytes());

    let mut offset = PNG_SIGNATURE.len();
    while offset + 12 <= png.len() {
        let data_len = u32::from_be_bytes([
            png[offset],
            png[offset + 1],
            png[offset + 2],
            png[offset + 3],
        ]) as usize;
        let chunk_len = data_len.saturating_add(12);
        let chunk_type = u32::from_be_bytes([
            png[offset + 4],
            png[offset + 5],
            png[offset + 6],
            png[offset + 7],
        ]);
        if offset + chunk_len > png.len() {
            break;
        }
        if chunk_type == CHUNK_PHYS || chunk_type == CHUNK_IDAT {
            let skip = if chunk_type == CHUNK_PHYS {
                chunk_len
            } else {
                0
            };
            let mut result = Vec::with_capacity(png.len() - skip + chunk.len());
            result.extend_from_slice(&png[..offset]);
            result.extend_from_slice(&chunk);
            result.extend_from_slice(&png[offset + skip..]);
            return Ok(result);
        }
        offset += chunk_len;
    }

    Err(MerchCoreError::Png("Missing PNG image data".to_owned()))
}

/// Encode an RGBA8 buffer to PNG with the specified physical DPI embedded in `pHYs`.
pub fn encode_rgba_png_with_dpi(
    rgba: &[u8],
    width: u32,
    height: u32,
    dpi: f64,
) -> Result<Vec<u8>, MerchCoreError> {
    if width == 0 || height == 0 {
        return Err(MerchCoreError::InvalidInput(
            "PNG dimensions must be non-zero".to_owned(),
        ));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| MerchCoreError::InvalidInput("PNG buffer size overflow".to_owned()))?;
    if rgba.len() != expected {
        return Err(MerchCoreError::InvalidInput(format!(
            "RGBA length mismatch: expected {expected}, got {}",
            rgba.len()
        )));
    }

    let mut raw = Vec::new();
    {
        let mut encoder = png::Encoder::new(Cursor::new(&mut raw), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| MerchCoreError::Png(e.to_string()))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| MerchCoreError::Png(e.to_string()))?;
    }
    set_print_png_dpi(&raw, dpi)
}
