//! Baseline JPEG encoder and PNG/JPEG/WebP image file decoder without external native dependencies.

use std::borrow::Cow;
use std::fs::File;
use std::io::{BufReader, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use saier_scene::{build_icc_profile_bytes, ColorGamut, ParsedIccProfile};

use crate::error::StorageError;

/// Decoded RGBA8 image along with its parsed ICC profile and working gamut classification.
#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
    pub icc_profile: Option<Vec<u8>>,
    pub gamut: ColorGamut,
}

/// Extracts and concatenates embedded ICC profile bytes from JPEG `APP2` (`ICC_PROFILE\0`) segments.
#[must_use]
pub fn extract_jpeg_icc_profile(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut pos = 2usize;
    let mut chunks: Vec<(u8, u8, &[u8])> = Vec::new();
    while pos + 4 <= bytes.len() {
        if bytes[pos] != 0xFF {
            break;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        if marker == 0xD9 || marker == 0xDA || marker == 0x00 {
            break;
        }
        if (0xD0..=0xD8).contains(&marker) || marker == 0x01 {
            continue;
        }
        let seg_len = usize::from(u16::from_be_bytes([*bytes.get(pos)?, *bytes.get(pos + 1)?]));
        if seg_len < 2 || pos + seg_len > bytes.len() {
            break;
        }
        let payload = &bytes[pos + 2..pos + seg_len];
        if marker == 0xE2 && payload.len() >= 14 && &payload[..12] == b"ICC_PROFILE\0" {
            chunks.push((payload[12], payload[13], &payload[14..]));
        }
        pos += seg_len;
    }
    if chunks.is_empty() {
        return None;
    }
    let expected_total = chunks[0].1;
    if expected_total == 0 {
        return None;
    }
    chunks.sort_by_key(|(seq, _, _)| *seq);
    let mut out = Vec::new();
    for (_, _, slice) in chunks {
        out.extend_from_slice(slice);
    }
    (!out.is_empty()).then_some(out)
}

#[rustfmt::skip]
const STD_LUM_QUANT: [u16; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61,
    12, 12, 14, 19, 26, 58, 60, 55,
    14, 13, 16, 24, 40, 57, 69, 56,
    14, 17, 22, 29, 51, 87, 80, 62,
    18, 22, 37, 56, 68, 109, 103, 77,
    24, 35, 55, 64, 81, 104, 113, 92,
    49, 64, 78, 87, 103, 121, 120, 101,
    72, 92, 95, 98, 112, 100, 103, 99,
];

#[rustfmt::skip]
const STD_CHR_QUANT: [u16; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99,
    18, 21, 26, 66, 99, 99, 99, 99,
    24, 26, 56, 99, 99, 99, 99, 99,
    47, 66, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99,
];

#[rustfmt::skip]
const ZIGZAG: [usize; 64] = [
     0,  1,  8, 16,  9,  2,  3, 10,
    17, 24, 32, 25, 18, 11,  4,  5,
    12, 19, 26, 33, 40, 48, 41, 34,
    27, 20, 13,  6,  7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36,
    29, 22, 15, 23, 30, 37, 44, 51,
    58, 59, 52, 45, 38, 31, 39, 46,
    53, 60, 61, 54, 47, 55, 62, 63,
];

const DC_LUM_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_LUM_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const DC_CHR_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_CHR_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const AC_LUM_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
#[rustfmt::skip]
const AC_LUM_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12,
    0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08,
    0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16,
    0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
    0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59,
    0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79,
    0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98,
    0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6,
    0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4,
    0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea,
    0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

const AC_CHR_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
#[rustfmt::skip]
const AC_CHR_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21,
    0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71,
    0x13, 0x22, 0x32, 0x81, 0x08, 0x14, 0x42, 0x91,
    0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0,
    0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34,
    0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26,
    0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38,
    0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48,
    0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58,
    0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68,
    0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78,
    0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87,
    0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96,
    0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4,
    0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3,
    0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2,
    0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda,
    0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9,
    0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

struct HuffTable {
    codes: [u16; 256],
    sizes: [u8; 256],
}

impl HuffTable {
    fn from_spec(bits: &[u8; 16], vals: &[u8]) -> Self {
        let mut codes = [0u16; 256];
        let mut sizes = [0u8; 256];
        let mut code: u16 = 0;
        let mut idx = 0usize;
        for (bit_len_m1, &count) in bits.iter().enumerate() {
            let bit_len = (bit_len_m1 + 1) as u8;
            for _ in 0..count {
                if let Some(&sym) = vals.get(idx) {
                    codes[usize::from(sym)] = code;
                    sizes[usize::from(sym)] = bit_len;
                    idx += 1;
                }
                code += 1;
            }
            code <<= 1;
        }
        Self { codes, sizes }
    }
}

struct BitWriter<'a> {
    out: &'a mut Vec<u8>,
    bit_buf: u32,
    bit_count: u8,
}

impl<'a> BitWriter<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self {
            out,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    fn write_bits(&mut self, value: u16, nbits: u8) {
        if nbits == 0 {
            return;
        }
        let shift = 32 - u32::from(self.bit_count) - u32::from(nbits);
        let mask = (1u32 << nbits) - 1;
        self.bit_buf |= (u32::from(value) & mask) << shift;
        self.bit_count += nbits;
        while self.bit_count >= 8 {
            let byte = (self.bit_buf >> 24) as u8;
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0x00);
            }
            self.bit_buf <<= 8;
            self.bit_count -= 8;
        }
    }

    fn write_huff(&mut self, table: &HuffTable, sym: u8) {
        let idx = usize::from(sym);
        self.write_bits(table.codes[idx], table.sizes[idx]);
    }

    fn flush(&mut self) {
        if self.bit_count > 0 {
            let rem = 8 - self.bit_count;
            self.write_bits((1u16 << rem) - 1, rem);
        }
    }
}

fn bit_length_and_code(val: i32) -> (u8, u16) {
    if val == 0 {
        return (0, 0);
    }
    let abs_v = val.unsigned_abs();
    let nbits = (32 - abs_v.leading_zeros()) as u8;
    let encoded = if val > 0 {
        val as u16
    } else {
        let mask = ((1i32 << nbits) - 1) as u16;
        (val - 1) as u16 & mask
    };
    (nbits, encoded)
}

fn scale_quant_table(base: &[u16; 64], quality: u8) -> [u8; 64] {
    let q = i32::from(quality.clamp(1, 100));
    let scale = if q < 50 { 5000 / q } else { 200 - q * 2 };
    let mut out = [1u8; 64];
    for (i, dst) in out.iter_mut().enumerate() {
        let raw = ((i32::from(base[i]) * scale + 50) / 100).clamp(1, 255);
        *dst = raw as u8;
    }
    out
}

