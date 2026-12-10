//! Color space conversions, ICC v2/v4 parsing and generation, and CMYK soft proofing.

use crate::compositor::composite_roi;
use crate::snapshot::DocumentSnapshot;
use crate::tile::{linear_to_srgb_u8, srgb_u8_to_linear, TileSource};
use crate::types::{
    ColorGamut, OutputColorSpace, RectU32, RenderingIntent, SoftProofConfig, SoftProofProfile,
};

const D65_WHITE_XY: [f64; 2] = [0.3127, 0.3290];
const D50_WHITE_XYZ: [f64; 3] = [0.9642, 1.0000, 0.8249];

// CIE chromaticity coordinates (D65)
const SRGB_XY: [[f64; 2]; 3] = [[0.6400, 0.3300], [0.3000, 0.6000], [0.1500, 0.0600]];
const P3_XY: [[f64; 2]; 3] = [[0.6800, 0.3200], [0.2650, 0.6900], [0.1500, 0.0600]];
const ADOBE_XY: [[f64; 2]; 3] = [[0.6400, 0.3300], [0.2100, 0.7100], [0.1500, 0.0600]];
const REC2020_XY: [[f64; 2]; 3] = [[0.7080, 0.2920], [0.1700, 0.7970], [0.1310, 0.0460]];

const BRADFORD: [[f64; 3]; 3] = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];

type Mat3f64 = [[f64; 3]; 3];

#[must_use]
fn xy_to_xyz(xy: [f64; 2]) -> [f64; 3] {
    let x = xy[0] / xy[1];
    let y = 1.0;
    let z = (1.0 - xy[0] - xy[1]) / xy[1];
    [x, y, z]
}

