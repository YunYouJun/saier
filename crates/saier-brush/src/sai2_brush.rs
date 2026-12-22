use std::fmt;
use std::path::{Component, Path, PathBuf};

use crate::stroke::{BrushAuthor, BrushPreset};
use crate::texture::{fnv1a_64_hex, normalize_grayscale_dimensions, BrushTextureKind};

const MAX_BMP_DIM: u32 = 4096;

/// Errors raised when decoding SAI2 brush `.ini` configs or grayscale BMP/PNG brush assets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sai2BrushError {
    InvalidIni(String),
    InvalidBmp(String),
    InvalidImage(String),
}

impl fmt::Display for Sai2BrushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIni(msg) => write!(f, "invalid SAI2 brush config: {msg}"),
            Self::InvalidBmp(msg) => write!(f, "invalid BMP bitmap: {msg}"),
            Self::InvalidImage(msg) => write!(f, "invalid grayscale image: {msg}"),
        }
    }
}

impl std::error::Error for Sai2BrushError {}

/// Parsed PaintTool SAI 2 `.ini` brush configuration plus relative tip & paper texture hints.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedSai2BrushIni {
    pub preset: BrushPreset,
    pub tool_hint: Option<String>,
    pub tip_asset_ref: Option<String>,
    pub texture_asset_ref: Option<String>,
    pub warnings: Vec<String>,
}

/// Decodes UTF-8 / UTF-8 BOM / UTF-16LE / UTF-16BE / Latin-1 text buffers safely.
#[must_use]
pub fn decode_sai2_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_be_bytes(c))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

fn classify_sai2_tool_type(raw_lower: &str) -> Option<(BrushPreset, &'static str)> {
    if raw_lower.contains("water") || (raw_lower.contains("brush") && raw_lower.contains("wet")) {
        Some((
            BrushPreset::default_sai_watercolor_blend(16.0),
            "watercolor",
        ))
    } else if raw_lower.contains("pencil") || raw_lower.contains("chalk") {
        Some((BrushPreset::default_sai2_pencil(4.0), "pencil"))
    } else if raw_lower.contains("marker") {
        Some((BrushPreset::default_sai2_marker(12.0), "marker"))
    } else if raw_lower.contains("air") {
        Some((BrushPreset::default_sai2_airbrush(24.0), "airbrush"))
    } else if raw_lower.contains("blur") {
        Some((BrushPreset::default_sai2_blur(14.0), "blur"))
    } else if raw_lower.contains("smudge") || raw_lower.contains("blend") {
        Some((BrushPreset::default_sai2_smudge(14.0), "smudge"))
    } else if raw_lower.contains("binary")
        || raw_lower.contains("pixel")
        || raw_lower.contains("dot")
    {
        Some((BrushPreset::default_binary_pen(1.5), "binary_pen"))
    } else if matches!(
        raw_lower,
        "pen" | "ink" | "brush" | "gpen" | "g_pen" | "round_pen" | "mapping_pen"
    ) || raw_lower.contains("pen")
        || raw_lower.contains("ink")
        || raw_lower.contains("brush")
        || raw_lower.contains("acrylic")
        || raw_lower.contains("crayon")
        || raw_lower.contains("flat")
        || raw_lower.contains("bristle")
        || raw_lower.contains("calligraphy")
    {
        Some((BrushPreset::default_pen(4.0), "pen"))
    } else {
        None
    }
}

