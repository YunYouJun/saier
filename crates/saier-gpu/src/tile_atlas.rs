use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use saier_scene::{TileCoord, TileId, TILE_SIZE};

/// Pixel width and height of each physical atlas tile slice (`256`).
pub const ATLAS_TILE_SIZE: u32 = TILE_SIZE;

/// Canvas dimension above which `PresentRenderer` activates tiled physical-atlas presentation.
pub const TILED_CANVAS_THRESHOLD: u32 = 4096;

/// Maximum virtual document dimension supported by paged tile presentation (`65536`).
pub const MAX_TILED_CANVAS_DIM: u32 = 65_536;

/// Maximum axis dimension for the coarse overview fallback texture on giant canvases.
pub const OVERVIEW_MAX_DIM: u32 = 2048;

/// Default physical `256x256` atlas array layer budget (`256` slots ~= 85 MiB with mipmaps).
pub const DEFAULT_ATLAS_SLOTS: u32 = 256;

/// Sentinel stored in the GPU page table when a logical tile is not currently resident in the atlas.
pub const PAGE_TABLE_UNMAPPED: u32 = u32::MAX;

/// Computes bounded overview dimensions matching the aspect ratio of `(canvas_w, canvas_h)`.
#[must_use]
pub fn compute_overview_dimensions(
    canvas_w: u32,
    canvas_h: u32,
    device_max_dim: u32,
) -> (u32, u32) {
    let w = canvas_w.max(1);
    let h = canvas_h.max(1);
    let cap = OVERVIEW_MAX_DIM.min(device_max_dim.max(1));
    let max_axis = w.max(h);
    if max_axis <= cap {
        return (w, h);
    }
    let scale = f64::from(cap) / f64::from(max_axis);
    let ov_w = ((f64::from(w) * scale).round() as u32).clamp(1, cap);
    let ov_h = ((f64::from(h) * scale).round() as u32).clamp(1, cap);
    (ov_w, ov_h)
}

/// Returns the inclusive document tile range `(min_tx, min_ty, max_tx, max_ty)` intersecting the viewport.
///
/// Mirrors the exact viewport-to-document inverse transform in `canvas_present.wgsl`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn compute_visible_tile_range(
    viewport_size: [f32; 2],
    canvas_w: u32,
    canvas_h: u32,
    pan: [f32; 2],
    zoom: f32,
    rotation_rad: f32,
    flip_h: bool,
    pad_tiles: u32,
) -> Option<(u32, u32, u32, u32)> {
    if canvas_w == 0 || canvas_h == 0 {
        return None;
    }
    let vw = viewport_size[0].max(1.0);
    let vh = viewport_size[1].max(1.0);
    let z = zoom.max(0.01);
    let cw = canvas_w as f32;
    let ch = canvas_h as f32;
    let cx = cw * 0.5;
    let cy = ch * 0.5;
    let center_screen_x = pan[0] + cx * z;
    let center_screen_y = pan[1] + cy * z;
    let c = rotation_rad.cos();
    let s = rotation_rad.sin();

    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for (sx, sy) in [(0.0, 0.0), (vw, 0.0), (0.0, vh), (vw, vh)] {
        let dx = (sx - center_screen_x) / z;
        let dy = (sy - center_screen_y) / z;
        let mut ux = dx * c + dy * s;
        let uy = -dx * s + dy * c;
        if flip_h {
            ux = -ux;
        }
        let doc_x = ux + cx;
        let doc_y = uy + cy;
        min_x = min_x.min(doc_x);
        min_y = min_y.min(doc_y);
        max_x = max_x.max(doc_x);
        max_y = max_y.max(doc_y);
    }

    if max_x < 0.0 || max_y < 0.0 || min_x >= cw || min_y >= ch {
        return None;
    }

    let clamped_min_x = min_x.clamp(0.0, cw - 1.0);
    let clamped_min_y = min_y.clamp(0.0, ch - 1.0);
    let clamped_max_x = (max_x - 1e-3).max(min_x).clamp(0.0, cw - 1.0);
    let clamped_max_y = (max_y - 1e-3).max(min_y).clamp(0.0, ch - 1.0);

    let tiles_x = canvas_w.div_ceil(ATLAS_TILE_SIZE).max(1);
    let tiles_y = canvas_h.div_ceil(ATLAS_TILE_SIZE).max(1);

    let raw_min_tx = (clamped_min_x.floor() as u32) / ATLAS_TILE_SIZE;
    let raw_min_ty = (clamped_min_y.floor() as u32) / ATLAS_TILE_SIZE;
    let raw_max_tx = (clamped_max_x.floor() as u32) / ATLAS_TILE_SIZE;
    let raw_max_ty = (clamped_max_y.floor() as u32) / ATLAS_TILE_SIZE;

    let min_tx = raw_min_tx.saturating_sub(pad_tiles);
    let min_ty = raw_min_ty.saturating_sub(pad_tiles);
    let max_tx = raw_max_tx.saturating_add(pad_tiles).min(tiles_x - 1);
    let max_ty = raw_max_ty.saturating_add(pad_tiles).min(tiles_y - 1);
    Some((min_tx, min_ty, max_tx, max_ty))
}

