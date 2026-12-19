use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use crate::lz4::{compress_tile_buffer, decompress_tile_buffer};
use crate::types::{RectU32, TileCoord, TileId, TILE_SIZE};

/// Media tile channel index for impasto pile height (`0..=1`).
pub const MEDIA_CH_HEIGHT: usize = 0;
/// Media tile channel index for watercolor paper moisture / wetness (`0..=1`).
pub const MEDIA_CH_WETNESS: usize = 1;
/// Media tile channel index for impasto specular glossiness (`0..=1`).
pub const MEDIA_CH_GLOSS: usize = 2;
/// Media tile channel index for sparse presence (`max(height, wetness)`).
pub const MEDIA_CH_PRESENCE: usize = 3;

const INV_U16_MAX: f32 = 1.0 / 65535.0;

const SRGB_FLOAT_LUT_N: usize = 8192;

static LINEAR_TO_SRGB_LUT: OnceLock<Box<[u8; 65536]>> = OnceLock::new();
static SRGB_TO_LINEAR_LUT: OnceLock<[f32; 256]> = OnceLock::new();
static SRGB_TO_LINEAR_F32_LUT: OnceLock<Box<[f32; SRGB_FLOAT_LUT_N + 1]>> = OnceLock::new();
static LINEAR_TO_SRGB_F32_LUT: OnceLock<Box<[f32; SRGB_FLOAT_LUT_N + 1]>> = OnceLock::new();

#[inline]
fn init_srgb_to_linear_f32_lut() -> &'static [f32; SRGB_FLOAT_LUT_N + 1] {
    SRGB_TO_LINEAR_F32_LUT.get_or_init(|| {
        let mut lut = vec![0.0_f32; SRGB_FLOAT_LUT_N + 1].into_boxed_slice();
        for (i, dst) in lut.iter_mut().enumerate() {
            let x = (i as f32) / (SRGB_FLOAT_LUT_N as f32);
            *dst = ((x + 0.055) / 1.055).powf(2.4);
        }
        lut[SRGB_FLOAT_LUT_N] = 1.0;
        lut.try_into().expect("LUT length matches 8193")
    })
}

#[inline]
fn init_linear_to_srgb_f32_lut() -> &'static [f32; SRGB_FLOAT_LUT_N + 1] {
    LINEAR_TO_SRGB_F32_LUT.get_or_init(|| {
        let mut lut = vec![0.0_f32; SRGB_FLOAT_LUT_N + 1].into_boxed_slice();
        for (i, dst) in lut.iter_mut().enumerate() {
            let u = (i as f32) / (SRGB_FLOAT_LUT_N as f32);
            let x = u * u;
            *dst = 1.055 * x.powf(1.0 / 2.4) - 0.055;
        }
        lut[SRGB_FLOAT_LUT_N] = 1.0;
        lut.try_into().expect("LUT length matches 8193")
    })
}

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
    // Rust's float-to-integer cast saturates at both ends and maps NaN to zero.
    (value * 65535.0 + 0.5) as u16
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
    linear_to_srgb_encoder()(linear)
}

/// Resolve the shared LUT once per batch, outside the compositor's pixel loop.
#[inline]
pub(crate) fn linear_to_srgb_encoder() -> impl Fn(f32) -> u8 {
    let lut = init_linear_to_srgb_lut();
    move |linear| lut[usize::from(f32_to_u16(linear))]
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
        return c / 12.92;
    }
    if c >= 1.0 {
        return 1.0;
    }
    let lut = init_srgb_to_linear_f32_lut();
    let idx_f = c * (SRGB_FLOAT_LUT_N as f32);
    let i = (idx_f as usize).min(SRGB_FLOAT_LUT_N - 1);
    let t = idx_f - (i as f32);
    lut[i] + (lut[i + 1] - lut[i]) * t
}

/// Converts a normalized linear light channel value in `[0.0, 1.0]` to sRGB `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn linear_to_srgb_f32(linear: f32) -> f32 {
    let c = linear.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        return c * 12.92;
    }
    if c >= 1.0 {
        return 1.0;
    }
    let lut = init_linear_to_srgb_f32_lut();
    let idx_f = c.sqrt() * (SRGB_FLOAT_LUT_N as f32);
    let i = (idx_f as usize).min(SRGB_FLOAT_LUT_N - 1);
    let t = idx_f - (i as f32);
    lut[i] + (lut[i + 1] - lut[i]) * t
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
        Self::content_hashes([self])[0]
    }

    // Independent accumulators let the CPU overlap the multiply/shift chains
    // across tiles without changing the persisted hash or spawning worker threads.
    #[inline]
    fn content_hashes<const N: usize>(tiles: [&Self; N]) -> [u64; N] {
        let pixels = tiles.map(|t| t.pixels.as_slice());
        let mut hashes = [0xcbf2_9ce4_8422_2325_u64; N];
        for i in 0..Self::PIXEL_COUNT {
            for (hash, tile) in hashes.iter_mut().zip(&pixels) {
                let px = tile[i];
                let word = u64::from(px[0])
                    | (u64::from(px[1]) << 16)
                    | (u64::from(px[2]) << 32)
                    | (u64::from(px[3]) << 48);
                *hash = (*hash ^ word).wrapping_mul(0x0100_0000_01b3);
                *hash ^= *hash >> 33;
            }
        }
        hashes
    }
}

impl Default for TileBuffer {
    fn default() -> Self {
        Self::new_empty()
    }
}

/// Uncompressed CPU memory size of a single `256x256` RGBA16 [`TileBuffer`] in bytes (`512 KiB`).
pub const TILE_CPU_BYTES: usize = (TILE_SIZE as usize) * (TILE_SIZE as usize) * 8;

const DEFAULT_MAX_CPU_RESIDENT_BYTES: usize = 512 * 1024 * 1024;
const DEFAULT_MAX_COMPRESSED_BYTES: usize = 256 * 1024 * 1024;