fn dct_8x8(block: &[f32; 64]) -> [f32; 64] {
    const INV_SQRT2: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let mut tmp = [0.0_f32; 64];
    let mut out = [0.0_f32; 64];

    for y in 0..8 {
        for u in 0..8 {
            let cu = if u == 0 { INV_SQRT2 } else { 1.0 };
            let mut sum = 0.0_f32;
            for x in 0..8 {
                let angle = ((2 * x + 1) * u) as f32 * std::f32::consts::PI / 16.0;
                sum += block[y * 8 + x] * angle.cos();
            }
            tmp[y * 8 + u] = 0.5 * cu * sum;
        }
    }

    for u in 0..8 {
        for v in 0..8 {
            let cv = if v == 0 { INV_SQRT2 } else { 1.0 };
            let mut sum = 0.0_f32;
            for y in 0..8 {
                let angle = ((2 * y + 1) * v) as f32 * std::f32::consts::PI / 16.0;
                sum += tmp[y * 8 + u] * angle.cos();
            }
            out[v * 8 + u] = 0.5 * cv * sum;
        }
    }
    out
}

fn encode_block(
    bw: &mut BitWriter<'_>,
    samples: &[f32; 64],
    qtable: &[u8; 64],
    dc_table: &HuffTable,
    ac_table: &HuffTable,
    prev_dc: &mut i32,
) {
    let coeffs = dct_8x8(samples);
    let mut zz = [0i32; 64];
    for (zi, &natural_idx) in ZIGZAG.iter().enumerate() {
        let q = f32::from(qtable[natural_idx]);
        zz[zi] = (coeffs[natural_idx] / q).round() as i32;
    }

    let dc_diff = zz[0] - *prev_dc;
    *prev_dc = zz[0];
    let (dc_cat, dc_bits) = bit_length_and_code(dc_diff);
    bw.write_huff(dc_table, dc_cat);
    if dc_cat > 0 {
        bw.write_bits(dc_bits, dc_cat);
    }

    let mut last_nz = 0usize;
    for i in (1..64).rev() {
        if zz[i] != 0 {
            last_nz = i;
            break;
        }
    }
    let mut i = 1usize;
    while i <= last_nz {
        let mut zero_run = 0usize;
        while i <= last_nz && zz[i] == 0 {
            zero_run += 1;
            i += 1;
            if zero_run == 16 {
                bw.write_huff(ac_table, 0xF0);
                zero_run = 0;
            }
        }
        let (ac_cat, ac_bits) = bit_length_and_code(zz[i]);
        let sym = ((zero_run as u8) << 4) | ac_cat;
        bw.write_huff(ac_table, sym);
        bw.write_bits(ac_bits, ac_cat);
        i += 1;
    }
    if last_nz < 63 {
        bw.write_huff(ac_table, 0x00);
    }
}

fn push_dht(out: &mut Vec<u8>, class_and_id: u8, bits: &[u8; 16], vals: &[u8]) {
    let len = 2 + 1 + 16 + vals.len();
    out.extend_from_slice(&[0xFF, 0xC4]);
    out.extend_from_slice(&(len as u16).to_be_bytes());
    out.push(class_and_id);
    out.extend_from_slice(bits);
    out.extend_from_slice(vals);
}

fn push_dqt(out: &mut Vec<u8>, id: u8, qtable: &[u8; 64]) {
    out.extend_from_slice(&[0xFF, 0xDB, 0x00, 67, id]);
    for &zi in &ZIGZAG {
        out.push(qtable[zi]);
    }
}

/// Encodes straight RGBA8 pixels into a JFIF Baseline 4:4:4 JPEG byte buffer.
///
/// Transparent pixels are composited onto an opaque white background.
pub fn encode_rgba8_to_jpeg(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: u8,
) -> Result<Vec<u8>, StorageError> {
    encode_rgba8_to_jpeg_with_dpi(rgba, width, height, quality, 300.0)
}

/// Encodes straight RGBA8 pixels into a JFIF Baseline 4:4:4 JPEG byte buffer with `dpi`.
pub fn encode_rgba8_to_jpeg_with_dpi(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: u8,
    dpi: f32,
) -> Result<Vec<u8>, StorageError> {
    encode_rgba8_to_jpeg_with_profile(rgba, width, height, quality, dpi, ColorGamut::Srgb, None)
}