/// Configuration controlling physical GPU tile atlas slot allocation.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileAtlasBudget {
    /// Maximum number of `256x256` RGBA8 slices in the GPU `texture_2d_array` atlas.
    pub max_slots: u32,
}

impl Default for TileAtlasBudget {
    fn default() -> Self {
        Self {
            max_slots: DEFAULT_ATLAS_SLOTS,
        }
    }
}

/// Runtime telemetry reported by the physical GPU tile atlas.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhysicalTileAtlasStats {
    pub slot_count: u32,
    pub resident_slots: u32,
    pub tiles_x: u32,
    pub tiles_y: u32,
    pub atlas_vram_bytes: u64,
    pub overview_vram_bytes: u64,
    pub uploads: u64,
    pub evictions: u64,
    pub page_table_entries: u32,
}

#[derive(Copy, Clone, Debug, Default)]
struct AtlasSlotState {
    coord: Option<(u32, u32)>,
    last_used_frame: u64,
}

/// CPU-side page table and LRU slot allocator backing the GPU physical `texture_2d_array` atlas.
#[derive(Clone, Debug)]
pub struct PhysicalTileAtlas {
    slot_count: u32,
    tiles_x: u32,
    tiles_y: u32,
    page_table: Vec<u32>,
    page_table_dirty: bool,
    slots: Vec<AtlasSlotState>,
    frame_counter: u64,
    uploads: u64,
    evictions: u64,
}

impl PhysicalTileAtlas {
    #[must_use]
    pub fn new(slot_count: u32, canvas_w: u32, canvas_h: u32) -> Self {
        let count = slot_count.max(1);
        let tiles_x = canvas_w.max(1).div_ceil(ATLAS_TILE_SIZE).max(1);
        let tiles_y = canvas_h.max(1).div_ceil(ATLAS_TILE_SIZE).max(1);
        let entries = (tiles_x as usize) * (tiles_y as usize);
        Self {
            slot_count: count,
            tiles_x,
            tiles_y,
            page_table: vec![PAGE_TABLE_UNMAPPED; entries],
            page_table_dirty: true,
            slots: vec![AtlasSlotState::default(); count as usize],
            frame_counter: 1,
            uploads: 0,
            evictions: 0,
        }
    }

    #[must_use]
    pub const fn slot_count(&self) -> u32 {
        self.slot_count
    }

    #[must_use]
    pub const fn grid_size(&self) -> (u32, u32) {
        (self.tiles_x, self.tiles_y)
    }

    /// Updates grid dimensions and clears all slot assignments when canvas dimensions change.
    pub fn resize_grid(&mut self, canvas_w: u32, canvas_h: u32) {
        let tiles_x = canvas_w.max(1).div_ceil(ATLAS_TILE_SIZE).max(1);
        let tiles_y = canvas_h.max(1).div_ceil(ATLAS_TILE_SIZE).max(1);
        self.tiles_x = tiles_x;
        self.tiles_y = tiles_y;
        let entries = (tiles_x as usize) * (tiles_y as usize);
        self.page_table.clear();
        self.page_table.resize(entries, PAGE_TABLE_UNMAPPED);
        for slot in &mut self.slots {
            *slot = AtlasSlotState::default();
        }
        self.page_table_dirty = true;
    }

    /// Advances the logical frame counter for LRU eviction ordering.
    pub fn begin_frame(&mut self) {
        self.frame_counter = self.frame_counter.saturating_add(1);
    }

