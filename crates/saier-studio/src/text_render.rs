use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::OnceLock;

use saier_scene::{
    f32_to_u16, u16_to_f32, TextAlign, TextLayerSpec, TextOrientation, TileBuffer, TileCoord,
};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider, Tag};

struct CachedFontBytes {
    family: String,
    aliases: Vec<String>,
    weight: u16,
    italic: bool,
    face: u32,
    file: std::sync::Arc<FontFile>,
}

struct FontFile {
    path: PathBuf,
    bytes: OnceLock<Vec<u8>>,
}

impl CachedFontBytes {
    fn font(&self) -> Option<FontRef<'_>> {
        let bytes = self
            .file
            .bytes
            .get_or_init(|| std::fs::read(&self.file.path).unwrap_or_default());
        FontRef::from_index(bytes, self.face).ok()
    }
}

#[cfg(windows)]
fn windows_fonts(paths: &mut Vec<PathBuf>) {
    use std::{
        os::windows::ffi::OsStringExt,
        ptr::{null, null_mut},
    };
    use windows_sys::Win32::System::{Environment::ExpandEnvironmentStringsW, Registry::*};
    let system = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()))
        .join("Fonts");
    paths.extend([system.join("msyh.ttc"), system.join("arial.ttf")]);
    let user =
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join(r"Microsoft\Windows\Fonts"));
    let key: Vec<u16> = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Fonts"
        .encode_utf16()
        .chain([0])
        .collect();
    for (root, dir) in [
        (HKEY_LOCAL_MACHINE, Some(system)),
        (HKEY_CURRENT_USER, user),
    ] {
        if let Some(dir) = &dir {
            scan_font_dir(dir, 2, paths);
        }
        let mut handle = null_mut();
        // SAFETY: key is NUL terminated, handle is closed after enumeration.
        if unsafe { RegOpenKeyExW(root, key.as_ptr(), 0, KEY_QUERY_VALUE, &mut handle) } != 0 {
            continue;
        }
        let mut name = vec![0u16; 16384];
        let mut data = vec![0u16; 32768];
        for index in 0.. {
            let mut n = name.len() as u32;
            let mut bytes = (data.len() * 2) as u32;
            let mut kind = 0;
            // SAFETY: lengths are reset in UTF-16 units (name) and bytes (data).
            let result = unsafe {
                RegEnumValueW(
                    handle,
                    index,
                    name.as_mut_ptr(),
                    &mut n,
                    null(),
                    &mut kind,
                    data.as_mut_ptr().cast(),
                    &mut bytes,
                )
            };
            if result == windows_sys::Win32::Foundation::ERROR_MORE_DATA {
                continue;
            }
            if result != 0 {
                break;
            }
            if !matches!(kind, REG_SZ | REG_EXPAND_SZ) || bytes < 2 {
                continue;
            }
            let mut value = data[..bytes as usize / 2].to_vec();
            value.push(0);
            if kind == REG_EXPAND_SZ {
                let mut expanded = vec![0u16; 32768];
                // SAFETY: value has a terminator and output has the indicated capacity.
                let count = unsafe {
                    ExpandEnvironmentStringsW(
                        value.as_ptr(),
                        expanded.as_mut_ptr(),
                        expanded.len() as u32,
                    )
                };
                if count == 0 || count as usize > expanded.len() {
                    continue;
                }
                value = expanded;
            }
            let end = value.iter().position(|v| *v == 0).unwrap_or(value.len());
            let path = PathBuf::from(std::ffi::OsString::from_wide(&value[..end]));
            if path.is_absolute() {
                paths.push(path);
            } else if let Some(dir) = &dir {
                paths.push(dir.join(path));
            }
        }
        unsafe {
            RegCloseKey(handle);
        }
    }
}

static SYSTEM_FONT_CACHE: OnceLock<Vec<CachedFontBytes>> = OnceLock::new();
static SYSTEM_FONT_NAMES: OnceLock<Vec<String>> = OnceLock::new();

fn scan_font_dir(dir: &std::path::Path, depth: u8, out: &mut Vec<PathBuf>) {
    if depth == 0 || !dir.is_dir() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            scan_font_dir(&p, depth - 1, out);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            let ext_lo = ext.to_ascii_lowercase();
            if matches!(ext_lo.as_str(), "ttf" | "otf" | "ttc" | "otc") {
                out.push(p);
            }
        }
    }
}

fn load_system_fonts() -> &'static [CachedFontBytes] {
    SYSTEM_FONT_CACHE.get_or_init(|| {
        let mut candidate_paths: Vec<PathBuf> = [
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/STHeiti Light.ttc",
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();

        let mut scanned = Vec::new();
        for dir in [
            std::path::Path::new("/System/Library/Fonts"),
            std::path::Path::new("/Library/Fonts"),
            std::path::Path::new("/usr/share/fonts"),
        ] {
            scan_font_dir(dir, 2, &mut scanned);
        }
        #[cfg(windows)]
        windows_fonts(&mut candidate_paths);
        scanned.sort();
        #[cfg(not(windows))]
        scanned.truncate(24);
        candidate_paths.extend(scanned);
        let mut seen = std::collections::HashSet::new();
        let mut loaded = Vec::new();
        for path in candidate_paths {
            if !path.is_file() || !seen.insert(path.to_string_lossy().to_lowercase()) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(collection) = skrifa::raw::FileRef::new(&bytes) else {
                continue;
            };
            let stem = path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let file = std::sync::Arc::new(FontFile {
                path,
                bytes: OnceLock::new(),
            });
            for (face, font) in collection.fonts().enumerate() {
                use skrifa::string::StringId;
                let Ok(font) = font else { continue };
                let mut names = Vec::new();
                for id in [StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME] {
                    let mut localized: Vec<_> = font
                        .localized_strings(id)
                        .map(|name| {
                            let lang = name.language().unwrap_or_default();
                            let rank = if lang.starts_with("zh") {
                                0
                            } else if lang.starts_with("ja") {
                                1
                            } else if lang.starts_with("en") {
                                2
                            } else {
                                3
                            };
                            (rank, name.to_string())
                        })
                        .filter(|(_, name)| !name.trim().is_empty())
                        .collect();
                    localized.sort_by_key(|(rank, _)| *rank);
                    names.extend(localized.into_iter().map(|(_, name)| name));
                }
                names.push(stem.clone());
                let attributes = font.attributes();
                loaded.push(CachedFontBytes {
                    family: if cfg!(windows) {
                        names[0].clone()
                    } else {
                        stem.clone()
                    },
                    aliases: names,
                    weight: attributes.weight.value() as u16,
                    italic: attributes.style != skrifa::attribute::Style::Normal,
                    face: face as u32,
                    file: file.clone(),
                });
            }
        }
        loaded
    })
}