/// Parses a SAI2 brush `.ini` text configuration into a [`BrushPreset`] plus relative asset references.
pub fn parse_sai2_brush_ini(
    text: &str,
    fallback_name: &str,
    default_group: Option<&str>,
) -> Result<ParsedSai2BrushIni, Sai2BrushError> {
    let mut pairs: Vec<(String, String)> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with(';')
            || line.starts_with('#')
            || (line.starts_with('[') && line.ends_with(']'))
        {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        let val = v.trim().trim_matches('"').trim_matches('\'').trim();
        if !key.is_empty() && !val.is_empty() {
            pairs.push((key, val.to_owned()));
        }
    }

    if pairs.is_empty() {
        return Err(Sai2BrushError::InvalidIni(
            "no key=value entries found".to_owned(),
        ));
    }

    let mut tool_hint = pairs
        .iter()
        .find(|(k, _)| matches!(k.as_str(), "type" | "tool" | "mode" | "kind" | "brush_type"))
        .map(|(_, v)| v.to_ascii_lowercase());

    let (mut preset, canonical_hint) = match tool_hint.as_deref().and_then(classify_sai2_tool_type)
    {
        Some((p, hint)) => (p, Some(hint)),
        None => {
            tool_hint = None;
            (BrushPreset::default_pen(4.0), None)
        }
    };
    preset.tool_hint = canonical_hint.map(str::to_owned);

    let clean_fallback = fallback_name.trim();
    preset.name = if clean_fallback.is_empty() {
        "SAI2 Brush".to_owned()
    } else {
        clean_fallback.to_owned()
    };
    preset.group = default_group
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| Some("Imported · SAI2".to_owned()));
    preset.author = Some(BrushAuthor {
        name: "PaintTool SAI2 (.ini)".to_owned(),
        handle: None,
        url: None,
        support_links: Vec::new(),
    });
    preset.license = Some("custom".to_owned());
    let default_tip_id = preset.tip_id.clone();

    let mut recognized = 0usize;
    let mut explicit_texture_strength = false;
    let mut explicit_no_texture = false;
    let mut pressure_size_enabled: Option<bool> = None;
    let mut pressure_density_enabled: Option<bool> = None;
    let mut tip_asset_ref: Option<String> = None;
    let mut texture_asset_ref: Option<String> = None;
    let mut warnings = Vec::new();

    for (key, val) in &pairs {
        match key.as_str() {
            "name" | "title" => {
                preset.name = val.clone();
            }
            "group" | "category" | "folder" => {
                preset.group = Some(val.clone());
            }
            "type" | "tool" | "mode" | "kind" | "brush_type" => {
                if classify_sai2_tool_type(&val.to_ascii_lowercase()).is_some() {
                    recognized += 1;
                }
            }
            "size" | "diameter" | "max_size" => {
                if let Some(v) = parse_f32(val) {
                    recognized += 1;
                    preset.base_radius = (v * 0.5).clamp(0.5, 256.0);
                }
            }
            "radius" => {
                if let Some(v) = parse_f32(val) {
                    recognized += 1;
                    preset.base_radius = v.clamp(0.5, 256.0);
                }
            }
            "minsize" | "min_size" | "min_diameter" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.pressure_size.min = r;
                }
            }
            "density" | "opacity" | "alpha" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.opacity = r.clamp(0.01, 1.0);
                }
            }
            "mindensity" | "min_density" | "min_opacity" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.pressure_opacity.min = r;
                }
            }
            "hardness" | "edge" | "edge_hardness" | "quality" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.hardness = r;
                }
            }
            "spacing" | "interval" => {
                if let Some(v) = parse_f32(val) {
                    recognized += 1;
                    let norm = if val.contains('%') || v > 4.0 {
                        v / 100.0
                    } else {
                        v
                    };
                    preset.spacing = norm.clamp(0.01, 4.0);
                }
            }
            "roundness" | "flatness" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.roundness = r.clamp(0.05, 1.0);
                }
            }
            "angle" | "rotation" => {
                if let Some(deg) = parse_f32(val) {
                    recognized += 1;
                    preset.rotation = deg.to_radians();
                }
            }
            "angle_follow" | "follow_angle" => {
                if let Some(b) = parse_bool(val) {
                    recognized += 1;
                    preset.angle_follow = b;
                }
            }
            "blending" | "blend" | "mix" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.blending = r;
                }
            }
            "dilution" | "water" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.dilution = r;
                }
            }
            "persistence" | "color_stretch" | "stretch" | "persist" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.persistence = r.clamp(0.0, 0.99);
                }
            }
            "color_amount" | "paint_load" | "load" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.color_amount = r;
                }
            }
            "keep_opacity" | "keepopacity" | "keep_alpha" => {
                if let Some(b) = parse_bool(val) {
                    recognized += 1;
                    preset.keep_opacity = b;
                }
            }
            "wet_edge" | "wetedge" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    preset.wet_edge = r;
                }
            }
            "binary" | "binary_mode" | "aa_off" => {
                if let Some(b) = parse_bool(val) {
                    recognized += 1;
                    preset.binary_mode = b;
                }
            }
            "pressure_size" | "press_size" => {
                if let Some(b) = parse_bool(val) {
                    recognized += 1;
                    pressure_size_enabled = Some(b);
                }
            }
            "pressure_density" | "pressure_opacity" | "press_density" => {
                if let Some(b) = parse_bool(val) {
                    recognized += 1;
                    pressure_density_enabled = Some(b);
                }
            }
            "bristle" | "elemap" | "blotmap" | "tip" | "shape" | "brush_form" => {
                recognized += 1;
                if is_none_token(val) {
                    tip_asset_ref = None;
                    preset.tip_id.clone_from(&default_tip_id);
                } else {
                    tip_asset_ref = Some(val.clone());
                }
            }
            "texture" | "papertex" | "paper" => {
                recognized += 1;
                if is_none_token(val) {
                    explicit_no_texture = true;
                    texture_asset_ref = None;
                    preset.texture_kind = BrushTextureKind::None;
                    preset.texture_id = None;
                    preset.texture_strength = 0.0;
                    preset.texture_edge_only = 0.0;
                } else {
                    explicit_no_texture = false;
                    texture_asset_ref = Some(val.clone());
                }
            }
            "texture_depth" | "texture_strength" | "tex_strength" | "depth" => {
                if let Some(r) = ratio_from_ini(val) {
                    recognized += 1;
                    explicit_texture_strength = true;
                    preset.texture_strength = r;
                }
            }
            "texture_scale" | "tex_scale" => {
                if let Some(v) = parse_f32(val) {
                    recognized += 1;
                    let norm = if val.contains('%') || v > 16.0 {
                        v / 100.0
                    } else {
                        v
                    };
                    preset.texture_scale = norm.clamp(0.1, 16.0);
                }
            }
            _ => {}
        }
    }

    if explicit_no_texture {
        texture_asset_ref = None;
        preset.texture_kind = BrushTextureKind::None;
        preset.texture_id = None;
        preset.texture_strength = 0.0;
        preset.texture_edge_only = 0.0;
    } else if texture_asset_ref.is_some()
        && !explicit_texture_strength
        && preset.texture_strength <= 1e-4
    {
        preset.texture_strength = 0.55;
    }
    if pressure_size_enabled == Some(false) {
        preset.pressure_size.min = 1.0;
        preset.pressure_size.max = 1.0;
    }
    if pressure_density_enabled == Some(false) {
        preset.pressure_opacity.min = 1.0;
        preset.pressure_opacity.max = 1.0;
    }
    if !preset.binary_mode && preset.tool_hint.as_deref() == Some("binary_pen") {
        preset.tool_hint = Some("pen".to_owned());
        tool_hint = Some("pen".to_owned());
    }
    if recognized == 0 {
        return Err(Sai2BrushError::InvalidIni(
            "no recognized SAI2 brush parameters".to_owned(),
        ));
    }

    preset.id = sai2_preset_id_with_assets(text, &preset.name, None, None);

    if tip_asset_ref.as_deref().is_some_and(contains_parent_escape) {
        warnings.push("Ignored unsafe parent-directory tip path in SAI2 .ini".to_owned());
        tip_asset_ref = None;
    }
    if texture_asset_ref
        .as_deref()
        .is_some_and(contains_parent_escape)
    {
        warnings.push("Ignored unsafe parent-directory texture path in SAI2 .ini".to_owned());
        texture_asset_ref = None;
    }

    Ok(ParsedSai2BrushIni {
        preset,
        tool_hint,
        tip_asset_ref,
        texture_asset_ref,
        warnings,
    })
}

