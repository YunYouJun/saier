use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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

const FORMAT_VERSION: &str = "saier.native.v2";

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
}

#[derive(Deserialize)]
struct PersistedCommit {
    id: CommitId,
    parent: Option<CommitId>,
    second_parent: Option<CommitId>,
    label: String,
    author: AuthorKind,
    command: KernelCommand,
    snapshot: PersistedSnapshot,
}

#[derive(Serialize)]
struct PersistedCommitRef<'a> {
    id: CommitId,
    parent: Option<CommitId>,
    second_parent: Option<CommitId>,
    label: &'a str,
    author: &'a AuthorKind,
    command: &'a KernelCommand,
    snapshot: PersistedSnapshotRef<'a>,
}

#[derive(Deserialize)]
struct PersistedSnapshot {
    revision_id: RevisionId,
    root_id: NodeId,
    canvas_size: (u32, u32),
    color_profile: ColorProfile,
    nodes: Vec<PersistedNode>,
}

#[derive(Serialize)]
struct PersistedSnapshotRef<'a> {
    revision_id: RevisionId,
    root_id: NodeId,
    canvas_size: (u32, u32),
    color_profile: ColorProfile,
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
    #[serde(default = "default_mask_enabled")]
    mask_enabled: bool,
    #[serde(default)]
    watercolor_fringe: f32,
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
    mask_enabled: bool,
    watercolor_fringe: f32,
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
        strokes: Vec<VectorStroke>,
        cached_tiles: Vec<(TileCoord, TileId)>,
    },
    Adjustment(AdjustmentSpec),
}