#[must_use]
fn mul_mat3_f64(m: &Mat3f64, v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

#[must_use]
fn mul_mat3_mat3_f64(a: &Mat3f64, b: &Mat3f64) -> Mat3f64 {
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    out
}

#[must_use]
fn invert_mat3_f64(m: &Mat3f64) -> Option<Mat3f64> {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = m[1][2] * m[2][0] - m[1][0] * m[2][2];
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    Some([
        [
            c00 * inv,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv,
        ],
        [
            c01 * inv,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv,
        ],
        [
            c02 * inv,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv,
        ],
    ])
}

#[must_use]
fn primaries_to_rgb_to_xyz_d65(primaries: [[f64; 2]; 3]) -> Mat3f64 {
    let r = xy_to_xyz(primaries[0]);
    let g = xy_to_xyz(primaries[1]);
    let b = xy_to_xyz(primaries[2]);
    let m_raw = [[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]];
    let inv = invert_mat3_f64(&m_raw).expect("standard RGB primaries must be linearly independent");
    let s = mul_mat3_f64(&inv, xy_to_xyz(D65_WHITE_XY));
    [
        [r[0] * s[0], g[0] * s[1], b[0] * s[2]],
        [r[1] * s[0], g[1] * s[1], b[1] * s[2]],
        [r[2] * s[0], g[2] * s[1], b[2] * s[2]],
    ]
}

#[must_use]
fn bradford_adapt_matrix(src_white: [f64; 3], dst_white: [f64; 3]) -> Mat3f64 {
    let bfd_inv = invert_mat3_f64(&BRADFORD).expect("Bradford matrix invertible");
    let src_lms = mul_mat3_f64(&BRADFORD, src_white);
    let dst_lms = mul_mat3_f64(&BRADFORD, dst_white);
    let scale = [
        [dst_lms[0] / src_lms[0], 0.0, 0.0],
        [0.0, dst_lms[1] / src_lms[1], 0.0],
        [0.0, 0.0, dst_lms[2] / src_lms[2]],
    ];
    mul_mat3_mat3_f64(&bfd_inv, &mul_mat3_mat3_f64(&scale, &BRADFORD))
}

#[must_use]
fn d65_to_d50_matrix() -> Mat3f64 {
    bradford_adapt_matrix(xy_to_xyz(D65_WHITE_XY), D50_WHITE_XYZ)
}

#[must_use]
fn d50_to_d65_matrix() -> Mat3f64 {
    bradford_adapt_matrix(D50_WHITE_XYZ, xy_to_xyz(D65_WHITE_XY))
}

#[must_use]
fn gamut_rgb_to_xyz_d65(gamut: ColorGamut) -> Mat3f64 {
    match gamut {
        ColorGamut::Srgb => primaries_to_rgb_to_xyz_d65(SRGB_XY),
        ColorGamut::DisplayP3 => primaries_to_rgb_to_xyz_d65(P3_XY),
        ColorGamut::AdobeRgb => primaries_to_rgb_to_xyz_d65(ADOBE_XY),
        ColorGamut::Rec2020 => primaries_to_rgb_to_xyz_d65(REC2020_XY),
    }
}

#[must_use]
fn gamut_rgb_to_xyz_d50(gamut: ColorGamut) -> Mat3f64 {
    let m65 = gamut_rgb_to_xyz_d65(gamut);
    mul_mat3_mat3_f64(&d65_to_d50_matrix(), &m65)
}

/// Classifies a PNG `cHRM` primary triplet `(R, G, B)` in CIE xy into the nearest supported gamut.
#[must_use]
pub fn classify_chromaticities(red: [f64; 2], green: [f64; 2], blue: [f64; 2]) -> ColorGamut {
    let mut best = (ColorGamut::Srgb, f64::INFINITY);
    for (gamut, ref_xy) in [
        (ColorGamut::Srgb, SRGB_XY),
        (ColorGamut::DisplayP3, P3_XY),
        (ColorGamut::AdobeRgb, ADOBE_XY),
        (ColorGamut::Rec2020, REC2020_XY),
    ] {
        let d2 = (red[0] - ref_xy[0][0]).powi(2)
            + (red[1] - ref_xy[0][1]).powi(2)
            + (green[0] - ref_xy[1][0]).powi(2)
            + (green[1] - ref_xy[1][1]).powi(2)
            + (blue[0] - ref_xy[2][0]).powi(2)
            + (blue[1] - ref_xy[2][1]).powi(2);
        if d2 < best.1 {
            best = (gamut, d2);
        }
    }
    if best.1 < 0.01 {
        best.0
    } else {
        ColorGamut::Srgb
    }
}

/// Precomputed 8-bit TRC LUTs + 3x3 chromatic adaptation/gamut matrix for fast per-image pixel conversion.
#[derive(Clone, Debug)]
pub struct PreparedIccTransform {
    r_lut: [f32; 256],
    g_lut: [f32; 256],
    b_lut: [f32; 256],
    mat: [[f32; 3]; 3],
}

impl PreparedIccTransform {
    /// Converts an 8-bit encoded RGB triplet into linear working-gamut RGB using precomputed LUTs and matrix.
    #[inline]
    #[must_use]
    pub fn transform_u8(&self, rgb: [u8; 3]) -> [f32; 3] {
        let lin = [
            self.r_lut[usize::from(rgb[0])],
            self.g_lut[usize::from(rgb[1])],
            self.b_lut[usize::from(rgb[2])],
        ];
        mul_mat3(&self.mat, lin)
    }
}

/// Multiplies a row-major `3x3` float matrix by a 3D color vector.
#[inline]
#[must_use]
pub fn mul_mat3(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Returns the row-major `3x3` linear matrix converting from `src` gamut into `dst` gamut (Bradford D65).
#[must_use]
pub fn gamut_to_gamut_matrix(src: ColorGamut, dst: ColorGamut) -> [[f32; 3]; 3] {
    if src == dst {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let src_to_xyz = gamut_rgb_to_xyz_d65(src);
    let dst_to_xyz = gamut_rgb_to_xyz_d65(dst);
    let xyz_to_dst = invert_mat3_f64(&dst_to_xyz).expect("gamut matrix invertible");
    let m = mul_mat3_mat3_f64(&xyz_to_dst, &src_to_xyz);
    [
        [m[0][0] as f32, m[0][1] as f32, m[0][2] as f32],
        [m[1][0] as f32, m[1][1] as f32, m[1][2] as f32],
        [m[2][0] as f32, m[2][1] as f32, m[2][2] as f32],
    ]
}

/// Returns the row-major `3x3` linear matrix mapping document `doc_gamut` into `output_space`.
#[must_use]
pub fn working_to_output_matrix(
    doc_gamut: ColorGamut,
    output_space: OutputColorSpace,
) -> [[f32; 3]; 3] {
    let dst = match output_space {
        OutputColorSpace::Srgb | OutputColorSpace::ExtendedSrgbLinear => ColorGamut::Srgb,
        OutputColorSpace::DisplayP3 => ColorGamut::DisplayP3,
    };
    gamut_to_gamut_matrix(doc_gamut, dst)
}

/// Decodes a normalized encoded `[0.0, 1.0]` channel value using `gamut`'s transfer function.
#[inline]
#[must_use]
pub fn encoded_to_linear_gamut(v: f32, gamut: ColorGamut) -> f32 {
    let x = v.clamp(0.0, 1.0);
    match gamut {
        ColorGamut::Srgb | ColorGamut::DisplayP3 => {
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        }
        ColorGamut::AdobeRgb => x.powf(563.0 / 256.0),
        ColorGamut::Rec2020 => {
            const A: f32 = 1.099_296_8;
            const B: f32 = 0.018_053_968;
            if x < 4.5 * B {
                x / 4.5
            } else {
                ((x + (A - 1.0)) / A).powf(1.0 / 0.45)
            }
        }
    }
}

/// Encodes a linear `[0.0, 1.0]` channel value using `gamut`'s transfer function.
#[inline]
#[must_use]
pub fn linear_to_encoded_gamut(linear: f32, gamut: ColorGamut) -> f32 {
    let x = linear.clamp(0.0, 1.0);
    match gamut {
        ColorGamut::Srgb | ColorGamut::DisplayP3 => {
            if x <= 0.003_130_8 {
                x * 12.92
            } else {
                1.055 * x.powf(1.0 / 2.4) - 0.055
            }
        }
        ColorGamut::AdobeRgb => x.powf(256.0 / 563.0),
        ColorGamut::Rec2020 => {
            const A: f32 = 1.099_296_8;
            const B: f32 = 0.018_053_968;
            if x < B {
                4.5 * x
            } else {
                A * x.powf(0.45) - (A - 1.0)
            }
        }
    }
}

/// Decodes an 8-bit channel in `gamut` to normalized linear float `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn encoded_u8_to_linear_gamut(byte: u8, gamut: ColorGamut) -> f32 {
    match gamut {
        ColorGamut::Srgb | ColorGamut::DisplayP3 => srgb_u8_to_linear(byte),
        ColorGamut::AdobeRgb | ColorGamut::Rec2020 => {
            encoded_to_linear_gamut(f32::from(byte) / 255.0, gamut)
        }
    }
}

/// Encodes a linear `[0.0, 1.0]` component as an 8-bit integer under `gamut`.
#[inline]
#[must_use]
pub fn linear_to_encoded_u8_gamut(linear: f32, gamut: ColorGamut) -> u8 {
    match gamut {
        ColorGamut::Srgb | ColorGamut::DisplayP3 => linear_to_srgb_u8(linear),
        ColorGamut::AdobeRgb | ColorGamut::Rec2020 => {
            (linear_to_encoded_gamut(linear, gamut).clamp(0.0, 1.0) * 255.0).round() as u8
        }
    }
}

/// Composites a document ROI into straight RGBA8 encoded for its embedded `gamut` ICC profile.
#[must_use]
pub fn composite_roi_encoded_for_gamut<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    rect: RectU32,
    gamut: ColorGamut,
) -> Vec<u8> {
    let mut rgba = composite_roi(snapshot, pool, rect);
    if matches!(gamut, ColorGamut::AdobeRgb | ColorGamut::Rec2020) {
        reencode_srgb_rgba8_to_gamut(&mut rgba, gamut);
    }
    rgba
}

/// Converts straight RGBA8 pixel channels encoded with the sRGB transfer function into `gamut`'s
/// native transfer encoding (no-op for `Srgb` and `DisplayP3`).
pub fn reencode_srgb_rgba8_to_gamut(rgba: &mut [u8], gamut: ColorGamut) {
    if matches!(gamut, ColorGamut::Srgb | ColorGamut::DisplayP3) {
        return;
    }
    for px in rgba.as_chunks_mut::<4>().0 {
        px[0] = linear_to_encoded_u8_gamut(srgb_u8_to_linear(px[0]), gamut);
        px[1] = linear_to_encoded_u8_gamut(srgb_u8_to_linear(px[1]), gamut);
        px[2] = linear_to_encoded_u8_gamut(srgb_u8_to_linear(px[2]), gamut);
    }
}

/// Parses an ICC Tone Reproduction Curve (`curv` or `para`).
#[derive(Clone, Debug, PartialEq)]
pub enum IccCurve {
    Identity,
    Gamma(f32),
    Lut(Vec<f32>),
    Parametric {
        func_type: u16,
        g: f32,
        a: f32,
        b: f32,
        c: f32,
        d: f32,
        e: f32,
        f: f32,
    },
}

impl IccCurve {
    /// Evaluates the TRC on normalized `[0.0, 1.0]` input, returning linear light `[0.0, 1.0]`.
    #[must_use]
    pub fn eval(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Identity => x,
            Self::Gamma(gamma) => x.powf(*gamma),
            Self::Lut(table) => {
                if table.is_empty() {
                    return x;
                }
                if table.len() == 1 {
                    return table[0];
                }
                let scaled = x * ((table.len() - 1) as f32);
                let idx = (scaled.floor() as usize).min(table.len() - 2);
                let t = scaled - (idx as f32);
                table[idx] * (1.0 - t) + table[idx + 1] * t
            }
            Self::Parametric {
                func_type,
                g,
                a,
                b,
                c,
                d,
                e,
                f,
            } => match func_type {
                0 => x.powf(*g),
                1 => {
                    if x >= -b / (*a) {
                        (a * x + b).max(0.0).powf(*g)
                    } else {
                        0.0
                    }
                }
                2 => {
                    if x >= -b / (*a) {
                        ((a * x + b).max(0.0).powf(*g) + c).clamp(0.0, 1.0)
                    } else {
                        c.clamp(0.0, 1.0)
                    }
                }
                3 => {
                    if x >= *d {
                        (a * x + b).max(0.0).powf(*g).clamp(0.0, 1.0)
                    } else {
                        (c * x).clamp(0.0, 1.0)
                    }
                }
                _ => {
                    if x >= *d {
                        ((a * x + b).max(0.0).powf(*g) + e).clamp(0.0, 1.0)
                    } else {
                        (c * x + f).clamp(0.0, 1.0)
                    }
                }
            },
        }
    }
}