/// Builds a deterministic SAI2 preset ID incorporating the INI text, preset name,
/// and resolved tip/texture asset identities so identical INIs with distinct bitmaps
/// do not collide while exact reimports still deduplicate.
#[must_use]
pub fn sai2_preset_id_with_assets(
    ini_text: &str,
    preset_name: &str,
    tip_asset_key: Option<&str>,
    texture_asset_key: Option<&str>,
) -> String {
    let slug = slugify_id(preset_name);
    if tip_asset_key.is_none() && texture_asset_key.is_none() {
        let digest = fnv1a_64_hex(ini_text.as_bytes());
        return format!("sai2-{slug}-{}", &digest[..8]);
    }
    let mut buf = Vec::with_capacity(
        ini_text.len()
            + tip_asset_key.map_or(0, str::len)
            + texture_asset_key.map_or(0, str::len)
            + 16,
    );
    buf.extend_from_slice(ini_text.as_bytes());
    buf.push(0);
    if let Some(tip_key) = tip_asset_key {
        buf.extend_from_slice(b"tip:");
        buf.extend_from_slice(tip_key.as_bytes());
    }
    buf.push(0);
    if let Some(tex_key) = texture_asset_key {
        buf.extend_from_slice(b"tex:");
        buf.extend_from_slice(tex_key.as_bytes());
    }
    let digest = fnv1a_64_hex(&buf);
    format!("sai2-{slug}-{}", &digest[..8])
}