/// Encodes straight RGBA8 pixels into a JFIF Baseline 4:4:4 JPEG byte buffer with `dpi` and an embedded `APP2` ICC profile.
pub fn encode_rgba8_to_jpeg_with_profile(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: u8,
    dpi: f32,
    gamut: ColorGamut,
    custom_icc: Option<&[u8]>,
) -> Result<Vec<u8>, StorageError> {
    if width == 0 || height == 0 || width > 65535 || height > 65535 {
        return Err(StorageError::InvalidFormat(
            "invalid image dimensions for JPEG export".to_owned(),
        ));
    }
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() != expected {
        return Err(StorageError::InvalidFormat(
            "RGBA buffer length mismatch for JPEG export".to_owned(),
        ));
    }

    let lum_q = scale_quant_table(&STD_LUM_QUANT, quality);
    let chr_q = scale_quant_table(&STD_CHR_QUANT, quality);
    let dc_lum = HuffTable::from_spec(&DC_LUM_BITS, &DC_LUM_VALS);
    let ac_lum = HuffTable::from_spec(&AC_LUM_BITS, &AC_LUM_VALS);
    let dc_chr = HuffTable::from_spec(&DC_CHR_BITS, &DC_CHR_VALS);
    let ac_chr = HuffTable::from_spec(&AC_CHR_BITS, &AC_CHR_VALS);

    let dpi_u16 = if dpi.is_finite() {
        dpi.round().clamp(1.0, 65535.0) as u16
    } else {
        300
    };
    let [dx_hi, dx_lo] = dpi_u16.to_be_bytes();

    let owned_icc;
    let icc_bytes = match custom_icc {
        Some(c) if !c.is_empty() => c,
        _ => {
            owned_icc = build_icc_profile_bytes(gamut);
            &owned_icc
        }
    };

    let mut out =
        Vec::with_capacity((width as usize) * (height as usize) / 2 + icc_bytes.len() + 1024);
    // SOI + APP0 (JFIF 1.1 with units=1 DPI)
    out.extend_from_slice(&[0xFF, 0xD8]);
    out.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 16, b'J', b'F', b'I', b'F', 0x00, 1, 1, 1, dx_hi, dx_lo, dx_hi, dx_lo, 0,
        0,
    ]);
    // APP2 ICC_PROFILE\0 chunks
    const MAX_ICC_CHUNK: usize = 65_000;
    let total_chunks = icc_bytes.chunks(MAX_ICC_CHUNK).len().max(1);
    if total_chunks <= 255 {
        for (idx, chunk) in icc_bytes.chunks(MAX_ICC_CHUNK).enumerate() {
            let seg_len = (2 + 14 + chunk.len()) as u16;
            out.extend_from_slice(&[0xFF, 0xE2]);
            out.extend_from_slice(&seg_len.to_be_bytes());
            out.extend_from_slice(b"ICC_PROFILE\0");
            out.push((idx + 1) as u8);
            out.push(total_chunks as u8);
            out.extend_from_slice(chunk);
        }
    }
    push_dqt(&mut out, 0, &lum_q);
    push_dqt(&mut out, 1, &chr_q);

    // SOF0 (Baseline 8-bit, 4:4:4)
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 17, 8]);
    out.extend_from_slice(&(height as u16).to_be_bytes());
    out.extend_from_slice(&(width as u16).to_be_bytes());
    out.extend_from_slice(&[
        3, // Y, Cb, Cr
        1, 0x11, 0, // Y: 1x1, Q0
        2, 0x11, 1, // Cb: 1x1, Q1
        3, 0x11, 1, // Cr: 1x1, Q1
    ]);

    push_dht(&mut out, 0x00, &DC_LUM_BITS, &DC_LUM_VALS);
    push_dht(&mut out, 0x10, &AC_LUM_BITS, &AC_LUM_VALS);
    push_dht(&mut out, 0x01, &DC_CHR_BITS, &DC_CHR_VALS);
    push_dht(&mut out, 0x11, &AC_CHR_BITS, &AC_CHR_VALS);

    // SOS
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);

    let mut bw = BitWriter::new(&mut out);
    let (mut prev_y, mut prev_cb, mut prev_cr) = (0i32, 0i32, 0i32);
    let mut y_blk = [0.0_f32; 64];
    let mut cb_blk = [0.0_f32; 64];
    let mut cr_blk = [0.0_f32; 64];

    for by in (0..height).step_by(8) {
        for bx in (0..width).step_by(8) {
            for ly in 0..8u32 {
                let sy = (by + ly).min(height - 1);
                for lx in 0..8u32 {
                    let sx = (bx + lx).min(width - 1);
                    let idx = ((sy as usize) * (width as usize) + (sx as usize)) * 4;
                    let a = f32::from(rgba[idx + 3]) / 255.0;
                    let r = f32::from(rgba[idx]) * a + 255.0 * (1.0 - a);
                    let g = f32::from(rgba[idx + 1]) * a + 255.0 * (1.0 - a);
                    let b = f32::from(rgba[idx + 2]) * a + 255.0 * (1.0 - a);

                    let slot = (ly * 8 + lx) as usize;
                    y_blk[slot] = (0.299 * r + 0.587 * g + 0.114 * b) - 128.0;
                    cb_blk[slot] = -0.168736 * r - 0.331264 * g + 0.5 * b;
                    cr_blk[slot] = 0.5 * r - 0.418688 * g - 0.081312 * b;
                }
            }
            encode_block(&mut bw, &y_blk, &lum_q, &dc_lum, &ac_lum, &mut prev_y);
            encode_block(&mut bw, &cb_blk, &chr_q, &dc_chr, &ac_chr, &mut prev_cb);
            encode_block(&mut bw, &cr_blk, &chr_q, &dc_chr, &ac_chr, &mut prev_cr);
        }
    }

    bw.flush();
    out.extend_from_slice(&[0xFF, 0xD9]);
    Ok(out)
}

/// Exports straight RGBA8 pixels to a JPEG file on disk.
pub fn export_rgba8_to_jpeg_path(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: u8,
    path: &Path,
) -> Result<(), StorageError> {
    export_rgba8_to_jpeg_path_with_dpi(rgba, width, height, quality, 300.0, path)
}

/// Exports straight RGBA8 pixels to a JPEG file on disk with explicit `dpi`.
pub fn export_rgba8_to_jpeg_path_with_dpi(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: u8,
    dpi: f32,
    path: &Path,
) -> Result<(), StorageError> {
    export_rgba8_to_jpeg_path_with_profile(
        rgba,
        width,
        height,
        quality,
        dpi,
        ColorGamut::Srgb,
        None,
        path,
    )
}

/// Exports straight RGBA8 pixels to a JPEG file on disk with explicit `dpi` and embedded ICC profile.
#[allow(clippy::too_many_arguments)]
pub fn export_rgba8_to_jpeg_path_with_profile(
    rgba: &[u8],
    width: u32,
    height: u32,
    quality: u8,
    dpi: f32,
    gamut: ColorGamut,
    custom_icc: Option<&[u8]>,
    path: &Path,
) -> Result<(), StorageError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let bytes =
        encode_rgba8_to_jpeg_with_profile(rgba, width, height, quality, dpi, gamut, custom_icc)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Decodes a PNG/JPEG/WebP/BMP/TIFF/HEIC file natively or via platform transcoder into straight RGBA8,
/// rejecting images whose header dimensions exceed `max_dim` or `max_pixels` before allocating pixel buffers.
pub fn decode_image_file_to_rgba8_bounded(
    path: &Path,
    max_dim: u32,
    max_pixels: u64,
) -> Result<(u32, u32, Vec<u8>), StorageError> {
    let decoded = decode_image_file_with_icc_limits(path, Some(max_dim), Some(max_pixels))?;
    Ok((decoded.width, decoded.height, decoded.rgba8))
}

/// Decodes an in-memory PNG byte slice into straight RGBA8, rejecting images whose IHDR dimensions
/// exceed `max_dim` or `max_pixels` before allocating pixel buffers.
pub fn decode_png_bytes_to_rgba8_bounded(
    bytes: &[u8],
    max_dim: u32,
    max_pixels: u64,
) -> Result<(u32, u32, Vec<u8>), StorageError> {
    let decoded =
        decode_png_reader_with_icc(std::io::Cursor::new(bytes), Some(max_dim), Some(max_pixels))?;
    Ok((decoded.width, decoded.height, decoded.rgba8))
}

/// Decodes a PNG file natively, or JPEG/WebP/BMP/TIFF/HEIC via platform image transcoder, into straight RGBA8.
pub fn decode_image_file_to_rgba8(path: &Path) -> Result<(u32, u32, Vec<u8>), StorageError> {
    let decoded = decode_image_file_with_icc(path)?;
    Ok((decoded.width, decoded.height, decoded.rgba8))
}