static SPILL_DIR_SEQ: AtomicU64 = AtomicU64::new(1);
static SPILL_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Memory and disk spill budget configuration for [`TilePool`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TilePoolBudget {
    /// Maximum aggregate bytes kept uncompressed as [`TileResidency::CpuResident`].
    pub max_cpu_resident_bytes: usize,
    /// Maximum aggregate bytes kept in RAM as [`TileResidency::CompressedLz4`].
    pub max_compressed_bytes: usize,
    /// When `true`, compressed cold tiles beyond `max_compressed_bytes` spill to temp disk storage.
    pub enable_disk_spill: bool,
}

impl Default for TilePoolBudget {
    fn default() -> Self {
        Self {
            max_cpu_resident_bytes: DEFAULT_MAX_CPU_RESIDENT_BYTES,
            max_compressed_bytes: DEFAULT_MAX_COMPRESSED_BYTES,
            enable_disk_spill: true,
        }
    }
}

/// Live telemetry snapshot across [`TilePool`] memory and disk tiers.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TilePoolStats {
    pub total_tiles: usize,
    pub cpu_resident_tiles: usize,
    pub compressed_lz4_tiles: usize,
    pub evicted_tiles: usize,
    pub cpu_resident_bytes: usize,
    pub compressed_bytes: usize,
    pub evicted_disk_bytes: usize,
    pub compress_count: u64,
    pub spill_count: u64,
    pub page_in_from_lz4_count: u64,
    pub page_in_from_disk_count: u64,
}

/// Summary returned by [`TilePool::enforce_budget`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TileEvictionReport {
    pub compressed_tiles: usize,
    pub evicted_tiles: usize,
    pub freed_cpu_bytes: usize,
    pub freed_compressed_bytes: usize,
}

/// Entry stored inside [`TilePool`].
#[derive(Clone, Debug)]
pub struct TileEntry {
    pub id: TileId,
    pub hash: u64,
    pub residency: TileResidency,
    pub data: Arc<TileBuffer>,
}

#[derive(Debug)]
struct SpillDirGuard {
    path: Mutex<Option<PathBuf>>,
    custom_dir: Option<PathBuf>,
    auto_created: bool,
}

impl SpillDirGuard {
    fn new_auto() -> Self {
        Self {
            path: Mutex::new(None),
            custom_dir: None,
            auto_created: true,
        }
    }

    fn new_custom(dir: PathBuf) -> Self {
        Self {
            path: Mutex::new(None),
            custom_dir: Some(dir),
            auto_created: false,
        }
    }

    fn ensure_dir(&self) -> std::io::Result<PathBuf> {
        let mut guard = self
            .path
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(existing) = guard.as_ref() {
            return Ok(existing.clone());
        }
        let dir = if let Some(custom) = &self.custom_dir {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(custom)?;
            custom.clone()
        } else {
            let root = std::env::temp_dir();
            let mut created = None;
            for _ in 0..32 {
                let seq = SPILL_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
                let candidate = root.join(format!("saier-tile-spill-{}-{seq}", std::process::id()));
                let mut builder = std::fs::DirBuilder::new();
                builder.recursive(false);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(&candidate) {
                    Ok(()) => {
                        created = Some(candidate);
                        break;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(e),
                }
            }
            created.ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "failed to allocate unique private spill directory",
                )
            })?
        };
        *guard = Some(dir.clone());
        Ok(dir)
    }
}

impl Drop for SpillDirGuard {
    fn drop(&mut self) {
        if self.auto_created {
            let guard = self
                .path
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(dir) = guard.as_ref() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

#[derive(Debug)]
struct SpillFileGuard {
    path: PathBuf,
    _dir: Arc<SpillDirGuard>,
}

impl Drop for SpillFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Clone, Debug)]
enum TilePayload {
    CpuResident(Arc<TileBuffer>),
    CompressedLz4(Arc<[u8]>),
    Evicted {
        file: Arc<SpillFileGuard>,
        compressed_bytes: usize,
    },
}

#[derive(Debug)]
struct TileRecord {
    id: TileId,
    hash: u64,
    last_used: AtomicU64,
    payload: TilePayload,
}

impl Clone for TileRecord {
    fn clone(&self) -> Self {
        Self {
            id: self.id,
            hash: self.hash,
            last_used: AtomicU64::new(self.last_used.load(Ordering::Relaxed)),
            payload: self.payload.clone(),
        }
    }
}

impl TileRecord {
    const fn residency(&self) -> TileResidency {
        match &self.payload {
            TilePayload::CpuResident(_) => TileResidency::CpuResident,
            TilePayload::CompressedLz4(_) => TileResidency::CompressedLz4,
            TilePayload::Evicted { .. } => TileResidency::Evicted,
        }
    }
}

#[derive(Clone, Debug)]
struct TilePoolInner {
    next_id: u64,
    tiles: HashMap<TileId, TileRecord>,
    cpu_resident_tiles: usize,
    compressed_lz4_tiles: usize,
    evicted_tiles: usize,
    cpu_resident_bytes: usize,
    compressed_bytes: usize,
    evicted_disk_bytes: usize,
    compress_count: u64,
    spill_count: u64,
    page_in_from_lz4_count: u64,
    page_in_from_disk_count: u64,
}

impl Default for TilePoolInner {
    fn default() -> Self {
        Self {
            next_id: 1,
            tiles: HashMap::new(),
            cpu_resident_tiles: 0,
            compressed_lz4_tiles: 0,
            evicted_tiles: 0,
            cpu_resident_bytes: 0,
            compressed_bytes: 0,
            evicted_disk_bytes: 0,
            compress_count: 0,
            spill_count: 0,
            page_in_from_lz4_count: 0,
            page_in_from_disk_count: 0,
        }
    }
}

impl TilePoolInner {
    fn recompute_accounting(&mut self) {
        self.cpu_resident_tiles = 0;
        self.compressed_lz4_tiles = 0;
        self.evicted_tiles = 0;
        self.cpu_resident_bytes = 0;
        self.compressed_bytes = 0;
        self.evicted_disk_bytes = 0;
        for record in self.tiles.values() {
            match &record.payload {
                TilePayload::CpuResident(_) => {
                    self.cpu_resident_tiles += 1;
                    self.cpu_resident_bytes += TILE_CPU_BYTES;
                }
                TilePayload::CompressedLz4(bytes) => {
                    self.compressed_lz4_tiles += 1;
                    self.compressed_bytes += bytes.len();
                }
                TilePayload::Evicted {
                    compressed_bytes, ..
                } => {
                    self.evicted_tiles += 1;
                    self.evicted_disk_bytes += *compressed_bytes;
                }
            }
        }
    }

