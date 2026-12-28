use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use saier_command::{
    AuthorKind, CommitId, CommitNode, DocumentStore, KernelCommand, StoreCounters, StrokeMeta,
    TileDelta, TreeOp, VectorOp,
};
use saier_scene::{
    clamp_watercolor_fringe_radius, AdjustmentSpec, Affine2D, BlendMode, ColorProfile,
    DocumentSnapshot, ImpastoLighting, LayerBlendSpace, LayerPaperTexture, NodeContent, NodeId,
    Rect, RevisionId, RulerLayerSpec, SceneNode, SemanticMeta, TextLayerSpec, TileBuffer,
    TileCoord, TileEntry, TileId, TilePool, TileResidency, VectorPoint, VectorStroke,
    VectorStrokeStyle, VectorStrokeTexture, VectorStrokeTip, DEFAULT_WATERCOLOR_FRINGE_RADIUS,
    LEGACY_WATERCOLOR_FRINGE_RADIUS, TILE_SIZE,
};

use crate::error::StorageError;
use crate::sha256::Sha256;

const FORMAT_VERSION_V3: &str = "saier.native.v3";
const FORMAT_VERSION: &str = "saier.native.v2";
const LEGACY_FORMAT_VERSION: &str = "saier.native.v1";
const MAX_VECTOR_ASSET_DIM: u32 = 4096;
const MAX_VECTOR_ASSET_BYTES: usize = 16 * 1024 * 1024;
const MAX_COMPRESSED_HISTORY_DECODED_BYTES: usize = 256 * 1024 * 1024;

/// Resource budgets enforced when loading untrusted / cloud `.saier` databases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectLoadLimits {
    pub max_canvas_dim: u32,
    pub max_tile_count: usize,
    pub max_total_decoded_bytes: usize,
    pub max_commit_count: usize,
    pub max_vector_asset_count: usize,
    pub max_vector_asset_bytes: usize,
}

impl ProjectLoadLimits {
    /// Conservative budgets sized for remote/cloud `.saier` snapshots.
    #[must_use]
    pub fn cloud_default(max_canvas_dim: u32) -> Self {
        Self {
            max_canvas_dim: max_canvas_dim.max(1024),
            max_tile_count: 8_192,
            max_total_decoded_bytes: 2 * 1024 * 1024 * 1024,
            max_commit_count: 50_000,
            max_vector_asset_count: 10_000,
            max_vector_asset_bytes: 512 * 1024 * 1024,
        }
    }
}

fn zstd_decode_bounded(compressed: &[u8], max_bytes: usize) -> Result<Vec<u8>, StorageError> {
    let decoder = zstd::stream::read::Decoder::new(Cursor::new(compressed))?;
    let limit = (max_bytes as u64).saturating_add(1);
    let mut out = Vec::with_capacity(max_bytes.min(64 * 1024));
    decoder.take(limit).read_to_end(&mut out)?;
    if out.len() > max_bytes {
        return Err(StorageError::CorruptData(format!(
            "compressed payload exceeded {max_bytes}-byte decode limit"
        )));
    }
    Ok(out)
}

fn validated_vector_asset_len(key: &str, width: u32, height: u32) -> Result<usize, String> {
    if width == 0 || height == 0 || width > MAX_VECTOR_ASSET_DIM || height > MAX_VECTOR_ASSET_DIM {
        return Err(format!(
            "invalid dimensions ({width}x{height}) for vector asset '{key}' (max {MAX_VECTOR_ASSET_DIM}x{MAX_VECTOR_ASSET_DIM})"
        ));
    }
    usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .filter(|&bytes| bytes <= MAX_VECTOR_ASSET_BYTES)
        .ok_or_else(|| format!("dimension overflow for vector asset '{key}'"))
}

/// Session-only recovery information, never included in published projects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutosaveMetadata {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_canonical_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_file_fingerprint: Option<(u64, u64)>,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub saved_at_unix_secs: u64,
    pub pid: u32,
    pub tab_id: u64,
}

/// Incremental save statistics returned by [`SaierProjectDb::save_store`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveStats {
    pub total_commits: usize,
    pub written_tiles: usize,
    pub skipped_existing_tiles: usize,
    pub pruned_tiles: usize,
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
    #[serde(default)]
    color_managed: bool,
}

#[derive(Deserialize)]
struct PersistedCommit {
    id: CommitId,
    parent: Option<CommitId>,
    second_parent: Option<CommitId>,
    label: String,
    author: AuthorKind,
    command: PersistedKernelCommand,
    snapshot: PersistedSnapshot,
}

#[derive(Serialize)]
struct PersistedCommitRef<'a> {
    id: CommitId,
    parent: Option<CommitId>,
    second_parent: Option<CommitId>,
    label: &'a str,
    author: &'a AuthorKind,
    command: PersistedKernelCommandRef<'a>,
    snapshot: PersistedSnapshotRef<'a>,
}

#[derive(Deserialize)]
struct PersistedVectorStroke {
    id: u64,
    brush_preset_id: String,
    color: [f32; 4],
    width: f32,
    #[serde(default)]
    opacity: Option<f32>,
    #[serde(default)]
    style: Option<VectorStrokeStyle>,
    #[serde(default)]
    custom_texture_asset: Option<String>,
    #[serde(default)]
    tip_bitmap_asset: Option<String>,
    points: Arc<Vec<VectorPoint>>,
}

#[derive(Serialize)]
struct PersistedVectorStrokeRef<'a> {
    id: u64,
    brush_preset_id: &'a str,
    color: [f32; 4],
    width: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<Cow<'a, VectorStrokeStyle>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_texture_asset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tip_bitmap_asset: Option<String>,
    points: &'a [VectorPoint],
}

#[allow(clippy::enum_variant_names)]
#[derive(Deserialize)]
enum PersistedVectorOp {
    AddStroke(PersistedVectorStroke),
    RemoveStroke { stroke_id: u64 },
    ReplaceStroke(PersistedVectorStroke),
}

#[allow(clippy::enum_variant_names)]
#[derive(Serialize)]
enum PersistedVectorOpRef<'a> {
    AddStroke(PersistedVectorStrokeRef<'a>),
    RemoveStroke { stroke_id: u64 },
    ReplaceStroke(PersistedVectorStrokeRef<'a>),
}

#[derive(Deserialize)]
enum PersistedKernelCommand {
    PatchRasterTiles {
        layer_id: NodeId,
        deltas: Vec<TileDelta>,
        source_meta: Option<StrokeMeta>,
    },
    PatchLayerMaskTiles {
        layer_id: NodeId,
        deltas: Vec<TileDelta>,
    },
    PatchLayerMediaTiles {
        layer_id: NodeId,
        deltas: Vec<TileDelta>,
    },
    MutateVectorStrokes {
        layer_id: NodeId,
        ops: Vec<PersistedVectorOp>,
        tile_deltas: Vec<TileDelta>,
    },
    MutateSceneTree(TreeOp),
    SetCanvasSize {
        width: u32,
        height: u32,
    },
    SetCanvasDpi {
        dpi: f32,
    },
    SetColorProfile {
        color_profile: ColorProfile,
    },
    SetImpastoLighting {
        lighting: ImpastoLighting,
    },
    SetPrintTemplate {
        template: Option<saier_scene::PrintTemplateSpec>,
    },
    Transaction {
        label: String,
        author: AuthorKind,
        commands: Vec<PersistedKernelCommand>,
    },
}

#[derive(Serialize)]
enum PersistedKernelCommandRef<'a> {
    PatchRasterTiles {
        layer_id: NodeId,
        deltas: &'a [TileDelta],
        source_meta: &'a Option<StrokeMeta>,
    },
    PatchLayerMaskTiles {
        layer_id: NodeId,
        deltas: &'a [TileDelta],
    },
    PatchLayerMediaTiles {
        layer_id: NodeId,
        deltas: &'a [TileDelta],
    },
    MutateVectorStrokes {
        layer_id: NodeId,
        ops: Vec<PersistedVectorOpRef<'a>>,
        tile_deltas: &'a [TileDelta],
    },
    MutateSceneTree(&'a TreeOp),
    SetCanvasSize {
        width: u32,
        height: u32,
    },
    SetCanvasDpi {
        dpi: f32,
    },
    SetColorProfile {
        color_profile: &'a ColorProfile,
    },
    SetImpastoLighting {
        lighting: &'a ImpastoLighting,
    },
    SetPrintTemplate {
        template: Option<&'a saier_scene::PrintTemplateSpec>,
    },
    Transaction {
        label: &'a str,
        author: &'a AuthorKind,
        commands: Vec<PersistedKernelCommandRef<'a>>,
    },
}

#[derive(Deserialize)]
struct PersistedSnapshot {
    revision_id: RevisionId,
    root_id: NodeId,
    canvas_size: (u32, u32),
    color_profile: ColorProfile,
    #[serde(default)]
    layer_blend_space: LayerBlendSpace,
    #[serde(default = "default_canvas_dpi")]
    dpi: f32,
    #[serde(default)]
    impasto_lighting: ImpastoLighting,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    print_template: Option<saier_scene::PrintTemplateSpec>,
    nodes: Vec<PersistedNode>,
}

const fn default_canvas_dpi() -> f32 {
    300.0
}

#[derive(Serialize)]
struct PersistedSnapshotRef<'a> {
    revision_id: RevisionId,
    root_id: NodeId,
    canvas_size: (u32, u32),
    color_profile: ColorProfile,
    layer_blend_space: LayerBlendSpace,
    dpi: f32,
    impasto_lighting: ImpastoLighting,
    #[serde(skip_serializing_if = "Option::is_none")]
    print_template: Option<&'a saier_scene::PrintTemplateSpec>,
    nodes: Vec<PersistedNodeRef<'a>>,
}

#[derive(Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    media_tiles: Option<Vec<(TileCoord, TileId)>>,
    #[serde(default = "default_mask_enabled")]
    mask_enabled: bool,
    #[serde(default)]
    watercolor_fringe: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    watercolor_fringe_radius: Option<f32>,
    #[serde(default)]
    locked: bool,
    #[serde(default)]
    selection_source: bool,
    #[serde(default)]
    paper_texture: Option<LayerPaperTexture>,
    semantic: SemanticMeta,
    content: PersistedContent,
}

#[derive(Serialize)]
struct PersistedNodeRef<'a> {
    id: NodeId,
    name: &'a str,
    parent: Option<NodeId>,
    children: &'a [NodeId],
    visible: bool,
    opacity: f32,
    blend_mode: BlendMode,
    clipping_mask: bool,
    lock_alpha: bool,
    transform: Affine2D,
    bounds: Rect,
    mask_tiles: Option<Vec<(TileCoord, TileId)>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    media_tiles: Option<Vec<(TileCoord, TileId)>>,
    mask_enabled: bool,
    watercolor_fringe: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    watercolor_fringe_radius: Option<f32>,
    locked: bool,
    selection_source: bool,
    paper_texture: &'a Option<LayerPaperTexture>,
    semantic: &'a SemanticMeta,
    content: PersistedContentRef<'a>,
}

const fn default_mask_enabled() -> bool {
    true
}

#[derive(Deserialize)]
enum PersistedContent {
    Group,
    Raster {
        tiles: Vec<(TileCoord, TileId)>,
    },
    Vector {
        strokes: Vec<PersistedVectorStroke>,
        cached_tiles: Vec<(TileCoord, TileId)>,
    },
    Adjustment(AdjustmentSpec),
    Text {
        spec: TextLayerSpec,
        cached_tiles: Vec<(TileCoord, TileId)>,
    },
    Ruler(RulerLayerSpec),
}

#[derive(Serialize)]
enum PersistedContentRef<'a> {
    Group,
    Raster {
        tiles: Vec<(TileCoord, TileId)>,
    },
    Vector {
        strokes: Vec<PersistedVectorStrokeRef<'a>>,
        cached_tiles: Vec<(TileCoord, TileId)>,
    },
    Adjustment(&'a AdjustmentSpec),
    Text {
        spec: &'a TextLayerSpec,
        cached_tiles: Vec<(TileCoord, TileId)>,
    },
    Ruler(&'a RulerLayerSpec),
}

struct ReadonlyTempDir(PathBuf);

impl Drop for ReadonlyTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn next_readonly_temp_dir() -> Result<PathBuf, StorageError> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let base = std::env::temp_dir();
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for _ in 0..1024 {
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("saier-ro-{pid}-{nanos}-{seq}"));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(StorageError::Io(err)),
        }
    }
    Err(StorageError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "failed to create an exclusive temporary directory for read-only SQLite open",
    )))
}

fn encode_sqlite_uri_path(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '?' => out.push_str("%3F"),
            '#' => out.push_str("%23"),
            _ => out.push(ch),
        }
    }
    out
}

