use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use saier_command::{
    AuthorKind, CommitId, CommitNode, DocumentStore, KernelCommand, StoreCounters,
};
use saier_scene::{
    AdjustmentSpec, Affine2D, BlendMode, ColorProfile, DocumentSnapshot, NodeContent, NodeId, Rect,
    RevisionId, SceneNode, SemanticMeta, TileBuffer, TileCoord, TileEntry, TileId, TilePool,
    TileResidency, VectorStroke, TILE_SIZE,
};

use crate::error::StorageError;

const FORMAT_VERSION: &str = "saier.native.v1";

/// Incremental save statistics returned by [`SaierProjectDb::save_store`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveStats {
    pub total_commits: usize,
    pub written_tiles: usize,
    pub skipped_existing_tiles: usize,
    pub compressed_bytes: usize,
}

/// Persisted timelapse frame row stored inside the `.saier` SQLite project container.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTimelapseFrame {
    pub seq: i64,
    pub commit_id: CommitId,
    pub author: String,
    pub width: u32,
    pub height: u32,
    pub png_bytes: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
struct PersistedMeta {
    format_version: String,
    next_tile_id: u64,
    next_commit_id: u64,
    next_node_id: u64,
    next_stroke_id: u64,
    next_revision_id: u64,
}

#[derive(Serialize, Deserialize)]
struct PersistedSnapshot {
    revision_id: RevisionId,
    root_id: NodeId,
    canvas_size: (u32, u32),
    color_profile: ColorProfile,
    nodes: Vec<PersistedNode>,
}

#[derive(Serialize, Deserialize)]
struct PersistedNode {
    id: NodeId,
    name: String,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    visible: bool,
    opacity: f32,
    blend_mode: BlendMode,
    clipping_mask: bool,
    lock_alpha: bool,
    transform: Affine2D,
    bounds: Rect,
    #[serde(default)]
    mask_tiles: Option<Vec<(TileCoord, TileId)>>,
    #[serde(default = "default_mask_enabled")]
    mask_enabled: bool,
    #[serde(default)]
    watercolor_fringe: f32,
    semantic: SemanticMeta,
    content: PersistedContent,
}

const fn default_mask_enabled() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
enum PersistedContent {
    Group,
    Raster {
        tiles: Vec<(TileCoord, TileId)>,
    },
    Vector {
        strokes: Vec<VectorStroke>,
        cached_tiles: Vec<(TileCoord, TileId)>,
    },
    Adjustment(AdjustmentSpec),
}

/// Content-addressed incremental SQLite + `zstd` project container (`.saier`).
pub struct SaierProjectDb {
    conn: Connection,
}