/// Parsed ICC v2/v4 RGB matrix-TRC (or LUT-described) profile metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedIccProfile {
    pub description: String,
    pub data_space: [u8; 4],
    pub pcs: [u8; 4],
    /// Column vectors `[rXYZ, gXYZ, bXYZ]` in D50 PCS.
    pub rgb_to_xyz_d50: Option<[[f32; 3]; 3]>,
    pub r_trc: Option<IccCurve>,
    pub g_trc: Option<IccCurve>,
    pub b_trc: Option<IccCurve>,
}

fn read_be_u16(bytes: &[u8], off: usize) -> Option<u16> {
    let slice = bytes.get(off..off + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_be_u32(bytes: &[u8], off: usize) -> Option<u32> {
    let slice = bytes.get(off..off + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_s15_fixed16(bytes: &[u8], off: usize) -> Option<f32> {
    let slice = bytes.get(off..off + 4)?;
    let raw = i32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]);
    Some((raw as f32) / 65536.0)
}

fn parse_xyz_tag(tag_bytes: &[u8]) -> Option<[f32; 3]> {
    if tag_bytes.len() < 20 || &tag_bytes[0..4] != b"XYZ " {
        return None;
    }
    Some([
        read_s15_fixed16(tag_bytes, 8)?,
        read_s15_fixed16(tag_bytes, 12)?,
        read_s15_fixed16(tag_bytes, 16)?,
    ])
}

fn parse_trc_tag(tag_bytes: &[u8]) -> Option<IccCurve> {
    if tag_bytes.len() < 12 {
        return None;
    }
    match &tag_bytes[0..4] {
        b"curv" => {
            let count = read_be_u32(tag_bytes, 8)? as usize;
            match count {
                0 => Some(IccCurve::Identity),
                1 => {
                    let raw = read_be_u16(tag_bytes, 12)?;
                    Some(IccCurve::Gamma(f32::from(raw) / 256.0))
                }
                _ => {
                    let max_entries = count.min(65536);
                    if tag_bytes.len() < 12 + max_entries * 2 {
                        return None;
                    }
                    let mut lut = Vec::with_capacity(max_entries);
                    for i in 0..max_entries {
                        let v = read_be_u16(tag_bytes, 12 + i * 2)?;
                        lut.push(f32::from(v) / 65535.0);
                    }
                    Some(IccCurve::Lut(lut))
                }
            }
        }
        b"para" => {
            let func_type = read_be_u16(tag_bytes, 8)?;
            let param_count = match func_type {
                0 => 1usize,
                1 => 3,
                2 => 4,
                3 => 5,
                4 => 7,
                _ => return None,
            };
            if tag_bytes.len() < 12 + param_count * 4 {
                return None;
            }
            let p = |idx: usize| -> f32 {
                if idx < param_count {
                    read_s15_fixed16(tag_bytes, 12 + idx * 4).unwrap_or(0.0)
                } else {
                    0.0
                }
            };
            Some(IccCurve::Parametric {
                func_type,
                g: p(0),
                a: p(1),
                b: p(2),
                c: p(3),
                d: p(4),
                e: p(5),
                f: p(6),
            })
        }
        _ => None,
    }
}

fn parse_desc_tag(tag_bytes: &[u8]) -> Option<String> {
    if tag_bytes.len() < 12 {
        return None;
    }
    match &tag_bytes[0..4] {
        b"desc" => {
            let ascii_len = read_be_u32(tag_bytes, 8)? as usize;
            let slice = tag_bytes.get(12..(12 + ascii_len).min(tag_bytes.len()))?;
            let text = String::from_utf8_lossy(slice)
                .trim_end_matches('\0')
                .trim()
                .to_owned();
            (!text.is_empty()).then_some(text)
        }
        b"mluc" => {
            let rec_count = read_be_u32(tag_bytes, 8)? as usize;
            if rec_count == 0 || tag_bytes.len() < 28 {
                return None;
            }
            let str_len = read_be_u32(tag_bytes, 20)? as usize;
            let str_off = read_be_u32(tag_bytes, 24)? as usize;
            let raw = tag_bytes.get(str_off..(str_off + str_len).min(tag_bytes.len()))?;
            let units: Vec<u16> = raw
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            let text = String::from_utf16_lossy(&units)
                .trim_end_matches('\0')
                .trim()
                .to_owned();
            (!text.is_empty()).then_some(text)
        }
        _ => None,
    }
}

impl ParsedIccProfile {
    /// Parses a binary ICC profile header and key colorimetry tags (`acsp`).
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < 132 || bytes.get(36..40) != Some(b"acsp") {
            return None;
        }
        let mut data_space = [0u8; 4];
        data_space.copy_from_slice(&bytes[16..20]);
        let mut pcs = [0u8; 4];
        pcs.copy_from_slice(&bytes[20..24]);

        let tag_count = (read_be_u32(bytes, 128)? as usize).min(256);
        let mut description = String::new();
        let mut r_xyz = None;
        let mut g_xyz = None;
        let mut b_xyz = None;
        let mut r_trc = None;
        let mut g_trc = None;
        let mut b_trc = None;

        for i in 0..tag_count {
            let rec = 132 + i * 12;
            let Some(sig) = bytes.get(rec..rec + 4) else {
                break;
            };
            let off = read_be_u32(bytes, rec + 4)? as usize;
            let len = read_be_u32(bytes, rec + 8)? as usize;
            let Some(tag_bytes) = bytes.get(off..off.saturating_add(len).min(bytes.len())) else {
                continue;
            };
            match sig {
                b"desc" => {
                    if let Some(d) = parse_desc_tag(tag_bytes) {
                        if description.is_empty() {
                            description = d;
                        }
                    }
                }
                b"rXYZ" => r_xyz = parse_xyz_tag(tag_bytes),
                b"gXYZ" => g_xyz = parse_xyz_tag(tag_bytes),
                b"bXYZ" => b_xyz = parse_xyz_tag(tag_bytes),
                b"rTRC" => r_trc = parse_trc_tag(tag_bytes),
                b"gTRC" => g_trc = parse_trc_tag(tag_bytes),
                b"bTRC" => b_trc = parse_trc_tag(tag_bytes),
                _ => {}
            }
        }

        let rgb_to_xyz_d50 = match (r_xyz, g_xyz, b_xyz) {
            (Some(r), Some(g), Some(b)) => {
                Some([[r[0], g[0], b[0]], [r[1], g[1], b[1]], [r[2], g[2], b[2]]])
            }
            _ => None,
        };

        Some(Self {
            description,
            data_space,
            pcs,
            rgb_to_xyz_d50,
            r_trc,
            g_trc,
            b_trc,
        })
    }

    /// Classifies this ICC profile into the closest supported working [`ColorGamut`].
    #[must_use]
    pub fn classify_gamut(&self) -> Option<ColorGamut> {
        if &self.data_space != b"RGB " {
            return None;
        }
        if let Some(m) = self.rgb_to_xyz_d50 {
            let mut best = (ColorGamut::Srgb, f64::INFINITY);
            for candidate in [
                ColorGamut::Srgb,
                ColorGamut::DisplayP3,
                ColorGamut::AdobeRgb,
                ColorGamut::Rec2020,
            ] {
                let ref_m = gamut_rgb_to_xyz_d50(candidate);
                let mut err = 0.0;
                for row in 0..3 {
                    for col in 0..3 {
                        let d = f64::from(m[row][col]) - ref_m[row][col];
                        err += d * d;
                    }
                }
                if err < best.1 {
                    best = (candidate, err);
                }
            }
            if best.1 < 0.03 {
                return Some(best.0);
            }
        }

        let lower = self.description.to_ascii_lowercase();
        if lower.contains("display p3") || lower.contains("dci-p3") || lower.contains("p3") {
            Some(ColorGamut::DisplayP3)
        } else if lower.contains("adobe rgb") || lower.contains("adobergb") {
            Some(ColorGamut::AdobeRgb)
        } else if lower.contains("2020") || lower.contains("bt.2020") {
            Some(ColorGamut::Rec2020)
        } else if lower.contains("srgb") {
            Some(ColorGamut::Srgb)
        } else {
            None
        }
    }

    /// Precomputes channel TRC LUTs and the adapted 3x3 conversion matrix into linear `dst_gamut`.
    #[must_use]
    pub fn prepare_transform(&self, dst_gamut: ColorGamut) -> PreparedIccTransform {
        let fallback_gamut = self.classify_gamut().unwrap_or(ColorGamut::Srgb);
        let mut r_lut = [0.0_f32; 256];
        let mut g_lut = [0.0_f32; 256];
        let mut b_lut = [0.0_f32; 256];
        for i in 0..256 {
            let u = i as u8;
            let norm = f32::from(u) / 255.0;
            r_lut[i] = self.r_trc.as_ref().map_or_else(
                || encoded_u8_to_linear_gamut(u, fallback_gamut),
                |c| c.eval(norm),
            );
            g_lut[i] = self.g_trc.as_ref().map_or_else(
                || encoded_u8_to_linear_gamut(u, fallback_gamut),
                |c| c.eval(norm),
            );
            b_lut[i] = self.b_trc.as_ref().map_or_else(
                || encoded_u8_to_linear_gamut(u, fallback_gamut),
                |c| c.eval(norm),
            );
        }

        let mat = if let Some(m_d50) = self.rgb_to_xyz_d50 {
            let m_d50_64 = [
                [
                    f64::from(m_d50[0][0]),
                    f64::from(m_d50[0][1]),
                    f64::from(m_d50[0][2]),
                ],
                [
                    f64::from(m_d50[1][0]),
                    f64::from(m_d50[1][1]),
                    f64::from(m_d50[1][2]),
                ],
                [
                    f64::from(m_d50[2][0]),
                    f64::from(m_d50[2][1]),
                    f64::from(m_d50[2][2]),
                ],
            ];
            let xyz_to_dst =
                invert_mat3_f64(&gamut_rgb_to_xyz_d65(dst_gamut)).expect("gamut matrix invertible");
            let combined = mul_mat3_mat3_f64(
                &xyz_to_dst,
                &mul_mat3_mat3_f64(&d50_to_d65_matrix(), &m_d50_64),
            );
            [
                [
                    combined[0][0] as f32,
                    combined[0][1] as f32,
                    combined[0][2] as f32,
                ],
                [
                    combined[1][0] as f32,
                    combined[1][1] as f32,
                    combined[1][2] as f32,
                ],
                [
                    combined[2][0] as f32,
                    combined[2][1] as f32,
                    combined[2][2] as f32,
                ],
            ]
        } else {
            gamut_to_gamut_matrix(fallback_gamut, dst_gamut)
        };

        PreparedIccTransform {
            r_lut,
            g_lut,
            b_lut,
            mat,
        }
    }

    /// Converts an 8-bit encoded RGB triplet in this ICC profile into linear `dst_gamut` RGB.
    #[must_use]
    pub fn rgb_u8_to_linear_gamut(&self, rgb: [u8; 3], dst_gamut: ColorGamut) -> [f32; 3] {
        self.prepare_transform(dst_gamut).transform_u8(rgb)
    }
}

fn push_s15_fixed16(out: &mut Vec<u8>, v: f64) {
    let raw = (v * 65536.0)
        .round()
        .clamp(i32::MIN as f64, i32::MAX as f64) as i32;
    out.extend_from_slice(&raw.to_be_bytes());
}

fn pad4(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn make_xyz_tag(xyz: [f64; 3]) -> Vec<u8> {
    let mut b = Vec::with_capacity(20);
    b.extend_from_slice(b"XYZ ");
    b.extend_from_slice(&[0u8; 4]);
    push_s15_fixed16(&mut b, xyz[0]);
    push_s15_fixed16(&mut b, xyz[1]);
    push_s15_fixed16(&mut b, xyz[2]);
    b
}

fn make_desc_tag(text: &str) -> Vec<u8> {
    let ascii = text.as_bytes();
    let mut b = Vec::with_capacity(96 + ascii.len());
    b.extend_from_slice(b"desc");
    b.extend_from_slice(&[0u8; 4]);
    b.extend_from_slice(&((ascii.len() + 1) as u32).to_be_bytes());
    b.extend_from_slice(ascii);
    b.push(0);
    // Unicode & ScriptCode fields (empty v2 desc tail)
    b.extend_from_slice(&[0u8; 8]); // Unicode lang + count=0
    b.extend_from_slice(&[0u8; 3]); // ScriptCode code + len=0
    b.extend_from_slice(&[0u8; 67]); // Macintosh ScriptCode pad
    pad4(&mut b);
    b
}

fn make_text_tag(text: &str) -> Vec<u8> {
    let mut b = Vec::with_capacity(12 + text.len());
    b.extend_from_slice(b"text");
    b.extend_from_slice(&[0u8; 4]);
    b.extend_from_slice(text.as_bytes());
    b.push(0);
    pad4(&mut b);
    b
}

fn make_trc_tag(gamut: ColorGamut) -> Vec<u8> {
    match gamut {
        ColorGamut::Srgb | ColorGamut::DisplayP3 => {
            // Parametric type 3 sRGB curve: g=2.4, a=1/1.055, b=0.055/1.055, c=1/12.92, d=0.04045
            let mut b = Vec::with_capacity(32);
            b.extend_from_slice(b"para");
            b.extend_from_slice(&[0u8; 4]);
            b.extend_from_slice(&3u16.to_be_bytes());
            b.extend_from_slice(&[0u8; 2]);
            push_s15_fixed16(&mut b, 2.4);
            push_s15_fixed16(&mut b, 1.0 / 1.055);
            push_s15_fixed16(&mut b, 0.055 / 1.055);
            push_s15_fixed16(&mut b, 1.0 / 12.92);
            push_s15_fixed16(&mut b, 0.04045);
            b
        }
        ColorGamut::AdobeRgb => {
            // u8Fixed8 gamma 563/256 (0x0233) per Adobe RGB (1998) specification
            let mut b = Vec::with_capacity(16);
            b.extend_from_slice(b"curv");
            b.extend_from_slice(&[0u8; 4]);
            b.extend_from_slice(&1u32.to_be_bytes());
            b.extend_from_slice(&0x0233u16.to_be_bytes());
            b.extend_from_slice(&[0u8; 2]);
            b
        }
        ColorGamut::Rec2020 => {
            // Parametric type 3 Rec.2020 EOTF
            let mut b = Vec::with_capacity(32);
            b.extend_from_slice(b"para");
            b.extend_from_slice(&[0u8; 4]);
            b.extend_from_slice(&3u16.to_be_bytes());
            b.extend_from_slice(&[0u8; 2]);
            push_s15_fixed16(&mut b, 1.0 / 0.45);
            push_s15_fixed16(&mut b, 1.0 / 1.099_296_826_809_44);
            push_s15_fixed16(&mut b, 0.099_296_826_809_44 / 1.099_296_826_809_44);
            push_s15_fixed16(&mut b, 1.0 / 4.5);
            push_s15_fixed16(&mut b, 4.5 * 0.018_053_968_510_807);
            b
        }
    }
}

fn make_sf32_tag(m: &Mat3f64) -> Vec<u8> {
    let mut b = Vec::with_capacity(44);
    b.extend_from_slice(b"sf32");
    b.extend_from_slice(&[0u8; 4]);
    for row in m {
        for &val in row {
            push_s15_fixed16(&mut b, val);
        }
    }
    b
}

/// Generates a spec-compliant ICC v2.4 RGB matrix-TRC binary profile for `gamut`.
#[must_use]
pub fn build_icc_profile_bytes(gamut: ColorGamut) -> Vec<u8> {
    let name = match gamut {
        ColorGamut::Srgb => "sRGB IEC61966-2.1 (Saier)",
        ColorGamut::DisplayP3 => "Display P3 (Saier)",
        ColorGamut::AdobeRgb => "Adobe RGB (1998) (Saier)",
        ColorGamut::Rec2020 => "ITU-R BT.2020 (Saier)",
    };
    let m50 = gamut_rgb_to_xyz_d50(gamut);
    let chad = d65_to_d50_matrix();
    let trc = make_trc_tag(gamut);

    let tags: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"desc", make_desc_tag(name)),
        (*b"cprt", make_text_tag("CC0 / Saier Studio")),
        (*b"wtpt", make_xyz_tag(D50_WHITE_XYZ)),
        (*b"chad", make_sf32_tag(&chad)),
        (*b"rXYZ", make_xyz_tag([m50[0][0], m50[1][0], m50[2][0]])),
        (*b"gXYZ", make_xyz_tag([m50[0][1], m50[1][1], m50[2][1]])),
        (*b"bXYZ", make_xyz_tag([m50[0][2], m50[1][2], m50[2][2]])),
        (*b"rTRC", trc.clone()),
        (*b"gTRC", trc.clone()),
        (*b"bTRC", trc),
    ];

    let header_and_table_len = 132 + tags.len() * 12;
    let mut data_block = Vec::new();
    let mut records: Vec<([u8; 4], u32, u32)> = Vec::with_capacity(tags.len());
    for (sig, payload) in tags {
        pad4(&mut data_block);
        let offset = (header_and_table_len + data_block.len()) as u32;
        let len = payload.len() as u32;
        data_block.extend_from_slice(&payload);
        records.push((sig, offset, len));
    }
    pad4(&mut data_block);

    let total_size = (header_and_table_len + data_block.len()) as u32;
    let mut out = Vec::with_capacity(total_size as usize);
    out.extend_from_slice(&total_size.to_be_bytes());
    out.extend_from_slice(b"ADBE"); // Preferred CMM
    out.extend_from_slice(&0x0240_0000u32.to_be_bytes()); // ICC v2.4.0
    out.extend_from_slice(b"mntr"); // Display device class
    out.extend_from_slice(b"RGB "); // Data color space
    out.extend_from_slice(b"XYZ "); // PCS
    out.extend_from_slice(&[0u8; 12]); // Creation timestamp
    out.extend_from_slice(b"acsp"); // Profile file signature
    out.extend_from_slice(b"APPL"); // Primary platform
    out.extend_from_slice(&0u32.to_be_bytes()); // Flags
    out.extend_from_slice(&[0u8; 16]); // Manufacturer, model, attributes
    out.extend_from_slice(&0u32.to_be_bytes()); // Rendering intent: Perceptual
    push_s15_fixed16(&mut out, D50_WHITE_XYZ[0]);
    push_s15_fixed16(&mut out, D50_WHITE_XYZ[1]);
    push_s15_fixed16(&mut out, D50_WHITE_XYZ[2]);
    out.extend_from_slice(b"SAIE"); // Creator
    out.extend_from_slice(&[0u8; 44]); // Profile ID + reserved

    debug_assert_eq!(out.len(), 128);
    out.extend_from_slice(&(records.len() as u32).to_be_bytes());
    for (sig, off, len) in records {
        out.extend_from_slice(&sig);
        out.extend_from_slice(&off.to_be_bytes());
        out.extend_from_slice(&len.to_be_bytes());
    }
    out.extend_from_slice(&data_block);
    out
}