fn sqlite_immutable_uri_from_raw(raw: &str, is_windows: bool) -> String {
    if is_windows {
        let normalized = raw.replace('\\', "/");
        if let Some(rest) = normalized.strip_prefix("//?/") {
            if rest.len() >= 4 && rest[..4].eq_ignore_ascii_case("unc/") {
                let encoded = encode_sqlite_uri_path(&rest[4..]);
                return format!("file:////{encoded}?immutable=1");
            }
            let encoded = encode_sqlite_uri_path(rest);
            return if encoded.starts_with('/') {
                format!("file://{encoded}?immutable=1")
            } else {
                format!("file:///{encoded}?immutable=1")
            };
        }
        if let Some(unc) = normalized.strip_prefix("//") {
            let encoded = encode_sqlite_uri_path(unc);
            return format!("file:////{encoded}?immutable=1");
        }
        let encoded = encode_sqlite_uri_path(&normalized);
        return if encoded.starts_with('/') {
            format!("file://{encoded}?immutable=1")
        } else {
            format!("file:///{encoded}?immutable=1")
        };
    }

    let encoded = encode_sqlite_uri_path(raw);
    if encoded.starts_with('/') {
        format!("file://{encoded}?immutable=1")
    } else {
        format!("file:///{encoded}?immutable=1")
    }
}

fn sqlite_immutable_uri(path: &Path) -> Option<String> {
    let abs = if path.is_relative() {
        std::env::current_dir().ok()?.join(path)
    } else {
        path.to_path_buf()
    };
    let raw = abs.to_str()?;
    Some(sqlite_immutable_uri_from_raw(raw, cfg!(windows)))
}

/// Content-addressed incremental SQLite + `zstd` project container (`.saier`).
pub struct SaierProjectDb {
    conn: Connection,
    _readonly_temp_dir: Option<ReadonlyTempDir>,
    source_fingerprint: Option<(u64, u64)>,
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
            CREATE TABLE IF NOT EXISTS vector_assets (
                asset_key TEXT PRIMARY KEY,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                zstd_alpha BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                zstd_blob BLOB NOT NULL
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
            CREATE TABLE IF NOT EXISTS staged_trajectories (
                branch TEXT PRIMARY KEY,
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
        Ok(Self {
            conn,
            _readonly_temp_dir: None,
            source_fingerprint: None,
        })
    }

    /// Returns the fingerprint `(total_bytes, fnv1a_64)` bound to the exact snapshot opened
    /// by [`Self::open_readonly`], or `None` if opened via [`Self::open`].
    #[must_use]
    pub const fn source_fingerprint(&self) -> Option<(u64, u64)> {
        self.source_fingerprint
    }

    /// Opens an existing `.saier` project database strictly in read-only mode without
    /// changing journal modes, running schema DDL, or creating WAL/SHM sidecars beside
    /// the original file or any hard-link alias.
    pub fn open_readonly(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open_readonly_inner(path.as_ref(), true)
    }

    /// Opens an existing `.saier` project database read-only without hashing the full file payload.
    /// Intended for fast thumbnail/preview reads where no external-conflict fingerprint baseline is needed.
    pub fn open_readonly_for_preview(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        Self::open_readonly_inner(path.as_ref(), false)
    }

    fn open_readonly_inner(path: &Path, compute_fingerprint: bool) -> Result<Self, StorageError> {
        let mut wal_os = path.as_os_str().to_os_string();
        wal_os.push("-wal");
        let wal_path = PathBuf::from(wal_os);

        if !wal_path.exists() {
            if let Some(uri) = sqlite_immutable_uri(path) {
                for _attempt in 0..3 {
                    let mut file = std::fs::File::open(path)?;
                    let before_ident = file_identity_from_handle(&file)
                        .or_else(|_| canonical_file_identity(path))?;
                    let before_meta = file.metadata()?;
                    let before_len = before_meta.len();
                    let before_mtime = before_meta.modified().ok();
                    let fp = if compute_fingerprint {
                        Some(hash_open_file(&mut file)?)
                    } else {
                        None
                    };
                    drop(file);

                    let conn = Connection::open_with_flags(
                        &uri,
                        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
                            | rusqlite::OpenFlags::SQLITE_OPEN_URI,
                    )?;

                    let after_meta = std::fs::metadata(path)?;
                    let after_ident = canonical_file_identity(path)?;
                    if !wal_path.exists()
                        && after_ident == before_ident
                        && after_meta.len() == before_len
                        && after_meta.modified().ok() == before_mtime
                    {
                        return Ok(Self {
                            conn,
                            _readonly_temp_dir: None,
                            source_fingerprint: fp,
                        });
                    }
                    let _ = conn.close();
                }
                return Err(StorageError::Io(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    format!(
                        "project file '{}' changed concurrently while opening read-only",
                        path.display()
                    ),
                )));
            }
        }

        // Legacy uncheckpointed `-wal` sidecar (or non-UTF-8 URI path): isolate SQLite's
        // WAL/SHM sidecar handling inside a disposable scratch directory so the source
        // directory receives zero sidecar writes.
        let temp_dir = ReadonlyTempDir(next_readonly_temp_dir()?);
        let temp_db = temp_dir.0.join("project.saier");
        std::fs::copy(path, &temp_db)?;
        if wal_path.exists() {
            let temp_wal = temp_dir.0.join("project.saier-wal");
            std::fs::copy(&wal_path, &temp_wal)?;
        }
        let fp = if compute_fingerprint {
            project_file_fingerprint(&temp_db)?
        } else {
            None
        };
        let conn = Connection::open_with_flags(
            &temp_db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Ok(Self {
            conn,
            _readonly_temp_dir: Some(temp_dir),
            source_fingerprint: fp,
        })
    }

    fn table_exists(&self, table_name: &str) -> Result<bool, StorageError> {
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            params![table_name],
            |row| row.get(0),
        )?;
        Ok(exists)
    }

    /// Incrementally saves `store` into SQLite: already-stored `TileId`s with matching content hash
    /// are skipped without re-compression, unreachable tiles are pruned, and the commit DAG is stored
    /// as a single `zstd`-compressed blob.
    pub fn save_store(&mut self, store: &DocumentStore) -> Result<SaveStats, StorageError> {
        self.save_store_incremental(store, true)
    }

    /// Reuse unchanged tiles and prune unreachable data. Autosaves defer compaction.
    pub fn save_store_incremental(
        &mut self,
        store: &DocumentStore,
        allow_vacuum: bool,
    ) -> Result<SaveStats, StorageError> {
        self.save_incremental(store, allow_vacuum, |_| Ok(()))
    }

    /// Publish a single recoverable revision, including both recording streams.
    pub fn save_autosave_bundle_incremental(
        &mut self,
        store: &DocumentStore,
        frames: &[StoredTimelapseFrame],
        trajectory_blob: &[u8],
        meta: &AutosaveMetadata,
    ) -> Result<SaveStats, StorageError> {
        self.save_incremental(store, false, |tx| {
            Self::sync_frames(tx, frames)?;
            Self::write_trajectory(tx, trajectory_blob)?;
            Self::write_autosave_meta(tx, meta)
        })
    }