    fn stats(&self) -> TilePoolStats {
        TilePoolStats {
            total_tiles: self.tiles.len(),
            cpu_resident_tiles: self.cpu_resident_tiles,
            compressed_lz4_tiles: self.compressed_lz4_tiles,
            evicted_tiles: self.evicted_tiles,
            cpu_resident_bytes: self.cpu_resident_bytes,
            compressed_bytes: self.compressed_bytes,
            evicted_disk_bytes: self.evicted_disk_bytes,
            compress_count: self.compress_count,
            spill_count: self.spill_count,
            page_in_from_lz4_count: self.page_in_from_lz4_count,
            page_in_from_disk_count: self.page_in_from_disk_count,
        }
    }
}

/// Read-only lookup abstraction over a live [`TilePool`] or detached snapshot tile map.
pub trait TileSource {
    /// Returns the immutable buffer for `id`, transparently paging in compressed/spilled tiles.
    fn get_tile(&self, id: TileId) -> Option<Arc<TileBuffer>>;
}

impl TileSource for TilePool {
    fn get_tile(&self, id: TileId) -> Option<Arc<TileBuffer>> {
        self.get(id)
    }
}

impl TileSource for HashMap<TileId, Arc<TileBuffer>> {
    fn get_tile(&self, id: TileId) -> Option<Arc<TileBuffer>> {
        self.get(&id).cloned()
    }
}

/// Zero-promotion read view over a [`TilePool`] for scans/serialization that must not pull
/// cold or spilled tiles back into retained CPU memory.
pub struct UnpromotedTileSource<'a>(&'a TilePool);

impl TileSource for UnpromotedTileSource<'_> {
    fn get_tile(&self, id: TileId) -> Option<Arc<TileBuffer>> {
        self.0.get_unpromoted(id)
    }
}

/// Immutable copy-on-write pool of `256x256` tiles referenced by [`TileId`].
///
/// Cold history tiles are transparently compressed with LZ4 (`CompressedLz4`) and
/// optionally spilled to disk (`Evicted`) when memory budgets are exceeded, then
/// paged back into `CpuResident` on read.
#[derive(Debug)]
pub struct TilePool {
    inner: RwLock<TilePoolInner>,
    access_clock: AtomicU64,
    budget: TilePoolBudget,
    spill_dir: Arc<SpillDirGuard>,
}

impl Clone for TilePool {
    fn clone(&self) -> Self {
        let inner = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        Self {
            inner: RwLock::new(inner),
            access_clock: AtomicU64::new(self.access_clock.load(Ordering::Relaxed)),
            budget: self.budget,
            spill_dir: Arc::clone(&self.spill_dir),
        }
    }
}

impl Default for TilePool {
    fn default() -> Self {
        Self::new()
    }
}