/// Decodes a PNG/JPEG/WebP/BMP/TIFF/HEIC file while extracting any embedded ICC profile (`iCCP` / `APP2`).
pub fn decode_image_file_with_icc(path: &Path) -> Result<DecodedImage, StorageError> {
    decode_image_file_with_icc_limits(path, None, None)
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn create_private_decode_dir(base: &Path) -> std::io::Result<TempDirGuard> {
    static NEXT_DECODE_SEQ: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let hasher_state = std::collections::hash_map::RandomState::new();
    for attempt in 0u64..32 {
        let seq = NEXT_DECODE_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let nonce = std::hash::BuildHasher::hash_one(&hasher_state, (pid, seq, nanos, attempt));
        let candidate = base.join(format!("saier_decode_{pid}_{seq}_{nonce:016x}"));
        #[cfg(unix)]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(not(unix))]
        let builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&candidate) {
            Ok(()) => return Ok(TempDirGuard(candidate)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "exhausted unique decode directory names",
    ))
}

fn validate_image_dimensions(
    width: u32,
    height: u32,
    max_dim: Option<u32>,
    max_pixels: Option<u64>,
    kind: &str,
) -> Result<(), StorageError> {
    if width == 0 || height == 0 {
        return Err(StorageError::InvalidFormat(format!(
            "{kind} dimensions must be non-zero"
        )));
    }
    if let Some(md) = max_dim {
        if width > md || height > md {
            return Err(StorageError::InvalidFormat(format!(
                "{kind} dimensions {}x{} exceed maximum {}px limit",
                width, height, md
            )));
        }
    }
    let header_pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| StorageError::InvalidFormat(format!("{kind} dimensions overflow")))?;
    if let Some(mp) = max_pixels {
        if header_pixels > mp {
            return Err(StorageError::InvalidFormat(format!(
                "{kind} pixel count {header_pixels} exceeds budget {mp}"
            )));
        }
    }
    Ok(())
}

fn read_prefix<R: std::io::Read>(reader: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0usize;
    while total < buf.len() {
        match reader.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(total)
}

fn read_next_jpeg_marker<R: std::io::Read>(reader: &mut R) -> std::io::Result<Option<u8>> {
    let mut b = [0u8; 1];
    if reader.read(&mut b)? == 0 {
        return Ok(None);
    }
    if b[0] != 0xFF {
        return Ok(None);
    }
    for _ in 0..64 {
        if reader.read(&mut b)? == 0 {
            return Ok(None);
        }
        if b[0] != 0xFF {
            return Ok(Some(b[0]));
        }
    }
    Ok(None)
}

fn probe_jpeg_dimensions<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
) -> Result<Option<(u32, u32)>, StorageError> {
    reader.seek(SeekFrom::Start(2))?;
    for _ in 0..4096 {
        let Some(marker) = read_next_jpeg_marker(reader)? else {
            return Ok(None);
        };
        if marker == 0xD9 || marker == 0xDA || marker == 0x00 {
            return Ok(None);
        }
        if (0xD0..=0xD8).contains(&marker) || marker == 0x01 {
            continue;
        }
        let mut len_buf = [0u8; 2];
        if read_prefix(reader, &mut len_buf)? < 2 {
            return Ok(None);
        }
        let seg_len = u16::from_be_bytes(len_buf);
        if seg_len < 2 {
            return Ok(None);
        }
        if matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        ) {
            if seg_len < 7 {
                return Ok(None);
            }
            let mut sof = [0u8; 5];
            if read_prefix(reader, &mut sof)? < 5 {
                return Ok(None);
            }
            let height = u32::from(u16::from_be_bytes([sof[1], sof[2]]));
            let width = u32::from(u16::from_be_bytes([sof[3], sof[4]]));
            return Ok(Some((width, height)));
        }
        reader.seek(SeekFrom::Current(i64::from(seg_len - 2)))?;
    }
    Ok(None)
}

fn read_u16_endian(little: bool, bytes: &[u8]) -> u16 {
    if little {
        u16::from_le_bytes([bytes[0], bytes[1]])
    } else {
        u16::from_be_bytes([bytes[0], bytes[1]])
    }
}

fn read_u32_endian(little: bool, bytes: &[u8]) -> u32 {
    if little {
        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    } else {
        u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }
}

fn probe_tiff_dimensions<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    little: bool,
    ifd_offset: u32,
    file_len: u64,
) -> Result<Option<(u32, u32)>, StorageError> {
    if u64::from(ifd_offset) < 8 || u64::from(ifd_offset).saturating_add(2) > file_len {
        return Ok(None);
    }
    reader.seek(SeekFrom::Start(u64::from(ifd_offset)))?;
    let mut cnt_buf = [0u8; 2];
    if read_prefix(reader, &mut cnt_buf)? < 2 {
        return Ok(None);
    }
    let count = read_u16_endian(little, &cnt_buf).min(512);
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    for _ in 0..count {
        let mut entry = [0u8; 12];
        if read_prefix(reader, &mut entry)? < 12 {
            break;
        }
        let tag = read_u16_endian(little, &entry[0..2]);
        let ty = read_u16_endian(little, &entry[2..4]);
        let val_cnt = read_u32_endian(little, &entry[4..8]);
        if (tag == 256 || tag == 257) && val_cnt == 1 {
            let val = match ty {
                3 => Some(u32::from(read_u16_endian(little, &entry[8..10]))),
                4 => Some(read_u32_endian(little, &entry[8..12])),
                _ => None,
            };
            if tag == 256 {
                width = val;
            } else {
                height = val;
            }
            if let (Some(w), Some(h)) = (width, height) {
                return Ok(Some((w, h)));
            }
        }
    }
    Ok(None)
}