#[derive(Copy, Clone, Debug)]
struct CmykPressModel {
    paper_white_lin: [f32; 3],
    c_prim: [f32; 3],
    m_prim: [f32; 3],
    y_prim: [f32; 3],
    my_prim: [f32; 3],
    cy_prim: [f32; 3],
    cm_prim: [f32; 3],
    cmy_prim: [f32; 3],
    black_floor_lin: [f32; 3],
    tac_limit: f32,
    gcr_start: f32,
    max_k: f32,
}

#[must_use]
const fn cmyk_press_model(profile: SoftProofProfile) -> Option<CmykPressModel> {
    match profile {
        SoftProofProfile::Off => None,
        SoftProofProfile::JapanColor2001Coated => Some(CmykPressModel {
            paper_white_lin: [0.955, 0.945, 0.915],
            c_prim: [0.004, 0.345, 0.720],
            m_prim: [0.680, 0.018, 0.240],
            y_prim: [0.910, 0.800, 0.006],
            my_prim: [0.620, 0.025, 0.012],
            cy_prim: [0.005, 0.275, 0.045],
            cm_prim: [0.028, 0.026, 0.265],
            cmy_prim: [0.022, 0.020, 0.022],
            black_floor_lin: [0.012, 0.011, 0.011],
            tac_limit: 3.10,
            gcr_start: 0.14,
            max_k: 0.92,
        }),
        SoftProofProfile::Fogra39Coated => Some(CmykPressModel {
            paper_white_lin: [0.940, 0.930, 0.905],
            c_prim: [0.005, 0.330, 0.700],
            m_prim: [0.670, 0.020, 0.215],
            y_prim: [0.900, 0.785, 0.008],
            my_prim: [0.610, 0.028, 0.014],
            cy_prim: [0.007, 0.265, 0.042],
            cm_prim: [0.026, 0.025, 0.250],
            cmy_prim: [0.020, 0.019, 0.021],
            black_floor_lin: [0.011, 0.010, 0.010],
            tac_limit: 3.00,
            gcr_start: 0.12,
            max_k: 0.93,
        }),
        SoftProofProfile::SwopV2Coated => Some(CmykPressModel {
            paper_white_lin: [0.920, 0.905, 0.865],
            c_prim: [0.008, 0.310, 0.640],
            m_prim: [0.640, 0.024, 0.210],
            y_prim: [0.875, 0.760, 0.012],
            my_prim: [0.585, 0.032, 0.016],
            cy_prim: [0.010, 0.245, 0.045],
            cm_prim: [0.032, 0.028, 0.230],
            cmy_prim: [0.026, 0.024, 0.025],
            black_floor_lin: [0.015, 0.014, 0.013],
            tac_limit: 2.85,
            gcr_start: 0.15,
            max_k: 0.90,
        }),
        SoftProofProfile::UncoatedNewsprint => Some(CmykPressModel {
            paper_white_lin: [0.845, 0.820, 0.750],
            c_prim: [0.022, 0.250, 0.480],
            m_prim: [0.505, 0.045, 0.180],
            y_prim: [0.760, 0.650, 0.025],
            my_prim: [0.460, 0.052, 0.030],
            cy_prim: [0.024, 0.200, 0.062],
            cm_prim: [0.045, 0.042, 0.185],
            cmy_prim: [0.042, 0.040, 0.040],
            black_floor_lin: [0.032, 0.030, 0.028],
            tac_limit: 2.35,
            gcr_start: 0.10,
            max_k: 0.85,
        }),
    }
}