/// Returns deduplicated cached OS font family names (always starting with `"Default"`).
#[must_use]
pub fn list_system_fonts() -> &'static [String] {
    SYSTEM_FONT_NAMES.get_or_init(|| {
        let mut names = BTreeMap::<String, String>::new();
        for f in load_system_fonts() {
            names
                .entry(f.family.to_lowercase())
                .or_insert_with(|| f.family.clone());
        }
        let mut out = vec!["Default".to_owned()];
        names.remove("default");
        out.extend(names.into_values());
        out
    })
}

#[derive(Default)]
struct PolygonEdgeCollector {
    edges: Vec<([f32; 2], [f32; 2])>,
    start: Option<[f32; 2]>,
    cur: [f32; 2],
    baseline_y: f32,
    offset_x: f32,
    italic_shear: f32,
}

impl PolygonEdgeCollector {
    #[inline]
    fn to_doc(&self, x: f32, y: f32) -> [f32; 2] {
        [
            self.offset_x + x + y * self.italic_shear,
            self.baseline_y - y,
        ]
    }
}

impl OutlinePen for PolygonEdgeCollector {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.to_doc(x, y);
        self.start = Some(p);
        self.cur = p;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.to_doc(x, y);
        if (p[0] - self.cur[0]).abs() > 1e-4 || (p[1] - self.cur[1]).abs() > 1e-4 {
            self.edges.push((self.cur, p));
            self.cur = p;
        }
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let p0 = self.cur;
        let p1 = self.to_doc(cx0, cy0);
        let p2 = self.to_doc(x, y);
        let steps = 8usize;
        let mut prev = p0;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let next = [
                u * u * p0[0] + 2.0 * u * t * p1[0] + t * t * p2[0],
                u * u * p0[1] + 2.0 * u * t * p1[1] + t * t * p2[1],
            ];
            if (next[0] - prev[0]).abs() > 1e-4 || (next[1] - prev[1]).abs() > 1e-4 {
                self.edges.push((prev, next));
                prev = next;
            }
        }
        self.cur = p2;
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let p0 = self.cur;
        let p1 = self.to_doc(cx0, cy0);
        let p2 = self.to_doc(cx1, cy1);
        let p3 = self.to_doc(x, y);
        let steps = 12usize;
        let mut prev = p0;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let u2 = u * u;
            let t2 = t * t;
            let next = [
                u2 * u * p0[0] + 3.0 * u2 * t * p1[0] + 3.0 * u * t2 * p2[0] + t2 * t * p3[0],
                u2 * u * p0[1] + 3.0 * u2 * t * p1[1] + 3.0 * u * t2 * p2[1] + t2 * t * p3[1],
            ];
            if (next[0] - prev[0]).abs() > 1e-4 || (next[1] - prev[1]).abs() > 1e-4 {
                self.edges.push((prev, next));
                prev = next;
            }
        }
        self.cur = p3;
    }

    fn close(&mut self) {
        if let Some(st) = self.start {
            if (st[0] - self.cur[0]).abs() > 1e-4 || (st[1] - self.cur[1]).abs() > 1e-4 {
                self.edges.push((self.cur, st));
                self.cur = st;
            }
        }
    }
}

/// Minimal deterministic 5x7 ASCII bitmap glyph fallback when system fonts do not cover a char.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' | 'a' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' | 'b' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' | 'c' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' | 'd' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' | 'e' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' | 'f' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' | 'g' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' | 'h' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' | 'i' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' | 'j' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' | 'k' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' | 'l' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' | 'm' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' | 'n' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' | 'o' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' | 'p' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' | 'q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' | 'r' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' | 's' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' | 't' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' | 'u' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' | 'v' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' | 'w' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' | 'x' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' | 'y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' | 'z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        ',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x08],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        ' ' => [0x00; 7],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
    }
}

type EdgeList = Vec<([f32; 2], [f32; 2])>;

fn find_glyph_font_match<'a>(
    font_family: &str,
    ch: char,
    weight: u16,
    fonts: &'a [CachedFontBytes],
) -> Option<(&'a CachedFontBytes, skrifa::GlyphId)> {
    let lookup = |f: &'a CachedFontBytes| Some((f, f.font()?.charmap().map(ch)?));
    if !font_family.is_empty() && font_family != "Default" {
        let mut matches: Vec<_> = fonts
            .iter()
            .filter(|f| {
                f.aliases
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(font_family))
            })
            .collect();
        matches.sort_by_key(|f| (f.italic, f.weight.abs_diff(weight)));
        if let Some(hit) = matches.into_iter().find_map(lookup) {
            return Some(hit);
        }
    }
    fonts.iter().find_map(lookup)
}

fn measure_glyph_advance(
    font_family: &str,
    ch: char,
    size_px: f32,
    font_weight: u16,
) -> Option<f32> {
    let size = Size::new(size_px);
    let fonts = load_system_fonts();
    let (font_data, gid) = find_glyph_font_match(font_family, ch, font_weight, fonts)?;
    let font = font_data.font()?;
    let wght_tag = Tag::new(b"wght");
    let var_loc = font.axes().get_by_tag(wght_tag).is_some().then(|| {
        font.axes()
            .location([(wght_tag, f32::from(font_weight.clamp(100, 900)))])
    });
    let loc = var_loc
        .as_ref()
        .map_or_else(LocationRef::default, LocationRef::from);
    let adv = font
        .glyph_metrics(size, loc)
        .advance_width(gid)
        .unwrap_or(size_px * 0.6);
    Some(adv)
}

fn find_glyph_edges(
    font_family: &str,
    ch: char,
    offset_x: f32,
    baseline_y: f32,
    size_px: f32,
    font_weight: u16,
    italic_shear: f32,
) -> Option<(EdgeList, f32, bool)> {
    let size = Size::new(size_px);
    let fonts = load_system_fonts();
    let (font_data, gid) = find_glyph_font_match(font_family, ch, font_weight, fonts)?;
    let font = font_data.font()?;
    let outline = font.outline_glyphs().get(gid)?;
    let wght_tag = Tag::new(b"wght");
    let has_var_wght = font.axes().get_by_tag(wght_tag).is_some();
    let var_loc = has_var_wght.then(|| {
        font.axes()
            .location([(wght_tag, f32::from(font_weight.clamp(100, 900)))])
    });
    let loc = var_loc
        .as_ref()
        .map_or_else(LocationRef::default, LocationRef::from);
    let adv = font
        .glyph_metrics(size, loc)
        .advance_width(gid)
        .unwrap_or(size_px * 0.6);
    let mut collector = PolygonEdgeCollector {
        offset_x,
        baseline_y,
        italic_shear,
        ..Default::default()
    };
    if outline
        .draw(DrawSettings::unhinted(size, loc), &mut collector)
        .is_ok()
    {
        return Some((
            collector.edges,
            adv,
            has_var_wght || font_data.weight >= 550,
        ));
    }
    None
}