    /// Marks all currently resident tiles intersecting `[min_tx..=max_tx, min_ty..=max_ty]`
    /// as used in the current frame so they cannot be evicted while streaming neighboring tiles.
    pub fn touch_visible_rect(&mut self, min_tx: u32, min_ty: u32, max_tx: u32, max_ty: u32) {
        if self.tiles_x == 0 || self.tiles_y == 0 {
            return;
        }
        let x0 = min_tx.min(self.tiles_x - 1);
        let y0 = min_ty.min(self.tiles_y - 1);
        let x1 = max_tx.min(self.tiles_x - 1);
        let y1 = max_ty.min(self.tiles_y - 1);
        if x0 > x1 || y0 > y1 {
            return;
        }
        let now = self.frame_counter;
        for ty in y0..=y1 {
            let row = (ty as usize) * (self.tiles_x as usize);
            for tx in x0..=x1 {
                let slot = self.page_table[row + (tx as usize)];
                if slot != PAGE_TABLE_UNMAPPED {
                    if let Some(entry) = self.slots.get_mut(slot as usize) {
                        entry.last_used_frame = now;
                    }
                }
            }
        }
    }

    /// Marks only the explicit target working-set coordinates as used in the current frame.
    pub fn touch_coords(&mut self, coords: &[(u32, u32)]) {
        if self.tiles_x == 0 || self.tiles_y == 0 {
            return;
        }
        let now = self.frame_counter;
        for &(tx, ty) in coords {
            if tx >= self.tiles_x || ty >= self.tiles_y {
                continue;
            }
            let slot = self.page_table[(ty as usize) * (self.tiles_x as usize) + (tx as usize)];
            if slot != PAGE_TABLE_UNMAPPED {
                if let Some(entry) = self.slots.get_mut(slot as usize) {
                    entry.last_used_frame = now;
                }
            }
        }
    }

    #[must_use]
    pub fn slot_for(&self, tx: u32, ty: u32) -> Option<u32> {
        if tx >= self.tiles_x || ty >= self.tiles_y {
            return None;
        }
        let slot = self.page_table[(ty as usize) * (self.tiles_x as usize) + (tx as usize)];
        (slot != PAGE_TABLE_UNMAPPED).then_some(slot)
    }

    #[must_use]
    pub fn is_resident(&self, tx: u32, ty: u32) -> bool {
        self.slot_for(tx, ty).is_some()
    }

    /// Allocates or reuses an atlas slot for tile `(tx, ty)`, evicting the LRU slot if full.
    ///
    /// Returns `Some((slot_idx, evicted_previous))` or `None` if `(tx, ty)` is out of bounds.
    pub fn allocate_slot(&mut self, tx: u32, ty: u32) -> Option<(u32, bool)> {
        if tx >= self.tiles_x || ty >= self.tiles_y {
            return None;
        }
        let page_idx = (ty as usize) * (self.tiles_x as usize) + (tx as usize);
        let now = self.frame_counter;

        let existing = self.page_table[page_idx];
        if existing != PAGE_TABLE_UNMAPPED {
            if let Some(slot) = self.slots.get_mut(existing as usize) {
                slot.last_used_frame = now;
            }
            self.uploads = self.uploads.saturating_add(1);
            return Some((existing, false));
        }

        let target_idx = if let Some(free_idx) = self.slots.iter().position(|s| s.coord.is_none()) {
            free_idx
        } else {
            self.slots
                .iter()
                .enumerate()
                .min_by_key(|(_, s)| s.last_used_frame)
                .map(|(i, _)| i)?
        };

        let mut evicted_prev = false;
        if let Some((old_tx, old_ty)) = self.slots[target_idx].coord.take() {
            let old_idx = (old_ty as usize) * (self.tiles_x as usize) + (old_tx as usize);
            if old_idx < self.page_table.len() {
                self.page_table[old_idx] = PAGE_TABLE_UNMAPPED;
            }
            self.evictions = self.evictions.saturating_add(1);
            evicted_prev = true;
        }

        let slot_u32 = target_idx as u32;
        self.slots[target_idx] = AtlasSlotState {
            coord: Some((tx, ty)),
            last_used_frame: now,
        };
        self.page_table[page_idx] = slot_u32;
        self.page_table_dirty = true;
        self.uploads = self.uploads.saturating_add(1);
        Some((slot_u32, evicted_prev))
    }

    /// Marks tile `(tx, ty)` as invalid so stale pixels are unmapped in the page table.
    pub fn invalidate_tile(&mut self, tx: u32, ty: u32) {
        if tx >= self.tiles_x || ty >= self.tiles_y {
            return;
        }
        let page_idx = (ty as usize) * (self.tiles_x as usize) + (tx as usize);
        let slot = self.page_table[page_idx];
        if slot != PAGE_TABLE_UNMAPPED {
            self.page_table[page_idx] = PAGE_TABLE_UNMAPPED;
            if let Some(entry) = self.slots.get_mut(slot as usize) {
                *entry = AtlasSlotState::default();
            }
            self.page_table_dirty = true;
        }
    }