impl TilePool {
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: RwLock::new(TilePoolInner::default()),
            access_clock: AtomicU64::new(1),
            budget: TilePoolBudget::default(),
            spill_dir: Arc::new(SpillDirGuard::new_auto()),
        }
    }

    /// Creates an empty [`TilePool`] configured with `budget`.
    #[must_use]
    pub fn with_budget(budget: TilePoolBudget) -> Self {
        Self {
            budget,
            ..Self::new()
        }
    }

    /// Overrides the directory used for disk spill files (builder style).
    #[must_use]
    pub fn with_spill_dir(mut self, dir: PathBuf) -> Self {
        self.spill_dir = Arc::new(SpillDirGuard::new_custom(dir));
        self
    }

    /// Returns the active [`TilePoolBudget`].
    #[must_use]
    pub const fn budget(&self) -> TilePoolBudget {
        self.budget
    }

    /// Updates the pool memory/disk budget.
    pub fn set_budget(&mut self, budget: TilePoolBudget) {
        self.budget = budget;
    }

    #[inline]
    fn tick(&self) -> u64 {
        self.access_clock.fetch_add(1, Ordering::Relaxed)
    }

    /// Reconstructs a [`TilePool`] from persisted tile entries.
    #[must_use]
    pub fn from_entries(next_id: u64, entries: Vec<TileEntry>) -> Self {
        let mut inner = TilePoolInner {
            next_id: 1,
            ..TilePoolInner::default()
        };
        let mut max_id = 0u64;
        for (idx, entry) in entries.into_iter().enumerate() {
            max_id = max_id.max(entry.id.0);
            inner.tiles.insert(
                entry.id,
                TileRecord {
                    id: entry.id,
                    hash: entry.hash,
                    last_used: AtomicU64::new(idx as u64 + 1),
                    payload: TilePayload::CpuResident(entry.data),
                },
            );
        }
        inner.next_id = next_id.max(max_id + 1);
        inner.recompute_accounting();
        let start_clock = (inner.tiles.len() as u64).saturating_add(1);
        Self {
            inner: RwLock::new(inner),
            access_clock: AtomicU64::new(start_clock),
            budget: TilePoolBudget::default(),
            spill_dir: Arc::new(SpillDirGuard::new_auto()),
        }
    }

    /// Returns the next monotonic [`TileId`] counter value.
    #[must_use]
    pub fn next_id(&self) -> u64 {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next_id
    }

    /// Returns a snapshot of live tier counts, byte usage, and page-in/eviction counters.
    #[must_use]
    pub fn stats(&self) -> TilePoolStats {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stats()
    }

    /// Returns `true` when either the uncompressed RAM tier or compressed RAM tier exceeds `budget`.
    #[must_use]
    pub fn needs_budget_enforcement(&self) -> bool {
        let inner = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.cpu_resident_bytes > self.budget.max_cpu_resident_bytes
            || (self.budget.enable_disk_spill
                && inner.compressed_bytes > self.budget.max_compressed_bytes)
    }

    /// Inserts a tile buffer into the pool.
    ///
    /// Enforces the sparse invariant: completely empty tiles return `None`
    /// and are never stored.
    pub fn insert(&mut self, buffer: TileBuffer) -> Option<TileId> {
        if buffer.is_empty() {
            return None;
        }
        let hash = buffer.content_hash();
        Some(self.insert_nonempty(buffer, hash))
    }

    /// Insert painted tiles in order, preserving the sparse result for each coordinate.
    pub fn insert_tiles(
        &mut self,
        tiles: Vec<(TileCoord, TileBuffer)>,
    ) -> Vec<(TileCoord, Option<TileId>)> {
        let mut output = Vec::with_capacity(tiles.len());
        let mut pending = tiles.into_iter();
        while let Some((a, left)) = pending.next() {
            let Some((b, right)) = pending.next() else {
                output.push((a, self.insert(left)));
                break;
            };
            if left.is_empty() {
                output.push((a, None));
                output.push((b, self.insert(right)));
            } else if right.is_empty() {
                let hash = left.content_hash();
                output.push((a, Some(self.insert_nonempty(left, hash))));
                output.push((b, None));
            } else {
                let [x, y] = TileBuffer::content_hashes([&left, &right]);
                output.push((a, Some(self.insert_nonempty(left, x))));
                output.push((b, Some(self.insert_nonempty(right, y))));
            }
        }
        output
    }

    fn insert_nonempty(&mut self, buffer: TileBuffer, hash: u64) -> TileId {
        let data = Arc::new(buffer);
        let tick = self.tick();
        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let id = TileId(inner.next_id);
        inner.next_id += 1;
        inner.tiles.insert(
            id,
            TileRecord {
                id,
                hash,
                last_used: AtomicU64::new(tick),
                payload: TilePayload::CpuResident(data),
            },
        );
        inner.cpu_resident_tiles += 1;
        inner.cpu_resident_bytes += TILE_CPU_BYTES;
        id
    }

    /// Retrieves a tile's immutable `Arc<TileBuffer>` by [`TileId`].
    ///
    /// If the tile is compressed or spilled to disk, it is transparently decompressed
    /// and promoted back to `CpuResident`.
    #[must_use]
    pub fn get(&self, id: TileId) -> Option<Arc<TileBuffer>> {
        enum ColdSource {
            Compressed(Arc<[u8]>),
            Evicted(Arc<SpillFileGuard>),
        }

        let cold = {
            let inner = self
                .inner
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let record = inner.tiles.get(&id)?;
            match &record.payload {
                TilePayload::CpuResident(arc) => {
                    record.last_used.store(self.tick(), Ordering::Relaxed);
                    return Some(Arc::clone(arc));
                }
                TilePayload::CompressedLz4(bytes) => ColdSource::Compressed(Arc::clone(bytes)),
                TilePayload::Evicted { file, .. } => ColdSource::Evicted(Arc::clone(file)),
            }
        };

        let from_disk = matches!(cold, ColdSource::Evicted(_));
        let decoded = match cold {
            ColdSource::Compressed(bytes) => decompress_tile_buffer(&bytes).ok()?,
            ColdSource::Evicted(file) => {
                let bytes = std::fs::read(&file.path).ok()?;
                decompress_tile_buffer(&bytes).ok()?
            }
        };
        let decoded_arc = Arc::new(decoded);
        let tick = self.tick();

        enum Transition {
            Existing(Arc<TileBuffer>),
            FromLz4(usize),
            FromDisk(usize),
        }

        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let transition = {
            let record = inner.tiles.get_mut(&id)?;
            match &record.payload {
                TilePayload::CpuResident(existing) => {
                    record.last_used.store(tick, Ordering::Relaxed);
                    Transition::Existing(Arc::clone(existing))
                }
                TilePayload::CompressedLz4(bytes) => {
                    let clen = bytes.len();
                    record.last_used.store(tick, Ordering::Relaxed);
                    record.payload = TilePayload::CpuResident(Arc::clone(&decoded_arc));
                    Transition::FromLz4(clen)
                }
                TilePayload::Evicted {
                    compressed_bytes, ..
                } => {
                    let clen = *compressed_bytes;
                    record.last_used.store(tick, Ordering::Relaxed);
                    record.payload = TilePayload::CpuResident(Arc::clone(&decoded_arc));
                    Transition::FromDisk(clen)
                }
            }
        };

        let mut should_enforce = false;
        let out = match transition {
            Transition::Existing(existing) => Some(existing),
            Transition::FromLz4(clen) => {
                inner.compressed_lz4_tiles = inner.compressed_lz4_tiles.saturating_sub(1);
                inner.compressed_bytes = inner.compressed_bytes.saturating_sub(clen);
                inner.cpu_resident_tiles += 1;
                inner.cpu_resident_bytes += TILE_CPU_BYTES;
                if from_disk {
                    inner.page_in_from_disk_count += 1;
                } else {
                    inner.page_in_from_lz4_count += 1;
                }
                should_enforce = inner.cpu_resident_bytes > self.budget.max_cpu_resident_bytes;
                Some(decoded_arc)
            }
            Transition::FromDisk(clen) => {
                inner.evicted_tiles = inner.evicted_tiles.saturating_sub(1);
                inner.evicted_disk_bytes = inner.evicted_disk_bytes.saturating_sub(clen);
                inner.cpu_resident_tiles += 1;
                inner.cpu_resident_bytes += TILE_CPU_BYTES;
                inner.page_in_from_disk_count += 1;
                should_enforce = inner.cpu_resident_bytes > self.budget.max_cpu_resident_bytes;
                Some(decoded_arc)
            }
        };
        drop(inner);
        if should_enforce {
            let mut keep = HashSet::with_capacity(1);
            keep.insert(id);
            let _ = self.enforce_budget(&keep);
        }
        out
    }

    /// Returns a read-only [`TileSource`] view that never promotes cold/evicted tiles back to RAM.
    #[must_use]
    pub const fn as_unpromoted_source(&self) -> UnpromotedTileSource<'_> {
        UnpromotedTileSource(self)
    }

    /// Reads a tile's immutable `Arc<TileBuffer>` without promoting `CompressedLz4` or
    /// `Evicted` tiles back into retained CPU memory (used by persistence/export).
    #[must_use]
    pub fn get_unpromoted(&self, id: TileId) -> Option<Arc<TileBuffer>> {
        enum ColdSource {
            Compressed(Arc<[u8]>),
            Evicted(Arc<SpillFileGuard>),
        }

        let cold = {
            let inner = self
                .inner
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let record = inner.tiles.get(&id)?;
            match &record.payload {
                TilePayload::CpuResident(arc) => return Some(Arc::clone(arc)),
                TilePayload::CompressedLz4(bytes) => ColdSource::Compressed(Arc::clone(bytes)),
                TilePayload::Evicted { file, .. } => ColdSource::Evicted(Arc::clone(file)),
            }
        };

        let decoded = match cold {
            ColdSource::Compressed(bytes) => decompress_tile_buffer(&bytes).ok()?,
            ColdSource::Evicted(file) => {
                let bytes = std::fs::read(&file.path).ok()?;
                decompress_tile_buffer(&bytes).ok()?
            }
        };
        Some(Arc::new(decoded))
    }

    /// Returns `(content_hash, residency)` without waking `CompressedLz4` or `Evicted` tiles.
    #[must_use]
    pub fn entry_meta(&self, id: TileId) -> Option<(u64, TileResidency)> {
        let inner = self
            .inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.tiles.get(&id).map(|rec| (rec.hash, rec.residency()))
    }

    /// Returns the current [`TileResidency`] of `id`, if present.
    #[must_use]
    pub fn residency(&self, id: TileId) -> Option<TileResidency> {
        self.entry_meta(id).map(|(_, res)| res)
    }

    /// Retrieves full entry snapshot by [`TileId`] (paging in compressed/spilled tiles if needed).
    #[must_use]
    pub fn entry(&self, id: TileId) -> Option<TileEntry> {
        let (hash, _) = self.entry_meta(id)?;
        let data = self.get(id)?;
        Some(TileEntry {
            id,
            hash,
            residency: TileResidency::CpuResident,
            data,
        })
    }

    /// Returns `true` if `id` exists in any residency tier of the pool.
    #[must_use]
    pub fn contains(&self, id: TileId) -> bool {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tiles
            .contains_key(&id)
    }

    /// Returns the number of live tiles currently held across all residency tiers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .tiles
            .len()
    }

    /// Returns `true` if no tiles are stored in the pool.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reclaims any tiles whose [`TileId`] is not present in `live_ids`.
    pub fn gc(&mut self, live_ids: &HashSet<TileId>) -> usize {
        let mut inner = self
            .inner
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = inner.tiles.len();
        inner.tiles.retain(|id, _| live_ids.contains(id));
        let removed = before - inner.tiles.len();
        if removed > 0 {
            inner.recompute_accounting();
        }
        removed
    }

    /// Enforces [`TilePoolBudget`] LRU-first while keeping any tile in `pinned` resident if possible.
    ///
    /// Compression and disk writes execute outside the pool lock so concurrent readers of hot tiles
    /// are never blocked while history tiles compress or spill.
    pub fn enforce_budget(&self, pinned: &HashSet<TileId>) -> TileEvictionReport {
        let mut report = TileEvictionReport::default();

        // Phase 1: Compress LRU CpuResident tiles -> CompressedLz4 until within RAM cap
        // (unpinned history tiles first, then coldest pinned active-head tiles if still over cap).
        let mut unpinned_cpu: Vec<(u64, TileId, Arc<TileBuffer>)> = Vec::new();
        let mut pinned_cpu: Vec<(u64, TileId, Arc<TileBuffer>)> = Vec::new();
        let cpu_excess = {
            let inner = self
                .inner
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if inner.cpu_resident_bytes > self.budget.max_cpu_resident_bytes {
                let excess = inner.cpu_resident_bytes - self.budget.max_cpu_resident_bytes;
                for record in inner.tiles.values() {
                    if let TilePayload::CpuResident(buf) = &record.payload {
                        let item = (
                            record.last_used.load(Ordering::Relaxed),
                            record.id,
                            Arc::clone(buf),
                        );
                        if pinned.contains(&record.id) {
                            pinned_cpu.push(item);
                        } else {
                            unpinned_cpu.push(item);
                        }
                    }
                }
                excess
            } else {
                0
            }
        };

        if cpu_excess > 0 && (!unpinned_cpu.is_empty() || !pinned_cpu.is_empty()) {
            unpinned_cpu.sort_by_key(|(used, id, _)| (*used, id.0));
            pinned_cpu.sort_by_key(|(used, id, _)| (*used, id.0));
            let needed_count = cpu_excess
                .div_ceil(TILE_CPU_BYTES)
                .min(unpinned_cpu.len() + pinned_cpu.len());
            let mut compressed_items = Vec::with_capacity(needed_count);
            for (_, id, buf) in unpinned_cpu
                .into_iter()
                .chain(pinned_cpu)
                .take(needed_count)
            {
                let bytes: Arc<[u8]> = Arc::from(compress_tile_buffer(&buf).into_boxed_slice());
                compressed_items.push((id, bytes));
            }

            let mut inner = self
                .inner
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for (id, bytes) in compressed_items {
                let Some(record) = inner.tiles.get_mut(&id) else {
                    continue;
                };
                if !matches!(record.payload, TilePayload::CpuResident(_)) {
                    continue;
                }
                let blen = bytes.len();
                record.payload = TilePayload::CompressedLz4(bytes);
                inner.cpu_resident_tiles = inner.cpu_resident_tiles.saturating_sub(1);
                inner.cpu_resident_bytes = inner.cpu_resident_bytes.saturating_sub(TILE_CPU_BYTES);
                inner.compressed_lz4_tiles += 1;
                inner.compressed_bytes += blen;
                inner.compress_count += 1;
                report.compressed_tiles += 1;
                report.freed_cpu_bytes += TILE_CPU_BYTES;
            }
        }

        if !self.budget.enable_disk_spill {
            return report;
        }

        // Phase 2: Spill LRU CompressedLz4 tiles -> disk Evicted until within compressed RAM cap
        // (unpinned history tiles first, then coldest pinned tiles if still over cap).
        let mut unpinned_comp: Vec<(u64, TileId, u64, Arc<[u8]>)> = Vec::new();
        let mut pinned_comp: Vec<(u64, TileId, u64, Arc<[u8]>)> = Vec::new();
        let compressed_excess = {
            let inner = self
                .inner
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if inner.compressed_bytes > self.budget.max_compressed_bytes {
                let excess = inner.compressed_bytes - self.budget.max_compressed_bytes;
                for record in inner.tiles.values() {
                    if let TilePayload::CompressedLz4(bytes) = &record.payload {
                        let item = (
                            record.last_used.load(Ordering::Relaxed),
                            record.id,
                            record.hash,
                            Arc::clone(bytes),
                        );
                        if pinned.contains(&record.id) {
                            pinned_comp.push(item);
                        } else {
                            unpinned_comp.push(item);
                        }
                    }
                }
                excess
            } else {
                0
            }
        };

        if compressed_excess > 0 && (!unpinned_comp.is_empty() || !pinned_comp.is_empty()) {
            let Ok(dir) = self.spill_dir.ensure_dir() else {
                return report;
            };
            unpinned_comp.sort_by_key(|(used, id, _, _)| (*used, id.0));
            pinned_comp.sort_by_key(|(used, id, _, _)| (*used, id.0));
            let mut accumulated = 0usize;
            let mut spilled = Vec::new();
            for (_, id, hash, bytes) in unpinned_comp.into_iter().chain(pinned_comp) {
                if accumulated >= compressed_excess {
                    break;
                }
                let seq = SPILL_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
                let final_path = dir.join(format!("tile_{}_{hash:016x}_{seq}.lz4", id.0));
                let tmp_path = dir.join(format!("tile_{}_{hash:016x}_{seq}.tmp", id.0));
                if std::fs::write(&tmp_path, &bytes).is_ok()
                    && std::fs::rename(&tmp_path, &final_path).is_ok()
                {
                    let len = bytes.len();
                    accumulated += len;
                    spilled.push((
                        id,
                        Arc::new(SpillFileGuard {
                            path: final_path,
                            _dir: Arc::clone(&self.spill_dir),
                        }),
                        len,
                    ));
                } else {
                    let _ = std::fs::remove_file(&tmp_path);
                }
            }

            if !spilled.is_empty() {
                let mut inner = self
                    .inner
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for (id, file, blen) in spilled {
                    let Some(record) = inner.tiles.get_mut(&id) else {
                        continue;
                    };
                    let TilePayload::CompressedLz4(existing) = &record.payload else {
                        continue;
                    };
                    let existing_len = existing.len();
                    record.payload = TilePayload::Evicted {
                        file,
                        compressed_bytes: blen,
                    };
                    inner.compressed_lz4_tiles = inner.compressed_lz4_tiles.saturating_sub(1);
                    inner.compressed_bytes = inner.compressed_bytes.saturating_sub(existing_len);
                    inner.evicted_tiles += 1;
                    inner.evicted_disk_bytes += blen;
                    inner.spill_count += 1;
                    report.evicted_tiles += 1;
                    report.freed_compressed_bytes += existing_len;
                }
            }
        }

        report
    }
}