fn scanline_fill_edges(
    edges: &[([f32; 2], [f32; 2])],
    color: [f32; 4],
    embolden_px: f32,
    canvas_w: u32,
    canvas_h: u32,
    tiles: &mut HashMap<TileCoord, TileBuffer>,
) {
    if edges.is_empty() {
        return;
    }
    let embolden = embolden_px.clamp(0.0, 4.0);
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &(a, b) in edges {
        min_x = min_x.min(a[0]).min(b[0]);
        min_y = min_y.min(a[1]).min(b[1]);
        max_x = max_x.max(a[0]).max(b[0]);
        max_y = max_y.max(a[1]).max(b[1]);
    }
    let x0 = (min_x.floor() as i32 - 1).clamp(0, canvas_w as i32 - 1);
    let y0 = (min_y.floor() as i32 - 1).clamp(0, canvas_h as i32 - 1);
    let x1 = ((max_x + embolden).ceil() as i32 + 1).clamp(0, canvas_w as i32 - 1);
    let y1 = (max_y.ceil() as i32 + 1).clamp(0, canvas_h as i32 - 1);
    if x1 < x0 || y1 < y0 {
        return;
    }
    let row_w = (x1 - x0 + 1) as usize;
    let mut row_cov = vec![0.0_f32; row_w];
    let mut hits: Vec<(f32, i32)> = Vec::with_capacity(16);
    const SUB_SAMPLES: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
    let ca = color[3].clamp(0.0, 1.0);

    for py in y0..=y1 {
        row_cov.fill(0.0);
        for &sy_off in &SUB_SAMPLES {
            let sy = py as f32 + sy_off;
            hits.clear();
            for &(a, b) in edges {
                let (y0e, y1e) = (a[1], b[1]);
                let (ymin, ymax) = (y0e.min(y1e), y0e.max(y1e));
                if sy < ymin || sy >= ymax || (y1e - y0e).abs() < 1e-6 {
                    continue;
                }
                let t = (sy - y0e) / (y1e - y0e);
                let ix = a[0] + (b[0] - a[0]) * t;
                let dir = if y1e > y0e { 1 } else { -1 };
                hits.push((ix, dir));
            }
            if hits.is_empty() {
                continue;
            }
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));

            let mut winding = 0i32;
            let mut hit_idx = 0usize;
            let mut span_start: Option<f32> = None;
            if embolden <= 0.02 {
                for (lx, cov_slot) in row_cov.iter_mut().enumerate() {
                    let px_c = (x0 + lx as i32) as f32 + 0.5;
                    while hit_idx < hits.len() && hits[hit_idx].0 <= px_c {
                        winding += hits[hit_idx].1;
                        hit_idx += 1;
                    }
                    if winding != 0 {
                        *cov_slot += 0.25;
                    }
                }
            } else {
                // Synthetic bold expands each filled horizontal span rightward by `embolden`.
                while hit_idx < hits.len() {
                    let prev_w = winding;
                    let hx = hits[hit_idx].0;
                    winding += hits[hit_idx].1;
                    hit_idx += 1;
                    if prev_w == 0 && winding != 0 {
                        span_start = Some(hx);
                    } else if prev_w != 0 && winding == 0 {
                        if let Some(sx) = span_start.take() {
                            let s0 = ((sx - 0.5).ceil() as i32 - x0).max(0) as usize;
                            let s1 = (((hx + embolden - 0.5).floor() as i32) - x0)
                                .clamp(-1, row_w as i32 - 1);
                            if s1 >= s0 as i32 {
                                for cov_slot in &mut row_cov[s0..=(s1 as usize)] {
                                    *cov_slot = (*cov_slot + 0.25).min(1.0);
                                }
                            }
                        }
                    }
                }
            }
        }
        for (lx, &cov) in row_cov.iter().enumerate() {
            if cov <= 1e-3 {
                continue;
            }
            let px = x0 + lx as i32;
            let a = (cov * ca).clamp(0.0, 1.0);
            let coord = TileCoord::from_pixel(px, py);
            let (ox, oy) = coord.pixel_origin();
            let buf = tiles.entry(coord).or_default();
            let prev = buf.get_pixel((px - ox) as u32, (py - oy) as u32);
            let inv = 1.0 - a;
            buf.set_pixel(
                (px - ox) as u32,
                (py - oy) as u32,
                [
                    f32_to_u16((color[0] * a + u16_to_f32(prev[0]) * inv).clamp(0.0, 1.0)),
                    f32_to_u16((color[1] * a + u16_to_f32(prev[1]) * inv).clamp(0.0, 1.0)),
                    f32_to_u16((color[2] * a + u16_to_f32(prev[2]) * inv).clamp(0.0, 1.0)),
                    f32_to_u16((a + u16_to_f32(prev[3]) * inv).clamp(0.0, 1.0)),
                ],
            );
        }
    }
}

#[inline]
fn transform_text_pt(
    p: [f32; 2],
    origin: [f32; 2],
    rotation_deg: f32,
    flip_x: bool,
    flip_y: bool,
) -> [f32; 2] {
    let mut lx = p[0] - origin[0];
    let mut ly = p[1] - origin[1];
    if flip_x {
        lx = -lx;
    }
    if flip_y {
        ly = -ly;
    }
    let (s, c) = rotation_deg.to_radians().sin_cos();
    [origin[0] + lx * c - ly * s, origin[1] + lx * s + ly * c]
}

#[inline]
fn inv_transform_text_pt(
    p: [f32; 2],
    origin: [f32; 2],
    rotation_deg: f32,
    flip_x: bool,
    flip_y: bool,
) -> [f32; 2] {
    let dx = p[0] - origin[0];
    let dy = p[1] - origin[1];
    let (s, c) = (-rotation_deg).to_radians().sin_cos();
    let mut lx = dx * c - dy * s;
    let mut ly = dx * s + dy * c;
    if flip_x {
        lx = -lx;
    }
    if flip_y {
        ly = -ly;
    }
    [origin[0] + lx, origin[1] + ly]
}

/// Stamps `text` in linear premultiplied `color` at `(origin_x, origin_y)` into sparse tiles.
///
/// Automatically uses loaded OS TrueType/OpenType CJK & Latin fonts via `skrifa`, falling back
/// per-glyph to the built-in 5x7 ASCII bitmap font in minimal headless environments.
#[must_use]
pub fn rasterize_text_to_tiles(
    text: &str,
    origin_x: f32,
    origin_y: f32,
    size_px: f32,
    color: [f32; 4],
    canvas_w: u32,
    canvas_h: u32,
) -> HashMap<TileCoord, TileBuffer> {
    rasterize_text_layer_to_tiles(
        &TextLayerSpec {
            text: text.to_owned(),
            font_family: "Default".to_owned(),
            font_size: size_px,
            color,
            x: origin_x,
            y: origin_y,
            line_height: 1.25,
            letter_spacing: 0.0,
            orientation: TextOrientation::Horizontal,
            outline_width: 0.0,
            outline_color: [1.0, 1.0, 1.0, 1.0],
            ..TextLayerSpec::default()
        },
        canvas_w,
        canvas_h,
    )
}

/// Single laid-out glyph positioned in unrotated document space.
#[derive(Clone, Debug, PartialEq)]
pub struct LaidOutGlyph {
    pub byte_start: usize,
    pub byte_end: usize,
    pub ch: char,
    pub line_idx: usize,
    pub local_x: f32,
    pub local_y: f32,
    pub advance: f32,
    pub width: f32,
    pub height: f32,
}