impl SaierProjectDb {
    /// Opens or creates a `.saier` project database with WAL durability enabled.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS tiles (
                tile_id INTEGER PRIMARY KEY,
                content_hash INTEGER NOT NULL,
                zstd_pixels BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS commits (
                commit_id INTEGER PRIMARY KEY,
                parent_id INTEGER,
                second_parent_id INTEGER,
                label TEXT NOT NULL,
                author_json TEXT NOT NULL,
                command_json TEXT NOT NULL,
                snapshot_json TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS branches (
                name TEXT PRIMARY KEY,
                head_commit_id INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS timelapse_frames (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                commit_id INTEGER NOT NULL,
                author TEXT NOT NULL,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                png_bytes BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS trajectory (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                zstd_blob BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS previews (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                png_bytes BLOB NOT NULL
            );
            ",
        )?;
        Ok(Self { conn })
    }

    /// Incrementally saves `store` into SQLite: already-stored `TileId`s are skipped without re-compression.
    pub fn save_store(&mut self, store: &DocumentStore) -> Result<SaveStats, StorageError> {
        let mut existing_tile_ids = HashSet::new();
        {
            let mut stmt = self.conn.prepare("SELECT tile_id FROM tiles")?;
            let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
            for r in rows {
                existing_tile_ids.insert(r? as u64);
            }
        }

        let tx = self.conn.transaction()?;
        let mut stats = SaveStats::default();

        {
            let mut insert_tile = tx.prepare(
                "INSERT OR IGNORE INTO tiles (tile_id, content_hash, zstd_pixels) VALUES (?1, ?2, ?3)",
            )?;

            for (&tile_id, entry) in store.pool().iter() {
                if existing_tile_ids.contains(&tile_id.0) {
                    stats.skipped_existing_tiles += 1;
                    continue;
                }
                let raw = encode_tile_bytes(&entry.data);
                let compressed = zstd::encode_all(raw.as_slice(), 3)?;
                stats.compressed_bytes += compressed.len();
                insert_tile.execute(params![tile_id.0 as i64, entry.hash as i64, compressed,])?;
                stats.written_tiles += 1;
            }
        }

        {
            let mut upsert_commit = tx.prepare(
                "INSERT OR REPLACE INTO commits
                 (commit_id, parent_id, second_parent_id, label, author_json, command_json, snapshot_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for commit in store.all_commits() {
                let author_json = serde_json::to_string(&commit.author)?;
                let command_json = serde_json::to_string(&commit.command)?;
                let snapshot_json =
                    serde_json::to_string(&to_persisted_snapshot(&commit.snapshot))?;
                upsert_commit.execute(params![
                    commit.id.0 as i64,
                    commit.parent.map(|p| p.0 as i64),
                    commit.second_parent.map(|p| p.0 as i64),
                    commit.label,
                    author_json,
                    command_json,
                    snapshot_json,
                ])?;
                stats.total_commits += 1;
            }
        }

        tx.execute("DELETE FROM branches", [])?;
        {
            let mut insert_branch =
                tx.prepare("INSERT INTO branches (name, head_commit_id) VALUES (?1, ?2)")?;
            for (name, head) in store.branch_heads() {
                insert_branch.execute(params![name, head.0 as i64])?;
            }
        }

        let counters = store.counters();
        let meta = PersistedMeta {
            format_version: FORMAT_VERSION.to_owned(),
            next_tile_id: store.pool().next_id(),
            next_commit_id: counters.next_commit_id,
            next_node_id: counters.next_node_id,
            next_stroke_id: counters.next_stroke_id,
            next_revision_id: counters.next_revision_id,
        };
        let meta_json = serde_json::to_string(&meta)?;
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('project_meta', ?1)",
            params![meta_json],
        )?;

        tx.commit()?;
        Ok(stats)
    }

    /// Loads the complete [`DocumentStore`] (pool, history DAG, branches, counters) from disk.
    pub fn load_store(&self) -> Result<DocumentStore, StorageError> {
        let meta_json: String = self.conn.query_row(
            "SELECT value FROM meta WHERE key = 'project_meta'",
            [],
            |row| row.get(0),
        )?;
        let meta: PersistedMeta = serde_json::from_str(&meta_json)?;
        if meta.format_version != FORMAT_VERSION {
            return Err(StorageError::CorruptData(format!(
                "unsupported format version: {}",
                meta.format_version
            )));
        }

        let mut entries = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT tile_id, content_hash, zstd_pixels FROM tiles")?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)? as u64,
                    row.get::<_, i64>(1)? as u64,
                    row.get::<_, Vec<u8>>(2)?,
                ))
            })?;
            for row in rows {
                let (id, hash, compressed) = row?;
                let raw = zstd::decode_all(compressed.as_slice())?;
                let buf = decode_tile_bytes(&raw)?;
                entries.push(TileEntry {
                    id: TileId(id),
                    hash,
                    residency: TileResidency::CpuResident,
                    data: Arc::new(buf),
                });
            }
        }
        let pool = TilePool::from_entries(meta.next_tile_id, entries);

        let mut commits = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT commit_id, parent_id, second_parent_id, label, author_json, command_json, snapshot_json
                 FROM commits",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)? as u64,
                    row.get::<_, Option<i64>>(1)?.map(|v| CommitId(v as u64)),
                    row.get::<_, Option<i64>>(2)?.map(|v| CommitId(v as u64)),
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                ))
            })?;
            for row in rows {
                let (cid, parent, second_parent, label, author_json, command_json, snapshot_json) =
                    row?;
                let author: AuthorKind = serde_json::from_str(&author_json)?;
                let command: KernelCommand = serde_json::from_str(&command_json)?;
                let persisted_snap: PersistedSnapshot = serde_json::from_str(&snapshot_json)?;
                let snapshot = from_persisted_snapshot(persisted_snap);
                commits.insert(
                    CommitId(cid),
                    CommitNode {
                        id: CommitId(cid),
                        parent,
                        second_parent,
                        label,
                        author,
                        command,
                        snapshot,
                    },
                );
            }
        }

        let mut branches = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT name, head_commit_id FROM branches")?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    CommitId(row.get::<_, i64>(1)? as u64),
                ))
            })?;
            for row in rows {
                let (name, head) = row?;
                branches.insert(name, head);
            }
        }

        Ok(DocumentStore::from_persisted(
            pool,
            commits,
            branches,
            StoreCounters {
                next_commit_id: meta.next_commit_id,
                next_node_id: meta.next_node_id,
                next_stroke_id: meta.next_stroke_id,
                next_revision_id: meta.next_revision_id,
            },
        ))
    }

    /// Appends a rendered timelapse PNG frame into the project's video track table.
    pub fn append_timelapse_frame(
        &mut self,
        commit_id: CommitId,
        author: &str,
        width: u32,
        height: u32,
        png_bytes: &[u8],
    ) -> Result<i64, StorageError> {
        self.conn.execute(
            "INSERT INTO timelapse_frames (commit_id, author, width, height, png_bytes)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                commit_id.0 as i64,
                author,
                width as i64,
                height as i64,
                png_bytes
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Replaces all stored timelapse frames inside a single SQLite transaction.
    pub fn replace_timelapse_frames(
        &mut self,
        frames: &[StoredTimelapseFrame],
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM timelapse_frames", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO timelapse_frames (commit_id, author, width, height, png_bytes)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for f in frames {
                stmt.execute(params![
                    f.commit_id.0 as i64,
                    &f.author,
                    f.width as i64,
                    f.height as i64,
                    &f.png_bytes
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Reads all stored timelapse frames in chronological order.
    pub fn load_timelapse_frames(&self) -> Result<Vec<StoredTimelapseFrame>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT seq, commit_id, author, width, height, png_bytes
             FROM timelapse_frames ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(StoredTimelapseFrame {
                seq: row.get(0)?,
                commit_id: CommitId(row.get::<_, i64>(1)? as u64),
                author: row.get(2)?,
                width: row.get::<_, i64>(3)? as u32,
                height: row.get::<_, i64>(4)? as u32,
                png_bytes: row.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Saves or replaces the zstd-compressed stroke trajectory blob in the `.saier` container.
    pub fn save_trajectory_blob(&mut self, blob: &[u8]) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO trajectory (id, zstd_blob) VALUES (1, ?1)",
            params![blob],
        )?;
        Ok(())
    }

    /// Loads the stored zstd-compressed stroke trajectory blob if present.
    pub fn load_trajectory_blob(&self) -> Result<Option<Vec<u8>>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT zstd_blob FROM trajectory WHERE id = 1")?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            let blob: Vec<u8> = row.get(0)?;
            Ok(Some(blob))
        } else {
            Ok(None)
        }
    }

    /// Saves or replaces the embedded PNG preview thumbnail in the `.saier` container.
    pub fn save_preview_png(
        &mut self,
        width: u32,
        height: u32,
        png_bytes: &[u8],
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO previews (id, width, height, png_bytes) VALUES (1, ?1, ?2, ?3)",
            params![width as i64, height as i64, png_bytes],
        )?;
        Ok(())
    }

    /// Loads the embedded PNG preview thumbnail `(width, height, png_bytes)` if present.
    pub fn load_preview_png(&self) -> Result<Option<(u32, u32, Vec<u8>)>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT width, height, png_bytes FROM previews WHERE id = 1")?;
        let mut rows = stmt.query([])?;
        if let Some(row) = rows.next()? {
            let w: i64 = row.get(0)?;
            let h: i64 = row.get(1)?;
            let bytes: Vec<u8> = row.get(2)?;
            Ok(Some((w.max(0) as u32, h.max(0) as u32, bytes)))
        } else {
            Ok(None)
        }
    }
}