#[allow(clippy::too_many_arguments)]
fn downsample_rgba8_area_rect(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    dst_x0: u32,
    dst_y0: u32,
    dst_x1: u32,
    dst_y1: u32,
) {
    if src_w == 0
        || src_h == 0
        || dst_w == 0
        || dst_h == 0
        || dst_x0 >= dst_x1
        || dst_y0 >= dst_y1
        || src.len() < (src_w as usize) * (src_h as usize) * 4
        || dst.len() < (dst_w as usize) * (dst_h as usize) * 4
    {
        return;
    }

    if src_w == dst_w && src_h == dst_h {
        let row_bytes = ((dst_x1 - dst_x0) as usize) * 4;
        for y in dst_y0..dst_y1 {
            let off = ((y as usize) * (src_w as usize) + (dst_x0 as usize)) * 4;
            dst[off..off + row_bytes].copy_from_slice(&src[off..off + row_bytes]);
        }
        return;
    }

    if src_w.is_multiple_of(dst_w) && src_h.is_multiple_of(dst_h) {
        let rx = src_w / dst_w;
        let ry = src_h / dst_h;
        let inv_area = 1.0 / ((rx * ry) as f32);
        let srgb_lut = init_srgb_to_linear_lut();

        for dy in dst_y0..dst_y1 {
            let sy0 = dy * ry;
            let sy1 = sy0 + ry;
            for dx in dst_x0..dst_x1 {
                let sx0 = dx * rx;
                let sx1 = sx0 + rx;
                let mut sum_r = 0.0_f32;
                let mut sum_g = 0.0_f32;
                let mut sum_b = 0.0_f32;
                let mut sum_a = 0.0_f32;

                for sy in sy0..sy1 {
                    let row_off = (sy as usize) * (src_w as usize);
                    for sx in sx0..sx1 {
                        let s_idx = (row_off + (sx as usize)) * 4;
                        let a_u8 = src[s_idx + 3];
                        if a_u8 == 0 {
                            continue;
                        }
                        if a_u8 == 255 {
                            sum_r += srgb_lut[usize::from(src[s_idx])];
                            sum_g += srgb_lut[usize::from(src[s_idx + 1])];
                            sum_b += srgb_lut[usize::from(src[s_idx + 2])];
                            sum_a += 1.0;
                        } else {
                            let a = f32::from(a_u8) * (1.0 / 255.0);
                            sum_r += srgb_lut[usize::from(src[s_idx])] * a;
                            sum_g += srgb_lut[usize::from(src[s_idx + 1])] * a;
                            sum_b += srgb_lut[usize::from(src[s_idx + 2])] * a;
                            sum_a += a;
                        }
                    }
                }

                let dst_idx = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
                if sum_a <= 1e-6 {
                    dst[dst_idx..dst_idx + 4].fill(0);
                    continue;
                }
                let out_a = (sum_a * inv_area).clamp(0.0, 1.0);
                if out_a <= 1e-4 {
                    dst[dst_idx..dst_idx + 4].fill(0);
                    continue;
                }
                let inv_a = 1.0 / sum_a;
                dst[dst_idx] = linear_to_srgb_u8(sum_r * inv_a);
                dst[dst_idx + 1] = linear_to_srgb_u8(sum_g * inv_a);
                dst[dst_idx + 2] = linear_to_srgb_u8(sum_b * inv_a);
                dst[dst_idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        return;
    }

    let scale_x = (src_w as f32) / (dst_w as f32);
    let scale_y = (src_h as f32) / (dst_h as f32);
    let srgb_lut = init_srgb_to_linear_lut();

    for dy in dst_y0..dst_y1 {
        let fy0 = (dy as f32) * scale_y;
        let fy1 = ((dy + 1) as f32) * scale_y;
        let sy_start = (fy0.floor() as u32).min(src_h - 1);
        let sy_end = (fy1.ceil() as u32).clamp(sy_start + 1, src_h);

        for dx in dst_x0..dst_x1 {
            let fx0 = (dx as f32) * scale_x;
            let fx1 = ((dx + 1) as f32) * scale_x;
            let sx_start = (fx0.floor() as u32).min(src_w - 1);
            let sx_end = (fx1.ceil() as u32).clamp(sx_start + 1, src_w);

            let mut sum_r = 0.0_f32;
            let mut sum_g = 0.0_f32;
            let mut sum_b = 0.0_f32;
            let mut sum_a = 0.0_f32;
            let mut total_w = 0.0_f32;

            for sy in sy_start..sy_end {
                let wy = (fy1.min((sy + 1) as f32) - fy0.max(sy as f32)).max(0.0);
                if wy <= 0.0 {
                    continue;
                }
                let row_off = (sy as usize) * (src_w as usize);
                for sx in sx_start..sx_end {
                    let wx = (fx1.min((sx + 1) as f32) - fx0.max(sx as f32)).max(0.0);
                    if wx <= 0.0 {
                        continue;
                    }
                    let w = wx * wy;
                    total_w += w;
                    let s_idx = (row_off + (sx as usize)) * 4;
                    let a_u8 = src[s_idx + 3];
                    if a_u8 == 0 {
                        continue;
                    }
                    let a = f32::from(a_u8) * (1.0 / 255.0);
                    let aw = a * w;
                    sum_r += srgb_lut[usize::from(src[s_idx])] * aw;
                    sum_g += srgb_lut[usize::from(src[s_idx + 1])] * aw;
                    sum_b += srgb_lut[usize::from(src[s_idx + 2])] * aw;
                    sum_a += aw;
                }
            }

            let dst_idx = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
            if total_w <= 0.0 || sum_a <= 1e-6 {
                dst[dst_idx..dst_idx + 4].fill(0);
                continue;
            }
            let out_a = (sum_a / total_w).clamp(0.0, 1.0);
            if out_a <= 1e-4 {
                dst[dst_idx..dst_idx + 4].fill(0);
                continue;
            }
            let inv_a = 1.0 / sum_a;
            dst[dst_idx] = linear_to_srgb_u8(sum_r * inv_a);
            dst[dst_idx + 1] = linear_to_srgb_u8(sum_g * inv_a);
            dst[dst_idx + 2] = linear_to_srgb_u8(sum_b * inv_a);
            dst[dst_idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

/// Downsamples an sRGB RGBA8 image to `dst_w x dst_h` using an exact premultiplied-linear area filter.
#[must_use]
pub fn downsample_rgba8_area(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    let dst_len = (dst_w as usize) * (dst_h as usize) * 4;
    let mut out = vec![0u8; dst_len];
    downsample_rgba8_area_rect(
        src, src_w, src_h, &mut out, dst_w, dst_h, 0, 0, dst_w, dst_h,
    );
    out
}

/// Incrementally updates only the destination pixels affected by `dirty` in `src` using area filtering.
///
/// Returns `[dx0, dy0, dx1, dy1]` in destination pixel coordinates.
pub fn downsample_rgba8_area_subrect(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
    dirty: RectU32,
) -> [u32; 4] {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 || dirty.width == 0 || dirty.height == 0
    {
        return [0, 0, 0, 0];
    }
    let sx0 = dirty.x.min(src_w);
    let sy0 = dirty.y.min(src_h);
    let sx1 = dirty.x.saturating_add(dirty.width).min(src_w);
    let sy1 = dirty.y.saturating_add(dirty.height).min(src_h);
    if sx0 >= sx1 || sy0 >= sy1 {
        return [0, 0, 0, 0];
    }
    let dx0 = (((sx0 as f64) * (dst_w as f64) / (src_w as f64)).floor() as u32).min(dst_w);
    let dy0 = (((sy0 as f64) * (dst_h as f64) / (src_h as f64)).floor() as u32).min(dst_h);
    let dx1 = (((sx1 as f64) * (dst_w as f64) / (src_w as f64)).ceil() as u32).min(dst_w);
    let dy1 = (((sy1 as f64) * (dst_h as f64) / (src_h as f64)).ceil() as u32).min(dst_h);
    downsample_rgba8_area_rect(src, src_w, src_h, dst, dst_w, dst_h, dx0, dy0, dx1, dy1);
    [dx0, dy0, dx1, dy1]
}

/// Computes sparse `(cell_idx, premul_linear_rgba)` thumbnail contributions for one `256x256` tile.
#[must_use]
pub fn compute_tile_thumbnail_contrib(
    coord: TileCoord,
    tile: &TileBuffer,
    canvas_w: u32,
    canvas_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<(u16, [f32; 4])> {
    if canvas_w == 0 || canvas_h == 0 || dst_w == 0 || dst_h == 0 {
        return Vec::new();
    }
    let (ox, oy) = coord.pixel_origin();
    let lx_start = (-ox).clamp(0, TILE_SIZE as i32) as u32;
    let lx_end = (canvas_w as i32 - ox).clamp(0, TILE_SIZE as i32) as u32;
    let ly_start = (-oy).clamp(0, TILE_SIZE as i32) as u32;
    let ly_end = (canvas_h as i32 - oy).clamp(0, TILE_SIZE as i32) as u32;
    if lx_start >= lx_end || ly_start >= ly_end {
        return Vec::new();
    }

    let px_count = (dst_w as usize) * (dst_h as usize);
    let mut local = vec![[0.0_f32; 4]; px_count];
    let scale_x = (dst_w as f32) / (canvas_w as f32);
    let scale_y = (dst_h as f32) / (canvas_h as f32);

    for ly in ly_start..ly_end {
        let py = (oy + ly as i32) as f32;
        let gy0 = py * scale_y;
        let gy1 = (py + 1.0) * scale_y;
        let dy_start = (gy0.floor() as u32).min(dst_h - 1);
        let dy_end = (gy1.ceil() as u32).clamp(dy_start + 1, dst_h);

        for lx in lx_start..lx_end {
            let raw = tile.get_pixel(lx, ly);
            if raw[3] == 0 {
                continue;
            }
            let r = u16_to_f32(raw[0]);
            let g = u16_to_f32(raw[1]);
            let b = u16_to_f32(raw[2]);
            let a = u16_to_f32(raw[3]).clamp(0.0, 1.0);

            let px = (ox + lx as i32) as f32;
            let gx0 = px * scale_x;
            let gx1 = (px + 1.0) * scale_x;
            let dx_start = (gx0.floor() as u32).min(dst_w - 1);
            let dx_end = (gx1.ceil() as u32).clamp(dx_start + 1, dst_w);

            for dy in dy_start..dy_end {
                let wy = (gy1.min((dy + 1) as f32) - gy0.max(dy as f32)).max(0.0);
                if wy <= 0.0 {
                    continue;
                }
                let row_off = (dy as usize) * (dst_w as usize);
                for dx in dx_start..dx_end {
                    let wx = (gx1.min((dx + 1) as f32) - gx0.max(dx as f32)).max(0.0);
                    if wx <= 0.0 {
                        continue;
                    }
                    let w = wx * wy;
                    let dst = &mut local[row_off + (dx as usize)];
                    dst[0] += r * w;
                    dst[1] += g * w;
                    dst[2] += b * w;
                    dst[3] += a * w;
                }
            }
        }
    }

    local
        .into_iter()
        .enumerate()
        .filter(|(_, acc)| acc[3] > 0.0)
        .map(|(idx, acc)| (idx as u16, acc))
        .collect()
}

/// Converts accumulated premultiplied linear thumbnail cells to sRGB RGBA8.
#[must_use]
pub fn finalize_thumbnail_accum(accum: &[[f32; 4]]) -> Vec<u8> {
    let mut out = vec![0u8; accum.len() * 4];
    for (i, acc) in accum.iter().enumerate() {
        let a = acc[3].clamp(0.0, 1.0);
        if a <= 1e-4 {
            continue;
        }
        let inv_a = 1.0 / acc[3];
        let idx = i * 4;
        out[idx] = linear_to_srgb_u8(acc[0] * inv_a);
        out[idx + 1] = linear_to_srgb_u8(acc[1] * inv_a);
        out[idx + 2] = linear_to_srgb_u8(acc[2] * inv_a);
        out[idx + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    out
}

/// Builds a `dst_w x dst_h` sRGB RGBA8 thumbnail from sparse linear-16 tiles using area filtering.
#[must_use]
pub fn build_tiles_thumbnail_rgba8_area(
    tiles: &BTreeMap<TileCoord, TileId>,
    pool: &TilePool,
    canvas_w: u32,
    canvas_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    let px_count = (dst_w as usize) * (dst_h as usize);
    if tiles.is_empty() || canvas_w == 0 || canvas_h == 0 || dst_w == 0 || dst_h == 0 {
        return vec![0u8; px_count * 4];
    }

    let mut accum = vec![[0.0_f32; 4]; px_count];
    for (&coord, &tid) in tiles {
        let Some(tile) = pool.get(tid) else {
            continue;
        };
        for (cell_idx, contrib) in
            compute_tile_thumbnail_contrib(coord, &tile, canvas_w, canvas_h, dst_w, dst_h)
        {
            let dst = &mut accum[usize::from(cell_idx)];
            dst[0] += contrib[0];
            dst[1] += contrib[1];
            dst[2] += contrib[2];
            dst[3] += contrib[3];
        }
    }

    finalize_thumbnail_accum(&accum)
}

#[cfg(test)]
mod srgb_lut_tests {
    use super::*;

    #[test]
    fn srgb_float_luts_match_exact_powf_within_sub_micro() {
        let exact_srgb_to_lin = |s: f32| -> f32 {
            let c = s.clamp(0.0, 1.0);
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let exact_lin_to_srgb = |l: f32| -> f32 {
            let c = l.clamp(0.0, 1.0);
            if c <= 0.003_130_8 {
                c * 12.92
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            }
        };

        let mut max_s2l = 0.0_f32;
        let mut max_l2s = 0.0_f32;
        const SAMPLES: usize = 100_000;
        for i in 0..=SAMPLES {
            let x = (i as f32) / (SAMPLES as f32);
            max_s2l = max_s2l.max((srgb_to_linear_f32(x) - exact_srgb_to_lin(x)).abs());
            max_l2s = max_l2s.max((linear_to_srgb_f32(x) - exact_lin_to_srgb(x)).abs());
        }
        for b in [
            -0.1_f32,
            0.0,
            0.003_130_7,
            0.003_130_8,
            0.003_130_9,
            0.040_44,
            0.040_45,
            0.040_46,
            0.5,
            1.0,
            1.2,
        ] {
            max_s2l = max_s2l.max((srgb_to_linear_f32(b) - exact_srgb_to_lin(b)).abs());
            max_l2s = max_l2s.max((linear_to_srgb_f32(b) - exact_lin_to_srgb(b)).abs());
        }
        assert!(max_s2l < 5e-7, "srgb_to_linear_f32 max err = {max_s2l:e}");
        assert!(max_l2s < 5e-7, "linear_to_srgb_f32 max err = {max_l2s:e}");
    }
}
