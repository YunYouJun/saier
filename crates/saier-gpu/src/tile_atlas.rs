use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use saier_scene::{TileCoord, TileId};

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
