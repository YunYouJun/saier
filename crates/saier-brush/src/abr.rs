use std::fmt;

use crate::stroke::{BrushAuthor, BrushPreset};
use crate::texture::{fnv1a_64_hex, normalize_grayscale_dimensions, CustomBrushTip};

const MAX_ABR_TIPS_HARD: usize = 128;
const MAX_ABR_SAMPLE_DIM: usize = 4096;

/// Configuration options for extracting grayscale sampled brush tips from Photoshop `.abr` files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbrExtractOptions {
    pub max_dimension: u32,
    pub max_tips: usize,
    pub id_prefix: String,
    pub group: Option<String>,
}

impl Default for AbrExtractOptions {
    fn default() -> Self {
        Self {
            max_dimension: 256,
            max_tips: 32,
            id_prefix: "abr".to_owned(),
            group: Some("Imported · ABR".to_owned()),
        }
    }
}

/// Extracted `.abr` brush tips, synthesized presets, and non-fatal parser diagnostics.
#[derive(Clone, Debug, PartialEq)]
pub struct AbrExtractResult {
    pub version: u16,
    pub sub_version: u16,
    pub tips: Vec<CustomBrushTip>,
    pub presets: Vec<BrushPreset>,
    pub warnings: Vec<String>,
    pub truncated_samples: usize,
}

/// Errors raised when an `.abr` buffer is corrupt or unsupported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AbrParseError {
    TooShort,
    UnsupportedVersion(u16),
    MissingSampleSection,
    NoReadableTips,
}

impl fmt::Display for AbrParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort => write!(f, "invalid ABR file: too short"),
            Self::UnsupportedVersion(v) => write!(
                f,
                "unsupported ABR version {v} (supported: v1/v2/v6/v7/v10)"
            ),
            Self::MissingSampleSection => {
                write!(f, "ABR file does not contain an 8BIMsamp tip section")
            }
            Self::NoReadableTips => write!(f, "no readable grayscale brush tips found in ABR file"),
        }
    }
}

impl std::error::Error for AbrParseError {}