    /// Unmaps all tiles across the page table without freeing the underlying GPU array allocation.
    pub fn invalidate_all(&mut self) {
        self.page_table.fill(PAGE_TABLE_UNMAPPED);
        for slot in &mut self.slots {
            *slot = AtlasSlotState::default();
        }
        self.page_table_dirty = true;
    }

    /// Returns the page table slice if modified since the previous flush, clearing the dirty flag.
    pub fn take_page_table_if_dirty(&mut self) -> Option<&[u32]> {
        if self.page_table_dirty {
            self.page_table_dirty = false;
            Some(&self.page_table)
        } else {
            None
        }
    }

    /// Estimates RGBA8 + full mip-chain VRAM size for `slot_count` `256x256` slices.
    #[must_use]
    pub fn atlas_vram_bytes(&self) -> u64 {
        // Sum of 256^2 + 128^2 + ... + 1^2 = 87,381 texels * 4 bytes per slot.
        let mut texels_per_slot = 0u64;
        let mut dim = ATLAS_TILE_SIZE;
        loop {
            texels_per_slot += u64::from(dim) * u64::from(dim);
            if dim <= 1 {
                break;
            }
            dim /= 2;
        }
        texels_per_slot * 4 * u64::from(self.slot_count)
    }

    #[must_use]
    pub fn stats(&self, overview_vram_bytes: u64) -> PhysicalTileAtlasStats {
        let resident_slots = self.slots.iter().filter(|s| s.coord.is_some()).count() as u32;
        PhysicalTileAtlasStats {
            slot_count: self.slot_count,
            resident_slots,
            tiles_x: self.tiles_x,
            tiles_y: self.tiles_y,
            atlas_vram_bytes: self.atlas_vram_bytes(),
            overview_vram_bytes,
            uploads: self.uploads,
            evictions: self.evictions,
            page_table_entries: self.page_table.len() as u32,
        }
    }
}

/// Single tile upload or eviction operation queued for the GPU tile atlas.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TileUploadOp {
    Upload { coord: TileCoord, tile_id: TileId },
    Evict { coord: TileCoord },
}

/// Batched dirty-tile GPU synchronization descriptor emitted at frame boundaries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileUploadBatch {
    pub ops: Vec<TileUploadOp>,
}

/// LRU GPU tile residency manager keeping VRAM bounded on 8K multi-layer canvases.
#[derive(Clone, Debug)]
pub struct TileAtlasManager {
    max_resident_tiles: usize,
    resident: HashMap<(u64, TileCoord), TileId>,
    lru_order: VecDeque<(u64, TileCoord)>,
    eviction_count: usize,
}

impl TileAtlasManager {
    #[must_use]
    pub fn new(max_resident_tiles: usize) -> Self {
        Self {
            max_resident_tiles: max_resident_tiles.max(1),
            resident: HashMap::new(),
            lru_order: VecDeque::new(),
            eviction_count: 0,
        }
    }

    /// Number of tiles currently tracked as GPU-resident.
    #[must_use]
    pub fn resident_count(&self) -> usize {
        self.resident.len()
    }

    /// Total number of LRU evictions performed since creation.
    #[must_use]
    pub const fn eviction_count(&self) -> usize {
        self.eviction_count
    }

    /// Ensures `(layer_id, coord) -> tile_id` is resident and marks it most-recently-used.
    pub fn touch(&mut self, layer_id: u64, coord: TileCoord, tile_id: TileId) -> TileUploadBatch {
        let mut batch = TileUploadBatch::default();
        let key = (layer_id, coord);
        let needs_upload = self.resident.get(&key).copied() != Some(tile_id);

        if needs_upload {
            self.resident.insert(key, tile_id);
            batch.ops.push(TileUploadOp::Upload { coord, tile_id });
        }

        if let Some(pos) = self.lru_order.iter().position(|k| *k == key) {
            self.lru_order.remove(pos);
        }
        self.lru_order.push_back(key);

        while self.resident.len() > self.max_resident_tiles {
            if let Some(evict_key) = self.lru_order.pop_front() {
                if self.resident.remove(&evict_key).is_some() {
                    self.eviction_count += 1;
                    batch.ops.push(TileUploadOp::Evict { coord: evict_key.1 });
                }
            } else {
                break;
            }
        }

        batch
    }
}