/// One laid-out horizontal line or vertical column in unrotated document space.
#[derive(Clone, Debug, PartialEq)]
pub struct LaidOutLine {
    pub line_idx: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub origin_x: f32,
    pub origin_y: f32,
    pub width: f32,
    pub height: f32,
    pub glyph_range: std::ops::Range<usize>,
}

/// Complete deterministic text layout used identically by rasterization, hit-testing, and IME placement.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLayout {
    pub glyphs: Vec<LaidOutGlyph>,
    pub lines: Vec<LaidOutLine>,
    /// Unrotated `[min_x, min_y, max_x, max_y]` bounding box in document coordinates.
    pub local_bounds: [f32; 4],
    pub pivot_doc: [f32; 2],
    pub line_height_px: f32,
    pub font_size_px: f32,
}

/// Computes unified multi-line/aligned/wrapped layout geometry for `spec` in unrotated document space.
#[must_use]
pub fn layout_text_layer(spec: &TextLayerSpec) -> TextLayout {
    let size = spec.font_size.clamp(8.0, 256.0);
    let scale = (size / 7.0).clamp(1.0, 48.0);
    let fallback_w = 5.0 * scale;
    let fallback_h = 7.0 * scale;
    let fallback_adv = 6.0 * scale;
    let line_h = size * spec.line_height.clamp(0.8, 3.0);
    let spacing = spec.letter_spacing.clamp(-size * 0.4, size * 2.0);
    let wrap_limit = match spec.orientation {
        TextOrientation::Horizontal => spec.box_width.map(|w| w.max(size)),
        TextOrientation::Vertical => spec.box_height.map(|h| h.max(size)),
    };

    let mut glyphs: Vec<LaidOutGlyph> = Vec::new();
    let mut lines: Vec<LaidOutLine> = Vec::new();

    let mut cur_line_glyph_start = 0usize;
    let mut cur_line_byte_start = 0usize;
    let mut cur_extent = 0.0_f32;

    let push_line = |lines: &mut Vec<LaidOutLine>,
                     byte_start: usize,
                     byte_end: usize,
                     glyph_start: usize,
                     glyph_end: usize,
                     extent: f32| {
        let line_idx = lines.len();
        let (origin_x, origin_y, width, height) = match spec.orientation {
            TextOrientation::Horizontal => (
                spec.x,
                spec.y + (line_idx as f32) * line_h,
                extent.max(0.0),
                line_h,
            ),
            TextOrientation::Vertical => (
                spec.x - (line_idx as f32) * line_h,
                spec.y,
                line_h,
                extent.max(0.0),
            ),
        };
        lines.push(LaidOutLine {
            line_idx,
            byte_start,
            byte_end,
            origin_x,
            origin_y,
            width,
            height,
            glyph_range: glyph_start..glyph_end,
        });
    };

    let mut last_byte_end = 0usize;
    for (byte_idx, ch) in spec.text.char_indices() {
        let ch_end = byte_idx + ch.len_utf8();
        last_byte_end = ch_end;
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            push_line(
                &mut lines,
                cur_line_byte_start,
                byte_idx,
                cur_line_glyph_start,
                glyphs.len(),
                cur_extent,
            );
            cur_line_glyph_start = glyphs.len();
            cur_line_byte_start = ch_end;
            cur_extent = 0.0;
            continue;
        }

        let adv = if ch.is_whitespace() {
            match spec.orientation {
                TextOrientation::Horizontal => (size * 0.35 + spacing).max(1.0),
                TextOrientation::Vertical => (size * 0.55 + spacing).max(1.0),
            }
        } else {
            let measured = measure_glyph_advance(&spec.font_family, ch, size, spec.font_weight)
                .map(|a| a.max(size * 0.25))
                .unwrap_or(fallback_adv);
            match spec.orientation {
                TextOrientation::Horizontal => (measured + spacing).max(1.0),
                TextOrientation::Vertical => (size * 1.05 + spacing).max(1.0),
            }
        };

        if let Some(limit) = wrap_limit {
            if glyphs.len() > cur_line_glyph_start && cur_extent + adv > limit {
                push_line(
                    &mut lines,
                    cur_line_byte_start,
                    byte_idx,
                    cur_line_glyph_start,
                    glyphs.len(),
                    cur_extent,
                );
                cur_line_glyph_start = glyphs.len();
                cur_line_byte_start = byte_idx;
                cur_extent = 0.0;
            }
        }

        let line_idx = lines.len();
        let (local_x, local_y, width, height) = match spec.orientation {
            TextOrientation::Horizontal => (
                spec.x + cur_extent,
                spec.y + (line_idx as f32) * line_h,
                adv,
                size,
            ),
            TextOrientation::Vertical => (
                spec.x - (line_idx as f32) * line_h,
                spec.y + cur_extent,
                size.max(fallback_w),
                adv.max(fallback_h * 0.8),
            ),
        };
        glyphs.push(LaidOutGlyph {
            byte_start: byte_idx,
            byte_end: ch_end,
            ch,
            line_idx,
            local_x,
            local_y,
            advance: adv,
            width,
            height,
        });
        cur_extent += adv;
    }

    push_line(
        &mut lines,
        cur_line_byte_start,
        last_byte_end.min(spec.text.len()),
        cur_line_glyph_start,
        glyphs.len(),
        cur_extent,
    );

    let local_bounds = match spec.orientation {
        TextOrientation::Horizontal => {
            let max_line_w = lines.iter().map(|l| l.width).fold(0.0_f32, f32::max);
            let box_w = spec.box_width.unwrap_or(max_line_w).max(size * 1.5);
            let total_h = ((lines.len() as f32) * line_h)
                .max(spec.box_height.unwrap_or(0.0))
                .max(line_h);
            for line in &mut lines {
                let shift_x = match spec.align {
                    TextAlign::Left => 0.0,
                    TextAlign::Center => (box_w - line.width) * 0.5,
                    TextAlign::Right => box_w - line.width,
                };
                line.origin_x += shift_x;
                for g in &mut glyphs[line.glyph_range.clone()] {
                    g.local_x += shift_x;
                }
            }
            [spec.x, spec.y, spec.x + box_w, spec.y + total_h]
        }
        TextOrientation::Vertical => {
            let max_col_h = lines.iter().map(|l| l.height).fold(0.0_f32, f32::max);
            let box_h = spec.box_height.unwrap_or(max_col_h).max(line_h);
            let total_w = ((lines.len() as f32) * line_h)
                .max(spec.box_width.unwrap_or(0.0))
                .max(line_h);
            for line in &mut lines {
                let shift_y = match spec.align {
                    TextAlign::Left => 0.0,
                    TextAlign::Center => (box_h - line.height) * 0.5,
                    TextAlign::Right => box_h - line.height,
                };
                line.origin_y += shift_y;
                for g in &mut glyphs[line.glyph_range.clone()] {
                    g.local_y += shift_y;
                }
            }
            let min_x = spec.x - (total_w - line_h).max(0.0);
            [min_x, spec.y, spec.x + line_h, spec.y + box_h]
        }
    };

    TextLayout {
        glyphs,
        lines,
        local_bounds,
        pivot_doc: [spec.x, spec.y],
        line_height_px: line_h,
        font_size_px: size,
    }
}