    fn save_incremental(
        &mut self,
        store: &DocumentStore,
        allow_vacuum: bool,
        finish: impl FnOnce(&Connection) -> Result<(), StorageError>,
    ) -> Result<SaveStats, StorageError> {
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut visited_commits = HashSet::new();
        let mut queue: VecDeque<CommitId> = VecDeque::new();
        for &head in store.branch_heads().values() {
            if visited_commits.insert(head) {
                queue.push_back(head);
            }
        }
        let mut reachable_commits = Vec::new();
        let mut live_tile_ids = HashSet::new();
        while let Some(cid) = queue.pop_front() {
            let Some(node) = store.commit_node(cid) else {
                continue;
            };
            node.snapshot.collect_live_tile_ids(&mut live_tile_ids);
            reachable_commits.push(node);
            if let Some(p) = node.parent {
                if visited_commits.insert(p) {
                    queue.push_back(p);
                }
            }
            if let Some(p2) = node.second_parent {
                if visited_commits.insert(p2) {
                    queue.push_back(p2);
                }
            }
        }
        reachable_commits.sort_by_key(|c| c.id.0);

        let mut sorted_live_tiles: Vec<TileId> = live_tile_ids.iter().copied().collect();
        sorted_live_tiles.sort_by_key(|t| t.0);

        let stored_version = tx
            .query_row(
                "SELECT value FROM meta WHERE key = 'project_meta'",
                [],
                |row| row.get::<_, String>(0),
            )
            .ok()
            .and_then(|raw| serde_json::from_str::<PersistedMeta>(&raw).ok())
            .map(|m| m.format_version);
        let same_format = matches!(
            stored_version.as_deref(),
            Some(FORMAT_VERSION | FORMAT_VERSION_V3)
        );

        let mut existing_asset_keys: HashSet<String> = HashSet::new();
        {
            let mut stmt = tx.prepare("SELECT asset_key FROM vector_assets")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            for r in rows {
                existing_asset_keys.insert(r?);
            }
        }

        let mut existing_tile_ids = Vec::new();
        let mut existing_tile_hashes: HashMap<u64, i64> = HashMap::new();
        {
            let mut stmt = tx.prepare("SELECT tile_id, content_hash FROM tiles")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, i64>(0)? as u64, row.get::<_, i64>(1)?))
            })?;
            for r in rows {
                let (tid, hash) = r?;
                existing_tile_ids.push(tid);
                if same_format {
                    existing_tile_hashes.insert(tid, hash);
                }
            }
        }

        let mut stats = SaveStats::default();

        if !same_format {
            tx.execute("DROP TABLE IF EXISTS commits", [])?;
        }

        {
            let mut insert_tile = tx.prepare(
                "INSERT OR REPLACE INTO tiles (tile_id, content_hash, zstd_pixels) VALUES (?1, ?2, ?3)",
            )?;

            for tile_id in sorted_live_tiles {
                let (hash, _) = store.pool().entry_meta(tile_id).ok_or_else(|| {
                    StorageError::CorruptData(format!("missing live tile {}", tile_id.0))
                })?;
                if existing_tile_hashes.get(&tile_id.0) == Some(&(hash as i64)) {
                    stats.skipped_existing_tiles += 1;
                    continue;
                }
                let data = store.pool().get_unpromoted(tile_id).ok_or_else(|| {
                    StorageError::CorruptData(format!("missing live tile {}", tile_id.0))
                })?;
                let raw = encode_tile_bytes(&data);
                let compressed = zstd::encode_all(raw.as_slice(), 6)?;
                stats.compressed_bytes += compressed.len();
                insert_tile.execute(params![tile_id.0 as i64, hash as i64, compressed])?;
                stats.written_tiles += 1;
            }
        }

        {
            let mut delete_tile = tx.prepare("DELETE FROM tiles WHERE tile_id = ?1")?;
            for existing_id in existing_tile_ids {
                if !live_tile_ids.contains(&TileId(existing_id)) {
                    delete_tile.execute(params![existing_id as i64])?;
                    stats.pruned_tiles += 1;
                }
            }
        }

        stats.total_commits = reachable_commits.len();
        let mut vector_assets = VectorAssetCollector::default();
        let mut history_encoder = zstd::stream::write::Encoder::new(Vec::new(), 6)?;
        for commit in &reachable_commits {
            let commit_ref = PersistedCommitRef {
                id: commit.id,
                parent: commit.parent,
                second_parent: commit.second_parent,
                label: &commit.label,
                author: &commit.author,
                command: to_persisted_command_ref(&commit.command, &mut vector_assets),
                snapshot: to_persisted_snapshot_ref(&commit.snapshot, &mut vector_assets),
            };
            serde_json::to_writer(&mut history_encoder, &commit_ref)?;
            history_encoder.write_all(b"\n")?;
        }
        let history_zstd = history_encoder.finish()?;
        tx.execute(
            "INSERT OR REPLACE INTO history (id, zstd_blob) VALUES (1, ?1)",
            params![history_zstd],
        )?;

        {
            let mut insert_asset = tx.prepare(
                "INSERT OR REPLACE INTO vector_assets (asset_key, width, height, zstd_alpha) VALUES (?1, ?2, ?3, ?4)",
            )?;
            let mut sorted_keys: Vec<&String> = vector_assets.assets.keys().collect();
            sorted_keys.sort();
            for key in &sorted_keys {
                let (width, height, alpha) = &vector_assets.assets[*key];
                let expected = validated_vector_asset_len(key, *width, *height)
                    .map_err(StorageError::InvalidFormat)?;
                if alpha.len() != expected {
                    return Err(StorageError::InvalidFormat(format!(
                        "vector asset '{key}' byte length mismatch: expected {expected}, got {}",
                        alpha.len()
                    )));
                }
            }
            for key in sorted_keys {
                if existing_asset_keys.contains(key) {
                    continue;
                }
                let (width, height, alpha) = &vector_assets.assets[key];
                let compressed = zstd::encode_all(alpha.as_slice(), 6)?;
                stats.compressed_bytes += compressed.len();
                insert_asset.execute(params![
                    key,
                    i64::from(*width),
                    i64::from(*height),
                    compressed
                ])?;
            }
        }
        let mut pruned_vector_assets = 0usize;
        {
            let mut delete_asset = tx.prepare("DELETE FROM vector_assets WHERE asset_key = ?1")?;
            for existing_key in &existing_asset_keys {
                if !vector_assets.assets.contains_key(existing_key) {
                    delete_asset.execute(params![existing_key])?;
                    pruned_vector_assets += 1;
                }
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
        let format_version = if vector_assets.assets.is_empty() {
            FORMAT_VERSION
        } else {
            FORMAT_VERSION_V3
        };
        let meta = PersistedMeta {
            format_version: format_version.to_owned(),
            next_tile_id: store.pool().next_id(),
            next_commit_id: counters.next_commit_id,
            next_node_id: counters.next_node_id,
            next_stroke_id: counters.next_stroke_id,
            next_revision_id: counters.next_revision_id,
            color_managed: true,
        };
        let meta_json = serde_json::to_string(&meta)?;
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('project_meta', ?1)",
            params![meta_json],
        )?;

        finish(&tx)?;
        tx.commit()?;

        if !allow_vacuum {
            return Ok(stats);
        }
        if let Ok(freelist_count) = self
            .conn
            .query_row("PRAGMA freelist_count", [], |row| row.get::<_, i64>(0))
        {
            let page_count = self
                .conn
                .query_row("PRAGMA page_count", [], |row| row.get::<_, i64>(0))
                .unwrap_or(0);
            if freelist_count > 0
                && (stats.pruned_tiles > 0
                    || pruned_vector_assets > 0
                    || freelist_count * 4 >= page_count.max(1))
            {
                let _ = self.conn.execute_batch("VACUUM;");
            }
        }

        Ok(stats)
    }

    /// Loads the complete [`DocumentStore`] (pool, history DAG, branches, counters) from disk.
    pub fn load_store(&self) -> Result<DocumentStore, StorageError> {
        self.load_store_with_limits(None)
    }

    /// Loads [`DocumentStore`] while enforcing strict tile, memory, commit, asset, and canvas budgets.
    pub fn load_store_bounded(
        &self,
        limits: &ProjectLoadLimits,
    ) -> Result<DocumentStore, StorageError> {
        self.load_store_with_limits(Some(limits))
    }

    fn load_store_with_limits(
        &self,
        limits: Option<&ProjectLoadLimits>,
    ) -> Result<DocumentStore, StorageError> {
        let meta_json: String = self.conn.query_row(
            "SELECT value FROM meta WHERE key = 'project_meta'",
            [],
            |row| row.get(0),
        )?;
        let meta: PersistedMeta = serde_json::from_str(&meta_json)?;
        let legacy = meta.format_version == LEGACY_FORMAT_VERSION;
        if !legacy
            && meta.format_version != FORMAT_VERSION
            && meta.format_version != FORMAT_VERSION_V3
        {
            return Err(StorageError::CorruptData(format!(
                "unsupported format version: {}",
                meta.format_version
            )));
        }

        if let Some(lim) = limits {
            let tile_count_raw: i64 =
                self.conn
                    .query_row("SELECT COUNT(*) FROM tiles", [], |row| row.get(0))?;
            let tile_count = usize::try_from(tile_count_raw)
                .map_err(|_| StorageError::CorruptData("negative tile count".to_owned()))?;
            if tile_count > lim.max_tile_count {
                return Err(StorageError::CorruptData(format!(
                    "tile count {tile_count} exceeds limit {}",
                    lim.max_tile_count
                )));
            }
            if tile_count
                .checked_mul((TILE_SIZE as usize) * (TILE_SIZE as usize) * 8)
                .is_none_or(|b| b > lim.max_total_decoded_bytes)
            {
                return Err(StorageError::CorruptData(format!(
                    "declared tile memory for {tile_count} tiles exceeds budget"
                )));
            }
        }

        let max_tile_raw_bytes = (TILE_SIZE as usize) * (TILE_SIZE as usize) * 8;
        let mut cumulative_decoded_bytes: usize = 0;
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
                let raw = zstd_decode_bounded(&compressed, max_tile_raw_bytes)?;
                if let Some(lim) = limits {
                    cumulative_decoded_bytes = cumulative_decoded_bytes
                        .checked_add(raw.len())
                        .ok_or_else(|| {
                            StorageError::CorruptData("decoded tile byte overflow".to_owned())
                        })?;
                    if cumulative_decoded_bytes > lim.max_total_decoded_bytes {
                        return Err(StorageError::CorruptData(format!(
                            "decoded tile memory {cumulative_decoded_bytes} exceeds limit {}",
                            lim.max_total_decoded_bytes
                        )));
                    }
                }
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

        let vector_assets = self.load_vector_assets_with_limits(limits)?;
        let mut inline_intern = HashMap::new();
        let mut commits = if legacy {
            self.load_legacy_commits_with_limits(&vector_assets, &mut inline_intern, limits)?
        } else {
            self.load_compressed_commits_with_limits(&vector_assets, &mut inline_intern, limits)?
        };
        if !meta.color_managed {
            for commit in commits.values_mut() {
                if matches!(
                    commit.snapshot.color_profile,
                    ColorProfile::LinearRgba16 {
                        gamut: saier_scene::ColorGamut::DisplayP3
                    }
                ) {
                    // Older projects stored Display P3 metadata for pixels encoded as sRGB.
                    commit.snapshot.color_profile = ColorProfile::LinearRgba16 {
                        gamut: saier_scene::ColorGamut::Srgb,
                    };
                }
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

        let store = DocumentStore::from_persisted(
            pool,
            commits,
            branches,
            StoreCounters {
                next_commit_id: meta.next_commit_id,
                next_node_id: meta.next_node_id,
                next_stroke_id: meta.next_stroke_id,
                next_revision_id: meta.next_revision_id,
            },
        );
        if let Some(lim) = limits {
            let snap = store.snapshot("main").map_err(|_| {
                StorageError::CorruptData("missing main snapshot in project".to_owned())
            })?;
            let (cw, ch) = snap.canvas_size;
            if cw == 0 || ch == 0 || cw > lim.max_canvas_dim || ch > lim.max_canvas_dim {
                return Err(StorageError::CorruptData(format!(
                    "canvas dimensions {cw}x{ch} exceed limit {}",
                    lim.max_canvas_dim
                )));
            }
        }
        Ok(store)
    }

    fn load_vector_assets_with_limits(
        &self,
        limits: Option<&ProjectLoadLimits>,
    ) -> Result<VectorAssetMap, StorageError> {
        let mut assets = HashMap::new();
        if !self.table_exists("vector_assets")? {
            return Ok(assets);
        }
        if let Some(lim) = limits {
            let asset_count_raw: i64 =
                self.conn
                    .query_row("SELECT COUNT(*) FROM vector_assets", [], |row| row.get(0))?;
            let asset_count = usize::try_from(asset_count_raw)
                .map_err(|_| StorageError::CorruptData("negative vector asset count".to_owned()))?;
            if asset_count > lim.max_vector_asset_count {
                return Err(StorageError::CorruptData(format!(
                    "vector asset count {asset_count} exceeds limit {}",
                    lim.max_vector_asset_count
                )));
            }
        }
        let mut stmt = self
            .conn
            .prepare("SELECT asset_key, width, height, zstd_alpha FROM vector_assets")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Vec<u8>>(3)?,
            ))
        })?;
        let mut cumulative_asset_bytes: usize = 0;
        for row in rows {
            let (key, w_i, h_i, compressed) = row?;
            let width = u32::try_from(w_i).map_err(|_| {
                StorageError::CorruptData(format!("invalid width for vector asset '{key}'"))
            })?;
            let height = u32::try_from(h_i).map_err(|_| {
                StorageError::CorruptData(format!("invalid height for vector asset '{key}'"))
            })?;
            let expected = validated_vector_asset_len(&key, width, height)
                .map_err(StorageError::CorruptData)?;
            if let Some(lim) = limits {
                cumulative_asset_bytes =
                    cumulative_asset_bytes
                        .checked_add(expected)
                        .ok_or_else(|| {
                            StorageError::CorruptData("vector asset byte overflow".to_owned())
                        })?;
                if cumulative_asset_bytes > lim.max_vector_asset_bytes {
                    return Err(StorageError::CorruptData(format!(
                        "vector asset memory {cumulative_asset_bytes} exceeds limit {}",
                        lim.max_vector_asset_bytes
                    )));
                }
            }
            let alpha = zstd_decode_bounded(&compressed, expected)?;
            if alpha.len() != expected {
                return Err(StorageError::CorruptData(format!(
                    "vector asset '{key}' byte length mismatch: expected {expected}, got {}",
                    alpha.len()
                )));
            }
            assets.insert(key, (width, height, Arc::new(alpha)));
        }
        Ok(assets)
    }

    fn load_compressed_commits_with_limits(
        &self,
        vector_assets: &VectorAssetMap,
        inline_intern: &mut VectorAssetMap,
        limits: Option<&ProjectLoadLimits>,
    ) -> Result<HashMap<CommitId, CommitNode>, StorageError> {
        let history_zstd: Vec<u8> =
            self.conn
                .query_row("SELECT zstd_blob FROM history WHERE id = 1", [], |row| {
                    row.get(0)
                })?;
        let history_decoder = zstd::stream::read::Decoder::new(Cursor::new(history_zstd))?;
        let bounded =
            history_decoder.take((MAX_COMPRESSED_HISTORY_DECODED_BYTES as u64).saturating_add(1));
        let mut reader = BufReader::new(bounded);
        let mut total_history_bytes: usize = 0;
        let mut commits = HashMap::new();
        let mut line = String::new();
        loop {
            line.clear();
            let read_bytes = reader.read_line(&mut line)?;
            if read_bytes == 0 {
                break;
            }
            total_history_bytes = total_history_bytes.saturating_add(read_bytes);
            if total_history_bytes > MAX_COMPRESSED_HISTORY_DECODED_BYTES {
                return Err(StorageError::CorruptData(format!(
                    "decoded commit history exceeded {MAX_COMPRESSED_HISTORY_DECODED_BYTES} bytes"
                )));
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(lim) = limits {
                if commits.len() >= lim.max_commit_count {
                    return Err(StorageError::CorruptData(format!(
                        "commit count exceeds limit {}",
                        lim.max_commit_count
                    )));
                }
            }
            let pc: PersistedCommit = serde_json::from_str(trimmed)?;
            commits.insert(
                pc.id,
                CommitNode {
                    id: pc.id,
                    parent: pc.parent,
                    second_parent: pc.second_parent,
                    label: pc.label,
                    author: pc.author,
                    command: from_persisted_command(pc.command, vector_assets, inline_intern)?,
                    snapshot: from_persisted_snapshot(pc.snapshot, vector_assets, inline_intern)?,
                },
            );
        }
        Ok(commits)
    }

    fn load_legacy_commits_with_limits(
        &self,
        vector_assets: &VectorAssetMap,
        inline_intern: &mut VectorAssetMap,
        limits: Option<&ProjectLoadLimits>,
    ) -> Result<HashMap<CommitId, CommitNode>, StorageError> {
        if let Some(lim) = limits {
            let count_raw: i64 =
                self.conn
                    .query_row("SELECT COUNT(*) FROM commits", [], |row| row.get(0))?;
            let count = usize::try_from(count_raw)
                .map_err(|_| StorageError::CorruptData("negative commit count".to_owned()))?;
            if count > lim.max_commit_count {
                return Err(StorageError::CorruptData(format!(
                    "commit count {count} exceeds limit {}",
                    lim.max_commit_count
                )));
            }
        }
        let mut stmt = self.conn.prepare(
            "SELECT commit_id, parent_id, second_parent_id, label, author_json, command_json, snapshot_json
             FROM commits",
        )?;
        let mut rows = stmt.query([])?;
        let mut commits = HashMap::new();
        while let Some(row) = rows.next()? {
            let id = CommitId(row.get::<_, i64>(0)? as u64);
            let snapshot: String = row.get(6)?;
            let author: String = row.get(4)?;
            let command: String = row.get(5)?;
            let persisted_cmd: PersistedKernelCommand = serde_json::from_str(&command)?;
            let persisted_snap: PersistedSnapshot = serde_json::from_str(&snapshot)?;
            commits.insert(
                id,
                CommitNode {
                    id,
                    parent: row.get::<_, Option<i64>>(1)?.map(|id| CommitId(id as u64)),
                    second_parent: row.get::<_, Option<i64>>(2)?.map(|id| CommitId(id as u64)),
                    label: row.get(3)?,
                    author: serde_json::from_str(&author)?,
                    command: from_persisted_command(persisted_cmd, vector_assets, inline_intern)?,
                    snapshot: from_persisted_snapshot(
                        persisted_snap,
                        vector_assets,
                        inline_intern,
                    )?,
                },
            );
        }
        Ok(commits)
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
        Self::insert_frames(&tx, frames)?;
        tx.commit()?;
        Ok(())
    }

    /// Append only the missing suffix unless the timeline was replaced or shortened.
    pub fn sync_timelapse_frames_incremental(
        &mut self,
        frames: &[StoredTimelapseFrame],
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        Self::sync_frames(&tx, frames)?;
        tx.commit()?;
        Ok(())
    }

    fn sync_frames(tx: &Connection, frames: &[StoredTimelapseFrame]) -> Result<(), StorageError> {
        let mut prefix = 0;
        let mut mismatch = None;
        {
            let mut stmt = tx.prepare(
                "SELECT seq, commit_id, author, width, height, png_bytes FROM timelapse_frames ORDER BY seq",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                if let Some(f) = frames.get(prefix) {
                    if row.get::<_, i64>(1)? == f.commit_id.0 as i64
                        && row.get_ref(2)?.as_str().ok() == Some(f.author.as_str())
                        && row.get::<_, u32>(3)? == f.width
                        && row.get::<_, u32>(4)? == f.height
                        && row.get_ref(5)?.as_blob().ok() == Some(f.png_bytes.as_slice())
                    {
                        prefix += 1;
                        continue;
                    }
                }
                mismatch = Some(row.get::<_, i64>(0)?);
                break;
            }
        }
        if let Some(seq) = mismatch {
            tx.execute("DELETE FROM timelapse_frames WHERE seq >= ?1", [seq])?;
        }
        Self::insert_frames(tx, &frames[prefix..])
    }

    /// Store recovery information in a session database.
    pub fn save_autosave_meta(&mut self, meta: &AutosaveMetadata) -> Result<(), StorageError> {
        Self::write_autosave_meta(&self.conn, meta)
    }

    fn write_autosave_meta(tx: &Connection, meta: &AutosaveMetadata) -> Result<(), StorageError> {
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('autosave_meta', ?1)",
            [serde_json::to_string(meta)?],
        )?;
        Ok(())
    }

    /// Legacy projects have no recovery information.
    pub fn load_autosave_meta(&self) -> Result<Option<AutosaveMetadata>, StorageError> {
        if !self.table_exists("meta")? {
            return Ok(None);
        }
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'autosave_meta'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(raw.map(|s| serde_json::from_str(&s)).transpose()?)
    }

    fn insert_frames(tx: &Connection, frames: &[StoredTimelapseFrame]) -> Result<(), StorageError> {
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
        Ok(())
    }

    /// Reads all stored timelapse frames in chronological order.
    pub fn load_timelapse_frames(&self) -> Result<Vec<StoredTimelapseFrame>, StorageError> {
        if !self.table_exists("timelapse_frames")? {
            return Ok(Vec::new());
        }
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
        Self::write_trajectory(&self.conn, blob)
    }

    fn write_trajectory(tx: &Connection, blob: &[u8]) -> Result<(), StorageError> {
        tx.execute(
            "INSERT OR REPLACE INTO trajectory (id, zstd_blob) VALUES (1, ?1)",
            params![blob],
        )?;
        Ok(())
    }

    /// Loads the stored zstd-compressed stroke trajectory blob if present.
    pub fn load_trajectory_blob(&self) -> Result<Option<Vec<u8>>, StorageError> {
        if !self.table_exists("trajectory")? {
            return Ok(None);
        }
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

    /// Replaces staged proposal stroke trajectories stored inside the `.saier` container.
    pub fn replace_staged_trajectories(
        &mut self,
        entries: &[(String, Vec<u8>)],
    ) -> Result<(), StorageError> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM staged_trajectories", [])?;
        {
            let mut stmt =
                tx.prepare("INSERT INTO staged_trajectories (branch, zstd_blob) VALUES (?1, ?2)")?;
            for (branch, blob) in entries {
                stmt.execute(params![branch, blob])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Loads all staged proposal stroke trajectories `(branch, zstd_blob)` stored in the container.
    pub fn load_staged_trajectories(&self) -> Result<Vec<(String, Vec<u8>)>, StorageError> {
        if !self.table_exists("staged_trajectories")? {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT branch, zstd_blob FROM staged_trajectories ORDER BY branch ASC")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Flushes WAL into the main SQLite database file, exits WAL mode cleanly, and closes the connection.
    pub fn checkpoint_and_close(self) -> Result<(), StorageError> {
        checkpoint_and_switch_to_delete_mode(&self.conn)?;
        self.conn.close().map_err(|(_, e)| e)?;
        Ok(())
    }

    /// Safely replaces `destination_path` with a checkpointed `staging_path` SQLite bundle.
    ///
    /// Acquires a [`ProjectWriteLock`] held across SQLite checkpointing and atomic rename so
    /// concurrent project writers cannot race between SQLite close and filesystem publication.
    pub fn replace_project_file_atomically(
        staging_path: &Path,
        destination_path: &Path,
    ) -> Result<(), StorageError> {
        Self::replace_project_file_atomically_checked(staging_path, destination_path, None)
            .map(|_| ())
    }

    /// Safely replaces `destination_path` with `staging_path` after verifying that the
    /// destination still matches `expected_fingerprint` (when provided) under [`ProjectWriteLock`].
    ///
    /// On the same filesystem (Unix), publishes via direct atomic `rename` with zero extra files
    /// created inside the destination directory. Across filesystems (or on Windows to inherit
    /// destination folder ACLs), copies the closed single-file bundle into an exclusive bounded
    /// sibling temp file, `sync_all()`s it, revalidates destination invariants at the commit
    /// boundary, and atomically replaces the target with bounded retry on transient Windows
    /// sharing/lock violations.
    ///
    /// Note: if an existing legacy destination has an uncheckpointed `-wal` sidecar and passes
    /// fingerprint verification, the pre-replace exclusive checkpoint normalizes that destination
    /// before swapping; if the final rename fails afterward, the destination remains intact in
    /// checkpointed `DELETE` journal mode.
    pub fn replace_project_file_atomically_checked(
        staging_path: &Path,
        destination_path: &Path,
        expected_fingerprint: Option<Option<(u64, u64)>>,
    ) -> Result<(u64, u64), StorageError> {
        Self::replace_project_file_atomically_checked_with_identity(
            staging_path,
            destination_path,
            expected_fingerprint,
            None,
        )
    }

    /// Safely replaces `destination_path` with `staging_path` after verifying both
    /// `expected_fingerprint` and (when provided) `expected_identity` under [`ProjectWriteLock`].
    pub fn replace_project_file_atomically_checked_with_identity(
        staging_path: &Path,
        destination_path: &Path,
        expected_fingerprint: Option<Option<(u64, u64)>>,
        expected_identity: Option<&ProjectFileIdentity>,
    ) -> Result<(u64, u64), StorageError> {
        Self::replace_project_file_atomically_internal(
            staging_path,
            destination_path,
            expected_fingerprint,
            expected_identity,
            false,
            None,
        )
    }

    #[doc(hidden)]
    pub fn replace_project_file_atomically_with_test_hook(
        staging_path: &Path,
        destination_path: &Path,
        expected_fingerprint: Option<Option<(u64, u64)>>,
        force_copy_swap: bool,
        before_final_commit_hook: Option<&dyn Fn()>,
    ) -> Result<(u64, u64), StorageError> {
        Self::replace_project_file_atomically_internal(
            staging_path,
            destination_path,
            expected_fingerprint,
            None,
            force_copy_swap,
            before_final_commit_hook,
        )
    }

    fn replace_project_file_atomically_internal(
        staging_path: &Path,
        destination_path: &Path,
        expected_fingerprint: Option<Option<(u64, u64)>>,
        expected_identity: Option<&ProjectFileIdentity>,
        force_copy_swap: bool,
        before_final_commit_hook: Option<&dyn Fn()>,
    ) -> Result<(u64, u64), StorageError> {
        let canonical_dest = resolve_canonical_project_path(destination_path)?;
        flush_file_writable(staging_path)?;
        let staged_fp = hash_single_file(staging_path)?;

        let _write_lock = ProjectWriteLock::try_acquire(&canonical_dest)?;
        verify_expected_destination(&canonical_dest, expected_fingerprint, expected_identity)?;

        let dest_parent = match canonical_dest.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };

        let use_copy_swap = if force_copy_swap || cfg!(windows) {
            true
        } else {
            !is_same_device(staging_path.parent(), Some(dest_parent))
        };

        let mut swap_guard = if use_copy_swap {
            let (guard, mut swap_file) = create_exclusive_sibling_swap_file(dest_parent)?;
            let mut src_file = std::fs::File::open(staging_path)?;
            std::io::copy(&mut src_file, &mut swap_file)?;
            swap_file.sync_all()?;
            drop(swap_file);
            drop(src_file);

            if let Some(hook) = before_final_commit_hook {
                hook();
            }

            check_destination_not_hard_linked(&canonical_dest)?;
            verify_expected_destination(&canonical_dest, expected_fingerprint, expected_identity)?;
            Some(guard)
        } else {
            if let Some(hook) = before_final_commit_hook {
                hook();
            }
            check_destination_not_hard_linked(&canonical_dest)?;
            verify_expected_destination(&canonical_dest, expected_fingerprint, expected_identity)?;
            None
        };

        let mut retry_expected_fp = expected_fingerprint;
        let mut effective_expected_identity = expected_identity.cloned();
        if expected_fingerprint != Some(None) && canonical_dest.exists() {
            let mut wal_os = canonical_dest.as_os_str().to_os_string();
            wal_os.push("-wal");
            let had_wal_sidecar = PathBuf::from(wal_os).exists();

            let conn = run_with_windows_sharing_retry(|| {
                Connection::open_with_flags(
                    &canonical_dest,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
                )
                .map_err(StorageError::Sqlite)
            })?;
            conn.execute_batch(
                "PRAGMA busy_timeout = 0;
                 PRAGMA locking_mode = EXCLUSIVE;
                 BEGIN EXCLUSIVE;",
            )?;
            verify_expected_destination(
                &canonical_dest,
                retry_expected_fp,
                effective_expected_identity.as_ref(),
            )?;
            if effective_expected_identity.is_none() {
                effective_expected_identity = canonical_file_identity(&canonical_dest).ok();
            }
            let current_mode: String =
                conn.query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
            let needs_wal_checkpoint = had_wal_sidecar || current_mode.eq_ignore_ascii_case("wal");
            conn.execute_batch("ROLLBACK;")?;
            if needs_wal_checkpoint {
                checkpoint_and_switch_to_delete_mode(&conn)?;
                // Capture the post-checkpoint fingerprint while SQLite still holds the exclusive
                // lock so a concurrent replacement between close() and rename() cannot become
                // the new expected baseline.
                let post_checkpoint_fp = if retry_expected_fp.is_some() {
                    if let Some(ref exp_id) = effective_expected_identity {
                        let cur_id = canonical_file_identity(&canonical_dest)?;
                        if cur_id != *exp_id {
                            let _ = conn.close();
                            return Err(StorageError::ExternalConflict {
                                path: canonical_dest,
                            });
                        }
                    }
                    #[cfg(unix)]
                    let fp = {
                        let mut handle = std::fs::File::open(&canonical_dest)?;
                        if let Some(ref exp_id) = effective_expected_identity {
                            let h_id = file_identity_from_handle(&handle)?;
                            if h_id != *exp_id {
                                let _ = conn.close();
                                return Err(StorageError::ExternalConflict {
                                    path: canonical_dest,
                                });
                            }
                        }
                        hash_open_file(&mut handle)?
                    };
                    #[cfg(not(unix))]
                    let fp = run_with_windows_sharing_retry(|| {
                        let mut handle = std::fs::File::open(&canonical_dest)?;
                        if let Some(ref exp_id) = effective_expected_identity {
                            let h_id = file_identity_from_handle(&handle)?;
                            if h_id != *exp_id {
                                return Err(StorageError::ExternalConflict {
                                    path: canonical_dest.clone(),
                                });
                            }
                        }
                        hash_open_file(&mut handle)
                    })?;
                    Some(Some(fp))
                } else {
                    None
                };
                conn.close().map_err(|(_, e)| e)?;
                if let Some(fp) = post_checkpoint_fp {
                    retry_expected_fp = Some(fp);
                }
            } else {
                conn.close().map_err(|(_, e)| e)?;
            }
        }

        let publish_src = swap_guard
            .as_ref()
            .map_or(staging_path, |guard| guard.path.as_path());
        apply_destination_unix_permissions(
            staging_path,
            publish_src,
            &canonical_dest,
            swap_guard.is_some(),
        )?;

        let commit_res = if expected_fingerprint == Some(None) {
            publish_no_clobber(publish_src, &canonical_dest)
        } else {
            rename_with_transient_retry(publish_src, &canonical_dest, || {
                check_destination_not_hard_linked(&canonical_dest)?;
                verify_expected_destination(
                    &canonical_dest,
                    retry_expected_fp,
                    effective_expected_identity.as_ref(),
                )
            })
        };

        // Fallback for Linux bind mounts (or similar) where `st_dev` matched but `rename`/`link`
        // returned `CrossesDevices` (`EXDEV`): stage into a sibling file in `dest_parent`.
        if let Err(StorageError::Io(ref io_err)) = commit_res {
            if io_err.kind() == std::io::ErrorKind::CrossesDevices && swap_guard.is_none() {
                let (mut guard, mut swap_file) = create_exclusive_sibling_swap_file(dest_parent)?;
                let mut src_file = std::fs::File::open(staging_path)?;
                std::io::copy(&mut src_file, &mut swap_file)?;
                swap_file.sync_all()?;
                drop(swap_file);
                drop(src_file);

                check_destination_not_hard_linked(&canonical_dest)?;
                verify_expected_destination(&canonical_dest, retry_expected_fp, expected_identity)?;
                apply_destination_unix_permissions(
                    staging_path,
                    &guard.path,
                    &canonical_dest,
                    true,
                )?;
                if expected_fingerprint == Some(None) {
                    publish_no_clobber(&guard.path, &canonical_dest)?;
                } else {
                    rename_with_transient_retry(&guard.path, &canonical_dest, || {
                        check_destination_not_hard_linked(&canonical_dest)?;
                        verify_expected_destination(
                            &canonical_dest,
                            retry_expected_fp,
                            expected_identity,
                        )
                    })?;
                }
                guard.disarm();
                let _ = std::fs::remove_file(staging_path);
                sync_directory_best_effort(dest_parent);
                return Ok(staged_fp);
            }
        }
        commit_res?;

        if let Some(guard) = swap_guard.as_mut() {
            guard.disarm();
            let _ = std::fs::remove_file(staging_path);
        }

        sync_directory_best_effort(dest_parent);
        Ok(staged_fp)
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
        if !self.table_exists("previews")? {
            return Ok(None);
        }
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
    let tile_size = TILE_SIZE as usize;
    let pixel_count = tile_size * tile_size;
    let mut out = vec![0u8; pixel_count * 8];
    for (ch, ch_planes) in out.chunks_exact_mut(pixel_count * 2).enumerate() {
        let (hi_plane, lo_plane) = ch_planes.split_at_mut(pixel_count);
        for (px_row, (hi_row, lo_row)) in pixels.chunks_exact(tile_size).zip(
            hi_plane
                .chunks_exact_mut(tile_size)
                .zip(lo_plane.chunks_exact_mut(tile_size)),
        ) {
            let mut prev = 0u16;
            for ((&px, hi), lo) in px_row.iter().zip(hi_row.iter_mut()).zip(lo_row.iter_mut()) {
                let val = px[ch];
                let delta = val.wrapping_sub(prev);
                prev = val;
                *hi = (delta >> 8) as u8;
                *lo = (delta & 0xFF) as u8;
            }
        }
    }
    out
}

fn decode_tile_bytes(bytes: &[u8]) -> Result<TileBuffer, StorageError> {
    let tile_size = TILE_SIZE as usize;
    let expected_pixels = tile_size * tile_size;
    let expected_bytes = expected_pixels * 8;
    if bytes.len() != expected_bytes {
        return Err(StorageError::CorruptData(format!(
            "tile byte length mismatch: expected {expected_bytes}, got {}",
            bytes.len()
        )));
    }
    let mut pixels = vec![[0u16; 4]; expected_pixels];
    for (ch, ch_planes) in bytes.chunks_exact(expected_pixels * 2).enumerate() {
        let (hi_plane, lo_plane) = ch_planes.split_at(expected_pixels);
        for (px_row, (hi_row, lo_row)) in pixels.chunks_exact_mut(tile_size).zip(
            hi_plane
                .chunks_exact(tile_size)
                .zip(lo_plane.chunks_exact(tile_size)),
        ) {
            let mut prev = 0u16;
            for ((px, &hi), &lo) in px_row.iter_mut().zip(hi_row.iter()).zip(lo_row.iter()) {
                let delta = u16::from_le_bytes([lo, hi]);
                prev = prev.wrapping_add(delta);
                px[ch] = prev;
            }
        }
    }
    TileBuffer::from_raw_pixels(pixels)
        .ok_or_else(|| StorageError::CorruptData("invalid tile buffer pixel count".to_owned()))
}

type VectorAssetMap = HashMap<String, (u32, u32, Arc<Vec<u8>>)>;
type VectorAssetPtrKey = (usize, usize, u32, u32);
type VectorAssetPtrCache = HashMap<VectorAssetPtrKey, (Arc<Vec<u8>>, String)>;

#[derive(Default)]
struct VectorAssetCollector {
    assets: VectorAssetMap,
    ptr_cache: VectorAssetPtrCache,
    #[cfg(test)]
    hash_computations: usize,
}

impl VectorAssetCollector {
    fn intern(&mut self, width: u32, height: u32, alpha: &Arc<Vec<u8>>) -> String {
        let ptr_key = (Arc::as_ptr(alpha) as usize, alpha.len(), width, height);
        if let Some((cached_arc, key)) = self.ptr_cache.get(&ptr_key) {
            if Arc::ptr_eq(cached_arc, alpha) {
                return key.clone();
            }
        }
        #[cfg(test)]
        {
            self.hash_computations += 1;
        }
        let (key, _) = intern_vector_asset_entry(&mut self.assets, width, height, alpha);
        self.ptr_cache
            .insert(ptr_key, (Arc::clone(alpha), key.clone()));
        key
    }
}

fn compute_vector_asset_key(width: u32, height: u32, alpha: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(&width.to_le_bytes());
    hasher.update(&height.to_le_bytes());
    hasher.update(alpha);
    format!("{width}x{height}:{}", hasher.finalize_hex())
}

fn intern_vector_asset_entry(
    map: &mut VectorAssetMap,
    width: u32,
    height: u32,
    alpha: &Arc<Vec<u8>>,
) -> (String, Arc<Vec<u8>>) {
    let base = compute_vector_asset_key(width, height, alpha);
    let mut key = base.clone();
    let mut suffix = 1usize;
    while let Some((ew, eh, existing)) = map.get(&key) {
        if *ew == width
            && *eh == height
            && (Arc::ptr_eq(existing, alpha) || existing.as_slice() == alpha.as_slice())
        {
            return (key, Arc::clone(existing));
        }
        key = format!("{base}-{suffix}");
        suffix += 1;
    }
    let shared = Arc::clone(alpha);
    map.insert(key.clone(), (width, height, Arc::clone(&shared)));
    (key, shared)
}

fn to_persisted_vector_stroke_ref<'a>(
    stroke: &'a VectorStroke,
    assets: &mut VectorAssetCollector,
) -> PersistedVectorStrokeRef<'a> {
    let mut custom_texture_asset = None;
    let mut tip_bitmap_asset = None;
    let style = match &stroke.style {
        Some(st) => {
            let has_bitmap_tip = matches!(st.tip, Some(VectorStrokeTip::Bitmap { .. }));
            if st.custom_texture.is_some() || has_bitmap_tip {
                let mut stripped = st.clone();
                if let Some(tex) = stripped.custom_texture.take() {
                    custom_texture_asset = Some(assets.intern(tex.width, tex.height, &tex.alpha));
                }
                if let Some(VectorStrokeTip::Bitmap {
                    width,
                    height,
                    alpha,
                }) = stripped.tip.as_ref()
                {
                    tip_bitmap_asset = Some(assets.intern(*width, *height, alpha));
                    stripped.tip = None;
                }
                (!stripped.is_default()).then_some(Cow::Owned(stripped))
            } else {
                Some(Cow::Borrowed(st))
            }
        }
        None => None,
    };
    PersistedVectorStrokeRef {
        id: stroke.id,
        brush_preset_id: &stroke.brush_preset_id,
        color: stroke.color,
        width: stroke.width,
        opacity: stroke.opacity,
        style,
        custom_texture_asset,
        tip_bitmap_asset,
        points: stroke.points.as_slice(),
    }
}

fn from_persisted_vector_stroke(
    ps: PersistedVectorStroke,
    assets: &VectorAssetMap,
    inline_intern: &mut VectorAssetMap,
) -> Result<VectorStroke, StorageError> {
    let mut style = ps.style;
    if let Some(key) = ps.custom_texture_asset {
        let (width, height, alpha) = assets
            .get(&key)
            .ok_or_else(|| StorageError::CorruptData(format!("missing vector asset '{key}'")))?;
        style
            .get_or_insert_with(VectorStrokeStyle::default)
            .custom_texture = Some(VectorStrokeTexture {
            width: *width,
            height: *height,
            alpha: Arc::clone(alpha),
        });
    } else if let Some(ref mut tex) = style.as_mut().and_then(|s| s.custom_texture.as_mut()) {
        let (_, shared) =
            intern_vector_asset_entry(inline_intern, tex.width, tex.height, &tex.alpha);
        tex.alpha = shared;
    }

    if let Some(key) = ps.tip_bitmap_asset {
        let (width, height, alpha) = assets
            .get(&key)
            .ok_or_else(|| StorageError::CorruptData(format!("missing vector asset '{key}'")))?;
        style.get_or_insert_with(VectorStrokeStyle::default).tip = Some(VectorStrokeTip::Bitmap {
            width: *width,
            height: *height,
            alpha: Arc::clone(alpha),
        });
    } else if let Some(VectorStrokeTip::Bitmap {
        width,
        height,
        alpha,
    }) = style.as_mut().and_then(|s| s.tip.as_mut())
    {
        let (_, shared) = intern_vector_asset_entry(inline_intern, *width, *height, alpha);
        *alpha = shared;
    }

    Ok(VectorStroke {
        id: ps.id,
        brush_preset_id: ps.brush_preset_id,
        color: ps.color,
        width: ps.width,
        opacity: ps.opacity,
        style,
        points: ps.points,
    })
}

fn to_persisted_command_ref<'a>(
    cmd: &'a KernelCommand,
    assets: &mut VectorAssetCollector,
) -> PersistedKernelCommandRef<'a> {
    match cmd {
        KernelCommand::PatchRasterTiles {
            layer_id,
            deltas,
            source_meta,
        } => PersistedKernelCommandRef::PatchRasterTiles {
            layer_id: *layer_id,
            deltas,
            source_meta,
        },
        KernelCommand::PatchLayerMaskTiles { layer_id, deltas } => {
            PersistedKernelCommandRef::PatchLayerMaskTiles {
                layer_id: *layer_id,
                deltas,
            }
        }
        KernelCommand::PatchLayerMediaTiles { layer_id, deltas } => {
            PersistedKernelCommandRef::PatchLayerMediaTiles {
                layer_id: *layer_id,
                deltas,
            }
        }
        KernelCommand::MutateVectorStrokes {
            layer_id,
            ops,
            tile_deltas,
        } => PersistedKernelCommandRef::MutateVectorStrokes {
            layer_id: *layer_id,
            ops: ops
                .iter()
                .map(|op| match op {
                    VectorOp::AddStroke(s) => {
                        PersistedVectorOpRef::AddStroke(to_persisted_vector_stroke_ref(s, assets))
                    }
                    VectorOp::RemoveStroke { stroke_id } => PersistedVectorOpRef::RemoveStroke {
                        stroke_id: *stroke_id,
                    },
                    VectorOp::ReplaceStroke(s) => PersistedVectorOpRef::ReplaceStroke(
                        to_persisted_vector_stroke_ref(s, assets),
                    ),
                })
                .collect(),
            tile_deltas,
        },
        KernelCommand::MutateSceneTree(op) => PersistedKernelCommandRef::MutateSceneTree(op),
        KernelCommand::SetCanvasSize { width, height } => {
            PersistedKernelCommandRef::SetCanvasSize {
                width: *width,
                height: *height,
            }
        }
        KernelCommand::SetCanvasDpi { dpi } => {
            PersistedKernelCommandRef::SetCanvasDpi { dpi: *dpi }
        }
        KernelCommand::SetColorProfile { color_profile } => {
            PersistedKernelCommandRef::SetColorProfile { color_profile }
        }
        KernelCommand::SetImpastoLighting { lighting } => {
            PersistedKernelCommandRef::SetImpastoLighting { lighting }
        }
        KernelCommand::SetPrintTemplate { template } => {
            PersistedKernelCommandRef::SetPrintTemplate {
                template: template.as_ref(),
            }
        }
        KernelCommand::Transaction {
            label,
            author,
            commands,
        } => PersistedKernelCommandRef::Transaction {
            label,
            author,
            commands: commands
                .iter()
                .map(|c| to_persisted_command_ref(c, assets))
                .collect(),
        },
    }
}

