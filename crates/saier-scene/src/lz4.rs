use std::fmt;

use crate::tile::TileBuffer;
use crate::types::TILE_SIZE;

const HASH_LOG: usize = 12;
const HASH_SIZE: usize = 1 << HASH_LOG;
const MIN_MATCH: usize = 4;
const MAX_DISTANCE: usize = 65_535;
const MF_LIMIT: usize = 12;
const LAST_LITERALS: usize = 5;
const TILE_PIXEL_COUNT: usize = (TILE_SIZE as usize) * (TILE_SIZE as usize);
const TILE_RAW_BYTES: usize = TILE_PIXEL_COUNT * 8;

/// Errors returned by [`decompress_block`] and [`decompress_tile_buffer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lz4Error {
    /// Compressed input ended before the expected block or sequence completed.
    UnexpectedEof,
    /// Match offset was zero or reached before the start of the decoded output.
    InvalidOffset,
    /// Decompressed length did not match the caller's expected buffer size.
    OutputSizeMismatch { expected: usize, actual: usize },
}

impl fmt::Display for Lz4Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => write!(f, "unexpected end of LZ4 compressed block"),
            Self::InvalidOffset => write!(f, "invalid match offset in LZ4 compressed block"),
            Self::OutputSizeMismatch { expected, actual } => write!(
                f,
                "LZ4 output size mismatch: expected {expected} bytes, got {actual}"
            ),
        }
    }
}

impl std::error::Error for Lz4Error {}

#[inline]
fn hash4(src: &[u8], pos: usize) -> usize {
    let val = u32::from_le_bytes([src[pos], src[pos + 1], src[pos + 2], src[pos + 3]]);
    ((val.wrapping_mul(2_654_435_761)) >> (32 - HASH_LOG)) as usize
}

#[inline]
fn read_u32_at(src: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes([src[pos], src[pos + 1], src[pos + 2], src[pos + 3]])
}

#[inline]
fn push_ext_len(out: &mut Vec<u8>, mut extra: usize) {
    while extra >= 255 {
        out.push(255);
        extra -= 255;
    }
    out.push(extra as u8);
}

#[inline]
fn emit_last_literals(out: &mut Vec<u8>, literals: &[u8]) {
    if literals.is_empty() {
        return;
    }
    let lit_len = literals.len();
    if lit_len >= 15 {
        out.push(0xF0);
        push_ext_len(out, lit_len - 15);
    } else {
        out.push((lit_len as u8) << 4);
    }
    out.extend_from_slice(literals);
}

/// Compresses `input` into a standard raw LZ4 block without any framing header.
#[must_use]
pub fn compress_block(input: &[u8]) -> Vec<u8> {
    if input.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(input.len() / 2 + 16);
    if input.len() < MF_LIMIT {
        emit_last_literals(&mut out, input);
        return out;
    }

    let mut hash_table = [u32::MAX; HASH_SIZE];
    let match_limit = input.len() - LAST_LITERALS;
    let mf_stop = input.len() - MF_LIMIT;

    let mut pos: usize = 0;
    let mut anchor: usize = 0;

    // Seed hash position 0 before advancing to position 1, matching reference LZ4.
    hash_table[hash4(input, 0)] = 0;
    pos += 1;

    while pos <= mf_stop {
        let mut step: usize = 1;
        let mut search_match_nb: usize = 1 << 6;
        let mut candidate: usize = 0;
        let mut found = false;

        while pos <= mf_stop {
            let h = hash4(input, pos);
            let next_pos = pos + step;
            step = search_match_nb >> 6;
            search_match_nb += 1;

            let prev = hash_table[h];
            hash_table[h] = pos as u32;

            if prev != u32::MAX {
                let prev_idx = prev as usize;
                let dist = pos - prev_idx;
                if dist > 0
                    && dist <= MAX_DISTANCE
                    && read_u32_at(input, prev_idx) == read_u32_at(input, pos)
                {
                    candidate = prev_idx;
                    found = true;
                    break;
                }
            }
            pos = next_pos;
        }

        if !found {
            break;
        }

        // Extend match backwards while both cursors stay in bounds and don't cross anchor.
        let mut match_pos = candidate;
        while pos > anchor && match_pos > 0 && input[pos - 1] == input[match_pos - 1] {
            pos -= 1;
            match_pos -= 1;
        }

        // Emit literals [anchor..pos) and match token.
        let lit_len = pos - anchor;
        let offset = (pos - match_pos) as u16;

        // Extend match forwards cleanly within match_limit.
        let mut fwd = MIN_MATCH;
        while pos + fwd < match_limit && input[pos + fwd] == input[match_pos + fwd] {
            fwd += 1;
        }
        let match_code = fwd - MIN_MATCH;

        let token_lit = lit_len.min(15) as u8;
        let token_match = match_code.min(15) as u8;
        out.push((token_lit << 4) | token_match);

        if lit_len >= 15 {
            push_ext_len(&mut out, lit_len - 15);
        }
        out.extend_from_slice(&input[anchor..pos]);
        out.extend_from_slice(&offset.to_le_bytes());
        if match_code >= 15 {
            push_ext_len(&mut out, match_code - 15);
        }

        pos += fwd;
        anchor = pos;

        if pos > mf_stop {
            break;
        }
        // Seed hash near the end of the match for chain continuity.
        if pos >= 2 {
            hash_table[hash4(input, pos - 2)] = (pos - 2) as u32;
        }
        pos += 1;
    }

    emit_last_literals(&mut out, &input[anchor..]);
    out
}

