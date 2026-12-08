use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::types::{TileId, TILE_SIZE};

const INV_U16_MAX: f32 = 1.0 / 65535.0;

static LINEAR_TO_SRGB_LUT: OnceLock<Box<[u8; 65536]>> = OnceLock::new();
static SRGB_TO_LINEAR_LUT: OnceLock<[f32; 256]> = OnceLock::new();

#[inline]
fn init_linear_to_srgb_lut() -> &'static [u8; 65536] {
    LINEAR_TO_SRGB_LUT.get_or_init(|| {
        let mut lut = vec![0u8; 65536].into_boxed_slice();
        for (i, dst) in lut.iter_mut().enumerate() {
            let x = (i as f32) * INV_U16_MAX;
            let srgb = if x <= 0.003_130_8 {
                x * 12.92
            } else {
                1.055 * x.powf(1.0 / 2.4) - 0.055
            };
            *dst = (srgb.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        lut.try_into().expect("LUT length matches 65536")
    })
}

#[inline]
fn init_srgb_to_linear_lut() -> &'static [f32; 256] {
    SRGB_TO_LINEAR_LUT.get_or_init(|| {
        let mut lut = [0.0_f32; 256];
        for (i, dst) in lut.iter_mut().enumerate() {
            let x = (i as f32) / 255.0;
            *dst = if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            };
        }
        lut
    })
}

/// Residency state of a tile across memory tiers.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TileResidency {
    CpuResident,
    CompressedLz4,
    GpuResident,
    Evicted,
}

/// Converts normalized linear `[0.0, 1.0]` float to 16-bit unsigned integer.
#[inline]
#[must_use]
pub fn f32_to_u16(value: f32) -> u16 {
    if value <= 0.0 {
        0
    } else if value >= 1.0 {
        65535
    } else {
        (value * 65535.0 + 0.5) as u16
    }
}

/// Converts 16-bit unsigned integer back to normalized linear `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn u16_to_f32(value: u16) -> f32 {
    f32::from(value) * INV_U16_MAX
}

/// Encodes a linear component in `[0.0, 1.0]` as an sRGB byte via an exact 16-bit LUT.
#[inline]
#[must_use]
pub fn linear_to_srgb_u8(linear: f32) -> u8 {
    if linear <= 0.0 {
        return 0;
    }
    if linear >= 1.0 {
        return 255;
    }
    let idx = (linear * 65535.0 + 0.5) as usize;
    init_linear_to_srgb_lut()[idx.min(65535)]
}

/// Decodes an sRGB byte to a normalized linear component in `[0.0, 1.0]` via LUT.
#[inline]
#[must_use]
pub fn srgb_u8_to_linear(srgb: u8) -> f32 {
    init_srgb_to_linear_lut()[usize::from(srgb)]
}