fn encode_tile_bytes(tile: &TileBuffer) -> Vec<u8> {
    let pixels = tile.as_pixels();
    let mut out = Vec::with_capacity(pixels.len() * 8);
    for px in pixels {
        for ch in px {
            out.extend_from_slice(&ch.to_le_bytes());
        }
    }
    out
}

fn decode_tile_bytes(bytes: &[u8]) -> Result<TileBuffer, StorageError> {
    let expected_pixels = (TILE_SIZE as usize) * (TILE_SIZE as usize);
    let expected_bytes = expected_pixels * 8;
    if bytes.len() != expected_bytes {
        return Err(StorageError::CorruptData(format!(
            "tile byte length mismatch: expected {expected_bytes}, got {}",
            bytes.len()
        )));
    }
    let mut pixels = Vec::with_capacity(expected_pixels);
    for chunk in bytes.as_chunks::<8>().0 {
        pixels.push([
            u16::from_le_bytes([chunk[0], chunk[1]]),
            u16::from_le_bytes([chunk[2], chunk[3]]),
            u16::from_le_bytes([chunk[4], chunk[5]]),
            u16::from_le_bytes([chunk[6], chunk[7]]),
        ]);
    }
    TileBuffer::from_raw_pixels(pixels)
        .ok_or_else(|| StorageError::CorruptData("invalid tile buffer pixel count".to_owned()))
}