#[inline]
fn read_ext_len(input: &[u8], cursor: &mut usize, initial: usize) -> Result<usize, Lz4Error> {
    let mut len = initial;
    if initial == 15 {
        loop {
            let b = *input.get(*cursor).ok_or(Lz4Error::UnexpectedEof)?;
            *cursor += 1;
            len = len
                .checked_add(usize::from(b))
                .ok_or(Lz4Error::UnexpectedEof)?;
            if b != 255 {
                break;
            }
        }
    }
    Ok(len)
}

/// Decompresses a raw LZ4 block compressed by [`compress_block`] into `expected_len` bytes.
pub fn decompress_block(input: &[u8], expected_len: usize) -> Result<Vec<u8>, Lz4Error> {
    if expected_len == 0 && input.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(expected_len);
    let mut cursor = 0usize;

    while cursor < input.len() {
        let token = input[cursor];
        cursor += 1;

        let lit_len = read_ext_len(input, &mut cursor, usize::from(token >> 4))?;
        let lit_end = cursor.checked_add(lit_len).ok_or(Lz4Error::UnexpectedEof)?;
        if lit_end > input.len() {
            return Err(Lz4Error::UnexpectedEof);
        }
        if out.len().saturating_add(lit_len) > expected_len {
            return Err(Lz4Error::OutputSizeMismatch {
                expected: expected_len,
                actual: out.len().saturating_add(lit_len),
            });
        }
        out.extend_from_slice(&input[cursor..lit_end]);
        cursor = lit_end;

        // The last sequence ends cleanly right after literals without offset/match bytes.
        if cursor == input.len() {
            break;
        }

        if cursor + 2 > input.len() {
            return Err(Lz4Error::UnexpectedEof);
        }
        let offset = usize::from(u16::from_le_bytes([input[cursor], input[cursor + 1]]));
        cursor += 2;
        if offset == 0 || offset > out.len() {
            return Err(Lz4Error::InvalidOffset);
        }

        let match_len = MIN_MATCH + read_ext_len(input, &mut cursor, usize::from(token & 0x0F))?;
        if out.len().saturating_add(match_len) > expected_len {
            return Err(Lz4Error::OutputSizeMismatch {
                expected: expected_len,
                actual: out.len().saturating_add(match_len),
            });
        }

        let match_start = out.len() - offset;
        if offset >= match_len {
            out.extend_from_within(match_start..match_start + match_len);
        } else {
            for i in 0..match_len {
                let b = out[match_start + i];
                out.push(b);
            }
        }
    }

    if out.len() != expected_len {
        return Err(Lz4Error::OutputSizeMismatch {
            expected: expected_len,
            actual: out.len(),
        });
    }
    Ok(out)
}

/// Losslessly compresses a `256x256` [`TileBuffer`] via channel byte-plane transpose + raw LZ4.
#[must_use]
pub fn compress_tile_buffer(tile: &TileBuffer) -> Vec<u8> {
    let pixels = tile.as_pixels();
    let mut planes = vec![0u8; TILE_RAW_BYTES];
    for (idx, px) in pixels.iter().enumerate() {
        let [r_lo, r_hi] = px[0].to_le_bytes();
        let [g_lo, g_hi] = px[1].to_le_bytes();
        let [b_lo, b_hi] = px[2].to_le_bytes();
        let [a_lo, a_hi] = px[3].to_le_bytes();
        planes[idx] = r_lo;
        planes[TILE_PIXEL_COUNT + idx] = r_hi;
        planes[TILE_PIXEL_COUNT * 2 + idx] = g_lo;
        planes[TILE_PIXEL_COUNT * 3 + idx] = g_hi;
        planes[TILE_PIXEL_COUNT * 4 + idx] = b_lo;
        planes[TILE_PIXEL_COUNT * 5 + idx] = b_hi;
        planes[TILE_PIXEL_COUNT * 6 + idx] = a_lo;
        planes[TILE_PIXEL_COUNT * 7 + idx] = a_hi;
    }
    compress_block(&planes)
}

/// Decompresses a compressed byte slice back into an exact [`TileBuffer`].
pub fn decompress_tile_buffer(compressed: &[u8]) -> Result<TileBuffer, Lz4Error> {
    let planes = decompress_block(compressed, TILE_RAW_BYTES)?;
    let mut pixels = Vec::with_capacity(TILE_PIXEL_COUNT);
    for idx in 0..TILE_PIXEL_COUNT {
        let r = u16::from_le_bytes([planes[idx], planes[TILE_PIXEL_COUNT + idx]]);
        let g = u16::from_le_bytes([
            planes[TILE_PIXEL_COUNT * 2 + idx],
            planes[TILE_PIXEL_COUNT * 3 + idx],
        ]);
        let b = u16::from_le_bytes([
            planes[TILE_PIXEL_COUNT * 4 + idx],
            planes[TILE_PIXEL_COUNT * 5 + idx],
        ]);
        let a = u16::from_le_bytes([
            planes[TILE_PIXEL_COUNT * 6 + idx],
            planes[TILE_PIXEL_COUNT * 7 + idx],
        ]);
        pixels.push([r, g, b, a]);
    }
    TileBuffer::from_raw_pixels(pixels).ok_or(Lz4Error::OutputSizeMismatch {
        expected: TILE_RAW_BYTES,
        actual: planes.len(),
    })
}
