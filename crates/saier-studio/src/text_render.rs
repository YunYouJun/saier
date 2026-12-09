use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::OnceLock;

use saier_scene::{f32_to_u16, u16_to_f32, TextLayerSpec, TextOrientation, TileBuffer, TileCoord};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

struct CachedFontBytes {
    family: String,
    bytes: Vec<u8>,
    ttc_faces: u32,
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
            if matches!(ext_lo.as_str(), "ttf" | "otf" | "ttc") {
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
            "C:\\Windows\\Fonts\\msyh.ttc",
            "C:\\Windows\\Fonts\\arial.ttf",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();

        let mut scanned = Vec::new();
        for dir in [
            std::path::Path::new("/System/Library/Fonts"),
            std::path::Path::new("/Library/Fonts"),
            std::path::Path::new("/usr/share/fonts"),
            std::path::Path::new("C:\\Windows\\Fonts"),
        ] {
            scan_font_dir(dir, 2, &mut scanned);
        }
        scanned.sort();
        scanned.truncate(24);
        for p in scanned {
            if !candidate_paths.contains(&p) {
                candidate_paths.push(p);
            }
        }

        let mut loaded = Vec::new();
        for path in candidate_paths {
            let family = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("System")
                .to_owned();
            if let Ok(bytes) = std::fs::read(&path) {
                let mut ttc_faces = 0u32;
                while ttc_faces < 8 && FontRef::from_index(&bytes, ttc_faces).is_ok() {
                    ttc_faces += 1;
                }
                if ttc_faces > 0 {
                    loaded.push(CachedFontBytes {
                        family,
                        bytes,
                        ttc_faces,
                    });
                }
            }
        }
        loaded
    })
}