fn from_persisted_command(
    cmd: PersistedKernelCommand,
    assets: &VectorAssetMap,
    inline_intern: &mut VectorAssetMap,
) -> Result<KernelCommand, StorageError> {
    Ok(match cmd {
        PersistedKernelCommand::PatchRasterTiles {
            layer_id,
            deltas,
            source_meta,
        } => KernelCommand::PatchRasterTiles {
            layer_id,
            deltas,
            source_meta,
        },
        PersistedKernelCommand::PatchLayerMaskTiles { layer_id, deltas } => {
            KernelCommand::PatchLayerMaskTiles { layer_id, deltas }
        }
        PersistedKernelCommand::PatchLayerMediaTiles { layer_id, deltas } => {
            KernelCommand::PatchLayerMediaTiles { layer_id, deltas }
        }
        PersistedKernelCommand::MutateVectorStrokes {
            layer_id,
            ops,
            tile_deltas,
        } => {
            let mut decoded_ops = Vec::with_capacity(ops.len());
            for op in ops {
                decoded_ops.push(match op {
                    PersistedVectorOp::AddStroke(ps) => VectorOp::AddStroke(
                        from_persisted_vector_stroke(ps, assets, inline_intern)?,
                    ),
                    PersistedVectorOp::RemoveStroke { stroke_id } => {
                        VectorOp::RemoveStroke { stroke_id }
                    }
                    PersistedVectorOp::ReplaceStroke(ps) => VectorOp::ReplaceStroke(
                        from_persisted_vector_stroke(ps, assets, inline_intern)?,
                    ),
                });
            }
            KernelCommand::MutateVectorStrokes {
                layer_id,
                ops: decoded_ops,
                tile_deltas,
            }
        }
        PersistedKernelCommand::MutateSceneTree(op) => KernelCommand::MutateSceneTree(op),
        PersistedKernelCommand::SetCanvasSize { width, height } => {
            KernelCommand::SetCanvasSize { width, height }
        }
        PersistedKernelCommand::SetCanvasDpi { dpi } => KernelCommand::SetCanvasDpi { dpi },
        PersistedKernelCommand::SetColorProfile { color_profile } => {
            KernelCommand::SetColorProfile { color_profile }
        }
        PersistedKernelCommand::SetImpastoLighting { lighting } => {
            KernelCommand::SetImpastoLighting { lighting }
        }
        PersistedKernelCommand::SetPrintTemplate { template } => {
            KernelCommand::SetPrintTemplate { template }
        }
        PersistedKernelCommand::Transaction {
            label,
            author,
            commands,
        } => {
            let mut decoded_cmds = Vec::with_capacity(commands.len());
            for sub in commands {
                decoded_cmds.push(from_persisted_command(sub, assets, inline_intern)?);
            }
            KernelCommand::Transaction {
                label,
                author,
                commands: decoded_cmds,
            }
        }
    })
}