/// Selects a unique case-insensitive match from `candidates`, preferring an exact match first
/// and returning `None` when zero or multiple distinct candidates fold to `target`.
#[must_use]
pub fn pick_unique_case_insensitive_match<'a>(
    target: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let target_lower = target.to_lowercase();
    let mut ci_match: Option<&'a str> = None;
    let mut ambiguous = false;
    for cand in candidates {
        if cand == target {
            return Some(cand);
        }
        if cand.to_lowercase() == target_lower {
            if let Some(prev) = ci_match {
                if prev != cand {
                    ambiguous = true;
                }
            } else {
                ci_match = Some(cand);
            }
        }
    }
    if ambiguous {
        None
    } else {
        ci_match
    }
}

fn find_unique_case_insensitive_child(
    dir: &Path,
    target_name: &str,
    want_dir: bool,
    allowed_root: &Path,
) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let target_lower = target_name.to_lowercase();
    let mut exact: Option<PathBuf> = None;
    let mut ci_canon: Option<PathBuf> = None;
    let mut ci_raw: Option<PathBuf> = None;
    let mut ambiguous = false;
    for entry in entries.flatten() {
        let fname_os = entry.file_name();
        let Some(fname) = fname_os.to_str() else {
            continue;
        };
        let path = entry.path();
        if fname == target_name {
            let Ok(canon) = std::fs::canonicalize(&path) else {
                continue;
            };
            let is_kind = if want_dir {
                canon.is_dir()
            } else {
                canon.is_file()
            };
            if canon.starts_with(allowed_root) && is_kind {
                exact = Some(canon);
                break;
            }
            continue;
        }
        if fname.to_lowercase() == target_lower {
            let Ok(canon) = std::fs::canonicalize(&path) else {
                continue;
            };
            let is_kind = if want_dir {
                canon.is_dir()
            } else {
                canon.is_file()
            };
            if canon.starts_with(allowed_root) && is_kind {
                if let Some(ref prev_canon) = ci_canon {
                    if prev_canon != &canon || ci_raw.as_ref() != Some(&path) {
                        ambiguous = true;
                    }
                } else {
                    ci_canon = Some(canon);
                    ci_raw = Some(path);
                }
            }
        }
    }
    exact.or_else(|| (!ambiguous).then_some(ci_canon).flatten())
}