/// Extracts grayscale sampled brush tips and presets from Photoshop `.abr` bytes (v1/v2/v6/v7/v10).
pub fn parse_abr_bytes(
    bytes: &[u8],
    options: &AbrExtractOptions,
) -> Result<AbrExtractResult, AbrParseError> {
    if bytes.len() < 12 {
        return Err(AbrParseError::TooShort);
    }
    let version = read_u16_be(bytes, 0).ok_or(AbrParseError::TooShort)?;
    let sub_version = read_u16_be(bytes, 2).ok_or(AbrParseError::TooShort)?;
    if !matches!(version, 1 | 2 | 6 | 7 | 10) {
        return Err(AbrParseError::UnsupportedVersion(version));
    }

    let max_dim = options.max_dimension.clamp(16, 512);
    let max_tips = options.max_tips.clamp(1, MAX_ABR_TIPS_HARD);
    let prefix = sanitize_id_prefix(&options.id_prefix);

    let mut warnings = Vec::new();
    let mut tips = Vec::new();
    let mut presets = Vec::new();
    let mut truncated_samples = 0usize;

    if matches!(version, 6 | 7 | 10) {
        let Some((samp_start, samp_end, section_truncated)) = find_8bim_section(bytes, b"samp")
        else {
            return Err(AbrParseError::MissingSampleSection);
        };
        let mut cursor = samp_start;
        let mut idx = 0usize;
        let mut stopped_truncated = false;
        while cursor + 4 <= samp_end {
            let Some(sample_size_u32) = read_u32_be(bytes, cursor) else {
                break;
            };
            cursor += 4;
            let sample_size = sample_size_u32 as usize;
            if sample_size == 0 {
                warnings.push(format!(
                    "Stopped reading ABR samples at sample #{}: empty sample size",
                    idx + 1
                ));
                stopped_truncated = true;
                break;
            }
            if cursor.saturating_add(sample_size) > samp_end {
                warnings.push(format!(
                    "Stopped reading ABR samples at truncated sample #{} (declared {sample_size} bytes, {} bytes remaining)",
                    idx + 1,
                    samp_end.saturating_sub(cursor)
                ));
                stopped_truncated = true;
                break;
            }
            let sample_end = cursor + sample_size;
            idx += 1;
            if tips.len() < max_tips {
                match parse_v6_samp_entry(bytes, cursor, sample_end, version, sub_version) {
                    Some((w, h, alpha)) => finalize_abr_tip(
                        w,
                        h,
                        alpha,
                        None,
                        max_dim,
                        &prefix,
                        options.group.as_ref(),
                        &mut tips,
                        &mut presets,
                        &mut warnings,
                    ),
                    None => warnings.push(format!("Skipped ABR sample #{idx}: unsupported header")),
                }
            } else {
                truncated_samples += 1;
            }
            cursor = align4(sample_end);
        }
        if !stopped_truncated && (section_truncated || cursor < samp_end) {
            warnings.push(
                "Stopped reading ABR samples before end of truncated 8BIMsamp section".to_owned(),
            );
        }
    } else {
        // Legacy ABR v1 / v2 store count in bytes[2..4] followed by typed brush blocks.
        let count = usize::from(sub_version);
        let mut cursor = 4usize;
        for idx in 0..count {
            if cursor + 6 > bytes.len() {
                warnings.push(format!(
                    "Stopped reading legacy ABR brushes at truncated entry #{} of {count}",
                    idx + 1
                ));
                break;
            }
            let brush_type = read_u16_be(bytes, cursor).unwrap_or(0);
            let brush_size = read_u32_be(bytes, cursor + 2).unwrap_or(0) as usize;
            let body_start = cursor + 6;
            if body_start.saturating_add(brush_size) > bytes.len() {
                warnings.push(format!(
                    "Stopped reading legacy ABR brushes at truncated entry #{} (declared {brush_size} bytes, {} bytes remaining)",
                    idx + 1,
                    bytes.len().saturating_sub(body_start)
                ));
                break;
            }
            let body_end = body_start + brush_size;
            if brush_type == 2 && body_end > body_start {
                if tips.len() < max_tips {
                    if let Some((parsed_name, w, h, alpha)) =
                        parse_legacy_v1_v2_sampled_body(bytes, body_start, body_end, version)
                    {
                        finalize_abr_tip(
                            w,
                            h,
                            alpha,
                            parsed_name,
                            max_dim,
                            &prefix,
                            options.group.as_ref(),
                            &mut tips,
                            &mut presets,
                            &mut warnings,
                        );
                    } else {
                        warnings.push(format!(
                            "Skipped legacy ABR brush #{}: unsupported sampled body",
                            idx + 1
                        ));
                    }
                } else {
                    truncated_samples += 1;
                }
            }
            cursor = body_end;
        }
    }

    if tips.is_empty() {
        return Err(AbrParseError::NoReadableTips);
    }

    if truncated_samples > 0 {
        warnings.push(format!(
            "ABR brush set truncated at {max_tips} tips ({truncated_samples} additional sample(s) skipped)"
        ));
    }

    Ok(AbrExtractResult {
        version,
        sub_version,
        tips,
        presets,
        warnings,
        truncated_samples,
    })
}