fn to_persisted_snapshot_ref<'a>(
    snap: &'a DocumentSnapshot,
    assets: &mut VectorAssetCollector,
) -> PersistedSnapshotRef<'a> {
    let nodes = snap
        .nodes
        .values()
        .map(|node| PersistedNodeRef {
            id: node.id,
            name: &node.name,
            parent: node.parent,
            children: &node.children,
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
            media_tiles: node
                .media_tiles
                .as_ref()
                .map(|m| m.iter().map(|(&k, &v)| (k, v)).collect()),
            mask_enabled: node.mask_enabled,
            watercolor_fringe: node.watercolor_fringe,
            watercolor_fringe_radius: Some(clamp_watercolor_fringe_radius(
                node.watercolor_fringe_radius,
            )),
            locked: node.locked,
            selection_source: node.selection_source,
            paper_texture: &node.paper_texture,
            semantic: &node.semantic,
            content: match &node.content {
                NodeContent::Group => PersistedContentRef::Group,
                NodeContent::Raster { tiles } => PersistedContentRef::Raster {
                    tiles: tiles.iter().map(|(&k, &v)| (k, v)).collect(),
                },
                NodeContent::Vector {
                    strokes,
                    cached_tiles,
                } => PersistedContentRef::Vector {
                    strokes: strokes
                        .iter()
                        .map(|s| to_persisted_vector_stroke_ref(s, assets))
                        .collect(),
                    cached_tiles: cached_tiles.iter().map(|(&k, &v)| (k, v)).collect(),
                },
                NodeContent::Adjustment(spec) => PersistedContentRef::Adjustment(spec),
                NodeContent::Text { spec, cached_tiles } => PersistedContentRef::Text {
                    spec,
                    cached_tiles: cached_tiles.iter().map(|(&k, &v)| (k, v)).collect(),
                },
                NodeContent::Ruler(spec) => PersistedContentRef::Ruler(spec),
            },
        })
        .collect();

    PersistedSnapshotRef {
        revision_id: snap.revision_id,
        root_id: snap.root_id,
        canvas_size: snap.canvas_size,
        color_profile: snap.color_profile,
        layer_blend_space: snap.layer_blend_space,
        dpi: snap.dpi,
        impasto_lighting: snap.impasto_lighting,
        print_template: snap.print_template.as_ref(),
        nodes,
    }
}