fn resolve_case_insensitive_contained_file(
    root_dir: &Path,
    rel_sub: &Path,
    allowed_root: &Path,
) -> Option<PathBuf> {
    let mut comps = Vec::new();
    for comp in rel_sub.components() {
        match comp {
            Component::Normal(os) => comps.push(os),
            Component::CurDir => continue,
            _ => return None,
        }
    }
    let (&last, dirs) = comps.split_last()?;
    let mut cur = std::fs::canonicalize(root_dir).ok()?;
    if !cur.starts_with(allowed_root) || !cur.is_dir() {
        return None;
    }
    for &dir_os in dirs {
        let dir_str = dir_os.to_str()?;
        let exact = cur.join(dir_os);
        if let Ok(canon) = std::fs::canonicalize(&exact) {
            if canon.starts_with(allowed_root) && canon.is_dir() {
                cur = canon;
                continue;
            }
        }
        cur = find_unique_case_insensitive_child(&cur, dir_str, true, allowed_root)?;
    }

    let last_str = last.to_str()?;
    if let Some(verified) = find_unique_case_insensitive_child(&cur, last_str, false, allowed_root)
    {
        return Some(verified);
    }
    if Path::new(last).extension().is_none() {
        for ext in ["bmp", "png"] {
            let target = format!("{last_str}.{ext}");
            if let Some(verified) =
                find_unique_case_insensitive_child(&cur, &target, false, allowed_root)
            {
                return Some(verified);
            }
        }
    }
    None
}

/// Safely resolves a relative SAI2 tip/texture reference inside `base_dir` or its immediate parent's
/// named asset folders (`subdirs`), rejecting absolute paths, `..` traversal, and symlink escapes.
#[must_use]
pub fn resolve_sai2_asset_relative_path(
    base_dir: &Path,
    raw_ref: &str,
    subdirs: &[&str],
) -> Option<PathBuf> {
    let trimmed = raw_ref.trim().trim_matches('"').trim_matches('\'');
    if trimmed.is_empty() || contains_parent_escape(trimmed) {
        return None;
    }
    let normalized = trimmed.replace('\\', "/");
    let rel_path = Path::new(&normalized);
    if rel_path.is_absolute() {
        return None;
    }
    let file_name = rel_path.file_name()?;

    let canon_base = std::fs::canonicalize(base_dir).ok()?;
    let canon_parent = base_dir
        .parent()
        .map(|parent| {
            if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            }
        })
        .and_then(|parent| std::fs::canonicalize(parent).ok())
        .filter(|p| p != &canon_base)
        .or_else(|| canon_base.parent().map(Path::to_path_buf));

    let mut search_specs: Vec<(&Path, PathBuf, &PathBuf)> =
        vec![(base_dir, rel_path.to_path_buf(), &canon_base)];
    for &sub in subdirs {
        search_specs.push((base_dir, Path::new(sub).join(file_name), &canon_base));
        search_specs.push((base_dir, Path::new(sub).join(rel_path), &canon_base));
    }
    if let Some(ref canon_p) = canon_parent {
        for &sub in subdirs {
            search_specs.push((canon_p.as_path(), Path::new(sub).join(file_name), canon_p));
        }
    }

    for &(root_dir, ref rel_sub, allowed_root) in &search_specs {
        let cand = root_dir.join(rel_sub);
        if let Some(verified) = verify_contained_file(&cand, allowed_root) {
            return Some(verified);
        }
        if cand.extension().is_none() {
            for ext in ["bmp", "png", "BMP", "PNG"] {
                let with_ext = cand.with_extension(ext);
                if let Some(verified) = verify_contained_file(&with_ext, allowed_root) {
                    return Some(verified);
                }
            }
        }
    }

    for &(root_dir, ref rel_sub, allowed_root) in &search_specs {
        if let Some(verified) =
            resolve_case_insensitive_contained_file(root_dir, rel_sub, allowed_root)
        {
            return Some(verified);
        }
    }
    None
}