fn to_persisted_snapshot(snap: &DocumentSnapshot) -> PersistedSnapshot {
    let nodes = snap
        .nodes
        .values()
        .map(|node| PersistedNode {
            id: node.id,
            name: node.name.clone(),
            parent: node.parent,
            children: node.children.clone(),
            visible: node.visible,
            opacity: node.opacity,
            blend_mode: node.blend_mode,
            clipping_mask: node.clipping_mask,
            lock_alpha: node.lock_alpha,
            transform: node.transform,
            bounds: node.bounds,
            mask_tiles: node
                .mask_tiles
                .as_ref()
                .map(|m| m.iter().map(|(&k, &v)| (k, v)).collect()),
            mask_enabled: node.mask_enabled,
            watercolor_fringe: node.watercolor_fringe,
            semantic: node.semantic.clone(),
            content: match &node.content {
                NodeContent::Group => PersistedContent::Group,
                NodeContent::Raster { tiles } => PersistedContent::Raster {
                    tiles: tiles.iter().map(|(&k, &v)| (k, v)).collect(),
                },
                NodeContent::Vector {
                    strokes,
                    cached_tiles,
                } => PersistedContent::Vector {
                    strokes: strokes.as_ref().clone(),
                    cached_tiles: cached_tiles.iter().map(|(&k, &v)| (k, v)).collect(),
                },
                NodeContent::Adjustment(spec) => PersistedContent::Adjustment(spec.clone()),
            },
        })
        .collect();

    PersistedSnapshot {
        revision_id: snap.revision_id,
        root_id: snap.root_id,
        canvas_size: snap.canvas_size,
        color_profile: snap.color_profile,
        nodes,
    }
}

fn from_persisted_snapshot(dto: PersistedSnapshot) -> DocumentSnapshot {
    let mut nodes = BTreeMap::new();
    for pn in dto.nodes {
        let content = match pn.content {
            PersistedContent::Group => NodeContent::Group,
            PersistedContent::Raster { tiles } => NodeContent::Raster {
                tiles: Arc::new(tiles.into_iter().collect()),
            },
            PersistedContent::Vector {
                strokes,
                cached_tiles,
            } => NodeContent::Vector {
                strokes: Arc::new(strokes),
                cached_tiles: Arc::new(cached_tiles.into_iter().collect()),
            },
            PersistedContent::Adjustment(spec) => NodeContent::Adjustment(spec),
        };
        nodes.insert(
            pn.id,
            Arc::new(SceneNode {
                id: pn.id,
                name: pn.name,
                parent: pn.parent,
                children: pn.children,
                visible: pn.visible,
                opacity: pn.opacity,
                blend_mode: pn.blend_mode,
                clipping_mask: pn.clipping_mask,
                lock_alpha: pn.lock_alpha,
                transform: pn.transform,
                bounds: pn.bounds,
                mask_tiles: pn.mask_tiles.map(|v| Arc::new(v.into_iter().collect())),
                mask_enabled: pn.mask_enabled,
                watercolor_fringe: pn.watercolor_fringe,
                semantic: pn.semantic,
                content,
            }),
        );
    }

    DocumentSnapshot {
        revision_id: dto.revision_id,
        root_id: dto.root_id,
        nodes: Arc::new(nodes),
        canvas_size: dto.canvas_size,
        color_profile: dto.color_profile,
    }
}