fn from_persisted_snapshot(
    dto: PersistedSnapshot,
    assets: &VectorAssetMap,
    inline_intern: &mut VectorAssetMap,
) -> Result<DocumentSnapshot, StorageError> {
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
            } => {
                let mut decoded_strokes = Vec::with_capacity(strokes.len());
                for ps in strokes {
                    decoded_strokes.push(from_persisted_vector_stroke(ps, assets, inline_intern)?);
                }
                NodeContent::Vector {
                    strokes: Arc::new(decoded_strokes),
                    cached_tiles: Arc::new(cached_tiles.into_iter().collect()),
                }
            }
            PersistedContent::Adjustment(spec) => NodeContent::Adjustment(spec),
            PersistedContent::Text { spec, cached_tiles } => NodeContent::Text {
                spec,
                cached_tiles: Arc::new(cached_tiles.into_iter().collect()),
            },
            PersistedContent::Ruler(spec) => NodeContent::Ruler(spec),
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
                media_tiles: pn.media_tiles.map(|v| Arc::new(v.into_iter().collect())),
                mask_enabled: pn.mask_enabled,
                watercolor_fringe: pn.watercolor_fringe,
                watercolor_fringe_radius: pn
                    .watercolor_fringe_radius
                    .map(clamp_watercolor_fringe_radius)
                    .unwrap_or_else(|| {
                        if pn.watercolor_fringe > 0.001 {
                            LEGACY_WATERCOLOR_FRINGE_RADIUS
                        } else {
                            DEFAULT_WATERCOLOR_FRINGE_RADIUS
                        }
                    }),
                locked: pn.locked,
                selection_source: pn.selection_source,
                paper_texture: pn.paper_texture,
                semantic: pn.semantic,
                content,
            }),
        );
    }

    Ok(DocumentSnapshot {
        revision_id: dto.revision_id,
        root_id: dto.root_id,
        nodes: Arc::new(nodes),
        canvas_size: dto.canvas_size,
        color_profile: dto.color_profile,
        layer_blend_space: dto.layer_blend_space,
        dpi: dto.dpi,
        impasto_lighting: dto.impasto_lighting,
        print_template: dto.print_template,
    })
}

/// Resolves symlinks (including dangling destination symlinks) and relative segments to
/// the canonical project file path so all writers share one lock and I/O target.
pub fn resolve_canonical_project_path(path: &Path) -> Result<std::path::PathBuf, StorageError> {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return Ok(canonical);
    }

    let mut cur = path.to_path_buf();
    let mut hops = 0usize;
    loop {
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                hops += 1;
                if hops > 40 {
                    return Err(StorageError::Io(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!(
                            "too many levels of symbolic links while resolving '{}'",
                            path.display()
                        ),
                    )));
                }
                let target = std::fs::read_link(&cur)?;
                cur = if target.is_absolute() {
                    target
                } else {
                    match cur.parent() {
                        Some(parent) if !parent.as_os_str().is_empty() => parent.join(target),
                        _ => target,
                    }
                };
                if let Ok(canonical) = std::fs::canonicalize(&cur) {
                    return Ok(canonical);
                }
            }
            _ => break,
        }
    }

    let abs_cur = if cur.is_absolute() {
        cur
    } else {
        std::env::current_dir()?.join(cur)
    };
    let mut existing = abs_cur.as_path();
    let mut tail_components: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        if let Some(name) = existing.file_name() {
            tail_components.push(name.to_os_string());
        }
        match existing.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => existing = parent,
            _ => break,
        }
    }
    let mut resolved = std::fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
    for comp in tail_components.into_iter().rev() {
        resolved.push(comp);
    }
    Ok(resolved)
}

/// Stable filesystem identity for deduplicating project save destinations across symlinks,
/// relative paths, Unix inodes, and Windows NTFS file indices.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ProjectFileIdentity {
    #[cfg(unix)]
    UnixInode {
        dev: u64,
        ino: u64,
    },
    #[cfg(windows)]
    WindowsFileIndex {
        volume_serial: u32,
        file_index: u64,
    },
    CanonicalPath(std::path::PathBuf),
}

#[cfg(windows)]
mod win_file_id {
    use std::ffi::c_void;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use std::path::Path;

    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ByHandleFileInformation {
        dw_file_attributes: u32,
        ft_creation_time: FileTime,
        ft_last_access_time: FileTime,
        ft_last_write_time: FileTime,
        dw_volume_serial_number: u32,
        n_file_size_high: u32,
        n_file_size_low: u32,
        n_number_of_links: u32,
        n_file_index_high: u32,
        n_file_index_low: u32,
    }

    extern "system" {
        fn GetFileInformationByHandle(
            h_file: *mut c_void,
            lp_file_information: *mut ByHandleFileInformation,
        ) -> i32;
    }

    pub fn query_file_identity(path: &Path) -> std::io::Result<(u32, u64, u32)> {
        let file = OpenOptions::new().access_mode(0).open(path)?;
        query_file_identity_from_handle(&file)
    }

    pub fn query_file_identity_from_handle(
        file: &std::fs::File,
    ) -> std::io::Result<(u32, u64, u32)> {
        let mut info = ByHandleFileInformation::default();
        // SAFETY: `file.as_raw_handle()` is valid while `file` is open and `info` is stack-allocated.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let file_index =
            (u64::from(info.n_file_index_high) << 32) | u64::from(info.n_file_index_low);
        Ok((
            info.dw_volume_serial_number,
            file_index,
            info.n_number_of_links,
        ))
    }
}

/// Returns a stable filesystem identity directly from an already-open `file` handle
/// (`fstat` on Unix or `GetFileInformationByHandle` on Windows), failing closed without path fallback.
pub fn file_identity_from_handle(
    file: &std::fs::File,
) -> Result<ProjectFileIdentity, StorageError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let meta = file.metadata()?;
        Ok(ProjectFileIdentity::UnixInode {
            dev: meta.dev(),
            ino: meta.ino(),
        })
    }
    #[cfg(windows)]
    {
        let (volume_serial, file_index, _) =
            win_file_id::query_file_identity_from_handle(file).map_err(StorageError::Io)?;
        Ok(ProjectFileIdentity::WindowsFileIndex {
            volume_serial,
            file_index,
        })
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = file;
        Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "handle-based file identity unsupported on this platform",
        )))
    }
}

/// Resolves symlinks and returns a stable filesystem identity for `path` (using `(dev, ino)`
/// on Unix or `(volume_serial, file_index)` on Windows when the file exists so hard-linked aliases match identically).
pub fn canonical_file_identity(path: &Path) -> Result<ProjectFileIdentity, StorageError> {
    let canonical = resolve_canonical_project_path(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if let Ok(meta) = std::fs::metadata(&canonical) {
            return Ok(ProjectFileIdentity::UnixInode {
                dev: meta.dev(),
                ino: meta.ino(),
            });
        }
    }
    #[cfg(windows)]
    {
        if let Ok(meta) = std::fs::metadata(&canonical) {
            if meta.is_file() {
                if let Ok((volume_serial, file_index, _)) =
                    win_file_id::query_file_identity(&canonical)
                {
                    return Ok(ProjectFileIdentity::WindowsFileIndex {
                        volume_serial,
                        file_index,
                    });
                }
            }
        }
    }
    Ok(ProjectFileIdentity::CanonicalPath(canonical))
}

/// Returns `true` when `path` resolves to an existing regular file with multiple hard links.
#[must_use]
pub fn is_hard_linked_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let target = resolve_canonical_project_path(path).unwrap_or_else(|_| path.to_path_buf());
        std::fs::metadata(&target).is_ok_and(|meta| meta.is_file() && meta.nlink() > 1)
    }
    #[cfg(windows)]
    {
        let target = resolve_canonical_project_path(path).unwrap_or_else(|_| path.to_path_buf());
        std::fs::metadata(&target).is_ok_and(|meta| meta.is_file())
            && win_file_id::query_file_identity(&target)
                .is_ok_and(|(_, _, link_count)| link_count > 1)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        false
    }
}

fn check_destination_not_hard_linked(canonical: &Path) -> Result<(), StorageError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if let Ok(meta) = std::fs::metadata(canonical) {
            if meta.is_file() && meta.nlink() > 1 {
                return Err(StorageError::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!(
                        "refusing to write hard-linked SQLite project '{}' (nlink={}); save to a separate file instead",
                        canonical.display(),
                        meta.nlink()
                    ),
                )));
            }
        }
    }
    #[cfg(windows)]
    {
        match std::fs::metadata(canonical) {
            Ok(meta) if meta.is_file() => {
                let (_, _, link_count) =
                    win_file_id::query_file_identity(canonical).map_err(StorageError::Io)?;
                if link_count > 1 {
                    return Err(StorageError::Io(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!(
                            "refusing to write hard-linked SQLite project '{}' (links={}); save to a separate file instead",
                            canonical.display(),
                            link_count
                        ),
                    )));
                }
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(StorageError::Io(err)),
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = canonical;
    }
    Ok(())
}