/// Returns the 4 document-space corners `[TL, TR, BR, BL]` of the laid-out text box.
#[must_use]
pub fn text_box_doc_corners(spec: &TextLayerSpec, layout: &TextLayout) -> [[f32; 2]; 4] {
    let [x0, y0, x1, y1] = layout.local_bounds;
    let origin = layout.pivot_doc;
    [
        transform_text_pt(
            [x0, y0],
            origin,
            spec.rotation_deg,
            spec.flip_x,
            spec.flip_y,
        ),
        transform_text_pt(
            [x1, y0],
            origin,
            spec.rotation_deg,
            spec.flip_x,
            spec.flip_y,
        ),
        transform_text_pt(
            [x1, y1],
            origin,
            spec.rotation_deg,
            spec.flip_x,
            spec.flip_y,
        ),
        transform_text_pt(
            [x0, y1],
            origin,
            spec.rotation_deg,
            spec.flip_x,
            spec.flip_y,
        ),
    ]
}

/// Returns the document-space position of the rotation handle centered above the text box.
#[must_use]
pub fn text_box_rotate_handle_doc(
    spec: &TextLayerSpec,
    layout: &TextLayout,
    offset_doc: f32,
) -> [f32; 2] {
    let [x0, y0, x1, _] = layout.local_bounds;
    transform_text_pt(
        [(x0 + x1) * 0.5, y0 - offset_doc],
        layout.pivot_doc,
        spec.rotation_deg,
        spec.flip_x,
        spec.flip_y,
    )
}

/// Returns `true` when `doc_pt` lies inside the rotated/flipped text box (with `pad_doc` margin).
#[must_use]
pub fn text_point_in_box(
    spec: &TextLayerSpec,
    layout: &TextLayout,
    doc_pt: [f32; 2],
    pad_doc: f32,
) -> bool {
    let lp = inv_transform_text_pt(
        doc_pt,
        layout.pivot_doc,
        spec.rotation_deg,
        spec.flip_x,
        spec.flip_y,
    );
    let [x0, y0, x1, y1] = layout.local_bounds;
    lp[0] >= x0 - pad_doc && lp[0] <= x1 + pad_doc && lp[1] >= y0 - pad_doc && lp[1] <= y1 + pad_doc
}

/// Returns the visual line index matching `clamped_byte`, honoring `prefer_downstream` at soft-wrap boundaries.
#[must_use]
pub fn find_caret_line_index(
    layout: &TextLayout,
    clamped_byte: usize,
    prefer_downstream: bool,
) -> usize {
    if layout.lines.is_empty() {
        return 0;
    }
    let mut matched = 0usize;
    let mut found_range = false;
    for (idx, line) in layout.lines.iter().enumerate() {
        if clamped_byte >= line.byte_start && clamped_byte <= line.byte_end {
            matched = idx;
            found_range = true;
            if !prefer_downstream {
                return idx;
            }
        } else if !found_range && clamped_byte > line.byte_end {
            matched = idx;
        }
    }
    matched
}

/// Hit-tests `doc_pt` against `layout`, returning `(byte_idx, prefer_downstream)` to preserve visual line at soft wraps.
#[must_use]
pub fn text_hit_test_caret(
    spec: &TextLayerSpec,
    layout: &TextLayout,
    doc_pt: [f32; 2],
) -> (usize, bool) {
    if spec.text.is_empty() || layout.lines.is_empty() {
        return (0, false);
    }
    let lp = inv_transform_text_pt(
        doc_pt,
        layout.pivot_doc,
        spec.rotation_deg,
        spec.flip_x,
        spec.flip_y,
    );
    let mut best_line = &layout.lines[0];
    let mut best_dist = f32::INFINITY;
    for line in &layout.lines {
        let dist = match spec.orientation {
            TextOrientation::Horizontal => {
                if lp[1] < line.origin_y {
                    line.origin_y - lp[1]
                } else if lp[1] > line.origin_y + line.height {
                    lp[1] - (line.origin_y + line.height)
                } else {
                    0.0
                }
            }
            TextOrientation::Vertical => {
                if lp[0] < line.origin_x {
                    line.origin_x - lp[0]
                } else if lp[0] > line.origin_x + line.width {
                    lp[0] - (line.origin_x + line.width)
                } else {
                    0.0
                }
            }
        };
        if dist < best_dist {
            best_dist = dist;
            best_line = line;
        }
    }

    let mut byte_idx = best_line.byte_end.min(spec.text.len());
    for g in &layout.glyphs[best_line.glyph_range.clone()] {
        let mid = match spec.orientation {
            TextOrientation::Horizontal => g.local_x + g.advance * 0.5,
            TextOrientation::Vertical => g.local_y + g.advance * 0.5,
        };
        let coord = match spec.orientation {
            TextOrientation::Horizontal => lp[0],
            TextOrientation::Vertical => lp[1],
        };
        if coord <= mid {
            byte_idx = g.byte_start.min(spec.text.len());
            break;
        }
    }
    let prefer_downstream = best_line.line_idx > 0
        && byte_idx == best_line.byte_start
        && best_line.byte_start == layout.lines[best_line.line_idx - 1].byte_end;
    (byte_idx, prefer_downstream)
}

/// Hit-tests `doc_pt` against `layout` and returns the nearest valid UTF-8 byte boundary in `spec.text`.
#[must_use]
pub fn text_hit_test_byte_index(
    spec: &TextLayerSpec,
    layout: &TextLayout,
    doc_pt: [f32; 2],
) -> usize {
    text_hit_test_caret(spec, layout, doc_pt).0
}

/// Computes the two document-space endpoints of the caret bar at `byte_idx`, honoring soft-wrap line affinity.
#[must_use]
pub fn text_caret_segment_doc_with_affinity(
    spec: &TextLayerSpec,
    layout: &TextLayout,
    byte_idx: usize,
    prefer_downstream: bool,
) -> ([f32; 2], [f32; 2]) {
    let mut clamped = byte_idx.min(spec.text.len());
    while clamped > 0 && !spec.text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let size = layout.font_size_px;
    let target_line = (!layout.lines.is_empty()).then(|| {
        let idx = find_caret_line_index(layout, clamped, prefer_downstream);
        &layout.lines[idx]
    });

    let (lx, ly) = if let Some(line) = target_line {
        if let Some(g) = layout.glyphs[line.glyph_range.clone()]
            .iter()
            .find(|g| clamped <= g.byte_start)
        {
            (g.local_x, g.local_y)
        } else {
            match spec.orientation {
                TextOrientation::Horizontal => (line.origin_x + line.width, line.origin_y),
                TextOrientation::Vertical => (line.origin_x, line.origin_y + line.height),
            }
        }
    } else {
        (spec.x, spec.y)
    };

    let (p0, p1) = match spec.orientation {
        TextOrientation::Horizontal => ([lx, ly], [lx, ly + size]),
        TextOrientation::Vertical => ([lx, ly], [lx + size, ly]),
    };
    (
        transform_text_pt(
            p0,
            layout.pivot_doc,
            spec.rotation_deg,
            spec.flip_x,
            spec.flip_y,
        ),
        transform_text_pt(
            p1,
            layout.pivot_doc,
            spec.rotation_deg,
            spec.flip_x,
            spec.flip_y,
        ),
    )
}