fn verify_contained_file(cand: &Path, allowed_root: &Path) -> Option<PathBuf> {
    let canon = std::fs::canonicalize(cand).ok()?;
    (canon.starts_with(allowed_root) && canon.is_file()).then_some(canon)
}

/// Decodes an uncompressed 8-bit indexed, 24-bit BGR, or 32-bit BGRA Windows `.bmp` into grayscale,
/// downsampled deterministically to `<= max_dim.clamp(16, 512)`.
pub fn decode_bmp_grayscale(
    bytes: &[u8],
    max_dim: u32,
) -> Result<(u32, u32, Vec<u8>), Sai2BrushError> {
    if bytes.len() < 54 || &bytes[..2] != b"BM" {
        return Err(Sai2BrushError::InvalidBmp("missing BM header".to_owned()));
    }
    let pixel_offset = read_u32_le(bytes, 10)
        .ok_or_else(|| Sai2BrushError::InvalidBmp("truncated file header".to_owned()))?
        as usize;
    let dib_size = read_u32_le(bytes, 14)
        .ok_or_else(|| Sai2BrushError::InvalidBmp("truncated DIB header".to_owned()))?
        as usize;
    if dib_size < 40 || 14usize.saturating_add(dib_size) > bytes.len() {
        return Err(Sai2BrushError::InvalidBmp(
            "unsupported DIB header".to_owned(),
        ));
    }
    let width_i = read_i32_le(bytes, 18)
        .ok_or_else(|| Sai2BrushError::InvalidBmp("missing width".to_owned()))?;
    let height_i = read_i32_le(bytes, 22)
        .ok_or_else(|| Sai2BrushError::InvalidBmp("missing height".to_owned()))?;
    if width_i <= 0 || height_i == 0 {
        return Err(Sai2BrushError::InvalidBmp("invalid dimensions".to_owned()));
    }
    let width = u32::try_from(width_i)
        .map_err(|_| Sai2BrushError::InvalidBmp("invalid width".to_owned()))?;
    let height = height_i.unsigned_abs();
    if width > MAX_BMP_DIM || height > MAX_BMP_DIM {
        return Err(Sai2BrushError::InvalidBmp(
            "dimensions exceed 4096px limit".to_owned(),
        ));
    }
    let top_down = height_i < 0;
    let planes = read_u16_le(bytes, 26).unwrap_or(0);
    let bpp = read_u16_le(bytes, 28).unwrap_or(0);
    let compression = read_u32_le(bytes, 30).unwrap_or(u32::MAX);
    if planes != 1 || compression != 0 || !matches!(bpp, 8 | 24 | 32) {
        return Err(Sai2BrushError::InvalidBmp(format!(
            "unsupported BMP format (bpp={bpp}, compression={compression})"
        )));
    }
    let colors_used = read_u32_le(bytes, 46).unwrap_or(0) as usize;

    let w = width as usize;
    let h = height as usize;
    let row_stride = (w * usize::from(bpp)).div_ceil(32) * 4;
    let needed = pixel_offset
        .checked_add(
            row_stride
                .checked_mul(h)
                .ok_or_else(|| Sai2BrushError::InvalidBmp("size overflow".to_owned()))?,
        )
        .ok_or_else(|| Sai2BrushError::InvalidBmp("offset overflow".to_owned()))?;
    if needed > bytes.len() {
        return Err(Sai2BrushError::InvalidBmp(
            "truncated pixel data".to_owned(),
        ));
    }

    let palette_off = 14 + dib_size;
    let palette_count = if colors_used == 0 {
        256usize
    } else {
        colors_used.min(256)
    };
    let mut palette_luma = [0u8; 256];
    let has_palette = bpp == 8 && palette_off.saturating_add(palette_count * 4) <= pixel_offset;
    for (idx, slot) in palette_luma.iter_mut().enumerate() {
        if has_palette && idx < palette_count {
            let off = palette_off + idx * 4;
            *slot = bgr_to_luma(bytes[off], bytes[off + 1], bytes[off + 2]);
        } else {
            *slot = idx as u8;
        }
    }

    let mut gray = vec![0u8; w * h];
    for row_idx in 0..h {
        let src_row = pixel_offset + row_idx * row_stride;
        let dst_y = if top_down { row_idx } else { h - 1 - row_idx };
        let dst_row = dst_y * w;
        match bpp {
            8 => {
                for x in 0..w {
                    gray[dst_row + x] = palette_luma[usize::from(bytes[src_row + x])];
                }
            }
            24 => {
                for x in 0..w {
                    let off = src_row + x * 3;
                    gray[dst_row + x] = bgr_to_luma(bytes[off], bytes[off + 1], bytes[off + 2]);
                }
            }
            32 => {
                for x in 0..w {
                    let off = src_row + x * 4;
                    gray[dst_row + x] = bgr_to_luma(bytes[off], bytes[off + 1], bytes[off + 2]);
                }
            }
            _ => unreachable!(),
        }
    }

    normalize_grayscale_dimensions(width, height, &gray, max_dim)
        .ok_or_else(|| Sai2BrushError::InvalidBmp("failed to normalize BMP".to_owned()))
}