fn fnv1a_hash_reader(
    file: &mut std::fs::File,
    hash: &mut u64,
    total_bytes: &mut u64,
) -> Result<(), StorageError> {
    use std::io::Read as _;
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        *total_bytes = total_bytes.saturating_add(n as u64);
        for &b in &buf[..n] {
            *hash ^= u64::from(b);
            *hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    Ok(())
}

fn hash_open_file(file: &mut std::fs::File) -> Result<(u64, u64), StorageError> {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut total_bytes: u64 = 0;
    fnv1a_hash_reader(file, &mut hash, &mut total_bytes)?;
    Ok((total_bytes, hash))
}

fn hash_single_file(path: &Path) -> Result<(u64, u64), StorageError> {
    let mut file = std::fs::File::open(path)?;
    hash_open_file(&mut file)
}

/// Computes `(total_bytes, fnv1a_64)` over a `.saier` database file and its `-wal` sidecar (if any),
/// returning `Ok(None)` when the canonical destination does not exist.
pub fn project_file_fingerprint(path: &Path) -> Result<Option<(u64, u64)>, StorageError> {
    let canonical = resolve_canonical_project_path(path)?;
    if !canonical.exists() {
        return Ok(None);
    }

    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut total_bytes: u64 = 0;

    let mut db_file = std::fs::File::open(&canonical)?;
    fnv1a_hash_reader(&mut db_file, &mut hash, &mut total_bytes)?;
    drop(db_file);

    let mut wal_os = canonical.as_os_str().to_os_string();
    wal_os.push("-wal");
    let wal_path = PathBuf::from(wal_os);
    if wal_path.is_file() {
        let mut wal_file = std::fs::File::open(&wal_path)?;
        fnv1a_hash_reader(&mut wal_file, &mut hash, &mut total_bytes)?;
    }

    Ok(Some((total_bytes, hash)))
}

fn verify_expected_destination(
    canonical_dest: &Path,
    expected_fingerprint: Option<Option<(u64, u64)>>,
    expected_identity: Option<&ProjectFileIdentity>,
) -> Result<(), StorageError> {
    if let Some(expected_id) = expected_identity {
        if !canonical_dest.exists() {
            return Err(StorageError::ExternalConflict {
                path: canonical_dest.to_path_buf(),
            });
        }
        let current_id =
            run_with_windows_sharing_retry(|| canonical_file_identity(canonical_dest))?;
        if current_id != *expected_id {
            return Err(StorageError::ExternalConflict {
                path: canonical_dest.to_path_buf(),
            });
        }
    }
    verify_expected_fingerprint(canonical_dest, expected_fingerprint)
}

fn verify_expected_fingerprint(
    canonical_dest: &Path,
    expected_fingerprint: Option<Option<(u64, u64)>>,
) -> Result<(), StorageError> {
    let Some(expected) = expected_fingerprint else {
        return Ok(());
    };
    let current = run_with_windows_sharing_retry(|| project_file_fingerprint(canonical_dest))?;
    if current != expected {
        if expected.is_none() {
            return Err(StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!(
                    "project file '{}' already exists; refusing to clobber",
                    canonical_dest.display()
                ),
            )));
        }
        return Err(StorageError::ExternalConflict {
            path: canonical_dest.to_path_buf(),
        });
    }
    Ok(())
}

fn checkpoint_and_switch_to_delete_mode(conn: &Connection) -> Result<(), StorageError> {
    let (busy, log, checkpointed): (i64, i64, i64) =
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE);", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
    if busy != 0 || (log > 0 && checkpointed < log) {
        return Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            format!(
                "SQLite WAL checkpoint incomplete (busy={busy}, log={log}, checkpointed={checkpointed})"
            ),
        )));
    }
    let mode: String = conn.query_row("PRAGMA journal_mode = DELETE;", [], |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("delete") {
        return Err(StorageError::Io(std::io::Error::other(format!(
            "failed to switch SQLite journal_mode to DELETE (got '{mode}')"
        ))));
    }
    Ok(())
}

fn flush_file_writable(path: &Path) -> Result<(), StorageError> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;
    file.sync_all()?;
    Ok(())
}

fn is_transient_windows_sharing_io_error(err: &std::io::Error) -> bool {
    if cfg!(windows) {
        matches!(err.raw_os_error(), Some(32 | 33))
    } else {
        let _ = err;
        false
    }
}

fn is_transient_windows_sharing_storage_error(err: &StorageError) -> bool {
    match err {
        StorageError::Io(io_err) => is_transient_windows_sharing_io_error(io_err),
        StorageError::Sqlite(rusqlite::Error::SqliteFailure(ffi_err, _)) => {
            cfg!(windows)
                && matches!(
                    ffi_err.extended_code.get(),
                    rusqlite::ffi::SQLITE_IOERR | rusqlite::ffi::SQLITE_CANTOPEN
                )
        }
        _ => false,
    }
}

const WINDOWS_SHARING_RETRY_BACKOFFS_MS: [u64; 5] = [20, 40, 80, 160, 320];

fn retry_with_backoff_schedule<T, E>(
    backoffs_ms: &[u64],
    is_transient: impl Fn(&E) -> bool,
    mut sleep_ms: impl FnMut(u64),
    mut op: impl FnMut() -> Result<T, E>,
) -> Result<T, E> {
    let mut attempt = 0usize;
    loop {
        match op() {
            Ok(val) => return Ok(val),
            Err(err) if attempt < backoffs_ms.len() && is_transient(&err) => {
                sleep_ms(backoffs_ms[attempt]);
                attempt += 1;
            }
            Err(err) => return Err(err),
        }
    }
}

fn run_with_windows_sharing_retry<T>(
    mut op: impl FnMut() -> Result<T, StorageError>,
) -> Result<T, StorageError> {
    if !cfg!(windows) {
        return op();
    }
    retry_with_backoff_schedule(
        &WINDOWS_SHARING_RETRY_BACKOFFS_MS,
        is_transient_windows_sharing_storage_error,
        |ms| std::thread::sleep(std::time::Duration::from_millis(ms)),
        &mut op,
    )
}

fn rename_with_transient_retry(
    src: &Path,
    dest: &Path,
    mut revalidate_before_attempt: impl FnMut() -> Result<(), StorageError>,
) -> Result<(), StorageError> {
    revalidate_before_attempt()?;
    if !cfg!(windows) {
        return std::fs::rename(src, dest).map_err(StorageError::Io);
    }
    let mut attempt = 0usize;
    loop {
        match std::fs::rename(src, dest) {
            Ok(()) => return Ok(()),
            Err(err)
                if attempt < WINDOWS_SHARING_RETRY_BACKOFFS_MS.len()
                    && is_transient_windows_sharing_io_error(&err) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(
                    WINDOWS_SHARING_RETRY_BACKOFFS_MS[attempt],
                ));
                revalidate_before_attempt()?;
                attempt += 1;
            }
            Err(err) => return Err(StorageError::Io(err)),
        }
    }
}

#[cfg(target_vendor = "apple")]
fn renamex_excl_apple(src: &Path, dest: &Path) -> Result<(), StorageError> {
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int, c_uint};
    use std::os::unix::ffi::OsStrExt as _;

    const RENAME_EXCL: c_uint = 0x0000_0004;
    unsafe extern "C" {
        fn renamex_np(from: *const c_char, to: *const c_char, flags: c_uint) -> c_int;
    }

    let c_src = CString::new(src.as_os_str().as_bytes()).map_err(|_| {
        StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "source path contains NUL byte",
        ))
    })?;
    let c_dest = CString::new(dest.as_os_str().as_bytes()).map_err(|_| {
        StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "destination path contains NUL byte",
        ))
    })?;

    // SAFETY: `c_src` and `c_dest` are valid NUL-terminated C strings passed to BSD `renamex_np`.
    let rc = unsafe { renamex_np(c_src.as_ptr(), c_dest.as_ptr(), RENAME_EXCL) };
    if rc == 0 {
        Ok(())
    } else {
        Err(StorageError::Io(std::io::Error::last_os_error()))
    }
}

fn publish_no_clobber(publish_src: &Path, canonical_dest: &Path) -> Result<(), StorageError> {
    match std::fs::hard_link(publish_src, canonical_dest) {
        Ok(()) => {
            let _ = std::fs::remove_file(publish_src);
            return Ok(());
        }
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(StorageError::Io(err));
        }
        Err(err) if err.kind() == std::io::ErrorKind::Unsupported => {}
        Err(err) => return Err(StorageError::Io(err)),
    }
    #[cfg(target_vendor = "apple")]
    {
        renamex_excl_apple(publish_src, canonical_dest)
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        let _ = (publish_src, canonical_dest);
        Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "filesystem does not support atomic no-clobber file creation",
        )))
    }
}

fn is_same_device(a: Option<&Path>, b: Option<&Path>) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let (Some(pa), Some(pb)) = (a, b) else {
            return false;
        };
        let pa = if pa.as_os_str().is_empty() {
            Path::new(".")
        } else {
            pa
        };
        let pb = if pb.as_os_str().is_empty() {
            Path::new(".")
        } else {
            pb
        };
        match (std::fs::metadata(pa), std::fs::metadata(pb)) {
            (Ok(ma), Ok(mb)) => ma.dev() == mb.dev(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        false
    }
}

struct SwapFileGuard {
    path: PathBuf,
    armed: bool,
}

impl SwapFileGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for SwapFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn create_exclusive_sibling_swap_file(
    dest_parent: &Path,
) -> Result<(SwapFileGuard, std::fs::File), StorageError> {
    static NEXT_SWAP_SEQ: AtomicU64 = AtomicU64::new(1);
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());

    for _ in 0..1024 {
        let seq = NEXT_SWAP_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = dest_parent.join(format!(".saier-swap-{pid}-{nanos}-{seq}.tmp"));
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(file) => {
                return Ok((
                    SwapFileGuard {
                        path: candidate,
                        armed: true,
                    },
                    file,
                ));
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(StorageError::Io(err)),
        }
    }

    Err(StorageError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "failed to create an exclusive sibling swap file",
    )))
}

fn apply_destination_unix_permissions(
    staging_path: &Path,
    publish_src: &Path,
    canonical_dest: &Path,
    use_copy_swap: bool,
) -> Result<(), StorageError> {
    #[cfg(unix)]
    {
        if let Ok(dest_meta) = std::fs::metadata(canonical_dest) {
            std::fs::set_permissions(publish_src, dest_meta.permissions())?;
        } else if use_copy_swap {
            if let Ok(stage_meta) = std::fs::metadata(staging_path) {
                std::fs::set_permissions(publish_src, stage_meta.permissions())?;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (staging_path, publish_src, canonical_dest, use_copy_swap);
    }
    Ok(())
}

fn sync_directory_best_effort(dir: &Path) {
    #[cfg(unix)]
    {
        if let Ok(handle) = std::fs::File::open(dir) {
            let _ = handle.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

fn validate_existing_real_dir(path: &Path) -> Result<(), StorageError> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        return Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "refusing symlinked local storage directory '{}'",
                path.display()
            ),
        )));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(StorageError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "refusing reparse-point local storage directory '{}'",
                    path.display()
                ),
            )));
        }
    }
    if !meta.is_dir() {
        return Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!(
                "local storage path '{}' exists and is not a directory",
                path.display()
            ),
        )));
    }
    Ok(())
}

fn ensure_private_dir(path: &Path) -> Result<(), StorageError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            validate_existing_real_dir(path)
        }
        Err(err) => Err(StorageError::Io(err)),
    }
}

fn local_cache_app_root() -> PathBuf {
    #[cfg(target_vendor = "apple")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|s| !s.is_empty()) {
            return PathBuf::from(home)
                .join("Library")
                .join("Caches")
                .join("Saier");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|s| !s.is_empty()) {
            return PathBuf::from(local).join("Saier");
        }
    }
    #[cfg(not(any(target_vendor = "apple", target_os = "windows")))]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|s| !s.is_empty()) {
            return PathBuf::from(home).join(".cache").join("saier");
        }
    }
    std::env::temp_dir().join("saier-cache")
}

fn local_storage_dir(subdir: &str) -> Result<PathBuf, StorageError> {
    let app_root = local_cache_app_root();
    ensure_private_dir(&app_root)?;
    let sub_dir = app_root.join(subdir);
    ensure_private_dir(&sub_dir)?;
    Ok(sub_dir)
}

/// Owned, exclusively created machine-local staging directory for writing `.saier` SQLite WAL
/// bundles outside user/cloud-synced directories. Automatically removes all staging artifacts on drop.
pub struct StagedProjectDir {
    dir: Option<PathBuf>,
}

impl StagedProjectDir {
    /// Creates an exclusively owned private staging directory inside the machine-local cache.
    pub fn create() -> Result<Self, StorageError> {
        let root = local_storage_dir("staging")?;
        Self::create_in(&root)
    }

    fn create_in(root: &Path) -> Result<Self, StorageError> {
        static NEXT_STAGE_DIR_SEQ: AtomicU64 = AtomicU64::new(1);
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());