/// Converts a normalized sRGB channel value in `[0.0, 1.0]` to linear light `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn srgb_to_linear_f32(srgb: f32) -> f32 {
    let c = srgb.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts a normalized linear light channel value in `[0.0, 1.0]` to sRGB `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn linear_to_srgb_f32(linear: f32) -> f32 {
    let c = linear.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Premultiplied linear 16-bit RGBA pixel buffer for a single `256x256` tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileBuffer {
    pixels: Vec<[u16; 4]>,
}

impl TileBuffer {
    const PIXEL_COUNT: usize = (TILE_SIZE as usize) * (TILE_SIZE as usize);

    /// Allocates a fully transparent tile buffer.
    #[must_use]
    pub fn new_empty() -> Self {
        Self {
            pixels: vec![[0, 0, 0, 0]; Self::PIXEL_COUNT],
        }
    }

    /// Wraps a raw `256x256` premultiplied linear RGBA16 pixel slice if its length matches [`TILE_SIZE`]^2.
    #[must_use]
    pub fn from_raw_pixels(pixels: Vec<[u16; 4]>) -> Option<Self> {
        (pixels.len() == Self::PIXEL_COUNT).then_some(Self { pixels })
    }

    /// Exposes the underlying premultiplied linear RGBA16 pixel slice.
    #[inline]
    #[must_use]
    pub fn as_pixels(&self) -> &[[u16; 4]] {
        &self.pixels
    }

    /// Exposes the mutable underlying premultiplied linear RGBA16 pixel slice.
    #[inline]
    #[must_use]
    pub fn as_pixels_mut(&mut self) -> &mut [[u16; 4]] {
        &mut self.pixels
    }

    #[inline]
    fn index(lx: u32, ly: u32) -> usize {
        debug_assert!(lx < TILE_SIZE && ly < TILE_SIZE);
        (ly as usize) * (TILE_SIZE as usize) + (lx as usize)
    }

    /// Reads premultiplied linear RGBA16 pixel at local tile coordinates `(lx, ly)`.
    #[inline]
    #[must_use]
    pub fn get_pixel(&self, lx: u32, ly: u32) -> [u16; 4] {
        self.pixels[Self::index(lx, ly)]
    }

    /// Writes premultiplied linear RGBA16 pixel at local tile coordinates `(lx, ly)`.
    #[inline]
    pub fn set_pixel(&mut self, lx: u32, ly: u32, rgba: [u16; 4]) {
        let idx = Self::index(lx, ly);
        self.pixels[idx] = rgba;
    }

    /// Porter-Duff `over` (or `atop` when `lock_alpha` is `true`) in premultiplied linear space.
    ///
    /// `straight_rgba` uses linear RGB channels and alpha in `[0.0, 1.0]`.
    #[inline]
    pub fn blend_pixel_over(
        &mut self,
        lx: u32,
        ly: u32,
        straight_rgba: [f32; 4],
        lock_alpha: bool,
    ) {
        let src_a = straight_rgba[3].clamp(0.0, 1.0);
        if src_a <= 0.0 {
            return;
        }
        let src_r = straight_rgba[0].clamp(0.0, 1.0) * src_a;
        let src_g = straight_rgba[1].clamp(0.0, 1.0) * src_a;
        let src_b = straight_rgba[2].clamp(0.0, 1.0) * src_a;

        let idx = Self::index(lx, ly);
        let dst = self.pixels[idx];
        let dst_r = u16_to_f32(dst[0]);
        let dst_g = u16_to_f32(dst[1]);
        let dst_b = u16_to_f32(dst[2]);
        let dst_a = u16_to_f32(dst[3]);

        let inv_src_a = 1.0 - src_a;

        if lock_alpha {
            if dst_a <= 0.0 {
                return;
            }
            let out_r = src_r * dst_a + dst_r * inv_src_a;
            let out_g = src_g * dst_a + dst_g * inv_src_a;
            let out_b = src_b * dst_a + dst_b * inv_src_a;
            self.pixels[idx] = [
                f32_to_u16(out_r),
                f32_to_u16(out_g),
                f32_to_u16(out_b),
                dst[3],
            ];
        } else {
            let out_r = src_r + dst_r * inv_src_a;
            let out_g = src_g + dst_g * inv_src_a;
            let out_b = src_b + dst_b * inv_src_a;
            let out_a = src_a + dst_a * inv_src_a;
            self.pixels[idx] = [
                f32_to_u16(out_r),
                f32_to_u16(out_g),
                f32_to_u16(out_b),
                f32_to_u16(out_a),
            ];
        }
    }

    /// Erases pixel alpha proportionally in premultiplied linear space.
    #[inline]
    pub fn erase_pixel(&mut self, lx: u32, ly: u32, erase_alpha: f32) {
        let keep = 1.0 - erase_alpha.clamp(0.0, 1.0);
        let idx = Self::index(lx, ly);
        let p = self.pixels[idx];
        if (p[0] | p[1] | p[2] | p[3]) == 0 {
            return;
        }
        self.pixels[idx] = [
            f32_to_u16(u16_to_f32(p[0]) * keep),
            f32_to_u16(u16_to_f32(p[1]) * keep),
            f32_to_u16(u16_to_f32(p[2]) * keep),
            f32_to_u16(u16_to_f32(p[3]) * keep),
        ];
    }

    /// Returns `true` if every pixel in the tile is zero (fully transparent).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pixels
            .iter()
            .all(|px| (px[0] | px[1] | px[2] | px[3]) == 0)
    }

    /// Deterministic 64-bit word-packed FNV-1a/SplitMix hash of the tile pixel buffer.
    #[must_use]
    pub fn content_hash(&self) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for px in &self.pixels {
            let word = u64::from(px[0])
                | (u64::from(px[1]) << 16)
                | (u64::from(px[2]) << 32)
                | (u64::from(px[3]) << 48);
            hash ^= word;
            hash = hash.wrapping_mul(0x0100_0000_01b3);
            hash ^= hash >> 33;
        }
        hash
    }
}

impl Default for TileBuffer {
    fn default() -> Self {
        Self::new_empty()
    }
}

/// Entry stored inside [`TilePool`].
#[derive(Clone, Debug)]
pub struct TileEntry {
    pub id: TileId,
    pub hash: u64,
    pub residency: TileResidency,
    pub data: Arc<TileBuffer>,
}

/// Read-only lookup abstraction over a live [`TilePool`] or detached snapshot tile map.
pub trait TileSource {
    /// Returns the immutable buffer for `id`, if present.
    fn get_tile(&self, id: TileId) -> Option<&Arc<TileBuffer>>;
}

impl TileSource for TilePool {
    fn get_tile(&self, id: TileId) -> Option<&Arc<TileBuffer>> {
        self.get(id)
    }
}

impl TileSource for HashMap<TileId, Arc<TileBuffer>> {
    fn get_tile(&self, id: TileId) -> Option<&Arc<TileBuffer>> {
        self.get(&id)
    }
}

/// Immutable copy-on-write pool of `256x256` tiles referenced by [`TileId`].
#[derive(Clone, Debug, Default)]
pub struct TilePool {
    next_id: u64,
    tiles: HashMap<TileId, TileEntry>,
}

impl TilePool {
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_id: 1,
            tiles: HashMap::new(),
        }
    }

    /// Reconstructs a [`TilePool`] from persisted tile entries.
    #[must_use]
    pub fn from_entries(next_id: u64, entries: Vec<TileEntry>) -> Self {
        let mut tiles = HashMap::with_capacity(entries.len());
        let mut max_id = 0u64;
        for entry in entries {
            max_id = max_id.max(entry.id.0);
            tiles.insert(entry.id, entry);
        }
        Self {
            next_id: next_id.max(max_id + 1),
            tiles,
        }
    }

    /// Returns the next monotonic [`TileId`] counter value.
    #[must_use]
    pub const fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Iterates over all live tile entries in the pool.
    pub fn iter(&self) -> impl Iterator<Item = (&TileId, &TileEntry)> {
        self.tiles.iter()
    }

    /// Inserts a tile buffer into the pool.
    ///
    /// Enforces the sparse invariant: completely empty tiles return `None`
    /// and are never stored.
    pub fn insert(&mut self, buffer: TileBuffer) -> Option<TileId> {
        if buffer.is_empty() {
            return None;
        }
        let id = TileId(self.next_id);
        self.next_id += 1;
        let hash = buffer.content_hash();
        self.tiles.insert(
            id,
            TileEntry {
                id,
                hash,
                residency: TileResidency::CpuResident,
                data: Arc::new(buffer),
            },
        );
        Some(id)
    }

    /// Retrieves a tile's immutable `Arc<TileBuffer>` by [`TileId`].
    #[must_use]
    pub fn get(&self, id: TileId) -> Option<&Arc<TileBuffer>> {
        self.tiles.get(&id).map(|entry| &entry.data)
    }

    /// Retrieves full entry metadata by [`TileId`].
    #[must_use]
    pub fn entry(&self, id: TileId) -> Option<&TileEntry> {
        self.tiles.get(&id)
    }

    /// Returns the number of live tiles currently held in the pool.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// Returns `true` if no tiles are stored in the pool.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Reclaims any tiles whose [`TileId`] is not present in `live_ids`.
    pub fn gc(&mut self, live_ids: &HashSet<TileId>) -> usize {
        let before = self.tiles.len();
        self.tiles.retain(|id, _| live_ids.contains(id));
        before - self.tiles.len()
    }
}