fn probe_isobmff_boxes<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
    budget: &mut usize,
    max_dims: &mut Option<(u32, u32)>,
) -> Result<(), StorageError> {
    let mut pos = start;
    while pos.saturating_add(8) <= end && *budget > 0 {
        *budget -= 1;
        reader.seek(SeekFrom::Start(pos))?;
        let mut hdr = [0u8; 8];
        if read_prefix(reader, &mut hdr)? < 8 {
            break;
        }
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let box_type = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let (hdr_len, box_end) = if size32 == 1 {
            let mut ext = [0u8; 8];
            if read_prefix(reader, &mut ext)? < 8 {
                break;
            }
            let size64 = u64::from_be_bytes(ext);
            if size64 < 16 {
                break;
            }
            (16u64, pos.saturating_add(size64).min(end))
        } else if size32 == 0 {
            (8u64, end)
        } else {
            let size64 = u64::from(size32);
            if size64 < 8 {
                break;
            }
            (8u64, pos.saturating_add(size64).min(end))
        };
        let payload_start = pos.saturating_add(hdr_len);
        if &box_type == b"ispe" && box_end.saturating_sub(payload_start) >= 12 {
            let mut ispe = [0u8; 12];
            if read_prefix(reader, &mut ispe)? == 12 {
                let w = u32::from_be_bytes([ispe[4], ispe[5], ispe[6], ispe[7]]);
                let h = u32::from_be_bytes([ispe[8], ispe[9], ispe[10], ispe[11]]);
                *max_dims = Some(match *max_dims {
                    Some((mw, mh)) => (mw.max(w), mh.max(h)),
                    None => (w, h),
                });
            }
        } else if &box_type == b"meta" && box_end.saturating_sub(payload_start) > 4 {
            probe_isobmff_boxes(reader, payload_start + 4, box_end, budget, max_dims)?;
        } else if matches!(&box_type, b"iprp" | b"ipco") {
            probe_isobmff_boxes(reader, payload_start, box_end, budget, max_dims)?;
        }
        if box_end <= pos {
            break;
        }
        pos = box_end;
    }
    Ok(())
}