        for _ in 0..1024 {
            let seq = NEXT_STAGE_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate = root.join(format!("stage-{pid}-{nanos}-{seq}"));
            #[cfg_attr(not(unix), allow(unused_mut))]
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt as _;
                builder.mode(0o700);
            }
            match builder.create(&candidate) {
                Ok(()) => {
                    return Ok(Self {
                        dir: Some(candidate),
                    })
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(StorageError::Io(err)),
            }
        }

        Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "failed to create an exclusive local staging directory",
        )))
    }

    /// Returns the path of the staged `.saier` SQLite database inside this directory.
    #[must_use]
    pub fn db_path(&self) -> PathBuf {
        self.path().join("project.saier")
    }

    /// Returns the root path of this private staging directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.dir
            .as_deref()
            .expect("StagedProjectDir path accessed after into_path")
    }

    /// Transfers ownership of the private `0o700` staging directory to the caller without deleting it on drop.
    #[must_use]
    pub fn into_path(mut self) -> PathBuf {
        self.dir
            .take()
            .expect("StagedProjectDir path already taken")
    }

    /// Best-effort cleanup of abandoned staging directories older than `max_age`.
    pub fn cleanup_stale_in_temp(max_age: std::time::Duration) -> usize {
        let Ok(root) = local_storage_dir("staging") else {
            return 0;
        };
        Self::cleanup_stale_in_root(&root, max_age)
    }

    /// Sweeps stale `stage-*` subdirectories under `root` older than `max_age`.
    pub fn cleanup_stale_in_root(root: &Path, max_age: std::time::Duration) -> usize {
        let Ok(entries) = std::fs::read_dir(root) else {
            return 0;
        };
        let now = std::time::SystemTime::now();
        let mut removed = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name_ok = entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("stage-"));
            if !name_ok {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let elapsed = now.duration_since(modified).unwrap_or_default();
            if elapsed >= max_age && std::fs::remove_dir_all(&path).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

impl Drop for StagedProjectDir {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Process-external advisory lock serializing project writes and atomic replacements
/// targeting the same `.saier` path.
///
/// Locks live in the machine-local cache directory (`locks/<sha256(canonical_path)>.lock`) so
/// opening or saving `.saier` projects in cloud-synced or read-only directories never creates
/// `.lock` sidecars beside user files. (Note: older `v0.1.0` binaries used sibling `.lock` files;
/// SQLite exclusive locking and fingerprint verification continue to protect against concurrent
/// overwrites.)
pub struct ProjectWriteLock {
    _file: std::fs::File,
}

impl Drop for ProjectWriteLock {
    fn drop(&mut self) {
        let _ = self._file.unlock();
    }
}

impl ProjectWriteLock {
    /// Non-blocking write lock acquisition in the machine-local lock directory.
    ///
    /// Rejects hard-linked `.saier` destinations (Unix `nlink > 1` or Windows NTFS `link_count > 1`)
    /// so writing in place or replacing atomically cannot corrupt or sever another alias.
    pub fn try_acquire(project_path: &Path) -> Result<Self, StorageError> {
        let canonical = resolve_canonical_project_path(project_path)?;
        check_destination_not_hard_linked(&canonical)?;
        Self::acquire_lock_file(project_path, &canonical)
    }

    /// Acquires the machine-local advisory lock file without rejecting hard links (for read +
    /// fingerprint sync).
    pub fn try_acquire_lock_only(project_path: &Path) -> Result<Self, StorageError> {
        let canonical = resolve_canonical_project_path(project_path)?;
        Self::acquire_lock_file(project_path, &canonical)
    }

    fn acquire_lock_file(project_path: &Path, canonical: &Path) -> Result<Self, StorageError> {
        let lock_path = project_lock_path(canonical)?;
        #[cfg_attr(not(unix), allow(clippy::never_loop))]
        for _attempt in 0..8 {
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&lock_path)?;
            file.try_lock().map_err(|err| match err {
                std::fs::TryLockError::WouldBlock => StorageError::Io(std::io::Error::new(
                    std::io::ErrorKind::WouldBlock,
                    format!(
                        "project file '{}' is locked by another writer",
                        project_path.display()
                    ),
                )),
                std::fs::TryLockError::Error(io_err) => StorageError::Io(io_err),
            })?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt as _;
                let Ok(handle_meta) = file.metadata() else {
                    continue;
                };
                let Ok(path_meta) = std::fs::metadata(&lock_path) else {
                    continue;
                };
                if handle_meta.dev() != path_meta.dev() || handle_meta.ino() != path_meta.ino() {
                    continue;
                }
            }

            return Ok(Self { _file: file });
        }

        Err(StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            format!(
                "lock file for '{}' was replaced concurrently; retry operation",
                project_path.display()
            ),
        )))
    }
}

fn project_lock_path(canonical_project_path: &Path) -> Result<PathBuf, StorageError> {
    let locks_dir = local_storage_dir("locks")?;
    let digest = Sha256::digest_hex(canonical_project_path.as_os_str().as_encoded_bytes());
    Ok(locks_dir.join(format!("{digest}.lock")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autosave_last_statement_failure_rolls_back_entire_bundle() {
        let dir = ReadonlyTempDir(next_readonly_temp_dir().unwrap());
        let path = dir.0.join("rollback.saier");
        let mut db = SaierProjectDb::open(&path).unwrap();
        let old = DocumentStore::new(64, 64, ColorProfile::default());
        let new = DocumentStore::new(128, 128, ColorProfile::default());
        let mut meta = AutosaveMetadata {
            title: "old".into(),
            original_path: None,
            original_canonical_path: None,
            original_file_fingerprint: None,
            canvas_width: 64,
            canvas_height: 64,
            saved_at_unix_secs: 1,
            pid: 1,
            tab_id: 1,
        };
        let mut frames = [StoredTimelapseFrame {
            seq: 1,
            commit_id: CommitId(1),
            author: "human".into(),
            width: 1,
            height: 1,
            png_bytes: vec![1],
        }];
        db.save_autosave_bundle_incremental(&old, &frames, b"old", &meta)
            .unwrap();
        db.conn
            .execute_batch(
                "CREATE TRIGGER fail_last BEFORE INSERT ON meta
            WHEN NEW.key = 'autosave_meta' BEGIN SELECT RAISE(ABORT, 'fail last'); END;",
            )
            .unwrap();
        let contents = |db: &SaierProjectDb| {
            [
                "tiles",
                "vector_assets",
                "history",
                "branches",
                "meta",
                "timelapse_frames",
                "trajectory",
            ]
            .map(|table| {
                let mut stmt = db
                    .conn
                    .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
                    .unwrap();
                let count = stmt.column_count();
                stmt.query_map([], |row| {
                    (0..count)
                        .map(|i| row.get::<_, rusqlite::types::Value>(i))
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap()
            })
        };
        let before = contents(&db);
        frames[0].png_bytes = vec![2];
        meta.title = "new".into();
        let err = db
            .save_autosave_bundle_incremental(&new, &frames, b"new", &meta)
            .unwrap_err();
        assert!(err.to_string().contains("fail last"));
        drop(db);
        let reopened = SaierProjectDb::open(&path).unwrap();
        assert_eq!(contents(&reopened), before);
        assert_eq!(
            reopened
                .load_store()
                .unwrap()
                .snapshot("main")
                .unwrap()
                .canvas_size,
            (64, 64)
        );
    }

    #[test]
    fn opens_legacy_commit_table_without_rewriting_the_project() {
        let dir = ReadonlyTempDir(next_readonly_temp_dir().unwrap());
        let path = dir.0.join("legacy.saier");
        let store = DocumentStore::new(640, 480, ColorProfile::default());
        let mut db = SaierProjectDb::open(&path).unwrap();
        db.save_store(&store).unwrap();
        let history: Vec<u8> = db
            .conn
            .query_row("SELECT zstd_blob FROM history WHERE id = 1", [], |row| {
                row.get(0)
            })
            .unwrap();
        let rows = zstd::decode_all(history.as_slice()).unwrap();
        db.conn
            .execute_batch(
                "CREATE TABLE commits (
                    commit_id INTEGER PRIMARY KEY, parent_id INTEGER, second_parent_id INTEGER,
                    label TEXT NOT NULL, author_json TEXT NOT NULL, command_json TEXT NOT NULL,
                    snapshot_json TEXT NOT NULL
                 );
                 DROP TABLE history;
                 UPDATE meta SET value = replace(value, 'saier.native.v2', 'saier.native.v1')
                 WHERE key = 'project_meta';",
            )
            .unwrap();
        for line in std::str::from_utf8(&rows).unwrap().lines() {
            let commit: serde_json::Value = serde_json::from_str(line).unwrap();
            db.conn
                .execute(
                    "INSERT INTO commits VALUES (?, ?, ?, ?, ?, ?, ?)",
                    rusqlite::params![
                        commit["id"].as_i64(),
                        commit["parent"].as_i64(),
                        commit["second_parent"].as_i64(),
                        commit["label"].as_str(),
                        commit["author"].to_string(),
                        commit["command"].to_string(),
                        commit["snapshot"].to_string(),
                    ],
                )
                .unwrap();
        }
        db.checkpoint_and_close().unwrap();
        let original = std::fs::read(&path).unwrap();
        let loaded = SaierProjectDb::open_readonly(&path)
            .unwrap()
            .load_store()
            .unwrap();
        assert_eq!(loaded.snapshot("main").unwrap().canvas_size, (640, 480));
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn sqlite_immutable_uri_handles_windows_verbatim_unc_and_reserved_chars() {
        assert_eq!(
            sqlite_immutable_uri_from_raw(r"\\?\C:\Users\Alice\art.saier", true),
            "file:///C:/Users/Alice/art.saier?immutable=1"
        );
        let unc_verbatim =
            sqlite_immutable_uri_from_raw(r"\\?\UNC\filesrv\share\art#1?.saier", true);
        assert_eq!(
            unc_verbatim,
            "file:////filesrv/share/art%231%3F.saier?immutable=1"
        );
        let unc_plain = sqlite_immutable_uri_from_raw(r"\\filesrv\share\art.saier", true);
        assert_eq!(unc_plain, "file:////filesrv/share/art.saier?immutable=1");
        assert_eq!(
            sqlite_immutable_uri_from_raw(r"C:\dir\a#1?%20.saier", true),
            "file:///C:/dir/a%231%3F%2520.saier?immutable=1"
        );
        assert_eq!(
            sqlite_immutable_uri_from_raw("/tmp/a#1?%20.saier", false),
            "file:///tmp/a%231%3F%2520.saier?immutable=1"
        );

        // Verify SQLite's bundled URI parser accepts empty-authority UNC syntax (`file:////...`)
        // instead of failing with `invalid uri authority`.
        let err = Connection::open_with_flags(
            &unc_plain,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
                | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        )
        .unwrap_err()
        .to_string();
        assert!(
            !err.contains("invalid uri authority"),
            "SQLite rejected UNC URI authority in '{unc_plain}': {err}"
        );
    }

    #[test]
    fn next_readonly_temp_dir_creates_distinct_exclusive_dirs() {
        let d1 = ReadonlyTempDir(next_readonly_temp_dir().unwrap());
        let d2 = ReadonlyTempDir(next_readonly_temp_dir().unwrap());
        assert_ne!(d1.0, d2.0);
        assert!(d1.0.is_dir());
        assert!(d2.0.is_dir());
        let p1 = d1.0.clone();
        let p2 = d2.0.clone();
        drop(d1);
        drop(d2);
        assert!(!p1.exists());
        assert!(!p2.exists());
    }

    #[test]
    fn transient_retry_backoff_retries_and_stops_on_permanent_error() {
        let mut sleeps = Vec::new();
        let mut attempts = 0usize;
        let res = retry_with_backoff_schedule(
            &WINDOWS_SHARING_RETRY_BACKOFFS_MS,
            |err: &std::io::Error| err.kind() == std::io::ErrorKind::WouldBlock,
            |ms| sleeps.push(ms),
            || {
                attempts += 1;
                if attempts <= 3 {
                    Err(std::io::Error::from(std::io::ErrorKind::WouldBlock))
                } else {
                    Ok(42)
                }
            },
        );
        assert_eq!(res.unwrap(), 42);
        assert_eq!(sleeps, vec![20, 40, 80]);

        // Permanent errors (like PermissionDenied) must fail immediately without backoff retries.
        let mut perm_sleeps = Vec::new();
        let mut perm_attempts = 0usize;
        let perm_err = retry_with_backoff_schedule::<(), _>(
            &WINDOWS_SHARING_RETRY_BACKOFFS_MS,
            |err: &std::io::Error| err.kind() == std::io::ErrorKind::WouldBlock,
            |ms| perm_sleeps.push(ms),
            || {
                perm_attempts += 1;
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            },
        )
        .unwrap_err();
        assert_eq!(perm_err.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(perm_attempts, 1);
        assert!(perm_sleeps.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_dir_rejects_symlinked_directory() {
        let base = std::env::temp_dir().join(format!(
            "saier-private-dir-symlink-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let real_target = base.join("real");
        std::fs::create_dir(&real_target).unwrap();
        let link_dir = base.join("link");
        std::os::unix::fs::symlink(&real_target, &link_dir).unwrap();

        let err = ensure_private_dir(&link_dir).unwrap_err();
        assert!(
            matches!(err, StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::InvalidInput),
            "expected InvalidInput for symlinked storage dir, got {err:?}"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn vector_asset_collector_reuses_hash_for_shared_arc_allocations() {
        let mut collector = VectorAssetCollector::default();
        let shared = Arc::new(vec![128u8; 64 * 64]);
        let k0 = collector.intern(64, 64, &shared);
        for _ in 0..499 {
            assert_eq!(collector.intern(64, 64, &shared), k0);
        }
        assert_eq!(collector.hash_computations, 1);

        let distinct = Arc::new(vec![128u8; 64 * 64]);
        let k1 = collector.intern(64, 64, &distinct);
        assert_eq!(k1, k0);
        assert_eq!(collector.hash_computations, 2);
    }
}