/// Returns deduplicated cached OS font family names (always starting with `"Default"`).
#[must_use]
pub fn list_system_fonts() -> &'static [String] {
    SYSTEM_FONT_NAMES.get_or_init(|| {
        let mut names = BTreeMap::<String, ()>::new();
        for f in load_system_fonts() {
            names.insert(f.family.clone(), ());
        }
        let mut out = vec!["Default".to_owned()];
        out.extend(names.into_keys());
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
}

impl PolygonEdgeCollector {
    #[inline]
    fn to_doc(&self, x: f32, y: f32) -> [f32; 2] {
        [self.offset_x + x, self.baseline_y - y]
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

fn find_glyph_edges(
    font_family: &str,
    ch: char,
    offset_x: f32,
    baseline_y: f32,
    size_px: f32,
) -> Option<(EdgeList, f32)> {
    let size = Size::new(size_px);
    let loc = LocationRef::default();
    let fonts = load_system_fonts();
    let try_font = |font_data: &CachedFontBytes| -> Option<(EdgeList, f32)> {
        for face in 0..font_data.ttc_faces {
            let Ok(font) = FontRef::from_index(&font_data.bytes, face) else {
                continue;
            };
            let Some(gid) = font.charmap().map(ch) else {
                continue;
            };
            let Some(outline) = font.outline_glyphs().get(gid) else {
                continue;
            };
            let adv = font
                .glyph_metrics(size, loc)
                .advance_width(gid)
                .unwrap_or(size_px * 0.6);
            let mut collector = PolygonEdgeCollector {
                offset_x,
                baseline_y,
                ..Default::default()
            };
            if outline
                .draw(DrawSettings::unhinted(size, loc), &mut collector)
                .is_ok()
            {
                return Some((collector.edges, adv));
            }
        }
        None
    };

    if !font_family.is_empty() && font_family != "Default" {
        for font_data in fonts {
            if font_data.family.eq_ignore_ascii_case(font_family) {
                if let Some(hit) = try_font(font_data) {
                    return Some(hit);
                }
            }
        }
    }
    for font_data in fonts {
        if let Some(hit) = try_font(font_data) {
            return Some(hit);
        }
    }
    None
}

fn scanline_fill_edges(
    edges: &[([f32; 2], [f32; 2])],
    color: [f32; 4],
    canvas_w: u32,
    canvas_h: u32,
    tiles: &mut HashMap<TileCoord, TileBuffer>,
) {
    if edges.is_empty() {
        return;
    }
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
    let x1 = (max_x.ceil() as i32 + 1).clamp(0, canvas_w as i32 - 1);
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

/// Rasterizes a full [`TextLayerSpec`] (horizontal/vertical layout, font family, spacing, and
/// optional outline stroke) deterministically into sparse `256x256` tiles.
#[must_use]
pub fn rasterize_text_layer_to_tiles(
    spec: &TextLayerSpec,
    canvas_w: u32,
    canvas_h: u32,
) -> HashMap<TileCoord, TileBuffer> {
    let mut fill_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let size = spec.font_size.clamp(8.0, 256.0);
    let scale = (size / 7.0).clamp(1.0, 48.0);
    let glyph_w = 5.0 * scale;
    let glyph_h = 7.0 * scale;
    let advance_fallback = 6.0 * scale;
    let line_h = size * spec.line_height.clamp(0.8, 3.0);
    let spacing = spec.letter_spacing.clamp(-size * 0.4, size * 2.0);
    let color = spec.color;
    let ca = color[3].clamp(0.0, 1.0);
    if ca <= 1e-4 || spec.text.trim().is_empty() || canvas_w == 0 || canvas_h == 0 {
        return fill_tiles;
    }

    let origin = [spec.x, spec.y];
    let norm_rot = spec.rotation_deg.rem_euclid(360.0);
    let has_xform = spec.flip_x || spec.flip_y || norm_rot.min(360.0 - norm_rot) > 1e-4;
    let mut cur_x = spec.x;
    let mut cur_y = spec.y;

    for ch in spec.text.chars() {
        if ch == '\n' {
            match spec.orientation {
                TextOrientation::Horizontal => {
                    cur_x = spec.x;
                    cur_y += line_h;
                }
                TextOrientation::Vertical => {
                    cur_x -= line_h;
                    cur_y = spec.y;
                }
            }
            continue;
        }
        if ch.is_whitespace() {
            match spec.orientation {
                TextOrientation::Horizontal => cur_x += size * 0.35 + spacing,
                TextOrientation::Vertical => cur_y += size * 0.55 + spacing,
            }
            continue;
        }
        if let Some((mut edges, adv)) =
            find_glyph_edges(&spec.font_family, ch, cur_x, cur_y + size * 0.85, size)
        {
            if has_xform {
                for (a, b) in &mut edges {
                    *a = transform_text_pt(*a, origin, spec.rotation_deg, spec.flip_x, spec.flip_y);
                    *b = transform_text_pt(*b, origin, spec.rotation_deg, spec.flip_x, spec.flip_y);
                }
            }
            scanline_fill_edges(&edges, color, canvas_w, canvas_h, &mut fill_tiles);
            match spec.orientation {
                TextOrientation::Horizontal => cur_x += adv.max(size * 0.25) + spacing,
                TextOrientation::Vertical => cur_y += size * 1.05 + spacing,
            }
            continue;
        }

        let rows = glyph_5x7(ch);
        let (x0, y0, x1, y1) = if has_xform {
            let corners = [
                transform_text_pt(
                    [cur_x, cur_y],
                    origin,
                    spec.rotation_deg,
                    spec.flip_x,
                    spec.flip_y,
                ),
                transform_text_pt(
                    [cur_x + glyph_w, cur_y],
                    origin,
                    spec.rotation_deg,
                    spec.flip_x,
                    spec.flip_y,
                ),
                transform_text_pt(
                    [cur_x + glyph_w, cur_y + glyph_h],
                    origin,
                    spec.rotation_deg,
                    spec.flip_x,
                    spec.flip_y,
                ),
                transform_text_pt(
                    [cur_x, cur_y + glyph_h],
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
                (cur_x.floor() as i32).max(0),
                (cur_y.floor() as i32).max(0),
                ((cur_x + glyph_w).ceil() as i32).min(canvas_w as i32 - 1),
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
                let gx = ((sx - cur_x) / scale).floor() as i32;
                let gy = ((sy - cur_y) / scale).floor() as i32;
                if !(0..7).contains(&gy) || !(0..5).contains(&gx) {
                    continue;
                }
                let bit = (rows[gy as usize] >> (4 - gx)) & 1;
                if bit == 0 {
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
        match spec.orientation {
            TextOrientation::Horizontal => cur_x += advance_fallback + spacing,
            TextOrientation::Vertical => cur_y += glyph_h + size * 0.25 + spacing,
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