/// Computes the two document-space endpoints of the caret bar at `byte_idx`.
#[must_use]
pub fn text_caret_segment_doc(
    spec: &TextLayerSpec,
    layout: &TextLayout,
    byte_idx: usize,
) -> ([f32; 2], [f32; 2]) {
    text_caret_segment_doc_with_affinity(spec, layout, byte_idx, false)
}

/// Computes rotated document-space highlight quads `[TL, TR, BR, BL]` for `range`.
#[must_use]
pub fn text_selection_quads_doc(
    spec: &TextLayerSpec,
    layout: &TextLayout,
    range: std::ops::Range<usize>,
) -> Vec<[[f32; 2]; 4]> {
    if range.start >= range.end || spec.text.is_empty() {
        return Vec::new();
    }
    let size = layout.font_size_px;
    let mut quads = Vec::new();
    for line in &layout.lines {
        let ol_start = range.start.max(line.byte_start);
        let ol_end = range.end.min(line.byte_end);
        let spans_newline = range.start <= line.byte_end
            && range.end > line.byte_end
            && line.byte_start <= line.byte_end;
        if ol_start >= ol_end && !spans_newline {
            continue;
        }
        let line_glyphs = &layout.glyphs[line.glyph_range.clone()];
        let (x0, y0, x1, y1) = match spec.orientation {
            TextOrientation::Horizontal => {
                let mut gx0 = line.origin_x + line.width;
                let mut gx1 = gx0;
                let mut any = false;
                for g in line_glyphs {
                    if g.byte_end > ol_start && g.byte_start < ol_end {
                        if !any {
                            gx0 = g.local_x;
                            any = true;
                        }
                        gx1 = g.local_x + g.advance;
                    }
                }
                if !any {
                    gx0 = line.origin_x + line.width;
                    gx1 = gx0 + size * 0.35;
                } else if spans_newline {
                    gx1 += size * 0.25;
                }
                (gx0, line.origin_y, gx1, line.origin_y + size)
            }
            TextOrientation::Vertical => {
                let mut gy0 = line.origin_y + line.height;
                let mut gy1 = gy0;
                let mut any = false;
                for g in line_glyphs {
                    if g.byte_end > ol_start && g.byte_start < ol_end {
                        if !any {
                            gy0 = g.local_y;
                            any = true;
                        }
                        gy1 = g.local_y + g.advance;
                    }
                }
                if !any {
                    gy0 = line.origin_y + line.height;
                    gy1 = gy0 + size * 0.35;
                } else if spans_newline {
                    gy1 += size * 0.25;
                }
                (line.origin_x, gy0, line.origin_x + size, gy1)
            }
        };
        let o = layout.pivot_doc;
        quads.push([
            transform_text_pt([x0, y0], o, spec.rotation_deg, spec.flip_x, spec.flip_y),
            transform_text_pt([x1, y0], o, spec.rotation_deg, spec.flip_x, spec.flip_y),
            transform_text_pt([x1, y1], o, spec.rotation_deg, spec.flip_x, spec.flip_y),
            transform_text_pt([x0, y1], o, spec.rotation_deg, spec.flip_x, spec.flip_y),
        ]);
    }
    quads
}

/// Returns the byte range of the word or CJK/whitespace cluster around `byte_idx`.
#[must_use]
pub fn text_word_range_at(text: &str, byte_idx: usize) -> std::ops::Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let mut clamped = byte_idx.min(text.len());
    while clamped > 0 && !text.is_char_boundary(clamped) {
        clamped -= 1;
    }
    if clamped == text.len() {
        if let Some((last_idx, _)) = text.char_indices().next_back() {
            clamped = last_idx;
        }
    }
    let ch = text[clamped..].chars().next().unwrap_or(' ');
    #[derive(Copy, Clone, PartialEq, Eq)]
    enum Class {
        AsciiWord,
        Whitespace,
        Other,
    }
    let classify = |c: char| -> Class {
        if c.is_ascii_alphanumeric() || c == '_' {
            Class::AsciiWord
        } else if c.is_whitespace() {
            Class::Whitespace
        } else {
            Class::Other
        }
    };
    let cls = classify(ch);
    if cls == Class::Other && !ch.is_ascii_punctuation() {
        // Individual CJK / symbol selection for double-click precision.
        return clamped..(clamped + ch.len_utf8());
    }
    let mut start = clamped;
    for (i, c) in text[..clamped].char_indices().rev() {
        if classify(c) == cls {
            start = i;
        } else {
            break;
        }
    }
    let tail_base = clamped + ch.len_utf8();
    let mut end = tail_base;
    for (rel, c) in text[tail_base..].char_indices() {
        if classify(c) == cls {
            end = tail_base + rel + c.len_utf8();
        } else {
            break;
        }
    }
    start..end
}