/// Converts straight RGBA8 pixels to normalized 8-bit grayscale (`max_dim.clamp(16, 512)`).
pub fn rgba8_to_grayscale_normalized(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_dim: u32,
) -> Result<(u32, u32, Vec<u8>), Sai2BrushError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| Sai2BrushError::InvalidImage("dimension overflow".to_owned()))?;
    if width == 0 || height == 0 || rgba.len() < expected {
        return Err(Sai2BrushError::InvalidImage(
            "truncated RGBA8 buffer".to_owned(),
        ));
    }
    let px_count = (width as usize) * (height as usize);
    let mut white_luma = Vec::with_capacity(px_count);
    let mut inv_alpha = Vec::with_capacity(px_count);
    let mut min_w = u8::MAX;
    let mut max_w = 0u8;
    let mut min_a = u8::MAX;
    let mut max_a = 0u8;

    for &px in rgba[..expected].as_chunks::<4>().0 {
        let a = px[3];
        let luma = rgb_to_luma(px[0], px[1], px[2]);
        let blended = ((u16::from(luma) * u16::from(a) + 255 * u16::from(255 - a) + 127) / 255)
            .min(255) as u8;
        min_w = min_w.min(blended);
        max_w = max_w.max(blended);
        min_a = min_a.min(a);
        max_a = max_a.max(a);
        white_luma.push(blended);
        inv_alpha.push(255 - a);
    }

    let gray = if max_w.saturating_sub(min_w) < 10 && max_a.saturating_sub(min_a) > 20 {
        inv_alpha
    } else {
        white_luma
    };
    normalize_grayscale_dimensions(width, height, &gray, max_dim)
        .ok_or_else(|| Sai2BrushError::InvalidImage("failed to downsample RGBA8".to_owned()))
}