#[inline]
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Evaluates non-destructive CMYK soft proofing + gamut overflow detection on linear `doc_gamut` RGB.
///
/// Mirrors the WGSL shader math in `crates/saier-gpu/src/shaders/canvas_present.wgsl`.
/// Returns `(simulated_linear_rgb_in_doc_gamut, out_of_gamut)`.
#[must_use]
pub fn soft_proof_linear_rgb(
    rgb: [f32; 3],
    doc_gamut: ColorGamut,
    cfg: SoftProofConfig,
) -> ([f32; 3], bool) {
    let to_srgb = gamut_to_gamut_matrix(doc_gamut, ColorGamut::Srgb);
    let lin_srgb = mul_mat3(&to_srgb, rgb);
    let Some(model) = cmyk_press_model(cfg.profile) else {
        let wide_oog = lin_srgb[0] < -0.008
            || lin_srgb[1] < -0.008
            || lin_srgb[2] < -0.008
            || lin_srgb[0] > 1.008
            || lin_srgb[1] > 1.008
            || lin_srgb[2] > 1.008;
        return (rgb, wide_oog);
    };

    let mut work_srgb = [
        lin_srgb[0].clamp(0.0, 1.0),
        lin_srgb[1].clamp(0.0, 1.0),
        lin_srgb[2].clamp(0.0, 1.0),
    ];
    if cfg.rendering_intent == RenderingIntent::Perceptual {
        let luma = 0.2126 * work_srgb[0] + 0.7152 * work_srgb[1] + 0.0722 * work_srgb[2];
        for ch in &mut work_srgb {
            *ch = luma + (*ch - luma) * 0.88;
        }
    }

    let c0 = 1.0 - work_srgb[0].clamp(0.0, 1.0).powf(1.0 / 2.2);
    let m0 = 1.0 - work_srgb[1].clamp(0.0, 1.0).powf(1.0 / 2.2);
    let y0 = 1.0 - work_srgb[2].clamp(0.0, 1.0).powf(1.0 / 2.2);

    let k_min = c0.min(m0).min(y0);
    let k = ((k_min - model.gcr_start) / (1.0 - model.gcr_start)).clamp(0.0, 1.0) * model.max_k;
    let denom = (1.0 - k).max(0.05);
    let mut c = ((c0 - k * 0.85) / denom).clamp(0.0, 1.0);
    let mut m = ((m0 - k * 0.85) / denom).clamp(0.0, 1.0);
    let mut y = ((y0 - k * 0.85) / denom).clamp(0.0, 1.0);

    let cmy_sum = c + m + y;
    let cmy_budget = (model.tac_limit - k).max(0.1);
    if cmy_sum > cmy_budget {
        let s = cmy_budget / cmy_sum;
        c *= s;
        m *= s;
        y *= s;
    }

    let white_corner = if cfg.simulate_paper_white {
        model.paper_white_lin
    } else {
        [1.0, 1.0, 1.0]
    };
    let x00 = mix3(white_corner, model.c_prim, c);
    let x10 = mix3(model.m_prim, model.cm_prim, c);
    let x01 = mix3(model.y_prim, model.cy_prim, c);
    let x11 = mix3(model.my_prim, model.cmy_prim, c);
    let xy0 = mix3(x00, x10, m);
    let xy1 = mix3(x01, x11, m);
    let press_cmy = mix3(xy0, xy1, y);
    let mut sim_srgb = mix3(press_cmy, model.black_floor_lin, k);

    if !cfg.simulate_paper_white {
        for (ch, pw) in sim_srgb.iter_mut().zip(model.paper_white_lin) {
            *ch = (*ch / pw).clamp(0.0, 1.0);
        }
    }

    let delta = ((lin_srgb[0] - sim_srgb[0]).powi(2)
        + (lin_srgb[1] - sim_srgb[1]).powi(2)
        + (lin_srgb[2] - sim_srgb[2]).powi(2))
    .sqrt();
    let max_c = lin_srgb[0].max(lin_srgb[1]).max(lin_srgb[2]);
    let min_c = lin_srgb[0].min(lin_srgb[1]).min(lin_srgb[2]);
    let wide_clip = lin_srgb[0] < -0.008
        || lin_srgb[1] < -0.008
        || lin_srgb[2] < -0.008
        || lin_srgb[0] > 1.008
        || lin_srgb[1] > 1.008
        || lin_srgb[2] > 1.008;
    let out_of_gamut = wide_clip || (delta > 0.20 && (max_c - min_c) > 0.35);

    let from_srgb = gamut_to_gamut_matrix(ColorGamut::Srgb, doc_gamut);
    (mul_mat3(&from_srgb, sim_srgb), out_of_gamut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamut_matrices_roundtrip_and_icc_profiles_parse_cleanly() {
        for gamut in [
            ColorGamut::Srgb,
            ColorGamut::DisplayP3,
            ColorGamut::AdobeRgb,
            ColorGamut::Rec2020,
        ] {
            let icc = build_icc_profile_bytes(gamut);
            assert_eq!(icc.len() % 4, 0);
            let parsed = ParsedIccProfile::parse(&icc).expect("built ICC must parse");
            assert_eq!(parsed.classify_gamut(), Some(gamut));

            // P3/Adobe primaries converted via ICC roundtrip back to `gamut` cleanly.
            let m_to_p3 = gamut_to_gamut_matrix(gamut, ColorGamut::DisplayP3);
            let m_back = gamut_to_gamut_matrix(ColorGamut::DisplayP3, gamut);
            let sample = [0.75_f32, 0.25, 0.10];
            let round = mul_mat3(&m_back, mul_mat3(&m_to_p3, sample));
            for i in 0..3 {
                assert!((round[i] - sample[i]).abs() < 1e-4);
            }

            // Encode `[1.0, 0.0, 0.0]` under `gamut` and decode via ParsedIccProfile back into `gamut`.
            let rec = parsed.rgb_u8_to_linear_gamut([255, 0, 0], gamut);
            assert!((rec[0] - 1.0).abs() < 0.015, "red={rec:?} for {gamut:?}");
            assert!(rec[1].abs() < 0.015);
            assert!(rec[2].abs() < 0.015);
        }
    }

    #[test]
    fn cmyk_soft_proof_attenuates_neon_colors_and_preserves_neutrals() {
        let cfg = SoftProofConfig {
            profile: SoftProofProfile::JapanColor2001Coated,
            gamut_warning: true,
            simulate_paper_white: false,
            rendering_intent: RenderingIntent::RelativeColorimetric,
        };
        // Neon blue in Display P3 is out of CMYK gamut and loses extreme blue chroma.
        let (proof_blue, oog_blue) =
            soft_proof_linear_rgb([0.0, 0.1, 1.0], ColorGamut::DisplayP3, cfg);
        assert!(oog_blue, "neon blue should trigger gamut warning");
        assert!(
            proof_blue[2] < 0.85,
            "CMYK blue should compress vs 1.0: {proof_blue:?}"
        );

        // Mid-gray remains neutral and in-gamut.
        let (proof_gray, oog_gray) =
            soft_proof_linear_rgb([0.22, 0.22, 0.22], ColorGamut::Srgb, cfg);
        assert!(!oog_gray, "neutral mid-gray must stay inside CMYK gamut");
        assert!((proof_gray[0] - proof_gray[1]).abs() < 0.05);
        assert!((proof_gray[1] - proof_gray[2]).abs() < 0.05);
    }

    #[test]
    fn prepared_icc_transform_and_chromaticity_classification_work() {
        assert_eq!(
            classify_chromaticities(SRGB_XY[0], SRGB_XY[1], SRGB_XY[2]),
            ColorGamut::Srgb
        );
        assert_eq!(
            classify_chromaticities(P3_XY[0], P3_XY[1], P3_XY[2]),
            ColorGamut::DisplayP3
        );
        assert_eq!(
            classify_chromaticities(ADOBE_XY[0], ADOBE_XY[1], ADOBE_XY[2]),
            ColorGamut::AdobeRgb
        );
        assert_eq!(
            classify_chromaticities(REC2020_XY[0], REC2020_XY[1], REC2020_XY[2]),
            ColorGamut::Rec2020
        );

        for src in [
            ColorGamut::Srgb,
            ColorGamut::DisplayP3,
            ColorGamut::AdobeRgb,
            ColorGamut::Rec2020,
        ] {
            let icc = build_icc_profile_bytes(src);
            let parsed = ParsedIccProfile::parse(&icc).unwrap();
            for dst in [
                ColorGamut::Srgb,
                ColorGamut::DisplayP3,
                ColorGamut::AdobeRgb,
            ] {
                let prepared = parsed.prepare_transform(dst);
                for rgb in [[0, 0, 0], [255, 0, 0], [32, 180, 95], [255, 255, 255]] {
                    let a = prepared.transform_u8(rgb);
                    let b = parsed.rgb_u8_to_linear_gamut(rgb, dst);
                    for i in 0..3 {
                        assert!((a[i] - b[i]).abs() < 1e-6);
                    }
                }
            }
        }
    }
}