/// Rasterizes a full [`TextLayerSpec`] (horizontal/vertical layout, font family, weight, italic,
/// alignment, wrapping, spacing, and optional outline stroke) deterministically into sparse `256x256` tiles.
#[must_use]
pub fn rasterize_text_layer_to_tiles(
    spec: &TextLayerSpec,
    canvas_w: u32,
    canvas_h: u32,
) -> HashMap<TileCoord, TileBuffer> {
    let mut fill_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let color = spec.color;
    let ca = color[3].clamp(0.0, 1.0);
    if ca <= 1e-4 || spec.text.trim().is_empty() || canvas_w == 0 || canvas_h == 0 {
        return fill_tiles;
    }

    let layout = layout_text_layer(spec);
    let size = layout.font_size_px;
    let scale = (size / 7.0).clamp(1.0, 48.0);
    let glyph_w = 5.0 * scale;
    let glyph_h = 7.0 * scale;
    let weight = spec.font_weight.clamp(100, 900);
    let synthetic_embolden_px = if weight >= 550 {
        ((f32::from(weight) - 400.0) / 500.0) * size * 0.055
    } else {
        0.0
    };
    let italic_shear = if spec.italic { 0.2125 } else { 0.0 };

    let origin = layout.pivot_doc;
    let norm_rot = spec.rotation_deg.rem_euclid(360.0);
    let has_xform = spec.flip_x || spec.flip_y || norm_rot.min(360.0 - norm_rot) > 1e-4;

    for glyph in &layout.glyphs {
        if glyph.ch.is_whitespace() {
            continue;
        }
        let cur_x = glyph.local_x;
        let cur_y = glyph.local_y;
        if let Some((mut edges, _adv, has_var_wght)) = find_glyph_edges(
            &spec.font_family,
            glyph.ch,
            cur_x,
            cur_y + size * 0.85,
            size,
            weight,
            italic_shear,
        ) {
            if has_xform {
                for (a, b) in &mut edges {
                    *a = transform_text_pt(*a, origin, spec.rotation_deg, spec.flip_x, spec.flip_y);
                    *b = transform_text_pt(*b, origin, spec.rotation_deg, spec.flip_x, spec.flip_y);
                }
            }
            let embolden = if has_var_wght {
                0.0
            } else {
                synthetic_embolden_px
            };
            scanline_fill_edges(&edges, color, embolden, canvas_w, canvas_h, &mut fill_tiles);
            continue;
        }

        let rows = glyph_5x7(glyph.ch);
        let extra_italic_w = glyph_h * italic_shear;
        let extra_bold_w = synthetic_embolden_px;
        let (x0, y0, x1, y1) = if has_xform {
            let corners = [
                transform_text_pt(
                    [cur_x - 1.0, cur_y],
                    origin,
                    spec.rotation_deg,
                    spec.flip_x,
                    spec.flip_y,
                ),
                transform_text_pt(
                    [cur_x + glyph_w + extra_italic_w + extra_bold_w, cur_y],
                    origin,
                    spec.rotation_deg,
                    spec.flip_x,
                    spec.flip_y,
                ),
                transform_text_pt(
                    [
                        cur_x + glyph_w + extra_italic_w + extra_bold_w,
                        cur_y + glyph_h,
                    ],
                    origin,
                    spec.rotation_deg,
                    spec.flip_x,
                    spec.flip_y,
                ),
                transform_text_pt(
                    [cur_x - 1.0, cur_y + glyph_h],
                    origin,
                    spec.rotation_deg,
                    spec.flip_x,
                    spec.flip_y,
                ),
            ];
            let mut min_cx = f32::INFINITY;
            let mut min_cy = f32::INFINITY;
            let mut max_cx = f32::NEG_INFINITY;
            let mut max_cy = f32::NEG_INFINITY;
            for c in corners {
                min_cx = min_cx.min(c[0]);
                min_cy = min_cy.min(c[1]);
                max_cx = max_cx.max(c[0]);
                max_cy = max_cy.max(c[1]);
            }
            (
                (min_cx.floor() as i32 - 1).max(0),
                (min_cy.floor() as i32 - 1).max(0),
                (max_cx.ceil() as i32 + 1).min(canvas_w as i32 - 1),
                (max_cy.ceil() as i32 + 1).min(canvas_h as i32 - 1),
            )
        } else {
            (
                (cur_x.floor() as i32 - 1).max(0),
                (cur_y.floor() as i32).max(0),
                ((cur_x + glyph_w + extra_italic_w + extra_bold_w).ceil() as i32)
                    .min(canvas_w as i32 - 1),
                ((cur_y + glyph_h).ceil() as i32).min(canvas_h as i32 - 1),
            )
        };

        for py in y0..=y1 {
            for px in x0..=x1 {
                let [sx, sy] = if has_xform {
                    inv_transform_text_pt(
                        [px as f32 + 0.5, py as f32 + 0.5],
                        origin,
                        spec.rotation_deg,
                        spec.flip_x,
                        spec.flip_y,
                    )
                } else {
                    [px as f32 + 0.5, py as f32 + 0.5]
                };
                let shear_dx = (cur_y + glyph_h - sy) * italic_shear;
                let gy = ((sy - cur_y) / scale).floor() as i32;
                if !(0..7).contains(&gy) {
                    continue;
                }
                let sample_hit = |qx: f32| -> bool {
                    let gx = ((qx - shear_dx - cur_x) / scale).floor() as i32;
                    (0..5).contains(&gx) && ((rows[gy as usize] >> (4 - gx)) & 1) != 0
                };
                if !(sample_hit(sx) || extra_bold_w > 0.2 && sample_hit(sx - extra_bold_w)) {
                    continue;
                }
                let coord = TileCoord::from_pixel(px, py);
                let (ox, oy) = coord.pixel_origin();
                let buf = fill_tiles.entry(coord).or_default();
                buf.set_pixel(
                    (px - ox) as u32,
                    (py - oy) as u32,
                    [
                        f32_to_u16(color[0] * ca),
                        f32_to_u16(color[1] * ca),
                        f32_to_u16(color[2] * ca),
                        f32_to_u16(ca),
                    ],
                );
            }
        }
    }

    let outline_w = spec.outline_width.clamp(0.0, 24.0);
    let oa = spec.outline_color[3].clamp(0.0, 1.0);
    if outline_w <= 0.1 || oa <= 1e-4 || fill_tiles.is_empty() {
        return fill_tiles;
    }

    let rad = outline_w.ceil() as i32;
    let r2 = outline_w * outline_w;
    let mut min_px = i32::MAX;
    let mut min_py = i32::MAX;
    let mut max_px = i32::MIN;
    let mut max_py = i32::MIN;
    for (&coord, buf) in &fill_tiles {
        let (ox, oy) = coord.pixel_origin();
        for ly in 0..saier_scene::TILE_SIZE {
            for lx in 0..saier_scene::TILE_SIZE {
                if buf.get_pixel(lx, ly)[3] > 0 {
                    let px = ox + lx as i32;
                    let py = oy + ly as i32;
                    min_px = min_px.min(px);
                    min_py = min_py.min(py);
                    max_px = max_px.max(px);
                    max_py = max_py.max(py);
                }
            }
        }
    }
    if min_px > max_px {
        return fill_tiles;
    }
    let rx0 = (min_px - rad).max(0);
    let ry0 = (min_py - rad).max(0);
    let rx1 = (max_px + rad).min(canvas_w as i32 - 1);
    let ry1 = (max_py + rad).min(canvas_h as i32 - 1);
    let rw = (rx1 - rx0 + 1) as usize;
    let rh = (ry1 - ry0 + 1) as usize;
    let mut out_cov = vec![0.0_f32; rw * rh];
    for (&coord, buf) in &fill_tiles {
        let (ox, oy) = coord.pixel_origin();
        for ly in 0..saier_scene::TILE_SIZE {
            let sy = oy + ly as i32;
            if sy < min_py || sy > max_py {
                continue;
            }
            for lx in 0..saier_scene::TILE_SIZE {
                let a = u16_to_f32(buf.get_pixel(lx, ly)[3]);
                if a <= 1e-3 {
                    continue;
                }
                let sx = ox + lx as i32;
                for dy in -rad..=rad {
                    let py = sy + dy;
                    if py < ry0 || py > ry1 {
                        continue;
                    }
                    let dy2 = (dy * dy) as f32;
                    for dx in -rad..=rad {
                        let px = sx + dx;
                        if px < rx0 || px > rx1 {
                            continue;
                        }
                        let d2 = (dx * dx) as f32 + dy2;
                        if d2 <= r2 {
                            let idx = ((py - ry0) as usize) * rw + ((px - rx0) as usize);
                            if a > out_cov[idx] {
                                out_cov[idx] = a;
                            }
                        }
                    }
                }
            }
        }
    }

    let mut out_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let oc = spec.outline_color;
    for py in ry0..=ry1 {
        for px in rx0..=rx1 {
            let cov = out_cov[((py - ry0) as usize) * rw + ((px - rx0) as usize)];
            if cov <= 1e-3 {
                continue;
            }
            let bg_a = (cov * oa).clamp(0.0, 1.0);
            let mut bg = [oc[0] * bg_a, oc[1] * bg_a, oc[2] * bg_a, bg_a];
            let coord = TileCoord::from_pixel(px, py);
            let (ox, oy) = coord.pixel_origin();
            let lx = (px - ox) as u32;
            let ly = (py - oy) as u32;
            if let Some(fg_buf) = fill_tiles.get(&coord) {
                let fg_raw = fg_buf.get_pixel(lx, ly);
                let fa = u16_to_f32(fg_raw[3]);
                if fa > 1e-4 {
                    let inv = 1.0 - fa;
                    bg = [
                        (u16_to_f32(fg_raw[0]) + bg[0] * inv).clamp(0.0, 1.0),
                        (u16_to_f32(fg_raw[1]) + bg[1] * inv).clamp(0.0, 1.0),
                        (u16_to_f32(fg_raw[2]) + bg[2] * inv).clamp(0.0, 1.0),
                        (fa + bg[3] * inv).clamp(0.0, 1.0),
                    ];
                }
            }
            let dst = out_tiles.entry(coord).or_default();
            dst.set_pixel(
                lx,
                ly,
                [
                    f32_to_u16(bg[0]),
                    f32_to_u16(bg[1]),
                    f32_to_u16(bg[2]),
                    f32_to_u16(bg[3]),
                ],
            );
        }
    }
    out_tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_font_index_matches_family_aliases_and_weights() {
        let names = list_system_fonts();
        assert_eq!(names[0], "Default");
        assert_eq!(
            names.len(),
            names
                .iter()
                .map(|n| n.to_lowercase())
                .collect::<std::collections::HashSet<_>>()
                .len()
        );
        let fonts = load_system_fonts();
        assert!(!fonts.is_empty());
        for f in fonts
            .iter()
            .filter(|f| f.aliases.iter().any(|a| a == "Arial") && !f.italic)
        {
            let (selected, _) = find_glyph_font_match("Arial", 'A', f.weight, fonts).unwrap();
            assert_eq!(selected.weight, f.weight);
        }
        eprintln!("{} faces, {} families", fonts.len(), names.len() - 1);
    }

    fn sum_non_empty_pixels(tiles: &HashMap<TileCoord, TileBuffer>) -> usize {
        let mut n = 0usize;
        for buf in tiles.values() {
            for ly in 0..saier_scene::TILE_SIZE {
                for lx in 0..saier_scene::TILE_SIZE {
                    if buf.get_pixel(lx, ly)[3] > 0 {
                        n += 1;
                    }
                }
            }
        }
        n
    }

    #[test]
    fn text_layout_alignment_wrapping_and_rotated_hit_test_work() {
        let spec = TextLayerSpec {
            text: "Hello\nSaierStudio".to_owned(),
            font_size: 28.0,
            x: 100.0,
            y: 80.0,
            align: TextAlign::Center,
            box_width: Some(320.0),
            rotation_deg: 25.0,
            ..TextLayerSpec::default()
        };
        let layout = layout_text_layer(&spec);
        assert_eq!(layout.lines.len(), 2);
        assert!((layout.lines[0].origin_x - spec.x).abs() > 1.0);
        assert!(layout.lines[0].width < layout.lines[1].width);

        let corners = text_box_doc_corners(&spec, &layout);
        let center = [
            (corners[0][0] + corners[2][0]) * 0.5,
            (corners[0][1] + corners[2][1]) * 0.5,
        ];
        assert!(text_point_in_box(&spec, &layout, center, 0.0));
        assert!(!text_point_in_box(
            &spec,
            &layout,
            [center[0] + 600.0, center[1]],
            0.0
        ));

        let g_mid = &layout.glyphs[layout.lines[1].glyph_range.start + 3];
        let pt_doc = transform_text_pt(
            [g_mid.local_x + 1.0, g_mid.local_y + 10.0],
            layout.pivot_doc,
            spec.rotation_deg,
            spec.flip_x,
            spec.flip_y,
        );
        let hit = text_hit_test_byte_index(&spec, &layout, pt_doc);
        assert!(spec.text.is_char_boundary(hit));
        assert_eq!(hit, g_mid.byte_start);

        let (c0, c1) = text_caret_segment_doc(&spec, &layout, hit);
        let caret_len = ((c1[0] - c0[0]).powi(2) + (c1[1] - c0[1]).powi(2)).sqrt();
        assert!((caret_len - layout.font_size_px).abs() < 1e-2);

        let quads = text_selection_quads_doc(&spec, &layout, 0..spec.text.len());
        assert_eq!(quads.len(), 2);
    }

    #[test]
    fn text_word_selection_handles_ascii_and_cjk() {
        let s = "Hello 云绘 World";
        assert_eq!(text_word_range_at(s, 2), 0..5);
        let cjk_idx = s.find('云').unwrap();
        assert_eq!(
            text_word_range_at(s, cjk_idx),
            cjk_idx..cjk_idx + '云'.len_utf8()
        );
    }

    #[test]
    fn bold_and_italic_produce_distinct_rasterized_pixels() {
        let regular = TextLayerSpec {
            text: "Test".to_owned(),
            font_size: 40.0,
            x: 64.0,
            y: 64.0,
            color: [1.0, 1.0, 1.0, 1.0],
            ..TextLayerSpec::default()
        };
        let bold = TextLayerSpec {
            font_weight: 700,
            ..regular.clone()
        };
        let italic = TextLayerSpec {
            italic: true,
            ..regular.clone()
        };

        let reg_tiles = rasterize_text_layer_to_tiles(&regular, 512, 256);
        let bold_tiles = rasterize_text_layer_to_tiles(&bold, 512, 256);
        let italic_tiles = rasterize_text_layer_to_tiles(&italic, 512, 256);

        let reg_cnt = sum_non_empty_pixels(&reg_tiles);
        let bold_cnt = sum_non_empty_pixels(&bold_tiles);
        assert!(reg_cnt > 100);
        assert!(
            bold_cnt > reg_cnt,
            "bold_cnt={bold_cnt} vs reg_cnt={reg_cnt}"
        );
        assert_ne!(
            reg_tiles
                .get(&TileCoord { x: 0, y: 0 })
                .map(|b| b.content_hash()),
            italic_tiles
                .get(&TileCoord { x: 0, y: 0 })
                .map(|b| b.content_hash())
        );
    }
}