/// Extracts normalized 8-bit brush tip alpha (`0` = transparent, `255` = ink) from straight RGBA8.
///
/// Images with genuine transparency preserve their alpha channel directly so marks reaching bitmap
/// corners are never misclassified as light-background cutouts; fully opaque images fall back to
/// luminance + [`normalize_sai2_tip_alpha`].
pub fn rgba8_to_tip_alpha_normalized(
    width: u32,
    height: u32,
    rgba: &[u8],
    max_dim: u32,
) -> Result<(u32, u32, Vec<u8>), Sai2BrushError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| Sai2BrushError::InvalidImage("dimension overflow".to_owned()))?;
    if width == 0 || height == 0 || rgba.len() < expected {
        return Err(Sai2BrushError::InvalidImage(
            "truncated RGBA8 buffer".to_owned(),
        ));
    }
    let px_count = (width as usize) * (height as usize);
    let mut min_a = u8::MAX;
    let mut alpha_buf = Vec::with_capacity(px_count);
    for &px in rgba[..expected].as_chunks::<4>().0 {
        min_a = min_a.min(px[3]);
        alpha_buf.push(px[3]);
    }
    if min_a < 250 {
        return normalize_grayscale_dimensions(width, height, &alpha_buf, max_dim).ok_or_else(
            || Sai2BrushError::InvalidImage("failed to normalize RGBA8 tip".to_owned()),
        );
    }
    let luma: Vec<u8> = rgba[..expected]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| rgb_to_luma(px[0], px[1], px[2]))
        .collect();
    let (nw, nh, gray) = normalize_grayscale_dimensions(width, height, &luma, max_dim)
        .ok_or_else(|| Sai2BrushError::InvalidImage("failed to normalize opaque tip".to_owned()))?;
    Ok((nw, nh, normalize_sai2_tip_alpha(nw, nh, &gray)))
}

/// Converts grayscale bitmap luminance into brush tip alpha (`0` = transparent, `255` = ink).
/// Automatically inverts dark-ink-on-white bitmaps (SAI2 `blotmap`/`elemap`/`bristle` convention).
#[must_use]
pub fn normalize_sai2_tip_alpha(width: u32, height: u32, gray: &[u8]) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || gray.len() < w * h {
        return Vec::new();
    }
    let corners = [gray[0], gray[w - 1], gray[(h - 1) * w], gray[h * w - 1]];
    let corner_avg = corners.iter().map(|&c| u16::from(c)).sum::<u16>() / 4;
    let min_val = gray[..w * h].iter().copied().min().unwrap_or(255);
    if corner_avg >= 220 && min_val < 200 {
        gray[..w * h].iter().map(|&v| 255 - v).collect()
    } else {
        gray[..w * h].to_vec()
    }
}

#[inline]
fn rgb_to_luma(r: u8, g: u8, b: u8) -> u8 {
    ((0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b))
        .round()
        .clamp(0.0, 255.0)) as u8
}

#[inline]
fn bgr_to_luma(b: u8, g: u8, r: u8) -> u8 {
    rgb_to_luma(r, g, b)
}

#[inline]
fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let s = bytes.get(off..off + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let s = bytes.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn read_i32_le(bytes: &[u8], off: usize) -> Option<i32> {
    let s = bytes.get(off..off + 4)?;
    Some(i32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn parse_f32(raw: &str) -> Option<f32> {
    let v = raw
        .trim()
        .trim_end_matches('%')
        .trim_end_matches("px")
        .trim()
        .parse::<f32>()
        .ok()?;
    v.is_finite().then_some(v)
}

fn ratio_from_ini(raw: &str) -> Option<f32> {
    let v = parse_f32(raw)?;
    let has_percent = raw.contains('%');
    let ratio = if has_percent || v > 1.0 { v / 100.0 } else { v };
    Some(ratio.clamp(0.0, 1.0))
}

fn parse_bool(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn is_none_token(raw: &str) -> bool {
    let low = raw.trim().to_ascii_lowercase();
    low.is_empty()
        || matches!(
            low.as_str(),
            "none" | "null" | "(none)" | "0" | "simple" | "simple circle" | "round"
        )
}

fn contains_parent_escape(raw: &str) -> bool {
    let norm = raw.trim().replace('\\', "/");
    let bytes = norm.as_bytes();
    if norm.starts_with('/')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
    {
        return true;
    }
    let p = Path::new(&norm);
    p.is_absolute()
        || p.components()
            .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)))
}

fn slugify_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "brush".to_owned()
    } else {
        trimmed.chars().take(24).collect()
    }
}