#[allow(clippy::too_many_arguments)]
fn finalize_abr_tip(
    w: u32,
    h: u32,
    alpha: Vec<u8>,
    parsed_name: Option<String>,
    max_dim: u32,
    prefix: &str,
    group: Option<&String>,
    tips: &mut Vec<CustomBrushTip>,
    presets: &mut Vec<BrushPreset>,
    warnings: &mut Vec<String>,
) {
    let i = tips.len();
    let Some((nw, nh, norm_alpha)) = normalize_grayscale_dimensions(w, h, &alpha, max_dim) else {
        warnings.push(format!("Skipped ABR tip #{}: dimension error", i + 1));
        return;
    };
    drop(alpha);
    let mut hash_input = Vec::with_capacity(8 + norm_alpha.len());
    hash_input.extend_from_slice(&nw.to_le_bytes());
    hash_input.extend_from_slice(&nh.to_le_bytes());
    hash_input.extend_from_slice(&norm_alpha);
    let digest = fnv1a_64_hex(&hash_input);
    let tip_id = format!("{prefix}-tip-{}-{}", i + 1, &digest[..8]);
    let tip_name = parsed_name.unwrap_or_else(|| format!("ABR Tip {}", i + 1));
    let Some(tip) = CustomBrushTip::new(&tip_id, &tip_name, nw, nh, norm_alpha) else {
        warnings.push(format!("Skipped ABR tip #{}: invalid buffer", i + 1));
        return;
    };
    let radius = ((nw.max(nh) as f32) * 0.125).clamp(6.0, 32.0);
    let mut preset = BrushPreset::default_pen(radius);
    preset.id = format!("{prefix}-brush-{}-{}", i + 1, &digest[..8]);
    preset.name = tip_name;
    preset.tool_hint = Some("pen".to_owned());
    preset.group = group.cloned();
    preset.sort_order = i as i32;
    preset.tip_id = tip.id.clone();
    preset.opacity = 0.92;
    preset.spacing = 0.18;
    preset.hardness = 0.0;
    preset.angle_follow = true;
    preset.pressure_size.min = 0.25;
    preset.pressure_opacity.min = 0.50;
    preset.license = Some("custom".to_owned());
    preset.author = Some(BrushAuthor {
        name: "Adobe Brush (.abr)".to_owned(),
        handle: None,
        url: None,
        support_links: Vec::new(),
    });
    tips.push(tip);
    presets.push(preset);
}

fn sanitize_id_prefix(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "abr".to_owned()
    } else {
        trimmed.chars().take(32).collect()
    }
}

#[inline]
const fn align4(offset: usize) -> usize {
    (offset + 3) & !3
}