fn probe_image_file_dimensions(path: &Path) -> Result<Option<(u32, u32)>, StorageError> {
    let file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let mut reader = BufReader::new(file);
    let mut head = [0u8; 64];
    let n = read_prefix(&mut reader, &mut head)?;

    if n >= 26 && &head[..2] == b"BM" {
        let dib_size = u32::from_le_bytes([head[14], head[15], head[16], head[17]]);
        if dib_size == 12 {
            let w = u32::from(u16::from_le_bytes([head[18], head[19]]));
            let h = u32::from(u16::from_le_bytes([head[20], head[21]]));
            return Ok(Some((w, h)));
        }
        if dib_size >= 40 {
            let w = i32::from_le_bytes([head[18], head[19], head[20], head[21]]).unsigned_abs();
            let h = i32::from_le_bytes([head[22], head[23], head[24], head[25]]).unsigned_abs();
            return Ok(Some((w, h)));
        }
        return Ok(None);
    }

    if n >= 10 && (&head[..6] == b"GIF87a" || &head[..6] == b"GIF89a") {
        let w = u32::from(u16::from_le_bytes([head[6], head[7]]));
        let h = u32::from(u16::from_le_bytes([head[8], head[9]]));
        return Ok(Some((w, h)));
    }

    if n >= 30 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        if &head[12..16] == b"VP8X" {
            let w = 1 + u32::from_le_bytes([head[24], head[25], head[26], 0]);
            let h = 1 + u32::from_le_bytes([head[27], head[28], head[29], 0]);
            return Ok(Some((w, h)));
        }
        if &head[12..16] == b"VP8L" && head[20] == 0x2F {
            let bits = u32::from_le_bytes([head[21], head[22], head[23], head[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            return Ok(Some((w, h)));
        }
        if &head[12..16] == b"VP8 " && head[23..26] == [0x9D, 0x01, 0x2A] {
            let w = u32::from(u16::from_le_bytes([head[26], head[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([head[28], head[29]]) & 0x3FFF);
            return Ok(Some((w, h)));
        }
        return Ok(None);
    }

    if n >= 4 && head[0] == 0xFF && head[1] == 0xD8 {
        return probe_jpeg_dimensions(&mut reader);
    }

    if n >= 8 && (&head[..4] == b"II\x2A\x00" || &head[..4] == b"MM\x00\x2A") {
        let little = &head[..2] == b"II";
        let ifd_offset = read_u32_endian(little, &head[4..8]);
        return probe_tiff_dimensions(&mut reader, little, ifd_offset, file_len);
    }

    if n >= 12 && &head[4..8] == b"ftyp" {
        let mut budget = 2048usize;
        let mut dims = None;
        probe_isobmff_boxes(&mut reader, 0, file_len, &mut budget, &mut dims)?;
        return Ok(dims);
    }

    Ok(None)
}

fn extract_jpeg_icc_from_file(path: &Path) -> Option<Vec<u8>> {
    const MAX_ICC_BYTES: usize = 16 * 1024 * 1024;
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let mut soi = [0u8; 2];
    if read_prefix(&mut reader, &mut soi).ok()? < 2 || soi != [0xFF, 0xD8] {
        return None;
    }
    let mut chunks: Vec<(u8, u8, Vec<u8>)> = Vec::new();
    let mut total_bytes = 0usize;
    for _ in 0..4096 {
        let marker = read_next_jpeg_marker(&mut reader).ok()??;
        if marker == 0xD9 || marker == 0xDA || marker == 0x00 {
            break;
        }
        if (0xD0..=0xD8).contains(&marker) || marker == 0x01 {
            continue;
        }
        let mut len_buf = [0u8; 2];
        if read_prefix(&mut reader, &mut len_buf).ok()? < 2 {
            break;
        }
        let seg_len = usize::from(u16::from_be_bytes(len_buf));
        if seg_len < 2 {
            break;
        }
        let payload_len = seg_len - 2;
        if marker == 0xE2 && payload_len >= 14 {
            let mut hdr = [0u8; 14];
            if read_prefix(&mut reader, &mut hdr).ok()? < 14 {
                break;
            }
            if &hdr[..12] == b"ICC_PROFILE\0" {
                let data_len = payload_len - 14;
                if total_bytes.saturating_add(data_len) > MAX_ICC_BYTES {
                    return None;
                }
                let mut data = vec![0u8; data_len];
                if read_prefix(&mut reader, &mut data).ok()? < data_len {
                    break;
                }
                total_bytes += data_len;
                chunks.push((hdr[12], hdr[13], data));
            } else {
                reader
                    .seek(SeekFrom::Current((payload_len - 14) as i64))
                    .ok()?;
            }
        } else {
            reader.seek(SeekFrom::Current(payload_len as i64)).ok()?;
        }
    }
    if chunks.is_empty() || chunks[0].1 == 0 {
        return None;
    }
    chunks.sort_by_key(|(seq, _, _)| *seq);
    let mut out = Vec::with_capacity(total_bytes);
    for (_, _, slice) in chunks {
        out.extend_from_slice(&slice);
    }
    (!out.is_empty()).then_some(out)
}

fn decode_image_file_with_icc_limits(
    path: &Path,
    max_dim: Option<u32>,
    max_pixels: Option<u64>,
) -> Result<DecodedImage, StorageError> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    let mut head = [0u8; 8];
    let has_png_magic = File::open(path)
        .and_then(|mut f| Ok(read_prefix(&mut f, &mut head)? == 8 && &head == b"\x89PNG\r\n\x1a\n"))
        .unwrap_or(false);

    if ext == "png" || has_png_magic {
        let file = File::open(path)?;
        return decode_png_reader_with_icc(BufReader::new(file), max_dim, max_pixels);
    }

    if max_dim.is_some() || max_pixels.is_some() {
        let probed = probe_image_file_dimensions(path)?;
        let Some((w, h)) = probed else {
            return Err(StorageError::InvalidFormat(format!(
                "cannot verify image dimensions before decoding '.{ext}'"
            )));
        };
        validate_image_dimensions(w, h, max_dim, max_pixels, "image")?;
    }

    let extracted_icc = extract_jpeg_icc_from_file(path);
    let tmp_dir_guard = create_private_decode_dir(&std::env::temp_dir())?;
    let tmp_png = tmp_dir_guard.0.join("decoded.png");

    if !transcode_to_temp_png(path, &tmp_png) {
        return Err(StorageError::InvalidFormat(format!(
            "cannot decode image format '.{ext}' on this system"
        )));
    }
    let tmp_file = File::open(&tmp_png)?;
    let mut decoded = decode_png_reader_with_icc(BufReader::new(tmp_file), max_dim, max_pixels)?;
    if let Some(icc) = extracted_icc {
        decoded.gamut = ParsedIccProfile::parse(&icc)
            .and_then(|p| p.classify_gamut())
            .unwrap_or(decoded.gamut);
        decoded.icc_profile = Some(icc);
    }
    Ok(decoded)
}

fn configure_silent_command(cmd: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn transcode_to_temp_png(src: &Path, dst_png: &Path) -> bool {
    if cfg!(target_os = "macos")
        && Command::new("/usr/bin/sips")
            .args(["-s", "format", "png"])
            .arg(src)
            .arg("--out")
            .arg(dst_png)
            .output()
            .is_ok_and(|out| out.status.success())
    {
        return true;
    }

    let mut magick_cmd = Command::new("magick");
    configure_silent_command(&mut magick_cmd)
        .arg(src)
        .arg(dst_png);
    if magick_cmd.output().is_ok_and(|out| out.status.success()) {
        return true;
    }

    #[cfg(target_os = "windows")]
    {
        let ps = "$ErrorActionPreference = 'Stop'; \
                  Add-Type -AssemblyName System.Drawing; \
                  $bmp = [System.Drawing.Bitmap]::FromFile($env:SAIER_IMG_SRC); \
                  try { $bmp.Save($env:SAIER_IMG_DST, [System.Drawing.Imaging.ImageFormat]::Png) } \
                  finally { $bmp.Dispose() }";
        let mut ps_cmd = Command::new("powershell");
        configure_silent_command(&mut ps_cmd)
            .env("SAIER_IMG_SRC", src)
            .env("SAIER_IMG_DST", dst_png)
            .args(["-NoProfile", "-Command", ps]);
        if ps_cmd.output().is_ok_and(|out| out.status.success()) {
            return true;
        }
    }

    let mut ffmpeg_cmd = Command::new("ffmpeg");
    configure_silent_command(&mut ffmpeg_cmd)
        .args(["-y", "-loglevel", "error", "-i"])
        .arg(src)
        .arg(dst_png);
    ffmpeg_cmd.output().is_ok_and(|out| out.status.success())
}

fn decode_png_reader_with_icc<R: std::io::BufRead + std::io::Seek>(
    reader: R,
    max_dim: Option<u32>,
    max_pixels: Option<u64>,
) -> Result<DecodedImage, StorageError> {
    let mut decoder = if let Some(mp) = max_pixels {
        let limit_bytes = usize::try_from(mp.saturating_mul(8).saturating_add(4 * 1024 * 1024))
            .unwrap_or(usize::MAX);
        png::Decoder::new_with_limits(reader, png::Limits { bytes: limit_bytes })
    } else {
        png::Decoder::new(reader)
    };
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| StorageError::InvalidFormat(e.to_string()))?;
    let info = reader.info().clone();
    validate_image_dimensions(info.width, info.height, max_dim, max_pixels, "PNG")?;
    let out_bytes = reader
        .output_buffer_size()
        .ok_or_else(|| StorageError::InvalidFormat("PNG output buffer size overflow".to_owned()))?;
    if let Some(mp) = max_pixels {
        if (out_bytes as u64) > mp.saturating_mul(8) {
            return Err(StorageError::InvalidFormat(format!(
                "PNG decoded buffer ({out_bytes} bytes) exceeds budget"
            )));
        }
    }

    let icc_profile = info.icc_profile.as_deref().map(ToOwned::to_owned);
    let gamut = icc_profile
        .as_deref()
        .and_then(ParsedIccProfile::parse)
        .and_then(|p| p.classify_gamut())
        .unwrap_or_else(|| {
            info.chromaticities()
                .or(info.source_chromaticities)
                .map_or(ColorGamut::Srgb, |chrm| {
                    saier_scene::classify_chromaticities(
                        [
                            f64::from(chrm.red.0.into_value()),
                            f64::from(chrm.red.1.into_value()),
                        ],
                        [
                            f64::from(chrm.green.0.into_value()),
                            f64::from(chrm.green.1.into_value()),
                        ],
                        [
                            f64::from(chrm.blue.0.into_value()),
                            f64::from(chrm.blue.1.into_value()),
                        ],
                    )
                })
        });
    let mut raw = vec![0u8; out_bytes];
    let frame = reader
        .next_frame(&mut raw)
        .map_err(|e| StorageError::InvalidFormat(e.to_string()))?;
    let w = frame.width;
    let h = frame.height;
    let count = (w as usize)
        .checked_mul(h as usize)
        .ok_or_else(|| StorageError::InvalidFormat("PNG dimensions overflow".to_owned()))?;
    let frame_len = frame.buffer_size();
    if matches!(frame.color_type, png::ColorType::Rgba) {
        let need = count
            .checked_mul(4)
            .ok_or_else(|| StorageError::InvalidFormat("PNG buffer overflow".to_owned()))?;
        if frame_len < need {
            return Err(StorageError::InvalidFormat(
                "truncated decoded RGBA PNG frame".to_owned(),
            ));
        }
        raw.truncate(need);
        return Ok(DecodedImage {
            width: w,
            height: h,
            rgba8: raw,
            icc_profile,
            gamut,
        });
    }
    let data = &raw[..frame_len];
    let mut rgba = Vec::with_capacity(count.saturating_mul(4));
    match frame.color_type {
        png::ColorType::Rgb => {
            let need = count.saturating_mul(3);
            if data.len() < need {
                return Err(StorageError::InvalidFormat(
                    "truncated decoded RGB PNG frame".to_owned(),
                ));
            }
            for px in data[..need].as_chunks::<3>().0 {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            let need = count.saturating_mul(2);
            if data.len() < need {
                return Err(StorageError::InvalidFormat(
                    "truncated decoded GrayscaleAlpha PNG frame".to_owned(),
                ));
            }
            for px in data[..need].as_chunks::<2>().0 {
                rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
        }
        png::ColorType::Grayscale => {
            if data.len() < count {
                return Err(StorageError::InvalidFormat(
                    "truncated decoded Grayscale PNG frame".to_owned(),
                ));
            }
            for &g in &data[..count] {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        _ => {
            return Err(StorageError::InvalidFormat(
                "unsupported decoded PNG color type".to_owned(),
            ));
        }
    }
    Ok(DecodedImage {
        width: w,
        height: h,
        rgba8: rgba,
        icc_profile,
        gamut,
    })
}

/// Encodes straight RGBA8 pixels to PNG, optionally stripping the alpha channel to RGB when
/// `strip_opaque_alpha` is `true` and every pixel is opaque, and selecting fast or archival
/// DEFLATE compression.
pub fn encode_rgba8_to_png(
    rgba: &[u8],
    width: u32,
    height: u32,
    strip_opaque_alpha: bool,
    high_compression: bool,
) -> Result<Vec<u8>, StorageError> {
    encode_rgba8_to_png_with_dpi(
        rgba,
        width,
        height,
        strip_opaque_alpha,
        high_compression,
        300.0,
    )
}

/// Encodes straight RGBA8 pixels to PNG with a `pHYs` chunk matching `dpi`.
pub fn encode_rgba8_to_png_with_dpi(
    rgba: &[u8],
    width: u32,
    height: u32,
    strip_opaque_alpha: bool,
    high_compression: bool,
    dpi: f32,
) -> Result<Vec<u8>, StorageError> {
    encode_rgba8_to_png_with_profile(
        rgba,
        width,
        height,
        strip_opaque_alpha,
        high_compression,
        dpi,
        ColorGamut::Srgb,
        None,
    )
}

/// Encodes straight RGBA8 pixels to PNG with `pHYs` chunk (`dpi`) and embedded `iCCP` ICC profile.
#[allow(clippy::too_many_arguments)]
pub fn encode_rgba8_to_png_with_profile(
    rgba: &[u8],
    width: u32,
    height: u32,
    strip_opaque_alpha: bool,
    high_compression: bool,
    dpi: f32,
    gamut: ColorGamut,
    custom_icc: Option<&[u8]>,
) -> Result<Vec<u8>, StorageError> {
    if width == 0 || height == 0 {
        return Err(StorageError::InvalidFormat(
            "png dimensions must be non-zero".to_owned(),
        ));
    }
    let pixel_count = (width as usize).saturating_mul(height as usize);
    let expected_len = pixel_count.saturating_mul(4);
    if rgba.len() != expected_len {
        return Err(StorageError::InvalidFormat(format!(
            "png pixel buffer length mismatch: expected {expected_len}, got {}",
            rgba.len()
        )));
    }
    let use_rgb = strip_opaque_alpha && rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255);
    let ppm = if dpi.is_finite() {
        (dpi.clamp(1.0, 2400.0) / 0.0254).round() as u32
    } else {
        11811
    };
    let icc_vec = match custom_icc {
        Some(c) if !c.is_empty() => c.to_vec(),
        _ => build_icc_profile_bytes(gamut),
    };
    let mut out = Vec::new();
    {
        let mut info = png::Info::with_size(width, height);
        info.color_type = if use_rgb {
            png::ColorType::Rgb
        } else {
            png::ColorType::Rgba
        };
        info.bit_depth = png::BitDepth::Eight;
        info.pixel_dims = Some(png::PixelDimensions {
            xppu: ppm,
            yppu: ppm,
            unit: png::Unit::Meter,
        });
        info.icc_profile = Some(Cow::Owned(icc_vec));
        let mut encoder = png::Encoder::with_info(&mut out, info)
            .map_err(|e| StorageError::InvalidFormat(e.to_string()))?;
        if high_compression {
            encoder.set_compression(png::Compression::High);
            encoder.set_filter(png::Filter::Adaptive);
        } else {
            encoder.set_compression(png::Compression::Fast);
        }
        if use_rgb {
            let mut rgb = Vec::with_capacity(pixel_count * 3);
            for px in rgba.as_chunks::<4>().0 {
                rgb.extend_from_slice(&[px[0], px[1], px[2]]);
            }
            let mut writer = encoder
                .write_header()
                .map_err(|e| StorageError::InvalidFormat(e.to_string()))?;
            writer
                .write_image_data(&rgb)
                .map_err(|e| StorageError::InvalidFormat(e.to_string()))?;
        } else {
            let mut writer = encoder
                .write_header()
                .map_err(|e| StorageError::InvalidFormat(e.to_string()))?;
            writer
                .write_image_data(rgba)
                .map_err(|e| StorageError::InvalidFormat(e.to_string()))?;
        }
    }
    Ok(out)
}

/// Encodes straight RGBA8 pixels to a compact PNG, dropping the alpha channel to RGB when opaque.
pub fn encode_rgba8_to_compact_png(
    rgba: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, StorageError> {
    encode_rgba8_to_png(rgba, width, height, true, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_dimensions_across_all_supported_image_headers() {
        let dir = create_private_decode_dir(&std::env::temp_dir()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&dir.0).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }

        // 1. BMP v12 + v40 (including negative top-down height)
        let mut bmp12 = vec![0u8; 26];
        bmp12[..2].copy_from_slice(b"BM");
        bmp12[14..18].copy_from_slice(&12u32.to_le_bytes());
        bmp12[18..20].copy_from_slice(&640u16.to_le_bytes());
        bmp12[20..22].copy_from_slice(&480u16.to_le_bytes());
        let p_bmp12 = dir.0.join("v12.bmp");
        std::fs::write(&p_bmp12, &bmp12).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_bmp12).unwrap(),
            Some((640, 480))
        );

        let mut bmp40 = vec![0u8; 54];
        bmp40[..2].copy_from_slice(b"BM");
        bmp40[14..18].copy_from_slice(&40u32.to_le_bytes());
        bmp40[18..22].copy_from_slice(&1920i32.to_le_bytes());
        bmp40[22..26].copy_from_slice(&(-1080i32).to_le_bytes());
        let p_bmp40 = dir.0.join("v40.bmp");
        std::fs::write(&p_bmp40, &bmp40).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_bmp40).unwrap(),
            Some((1920, 1080))
        );

        // 2. GIF89a
        let mut gif = b"GIF89a\0\0\0\0".to_vec();
        gif[6..8].copy_from_slice(&320u16.to_le_bytes());
        gif[8..10].copy_from_slice(&240u16.to_le_bytes());
        let p_gif = dir.0.join("a.gif");
        std::fs::write(&p_gif, &gif).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_gif).unwrap(),
            Some((320, 240))
        );

        // 3. WebP VP8X, VP8L, VP8
        let mut webpx = vec![0u8; 30];
        webpx[0..4].copy_from_slice(b"RIFF");
        webpx[8..12].copy_from_slice(b"WEBP");
        webpx[12..16].copy_from_slice(b"VP8X");
        let w_m1 = (4099u32 - 1).to_le_bytes();
        let h_m1 = (2047u32 - 1).to_le_bytes();
        webpx[24..27].copy_from_slice(&w_m1[..3]);
        webpx[27..30].copy_from_slice(&h_m1[..3]);
        let p_webpx = dir.0.join("x.webp");
        std::fs::write(&p_webpx, &webpx).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_webpx).unwrap(),
            Some((4099, 2047))
        );

        let mut webpl = vec![0u8; 30];
        webpl[0..4].copy_from_slice(b"RIFF");
        webpl[8..12].copy_from_slice(b"WEBP");
        webpl[12..16].copy_from_slice(b"VP8L");
        webpl[20] = 0x2F;
        let bits = (700u32 - 1) | ((500u32 - 1) << 14);
        webpl[21..25].copy_from_slice(&bits.to_le_bytes());
        let p_webpl = dir.0.join("l.webp");
        std::fs::write(&p_webpl, &webpl).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_webpl).unwrap(),
            Some((700, 500))
        );

        let mut webp_lossy = vec![0u8; 30];
        webp_lossy[0..4].copy_from_slice(b"RIFF");
        webp_lossy[8..12].copy_from_slice(b"WEBP");
        webp_lossy[12..16].copy_from_slice(b"VP8 ");
        webp_lossy[23..26].copy_from_slice(&[0x9D, 0x01, 0x2A]);
        webp_lossy[26..28].copy_from_slice(&512u16.to_le_bytes());
        webp_lossy[28..30].copy_from_slice(&384u16.to_le_bytes());
        let p_webp8 = dir.0.join("8.webp");
        std::fs::write(&p_webp8, &webp_lossy).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_webp8).unwrap(),
            Some((512, 384))
        );

        // 4. JPEG SOF0
        let jpeg = vec![
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x04,
            0xB0, 0x06, 0x40, 0x03, 0x01, 0x11, 0x00, 0xFF, 0xD9,
        ];
        let p_jpg = dir.0.join("a.jpg");
        std::fs::write(&p_jpg, &jpeg).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_jpg).unwrap(),
            Some((1600, 1200))
        );

        // 5. TIFF LE + BE
        let mut tiff_le = vec![b'I', b'I', 0x2A, 0x00, 8, 0, 0, 0];
        tiff_le.extend_from_slice(&2u16.to_le_bytes());
        tiff_le.extend_from_slice(&256u16.to_le_bytes());
        tiff_le.extend_from_slice(&3u16.to_le_bytes());
        tiff_le.extend_from_slice(&1u32.to_le_bytes());
        tiff_le.extend_from_slice(&1024u16.to_le_bytes());
        tiff_le.extend_from_slice(&[0, 0]);
        tiff_le.extend_from_slice(&257u16.to_le_bytes());
        tiff_le.extend_from_slice(&4u16.to_le_bytes());
        tiff_le.extend_from_slice(&1u32.to_le_bytes());
        tiff_le.extend_from_slice(&768u32.to_le_bytes());
        let p_tiff = dir.0.join("a.tif");
        std::fs::write(&p_tiff, &tiff_le).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_tiff).unwrap(),
            Some((1024, 768))
        );

        let mut tiff_be = vec![b'M', b'M', 0x00, 0x2A, 0, 0, 0, 8];
        tiff_be.extend_from_slice(&2u16.to_be_bytes());
        tiff_be.extend_from_slice(&256u16.to_be_bytes());
        tiff_be.extend_from_slice(&4u16.to_be_bytes());
        tiff_be.extend_from_slice(&1u32.to_be_bytes());
        tiff_be.extend_from_slice(&2048u32.to_be_bytes());
        tiff_be.extend_from_slice(&257u16.to_be_bytes());
        tiff_be.extend_from_slice(&3u16.to_be_bytes());
        tiff_be.extend_from_slice(&1u32.to_be_bytes());
        tiff_be.extend_from_slice(&1536u16.to_be_bytes());
        tiff_be.extend_from_slice(&[0, 0]);
        let p_tiff_be = dir.0.join("b.tif");
        std::fs::write(&p_tiff_be, &tiff_be).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_tiff_be).unwrap(),
            Some((2048, 1536))
        );

        // 6. ISOBMFF (ftyp -> meta -> iprp -> ipco -> ispe)
        let make_box = |ty: &[u8; 4], payload: &[u8]| -> Vec<u8> {
            let mut out = Vec::with_capacity(8 + payload.len());
            out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
            out.extend_from_slice(ty);
            out.extend_from_slice(payload);
            out
        };
        let mut ispe_payload = vec![0u8; 12];
        ispe_payload[4..8].copy_from_slice(&6000u32.to_be_bytes());
        ispe_payload[8..12].copy_from_slice(&4000u32.to_be_bytes());
        let ispe = make_box(b"ispe", &ispe_payload);
        let ipco = make_box(b"ipco", &ispe);
        let iprp = make_box(b"iprp", &ipco);
        let mut meta_payload = vec![0u8; 4];
        meta_payload.extend_from_slice(&iprp);
        let meta = make_box(b"meta", &meta_payload);
        let mut heic = make_box(b"ftyp", b"heic\0\0\0\0heic");
        heic.extend_from_slice(&meta);
        let p_heic = dir.0.join("a.heic");
        std::fs::write(&p_heic, &heic).unwrap();
        assert_eq!(
            probe_image_file_dimensions(&p_heic).unwrap(),
            Some((6000, 4000))
        );
    }
}