#[derive(Serialize)]
enum PersistedContentRef<'a> {
    Group,
    Raster {
        tiles: Vec<(TileCoord, TileId)>,
    },
    Vector {
        strokes: &'a [VectorStroke],
        cached_tiles: Vec<(TileCoord, TileId)>,
    },
    Adjustment(&'a AdjustmentSpec),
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
        })
    }

    /// Opens an existing `.saier` project database strictly in read-only mode without
    /// changing journal modes, running schema DDL, or creating WAL/SHM sidecars beside
    /// the original file or any hard-link alias.
    pub fn open_readonly(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path = path.as_ref();
        let mut wal_os = path.as_os_str().to_os_string();
        wal_os.push("-wal");
        let wal_path = PathBuf::from(wal_os);

        if !wal_path.exists() {
            if let Some(uri) = sqlite_immutable_uri(path) {
                let conn = Connection::open_with_flags(
                    &uri,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
                        | rusqlite::OpenFlags::SQLITE_OPEN_URI,
                )?;
                return Ok(Self {
                    conn,
                    _readonly_temp_dir: None,
                });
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
        let conn = Connection::open_with_flags(
            &temp_db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Ok(Self {
            conn,
            _readonly_temp_dir: Some(temp_dir),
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

        let stored_version = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'project_meta'",
                [],
                |row| row.get::<_, String>(0),
            )
            .ok()
            .and_then(|raw| serde_json::from_str::<PersistedMeta>(&raw).ok())
            .map(|m| m.format_version);
        let same_format = stored_version.as_deref() == Some(FORMAT_VERSION);

        let mut existing_tile_ids = Vec::new();
        let mut existing_tile_hashes: HashMap<u64, i64> = HashMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT tile_id, content_hash FROM tiles")?;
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

        let tx = self.conn.transaction()?;
        let mut stats = SaveStats::default();

        if !same_format {
            tx.execute("DROP TABLE IF EXISTS commits", [])?;
        }

        {
            let mut insert_tile = tx.prepare(
                "INSERT OR REPLACE INTO tiles (tile_id, content_hash, zstd_pixels) VALUES (?1, ?2, ?3)",
            )?;

            for tile_id in sorted_live_tiles {
                let entry = store.pool().entry(tile_id).ok_or_else(|| {
                    StorageError::CorruptData(format!("missing live tile {}", tile_id.0))
                })?;
                if existing_tile_hashes.get(&tile_id.0) == Some(&(entry.hash as i64)) {
                    stats.skipped_existing_tiles += 1;
                    continue;
                }
                let raw = encode_tile_bytes(&entry.data);
                let compressed = zstd::encode_all(raw.as_slice(), 6)?;
                stats.compressed_bytes += compressed.len();
                insert_tile.execute(params![tile_id.0 as i64, entry.hash as i64, compressed])?;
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
        let mut history_encoder = zstd::stream::write::Encoder::new(Vec::new(), 6)?;
        for commit in &reachable_commits {
            let commit_ref = PersistedCommitRef {
                id: commit.id,
                parent: commit.parent,
                second_parent: commit.second_parent,
                label: &commit.label,
                author: &commit.author,
                command: &commit.command,
                snapshot: to_persisted_snapshot_ref(&commit.snapshot),
            };
            serde_json::to_writer(&mut history_encoder, &commit_ref)?;
            history_encoder.write_all(b"\n")?;
        }
        let history_zstd = history_encoder.finish()?;
        tx.execute(
            "INSERT OR REPLACE INTO history (id, zstd_blob) VALUES (1, ?1)",
            params![history_zstd],
        )?;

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

        if let Ok(freelist_count) = self
            .conn
            .query_row("PRAGMA freelist_count", [], |row| row.get::<_, i64>(0))
        {
            let page_count = self
                .conn
                .query_row("PRAGMA page_count", [], |row| row.get::<_, i64>(0))
                .unwrap_or(0);
            if freelist_count > 0
                && (stats.pruned_tiles > 0 || freelist_count * 4 >= page_count.max(1))
            {
                let _ = self.conn.execute_batch("VACUUM;");
            }
        }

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

        let history_zstd: Vec<u8> =
            self.conn
                .query_row("SELECT zstd_blob FROM history WHERE id = 1", [], |row| {
                    row.get(0)
                })?;
        let history_decoder = zstd::stream::read::Decoder::new(Cursor::new(history_zstd))?;
        let mut reader = BufReader::new(history_decoder);
        let mut commits = HashMap::new();
        let mut line = String::new();
        loop {
            line.clear();
            let read_bytes = reader.read_line(&mut line)?;
            if read_bytes == 0 {
                break;
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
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
                    command: pc.command,
                    snapshot: from_persisted_snapshot(pc.snapshot),
                },
            );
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
        self.conn.execute(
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
        self.conn.execute_batch(
            "PRAGMA wal_checkpoint(TRUNCATE);
             PRAGMA journal_mode = DELETE;",
        )?;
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
    pub fn replace_project_file_atomically_checked(
        staging_path: &Path,
        destination_path: &Path,
        expected_fingerprint: Option<Option<(u64, u64)>>,
    ) -> Result<(u64, u64), StorageError> {
        let canonical_dest = resolve_canonical_project_path(destination_path)?;
        let _write_lock = ProjectWriteLock::try_acquire(&canonical_dest)?;
        if let Some(expected) = expected_fingerprint {
            let current = project_file_fingerprint(&canonical_dest)?;
            if current != expected {
                return Err(StorageError::Io(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!(
                        "project file '{}' changed on disk since load; refusing to overwrite with stale snapshot",
                        canonical_dest.display()
                    ),
                )));
            }
        }
        if canonical_dest.exists() {
            let conn = Connection::open_with_flags(
                &canonical_dest,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
            )?;
            conn.execute_batch(
                "PRAGMA busy_timeout = 0;
                 PRAGMA locking_mode = EXCLUSIVE;
                 PRAGMA wal_checkpoint(TRUNCATE);
                 PRAGMA journal_mode = DELETE;",
            )?;
            conn.close().map_err(|(_, e)| e)?;
        }
        std::fs::rename(staging_path, &canonical_dest)?;
        Ok(project_file_fingerprint(&canonical_dest)?.unwrap_or((0, 0)))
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

fn to_persisted_snapshot_ref(snap: &DocumentSnapshot) -> PersistedSnapshotRef<'_> {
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
            mask_enabled: node.mask_enabled,
            watercolor_fringe: node.watercolor_fringe,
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
                    strokes: strokes.as_slice(),
                    cached_tiles: cached_tiles.iter().map(|(&k, &v)| (k, v)).collect(),
                },
                NodeContent::Adjustment(spec) => PersistedContentRef::Adjustment(spec),
            },
        })
        .collect();

    PersistedSnapshotRef {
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

/// Computes `(total_bytes, fnv1a_64)` over a `.saier` database file and its `-wal` sidecar (if any),
/// returning `Ok(None)` when the canonical destination does not exist.
pub fn project_file_fingerprint(path: &Path) -> Result<Option<(u64, u64)>, StorageError> {
    use std::io::Read as _;

    let canonical = resolve_canonical_project_path(path)?;
    if !canonical.exists() {
        return Ok(None);
    }

    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut total_bytes: u64 = 0;
    let mut buf = [0u8; 16 * 1024];

    let mut hash_file = |file_path: &Path| -> Result<(), StorageError> {
        let mut f = std::fs::File::open(file_path)?;
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total_bytes = total_bytes.saturating_add(n as u64);
            for &b in &buf[..n] {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
        Ok(())
    };

    hash_file(&canonical)?;
    let wal_path = std::path::PathBuf::from(format!("{}-wal", canonical.display()));
    if wal_path.is_file() {
        hash_file(&wal_path)?;
    }

    Ok(Some((total_bytes, hash)))
}

/// Process-external advisory lock serializing project writes and atomic replacements
/// targeting the same `.saier` path.
pub struct ProjectWriteLock {
    _file: std::fs::File,
}

impl ProjectWriteLock {
    /// Non-blocking write lock acquisition on a sibling hidden `.<name>.lock` file.
    ///
    /// Rejects hard-linked `.saier` destinations (Unix `nlink > 1` or Windows NTFS `link_count > 1`)
    /// so writing in place or replacing atomically cannot corrupt or sever another alias.
    pub fn try_acquire(project_path: &Path) -> Result<Self, StorageError> {
        let canonical = resolve_canonical_project_path(project_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            if let Ok(meta) = std::fs::metadata(&canonical) {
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
            match std::fs::metadata(&canonical) {
                Ok(meta) if meta.is_file() => {
                    let (_, _, link_count) =
                        win_file_id::query_file_identity(&canonical).map_err(StorageError::Io)?;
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
        Self::acquire_lock_file(project_path, &canonical)
    }

    /// Acquires the sibling advisory lock file without rejecting hard links (for read + fingerprint sync).
    pub fn try_acquire_lock_only(project_path: &Path) -> Result<Self, StorageError> {
        let canonical = resolve_canonical_project_path(project_path)?;
        Self::acquire_lock_file(project_path, &canonical)
    }

    fn acquire_lock_file(project_path: &Path, canonical: &Path) -> Result<Self, StorageError> {
        let lock_path = project_lock_path(canonical);
        if let Some(parent) = lock_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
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
        Ok(Self { _file: file })
    }
}

fn project_lock_path(project_path: &Path) -> std::path::PathBuf {
    let file_name = project_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("project.saier");
    let lock_name = format!(".{file_name}.lock");
    match project_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(lock_name),
        _ => std::path::PathBuf::from(lock_name),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