#[inline]
fn read_u16_be(bytes: &[u8], off: usize) -> Option<u16> {
    let slice = bytes.get(off..off + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

#[inline]
fn read_i16_be(bytes: &[u8], off: usize) -> Option<i16> {
    let slice = bytes.get(off..off + 2)?;
    Some(i16::from_be_bytes([slice[0], slice[1]]))
}

#[inline]
fn read_u32_be(bytes: &[u8], off: usize) -> Option<u32> {
    let slice = bytes.get(off..off + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[inline]
fn read_i32_be(bytes: &[u8], off: usize) -> Option<i32> {
    let slice = bytes.get(off..off + 4)?;
    Some(i32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn find_8bim_section(bytes: &[u8], tag: &[u8; 4]) -> Option<(usize, usize, bool)> {
    let mut offset = 4usize;
    while offset.saturating_add(12) <= bytes.len() {
        if bytes.get(offset..offset + 4)? != b"8BIM" {
            break;
        }
        let key = bytes.get(offset + 4..offset + 8)?;
        let size = read_u32_be(bytes, offset + 8)? as usize;
        let data_start = offset + 12;
        let declared_end = data_start.saturating_add(size);
        let truncated = declared_end > bytes.len();
        let data_end = bytes.len().min(declared_end);
        if key == tag {
            return Some((data_start, data_end, truncated));
        }
        offset = align4(data_end);
    }
    None
}

fn parse_legacy_v1_v2_sampled_body(
    bytes: &[u8],
    body_start: usize,
    body_end: usize,
    version: u16,
) -> Option<(Option<String>, u32, u32, Vec<u8>)> {
    if version == 2 && body_start.saturating_add(10) <= body_end {
        if let Some(name_len) = read_u32_be(bytes, body_start + 6).map(|n| n as usize) {
            if let Some(name_bytes) = name_len.checked_mul(2) {
                let name_start = body_start + 10;
                if let Some(name_end) = name_start.checked_add(name_bytes) {
                    if name_end <= body_end {
                        let units: Vec<u16> = bytes[name_start..name_end]
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|&c| u16::from_be_bytes(c))
                            .collect();
                        let decoded = String::from_utf16_lossy(&units);
                        let trimmed = decoded.trim_matches('\0').trim();
                        let parsed_name = (!trimmed.is_empty()).then(|| trimmed.to_owned());
                        let exact = name_end.saturating_add(9);
                        if is_valid_tip_header_at(bytes, exact, body_end) {
                            return decode_tip_at(bytes, exact, body_end)
                                .map(|(w, h, alpha)| (parsed_name, w, h, alpha));
                        }
                        if let Some((w, h, alpha)) =
                            probe_and_decode_tip(bytes, name_end, body_end, 64)
                        {
                            return Some((parsed_name, w, h, alpha));
                        }
                    }
                }
            }
        }
    }

    let exact_v1 = body_start.saturating_add(15);
    if is_valid_tip_header_at(bytes, exact_v1, body_end) {
        return decode_tip_at(bytes, exact_v1, body_end).map(|(w, h, alpha)| (None, w, h, alpha));
    }
    probe_and_decode_tip(bytes, body_start, body_end, 64).map(|(w, h, alpha)| (None, w, h, alpha))
}

fn parse_v6_samp_entry(
    bytes: &[u8],
    start: usize,
    end: usize,
    version: u16,
    sub_version: u16,
) -> Option<(u32, u32, Vec<u8>)> {
    if version == 6 && sub_version == 1 {
        let fixed = start.saturating_add(47);
        if is_valid_tip_header_at(bytes, fixed, end) {
            return decode_tip_at(bytes, fixed, end);
        }
    } else {
        for delta in [47usize, 301, 263, 37] {
            let cand = start.saturating_add(delta);
            if is_valid_tip_header_at(bytes, cand, end) {
                return decode_tip_at(bytes, cand, end);
            }
        }
    }
    probe_and_decode_tip(bytes, start, end, 320)
}

fn probe_and_decode_tip(
    bytes: &[u8],
    start: usize,
    end: usize,
    max_probe_span: usize,
) -> Option<(u32, u32, Vec<u8>)> {
    if end < start + 19 {
        return None;
    }
    let scan_limit = (end - 19).min(start.saturating_add(max_probe_span));
    for probe in start..=scan_limit {
        if is_valid_tip_header_at(bytes, probe, end) {
            if let Some(decoded) = decode_tip_at(bytes, probe, end) {
                return Some(decoded);
            }
        }
    }
    None
}

fn is_valid_tip_header_at(bytes: &[u8], offset: usize, end: usize) -> bool {
    if offset.saturating_add(19) > end || end > bytes.len() {
        return false;
    }
    let (Some(top), Some(left), Some(bottom), Some(right)) = (
        read_i32_be(bytes, offset),
        read_i32_be(bytes, offset + 4),
        read_i32_be(bytes, offset + 8),
        read_i32_be(bytes, offset + 12),
    ) else {
        return false;
    };
    let Some(depth) = read_i16_be(bytes, offset + 16) else {
        return false;
    };
    let compression = bytes[offset + 18];

    let Some(w_i32) = right.checked_sub(left) else {
        return false;
    };
    let Some(h_i32) = bottom.checked_sub(top) else {
        return false;
    };
    if w_i32 <= 0
        || h_i32 <= 0
        || (w_i32 as usize) > MAX_ABR_SAMPLE_DIM
        || (h_i32 as usize) > MAX_ABR_SAMPLE_DIM
    {
        return false;
    }
    if (depth != 8 && depth != 16) || (compression != 0 && compression != 1) {
        return false;
    }
    let w = w_i32 as usize;
    let h = h_i32 as usize;
    let px_start = offset + 19;
    if compression == 0 {
        let bytes_per_sample = if depth == 16 { 2 } else { 1 };
        let Some(needed) = w
            .checked_mul(h)
            .and_then(|n| n.checked_mul(bytes_per_sample))
        else {
            return false;
        };
        px_start.saturating_add(needed) <= end
    } else {
        let Some(row_table) = h.checked_mul(2) else {
            return false;
        };
        px_start.saturating_add(row_table) <= end
    }
}

fn decode_tip_at(bytes: &[u8], offset: usize, end: usize) -> Option<(u32, u32, Vec<u8>)> {
    let top = read_i32_be(bytes, offset)?;
    let left = read_i32_be(bytes, offset + 4)?;
    let bottom = read_i32_be(bytes, offset + 8)?;
    let right = read_i32_be(bytes, offset + 12)?;
    let depth = read_i16_be(bytes, offset + 16)?;
    let compression = *bytes.get(offset + 18)?;

    let width = u32::try_from(right.checked_sub(left)?).ok()?;
    let height = u32::try_from(bottom.checked_sub(top)?).ok()?;
    if width == 0
        || height == 0
        || (width as usize) > MAX_ABR_SAMPLE_DIM
        || (height as usize) > MAX_ABR_SAMPLE_DIM
    {
        return None;
    }
    let w = width as usize;
    let h = height as usize;
    let pixel_start = offset + 19;

    if depth == 8 {
        let alpha = match compression {
            0 => {
                let needed = w.checked_mul(h)?;
                bytes.get(pixel_start..pixel_start + needed)?.to_vec()
            }
            1 => decode_packbits_rows(bytes, pixel_start, end, w, h)?,
            _ => return None,
        };
        Some((width, height, alpha))
    } else if depth == 16 {
        let raw16 = match compression {
            0 => {
                let needed = w.checked_mul(h)?.checked_mul(2)?;
                bytes.get(pixel_start..pixel_start + needed)?.to_vec()
            }
            1 => decode_packbits_rows(bytes, pixel_start, end, w.checked_mul(2)?, h)?,
            _ => return None,
        };
        let mut alpha = Vec::with_capacity(w * h);
        for &pair in raw16.as_chunks::<2>().0 {
            let val16 = u16::from_be_bytes(pair);
            alpha.push((val16 >> 8) as u8);
        }
        Some((width, height, alpha))
    } else {
        None
    }
}

fn decode_packbits_rows(
    bytes: &[u8],
    start: usize,
    end: usize,
    row_bytes: usize,
    height: usize,
) -> Option<Vec<u8>> {
    let row_table_bytes = height.checked_mul(2)?;
    if start.checked_add(row_table_bytes)? > end || end > bytes.len() {
        return None;
    }
    let mut row_lengths = Vec::with_capacity(height);
    for y in 0..height {
        row_lengths.push(usize::from(read_u16_be(bytes, start + y * 2)?));
    }
    let mut out = vec![0u8; row_bytes.checked_mul(height)?];
    let mut cursor = start + row_table_bytes;
    for (y, row_len) in row_lengths.into_iter().enumerate() {
        let row_end = cursor.checked_add(row_len)?;
        if row_end > end {
            return None;
        }
        let mut out_x = 0usize;
        let row_off = y * row_bytes;
        while cursor < row_end {
            let n = bytes[cursor] as i8;
            cursor += 1;
            if n >= 0 {
                let count = usize::from(n as u8) + 1;
                let src_end = cursor.checked_add(count)?;
                let next_x = out_x.checked_add(count)?;
                if src_end > row_end || next_x > row_bytes {
                    return None;
                }
                out[row_off + out_x..row_off + next_x].copy_from_slice(&bytes[cursor..src_end]);
                cursor = src_end;
                out_x = next_x;
            } else if n >= -127 {
                let count = usize::from((-n) as u8) + 1;
                if cursor >= row_end {
                    return None;
                }
                let next_x = out_x.checked_add(count)?;
                if next_x > row_bytes {
                    return None;
                }
                let val = bytes[cursor];
                cursor += 1;
                out[row_off + out_x..row_off + next_x].fill(val);
                out_x = next_x;
            }
        }
        if out_x != row_bytes {
            return None;
        }
    }
    Some(out)
}
