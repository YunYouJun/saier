use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use saier_brush::{BrushPreset, CustomBrushTexture, CustomBrushTip, GlobalPressureCurve};
use saier_storage::{
    canonical_file_identity, encode_rgba8_to_compact_png, resolve_canonical_project_path,
    ProjectWriteLock, Sha256,
};
use serde::{Deserialize, Serialize};

use crate::keymap::{KeymapOverride, KeymapPreset};
use crate::prefs::{atomic_write_bytes, atomic_write_bytes_locked, PenButtonAction};

pub const SYNC_LIBRARY_SCHEMA_VERSION: u32 = 1;

/// Logical Lamport-augmented wall-clock timestamp for deterministic LWW CRDT convergence.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LwwStamp {
    pub updated_at_ms: u64,
    pub seq: u64,
    pub device_id: String,
}

/// Monotonic hybrid clock bound to one local device replica ID.
#[derive(Clone, Debug)]
pub struct LwwClock {
    device_id: String,
    last_ms: u64,
    seq: u64,
}

impl LwwClock {
    #[must_use]
    pub fn new(device_id: impl Into<String>) -> Self {
        Self {
            device_id: device_id.into(),
            last_ms: 0,
            seq: 0,
        }
    }

    #[must_use]
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn set_device_id(&mut self, device_id: impl Into<String>) {
        self.device_id = device_id.into();
    }

    /// Allocates a strictly increasing [`LwwStamp`] that dominates any previously observed stamp.
    pub fn tick(&mut self) -> LwwStamp {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        if now_ms > self.last_ms {
            self.last_ms = now_ms;
            self.seq = 0;
        } else {
            self.seq = self.seq.saturating_add(1);
        }
        LwwStamp {
            updated_at_ms: self.last_ms,
            seq: self.seq,
            device_id: self.device_id.clone(),
        }
    }

    /// Advances the local clock after reading a remote stamp so subsequent local edits strictly win.
    pub fn observe(&mut self, remote: &LwwStamp) {
        if remote.updated_at_ms > self.last_ms {
            self.last_ms = remote.updated_at_ms;
            self.seq = remote.seq;
        } else if remote.updated_at_ms == self.last_ms && remote.seq > self.seq {
            self.seq = remote.seq;
        }
    }
}

/// Generates a stable random-looking device identifier for per-device library replicas.
#[must_use]
pub fn generate_device_id() -> String {
    static NEXT_DEV_SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = NEXT_DEV_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    let host = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_default();
    let seed = format!("{}:{nanos}:{seq}:{user}:{host}", std::process::id());
    let digest = Sha256::digest_hex(seed.as_bytes());
    format!("dev-{}", &digest[..16])
}

/// Detected OS cloud-drive folder suggestion (e.g. iCloud Drive on macOS or OneDrive on Windows).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudDriveSuggestion {
    pub provider_label: String,
    pub suggested_dir: PathBuf,
}

/// Detects an available OS cloud-drive folder suitable for storing the syncable artist library.
#[must_use]
pub fn detect_cloud_drive_suggestion() -> Option<CloudDriveSuggestion> {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|s| !s.is_empty()) {
            let icloud_root = PathBuf::from(home)
                .join("Library")
                .join("Mobile Documents")
                .join("com~apple~CloudDocs");
            if icloud_root.is_dir() {
                return Some(CloudDriveSuggestion {
                    provider_label: "iCloud Drive".to_owned(),
                    suggested_dir: icloud_root.join("Saier").join("Library"),
                });
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
            if let Some(root) = std::env::var_os(var).filter(|s| !s.is_empty()) {
                let p = PathBuf::from(root);
                if p.is_dir() {
                    return Some(CloudDriveSuggestion {
                        provider_label: "OneDrive".to_owned(),
                        suggested_dir: p.join("Saier").join("Library"),
                    });
                }
            }
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushSyncEntry {
    pub stamp: LwwStamp,
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<BrushPreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<CustomBrushTip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dual_tip: Option<CustomBrushTip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<CustomBrushTexture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_png_base64: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextureSyncEntry {
    pub stamp: LwwStamp,
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<CustomBrushTexture>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushesReplicaV1 {
    pub schema_version: u32,
    #[serde(default)]
    pub entries: BTreeMap<String, BrushSyncEntry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub textures: BTreeMap<String, TextureSyncEntry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SwatchSyncEntry {
    pub stamp: LwwStamp,
    pub deleted: bool,
    pub rgba: [f32; 4],
    pub order_rank: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SwatchesReplicaV1 {
    pub schema_version: u32,
    #[serde(default)]
    pub entries: BTreeMap<String, SwatchSyncEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeymapReplicaV1 {
    pub schema_version: u32,
    pub stamp: LwwStamp,
    pub preset: KeymapPreset,
    #[serde(default)]
    pub overrides: Vec<KeymapOverride>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StylusReplicaV1 {
    pub schema_version: u32,
    pub stamp: LwwStamp,
    pub pressure_curve: GlobalPressureCurve,
    pub pen_button_1: PenButtonAction,
    pub pen_button_2: PenButtonAction,
}

/// Quantized canonical hex key for an RGBA swatch (`"rrggbbaa"`).
#[must_use]
pub fn swatch_rgba_key(rgba: [f32; 4]) -> String {
    let q = |v: f32| -> u8 { (v.clamp(0.0, 1.0) * 255.0).round() as u8 };
    format!(
        "{:02x}{:02x}{:02x}{:02x}",
        q(rgba[0]),
        q(rgba[1]),
        q(rgba[2]),
        q(rgba[3])
    )
}

#[must_use]
pub fn encode_icon_rgba_to_base64(width: u32, height: u32, rgba: &[u8]) -> Option<String> {
    let png_bytes = encode_rgba8_to_compact_png(rgba, width, height).ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(png_bytes))
}

#[must_use]
pub fn decode_icon_base64_to_rgba(b64: &str) -> Option<(u32, u32, Vec<u8>)> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    crate::decode_png_rgba_bytes(&bytes)
}

/// Converged state-based CRDT artist library across all observed device replicas.
#[derive(Clone, Debug, Default)]
pub struct ArtistLibraryState {
    pub brushes: BTreeMap<String, BrushSyncEntry>,
    pub textures: BTreeMap<String, TextureSyncEntry>,
    pub swatches: BTreeMap<String, SwatchSyncEntry>,
    pub keymap: Option<KeymapReplicaV1>,
    pub stylus: Option<StylusReplicaV1>,
    pub next_swatch_rank: u64,
}

impl ArtistLibraryState {
    pub fn record_brush_upsert(
        &mut self,
        stamp: LwwStamp,
        preset: BrushPreset,
        tip: Option<CustomBrushTip>,
        icon_id: Option<String>,
        icon_png_base64: Option<String>,
    ) {
        self.record_brush_upsert_with_tips(stamp, preset, tip, None, icon_id, icon_png_base64);
    }

    pub fn record_brush_upsert_with_tips(
        &mut self,
        stamp: LwwStamp,
        preset: BrushPreset,
        tip: Option<CustomBrushTip>,
        dual_tip: Option<CustomBrushTip>,
        icon_id: Option<String>,
        icon_png_base64: Option<String>,
    ) {
        self.record_brush_upsert_with_assets(
            stamp,
            preset,
            tip,
            dual_tip,
            None,
            None,
            icon_id,
            icon_png_base64,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_brush_upsert_with_assets(
        &mut self,
        stamp: LwwStamp,
        preset: BrushPreset,
        tip: Option<CustomBrushTip>,
        dual_tip: Option<CustomBrushTip>,
        texture_id: Option<String>,
        texture: Option<CustomBrushTexture>,
        icon_id: Option<String>,
        icon_png_base64: Option<String>,
    ) {
        self.brushes.insert(
            preset.id.clone(),
            BrushSyncEntry {
                stamp,
                deleted: false,
                preset: Some(preset),
                tip,
                dual_tip,
                texture_id,
                texture,
                icon_id,
                icon_png_base64,
            },
        );
    }

    pub fn record_brush_delete(&mut self, id: &str, stamp: LwwStamp) {
        self.brushes.insert(
            id.to_owned(),
            BrushSyncEntry {
                stamp,
                deleted: true,
                preset: None,
                tip: None,
                dual_tip: None,
                texture_id: None,
                texture: None,
                icon_id: None,
                icon_png_base64: None,
            },
        );
    }

    pub fn record_texture_upsert(
        &mut self,
        id: String,
        texture: CustomBrushTexture,
        stamp: LwwStamp,
    ) {
        self.textures.insert(
            id,
            TextureSyncEntry {
                stamp,
                deleted: false,
                texture: Some(texture),
            },
        );
    }

    pub fn record_swatch_upsert(&mut self, rgba: [f32; 4], stamp: LwwStamp) {
        let key = swatch_rgba_key(rgba);
        let rank = match self.swatches.get(&key) {
            Some(existing) if !existing.deleted => existing.order_rank,
            _ => {
                let r = self.next_swatch_rank;
                self.next_swatch_rank = self.next_swatch_rank.saturating_add(1);
                r
            }
        };
        self.swatches.insert(
            key,
            SwatchSyncEntry {
                stamp,
                deleted: false,
                rgba,
                order_rank: rank,
            },
        );
    }

    pub fn record_swatch_delete(&mut self, rgba: [f32; 4], stamp: LwwStamp) {
        let key = swatch_rgba_key(rgba);
        let rank = self
            .swatches
            .get(&key)
            .map_or(self.next_swatch_rank, |e| e.order_rank);
        self.swatches.insert(
            key,
            SwatchSyncEntry {
                stamp,
                deleted: true,
                rgba,
                order_rank: rank,
            },
        );
    }

    pub fn record_keymap(
        &mut self,
        stamp: LwwStamp,
        preset: KeymapPreset,
        overrides: Vec<KeymapOverride>,
    ) {
        self.keymap = Some(KeymapReplicaV1 {
            schema_version: SYNC_LIBRARY_SCHEMA_VERSION,
            stamp,
            preset,
            overrides,
        });
    }

    pub fn record_stylus(
        &mut self,
        stamp: LwwStamp,
        pressure_curve: GlobalPressureCurve,
        pen_button_1: PenButtonAction,
        pen_button_2: PenButtonAction,
    ) {
        self.stylus = Some(StylusReplicaV1 {
            schema_version: SYNC_LIBRARY_SCHEMA_VERSION,
            stamp,
            pressure_curve,
            pen_button_1,
            pen_button_2,
        });
    }

    pub fn merge_brushes(&mut self, incoming: &BrushesReplicaV1) -> bool {
        if incoming.schema_version != SYNC_LIBRARY_SCHEMA_VERSION {
            return false;
        }
        let mut changed = false;
        for (id, entry) in &incoming.entries {
            let should_take = match self.brushes.get(id) {
                None => true,
                Some(existing) => entry.stamp > existing.stamp,
            };
            if should_take {
                self.brushes.insert(id.clone(), entry.clone());
                changed = true;
            }
        }
        for (id, entry) in &incoming.textures {
            let should_take = match self.textures.get(id) {
                None => true,
                Some(existing) => entry.stamp > existing.stamp,
            };
            if should_take {
                self.textures.insert(id.clone(), entry.clone());
                changed = true;
            }
        }
        changed
    }

    pub fn merge_swatches(&mut self, incoming: &SwatchesReplicaV1) -> bool {
        if incoming.schema_version != SYNC_LIBRARY_SCHEMA_VERSION {
            return false;
        }
        let mut changed = false;
        for (key, entry) in &incoming.entries {
            self.next_swatch_rank = self
                .next_swatch_rank
                .max(entry.order_rank.saturating_add(1));
            let should_take = match self.swatches.get(key) {
                None => true,
                Some(existing) => entry.stamp > existing.stamp,
            };
            if should_take {
                self.swatches.insert(key.clone(), entry.clone());
                changed = true;
            }
        }
        changed
    }

    pub fn merge_keymap(&mut self, incoming: &KeymapReplicaV1) -> bool {
        if incoming.schema_version != SYNC_LIBRARY_SCHEMA_VERSION {
            return false;
        }
        let should_take = match &self.keymap {
            None => true,
            Some(existing) => incoming.stamp > existing.stamp,
        };
        if should_take {
            self.keymap = Some(incoming.clone());
        }
        should_take
    }

    pub fn merge_stylus(&mut self, incoming: &StylusReplicaV1) -> bool {
        if incoming.schema_version != SYNC_LIBRARY_SCHEMA_VERSION {
            return false;
        }
        let should_take = match &self.stylus {
            None => true,
            Some(existing) => incoming.stamp > existing.stamp,
        };
        if should_take {
            self.stylus = Some(incoming.clone());
        }
        should_take
    }

    #[must_use]
    pub fn to_brushes_replica(&self) -> BrushesReplicaV1 {
        BrushesReplicaV1 {
            schema_version: SYNC_LIBRARY_SCHEMA_VERSION,
            entries: self.brushes.clone(),
            textures: self.textures.clone(),
        }
    }

    #[must_use]
    pub fn to_swatches_replica(&self) -> SwatchesReplicaV1 {
        SwatchesReplicaV1 {
            schema_version: SYNC_LIBRARY_SCHEMA_VERSION,
            entries: self.swatches.clone(),
        }
    }

    #[must_use]
    pub fn active_textures(&self) -> Vec<(&str, &CustomBrushTexture)> {
        self.textures
            .iter()
            .filter_map(|(id, entry)| {
                (!entry.deleted)
                    .then_some(entry.texture.as_ref())
                    .flatten()
                    .map(|t| (id.as_str(), t))
            })
            .collect()
    }

    #[must_use]
    pub fn active_brushes(&self) -> Vec<&BrushSyncEntry> {
        let mut out: Vec<&BrushSyncEntry> = self
            .brushes
            .values()
            .filter(|entry| !entry.deleted && entry.preset.is_some())
            .collect();
        out.sort_by(|a, b| {
            let a_sort = a.preset.as_ref().map_or(i32::MAX, |p| p.sort_order);
            let b_sort = b.preset.as_ref().map_or(i32::MAX, |p| p.sort_order);
            let aid = a.preset.as_ref().map_or("", |p| p.id.as_str());
            let bid = b.preset.as_ref().map_or("", |p| p.id.as_str());
            a_sort.cmp(&b_sort).then_with(|| aid.cmp(bid))
        });
        out
    }

    #[must_use]
    pub fn active_swatches(&self) -> Vec<[f32; 4]> {
        let mut entries: Vec<(&String, &SwatchSyncEntry)> = self
            .swatches
            .iter()
            .filter(|(_, entry)| !entry.deleted)
            .collect();
        entries
            .sort_by(|(ka, a), (kb, b)| a.order_rank.cmp(&b.order_rank).then_with(|| ka.cmp(kb)));
        entries.into_iter().map(|(_, e)| e.rgba).collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct LibraryScanReport {
    pub files_read: usize,
    pub changed: bool,
    pub pending_icloud_files: usize,
    pub unsupported_files: usize,
    pub unreadable_files: usize,
    pub warnings: Vec<String>,
    pub directory_fingerprint: u64,
}

fn is_icloud_stub_name(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".icloud")
}

fn device_dir(library_dir: &Path, device_id: &str) -> PathBuf {
    library_dir.join("devices").join(device_id)
}

fn ensure_replica_not_evicted_stub(canonical: &Path) -> std::io::Result<()> {
    if !canonical.is_file() {
        if let Some(file_name) = canonical.file_name().and_then(|s| s.to_str()) {
            if let Some(parent) = canonical.parent() {
                if parent.join(format!(".{file_name}.icloud")).exists() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::WouldBlock,
                        format!(
                            "evicted iCloud stub pending for {}; deferring publish until hydrated",
                            canonical.display()
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Acquires the machine-local write lock for `devices/<device_id>/brushes.v1.json`,
/// merges any concurrent same-device replica already written by another window, and
/// publishes the converged `brushes.v1.json` atomically.
pub fn publish_device_brushes(
    library_dir: &Path,
    device_id: &str,
    state: &mut ArtistLibraryState,
    clock: &mut LwwClock,
    edited_key: Option<&str>,
) -> std::io::Result<()> {
    let dest = device_dir(library_dir, device_id).join("brushes.v1.json");
    let canonical =
        resolve_canonical_project_path(&dest).map_err(|e| std::io::Error::other(e.to_string()))?;
    if let Some(parent) = canonical.parent() {
        fs::create_dir_all(parent)?;
    }
    let _lock = ProjectWriteLock::try_acquire(&canonical)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    ensure_replica_not_evicted_stub(&canonical)?;

    if canonical.is_file() {
        let raw = fs::read_to_string(&canonical)?;
        let disk: BrushesReplicaV1 = serde_json::from_str(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if disk.schema_version != SYNC_LIBRARY_SCHEMA_VERSION {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("unsupported brushes schema_version {}", disk.schema_version),
            ));
        }
        for entry in disk.entries.values() {
            clock.observe(&entry.stamp);
        }
        for entry in disk.textures.values() {
            clock.observe(&entry.stamp);
        }
        if let Some(key) = edited_key {
            if let (Some(disk_entry), Some(local_entry)) =
                (disk.entries.get(key), state.brushes.get_mut(key))
            {
                if local_entry.stamp <= disk_entry.stamp {
                    local_entry.stamp = clock.tick();
                }
            }
            if let (Some(disk_tex), Some(local_tex)) =
                (disk.textures.get(key), state.textures.get_mut(key))
            {
                if local_tex.stamp <= disk_tex.stamp {
                    local_tex.stamp = clock.tick();
                }
            }
        }
        state.merge_brushes(&disk);
    }

    let json = serde_json::to_vec_pretty(&state.to_brushes_replica())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes_locked(&canonical, &json)
}

/// Acquires the machine-local write lock for `devices/<device_id>/swatches.v1.json`,
/// merges any concurrent same-device edits from disk, and publishes atomically.
pub fn publish_device_swatches(
    library_dir: &Path,
    device_id: &str,
    state: &mut ArtistLibraryState,
    clock: &mut LwwClock,
    edited_key: Option<&str>,
) -> std::io::Result<()> {
    let dest = device_dir(library_dir, device_id).join("swatches.v1.json");
    let canonical =
        resolve_canonical_project_path(&dest).map_err(|e| std::io::Error::other(e.to_string()))?;
    if let Some(parent) = canonical.parent() {
        fs::create_dir_all(parent)?;
    }
    let _lock = ProjectWriteLock::try_acquire(&canonical)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    ensure_replica_not_evicted_stub(&canonical)?;

    if canonical.is_file() {
        let raw = fs::read_to_string(&canonical)?;
        let disk: SwatchesReplicaV1 = serde_json::from_str(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if disk.schema_version != SYNC_LIBRARY_SCHEMA_VERSION {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "unsupported swatches schema_version {}",
                    disk.schema_version
                ),
            ));
        }
        for entry in disk.entries.values() {
            clock.observe(&entry.stamp);
        }
        if let Some(key) = edited_key {
            if let (Some(disk_entry), Some(local_entry)) =
                (disk.entries.get(key), state.swatches.get_mut(key))
            {
                if local_entry.stamp <= disk_entry.stamp {
                    local_entry.stamp = clock.tick();
                }
            }
        }
        state.merge_swatches(&disk);
    }

    let json = serde_json::to_vec_pretty(&state.to_swatches_replica())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes_locked(&canonical, &json)
}

/// Acquires the machine-local write lock for `devices/<device_id>/keymap.v1.json`,
/// reconciles any newer same-device write from another window, and publishes atomically.
pub fn publish_device_keymap(
    library_dir: &Path,
    device_id: &str,
    state: &mut ArtistLibraryState,
    clock: &mut LwwClock,
    local_edit_made: bool,
) -> std::io::Result<()> {
    let dest = device_dir(library_dir, device_id).join("keymap.v1.json");
    let canonical =
        resolve_canonical_project_path(&dest).map_err(|e| std::io::Error::other(e.to_string()))?;
    if let Some(parent) = canonical.parent() {
        fs::create_dir_all(parent)?;
    }
    let _lock = ProjectWriteLock::try_acquire(&canonical)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    ensure_replica_not_evicted_stub(&canonical)?;

    if canonical.is_file() {
        let raw = fs::read_to_string(&canonical)?;
        let disk: KeymapReplicaV1 = serde_json::from_str(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if disk.schema_version != SYNC_LIBRARY_SCHEMA_VERSION {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("unsupported keymap schema_version {}", disk.schema_version),
            ));
        }
        clock.observe(&disk.stamp);
        if local_edit_made {
            if let Some(ref mut current) = state.keymap {
                if current.stamp <= disk.stamp {
                    current.stamp = clock.tick();
                }
            }
        }
        state.merge_keymap(&disk);
    }

    let Some(ref replica) = state.keymap else {
        return Ok(());
    };
    let json = serde_json::to_vec_pretty(replica)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes_locked(&canonical, &json)
}

/// Acquires the machine-local write lock for `devices/<device_id>/stylus.v1.json`,
/// reconciles any newer same-device write from another window, and publishes atomically.
pub fn publish_device_stylus(
    library_dir: &Path,
    device_id: &str,
    state: &mut ArtistLibraryState,
    clock: &mut LwwClock,
    local_edit_made: bool,
) -> std::io::Result<()> {
    let dest = device_dir(library_dir, device_id).join("stylus.v1.json");
    let canonical =
        resolve_canonical_project_path(&dest).map_err(|e| std::io::Error::other(e.to_string()))?;
    if let Some(parent) = canonical.parent() {
        fs::create_dir_all(parent)?;
    }
    let _lock = ProjectWriteLock::try_acquire(&canonical)
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    ensure_replica_not_evicted_stub(&canonical)?;

    if canonical.is_file() {
        let raw = fs::read_to_string(&canonical)?;
        let disk: StylusReplicaV1 = serde_json::from_str(&raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if disk.schema_version != SYNC_LIBRARY_SCHEMA_VERSION {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("unsupported stylus schema_version {}", disk.schema_version),
            ));
        }
        clock.observe(&disk.stamp);
        if local_edit_made {
            if let Some(ref mut current) = state.stylus {
                if current.stamp <= disk.stamp {
                    current.stamp = clock.tick();
                }
            }
        }
        state.merge_stylus(&disk);
    }

    let Some(ref replica) = state.stylus else {
        return Ok(());
    };
    let json = serde_json::to_vec_pretty(replica)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes_locked(&canonical, &json)
}

pub fn write_device_brushes(
    library_dir: &Path,
    device_id: &str,
    replica: &BrushesReplicaV1,
) -> std::io::Result<()> {
    let path = device_dir(library_dir, device_id).join("brushes.v1.json");
    let json = serde_json::to_vec_pretty(replica)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes(&path, &json)
}

pub fn write_device_swatches(
    library_dir: &Path,
    device_id: &str,
    replica: &SwatchesReplicaV1,
) -> std::io::Result<()> {
    let path = device_dir(library_dir, device_id).join("swatches.v1.json");
    let json = serde_json::to_vec_pretty(replica)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes(&path, &json)
}

pub fn write_device_keymap(
    library_dir: &Path,
    device_id: &str,
    replica: &KeymapReplicaV1,
) -> std::io::Result<()> {
    let path = device_dir(library_dir, device_id).join("keymap.v1.json");
    let json = serde_json::to_vec_pretty(replica)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes(&path, &json)
}

pub fn write_device_stylus(
    library_dir: &Path,
    device_id: &str,
    replica: &StylusReplicaV1,
) -> std::io::Result<()> {
    let path = device_dir(library_dir, device_id).join("stylus.v1.json");
    let json = serde_json::to_vec_pretty(replica)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    atomic_write_bytes(&path, &json)
}

/// Computes an O(1)-per-file metadata fingerprint over `<library_dir>/devices/*/*.v1.json`.
#[must_use]
pub fn library_dir_fast_fingerprint(library_dir: &Path) -> u64 {
    let devices_root = library_dir.join("devices");
    let Ok(device_entries) = fs::read_dir(&devices_root) else {
        return 0;
    };
    let mut device_names = Vec::new();
    for entry in device_entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_icloud_stub_name(&name) && entry.path().is_dir() {
            device_names.push(name);
        }
    }
    device_names.sort();

    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };

    for dev_name in device_names {
        let dev_path = devices_root.join(&dev_name);
        for file_name in [
            "brushes.v1.json",
            "swatches.v1.json",
            "keymap.v1.json",
            "stylus.v1.json",
        ] {
            let file_path = dev_path.join(file_name);
            if let Ok(meta) = fs::metadata(&file_path) {
                feed(dev_name.as_bytes());
                feed(b"/");
                feed(file_name.as_bytes());
                feed(&meta.len().to_le_bytes());
                if let Ok(mtime) = meta.modified() {
                    if let Ok(dur) = mtime.duration_since(UNIX_EPOCH) {
                        feed(&dur.as_nanos().to_le_bytes());
                    }
                }
                if let Ok(ident) = canonical_file_identity(&file_path) {
                    feed(format!("{ident:?}").as_bytes());
                }
            }
        }
    }

    hash
}

/// Reads and merges all per-device replica domain files from `<library_dir>/devices/*/`.
///
/// Malformed JSON, evicted `.icloud` stubs, and future unsupported `schema_version` files are
/// skipped cleanly without overwriting or seeding defaults over existing files.
pub fn load_and_merge_library_dir(
    library_dir: &Path,
    state: &mut ArtistLibraryState,
    mut clock: Option<&mut LwwClock>,
) -> LibraryScanReport {
    let mut report = LibraryScanReport {
        directory_fingerprint: library_dir_fast_fingerprint(library_dir),
        ..Default::default()
    };
    let devices_root = library_dir.join("devices");
    let Ok(device_entries) = fs::read_dir(&devices_root) else {
        return report;
    };
    let mut device_dirs = Vec::new();
    for entry in device_entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_icloud_stub_name(&name) {
            report.pending_icloud_files += 1;
        } else if entry.path().is_dir() {
            device_dirs.push(entry.path());
        }
    }
    device_dirs.sort();

    for dev_path in device_dirs {
        if let Ok(sub_entries) = fs::read_dir(&dev_path) {
            for sub in sub_entries.flatten() {
                let name = sub.file_name().to_string_lossy().into_owned();
                if is_icloud_stub_name(&name) {
                    report.pending_icloud_files += 1;
                }
            }
        }

        let brushes_path = dev_path.join("brushes.v1.json");
        if brushes_path.is_file() {
            match fs::read_to_string(&brushes_path)
                .map_err(|e| e.to_string())
                .and_then(|raw| {
                    serde_json::from_str::<BrushesReplicaV1>(&raw).map_err(|e| e.to_string())
                }) {
                Ok(parsed) if parsed.schema_version == SYNC_LIBRARY_SCHEMA_VERSION => {
                    report.files_read += 1;
                    if let Some(ref mut c) = clock {
                        for entry in parsed.entries.values() {
                            c.observe(&entry.stamp);
                        }
                        for entry in parsed.textures.values() {
                            c.observe(&entry.stamp);
                        }
                    }
                    if state.merge_brushes(&parsed) {
                        report.changed = true;
                    }
                }
                Ok(other) => {
                    report.unsupported_files += 1;
                    report.warnings.push(format!(
                        "unsupported brushes schema_version {} in {}",
                        other.schema_version,
                        brushes_path.display()
                    ));
                }
                Err(err) => {
                    report.unreadable_files += 1;
                    report
                        .warnings
                        .push(format!("failed reading {}: {err}", brushes_path.display()));
                }
            }
        }

        let swatches_path = dev_path.join("swatches.v1.json");
        if swatches_path.is_file() {
            match fs::read_to_string(&swatches_path)
                .map_err(|e| e.to_string())
                .and_then(|raw| {
                    serde_json::from_str::<SwatchesReplicaV1>(&raw).map_err(|e| e.to_string())
                }) {
                Ok(parsed) if parsed.schema_version == SYNC_LIBRARY_SCHEMA_VERSION => {
                    report.files_read += 1;
                    if let Some(ref mut c) = clock {
                        for entry in parsed.entries.values() {
                            c.observe(&entry.stamp);
                        }
                    }
                    if state.merge_swatches(&parsed) {
                        report.changed = true;
                    }
                }
                Ok(other) => {
                    report.unsupported_files += 1;
                    report.warnings.push(format!(
                        "unsupported swatches schema_version {} in {}",
                        other.schema_version,
                        swatches_path.display()
                    ));
                }
                Err(err) => {
                    report.unreadable_files += 1;
                    report
                        .warnings
                        .push(format!("failed reading {}: {err}", swatches_path.display()));
                }
            }
        }

        let keymap_path = dev_path.join("keymap.v1.json");
        if keymap_path.is_file() {
            match fs::read_to_string(&keymap_path)
                .map_err(|e| e.to_string())
                .and_then(|raw| {
                    serde_json::from_str::<KeymapReplicaV1>(&raw).map_err(|e| e.to_string())
                }) {
                Ok(parsed) if parsed.schema_version == SYNC_LIBRARY_SCHEMA_VERSION => {
                    report.files_read += 1;
                    if let Some(ref mut c) = clock {
                        c.observe(&parsed.stamp);
                    }
                    if state.merge_keymap(&parsed) {
                        report.changed = true;
                    }
                }
                Ok(other) => {
                    report.unsupported_files += 1;
                    report.warnings.push(format!(
                        "unsupported keymap schema_version {} in {}",
                        other.schema_version,
                        keymap_path.display()
                    ));
                }
                Err(err) => {
                    report.unreadable_files += 1;
                    report
                        .warnings
                        .push(format!("failed reading {}: {err}", keymap_path.display()));
                }
            }
        }

        let stylus_path = dev_path.join("stylus.v1.json");
        if stylus_path.is_file() {
            match fs::read_to_string(&stylus_path)
                .map_err(|e| e.to_string())
                .and_then(|raw| {
                    serde_json::from_str::<StylusReplicaV1>(&raw).map_err(|e| e.to_string())
                }) {
                Ok(parsed) if parsed.schema_version == SYNC_LIBRARY_SCHEMA_VERSION => {
                    report.files_read += 1;
                    if let Some(ref mut c) = clock {
                        c.observe(&parsed.stamp);
                    }
                    if state.merge_stylus(&parsed) {
                        report.changed = true;
                    }
                }
                Ok(other) => {
                    report.unsupported_files += 1;
                    report.warnings.push(format!(
                        "unsupported stylus schema_version {} in {}",
                        other.schema_version,
                        stylus_path.display()
                    ));
                }
                Err(err) => {
                    report.unreadable_files += 1;
                    report
                        .warnings
                        .push(format!("failed reading {}: {err}", stylus_path.display()));
                }
            }
        }
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stamp(ms: u64, seq: u64, dev: &str) -> LwwStamp {
        LwwStamp {
            updated_at_ms: ms,
            seq,
            device_id: dev.to_owned(),
        }
    }

    #[test]
    fn offline_replicas_converge_identically_with_tombstones_and_payloads() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "saier-sync-library-crdt-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).unwrap();

        // Replica A: creates Brush 0 & Brush 1 (with custom tip + PNG icon), adds Red swatch.
        let mut rep_a = ArtistLibraryState::default();
        let mut b0 = BrushPreset::default_pen(6.0);
        b0.id = "brush-a-0".to_owned();
        b0.name = "A Ink".to_owned();
        rep_a.record_brush_upsert(stamp(100, 0, "dev-a"), b0, None, None, None);

        let mut b1 = BrushPreset::default_pencil(4.0);
        b1.id = "brush-a-1".to_owned();
        b1.name = "A Charcoal".to_owned();
        b1.tip_id = "tip-a-1".to_owned();
        b1.icon = Some("custom:charcoal".to_owned());
        let tip1 = CustomBrushTip::new("tip-a-1", "Charcoal", 4, 4, vec![200u8; 16]).unwrap();
        let icon_b64 = encode_icon_rgba_to_base64(2, 2, &[255u8; 16]).unwrap();
        rep_a.record_brush_upsert(
            stamp(110, 0, "dev-a"),
            b1,
            Some(tip1.clone()),
            Some("custom:charcoal".to_owned()),
            Some(icon_b64.clone()),
        );
        rep_a.record_swatch_upsert([1.0, 0.0, 0.0, 1.0], stamp(120, 0, "dev-a"));

        // Replica B starts from snapshot at t=100, then offline: deletes Brush 0, creates Brush 2, adds Blue swatch.
        let mut rep_b = ArtistLibraryState::default();
        rep_b.merge_brushes(&rep_a.to_brushes_replica());
        rep_b.record_brush_delete("brush-a-0", stamp(200, 0, "dev-b"));
        let mut b2 = BrushPreset::default_marker(12.0);
        b2.id = "brush-b-2".to_owned();
        b2.name = "B Marker".to_owned();
        rep_b.record_brush_upsert(stamp(210, 0, "dev-b"), b2, None, None, None);
        rep_b.record_swatch_upsert([0.0, 0.0, 1.0, 1.0], stamp(220, 0, "dev-b"));

        // Write each device to its own isolated folder under tmp_dir.
        write_device_brushes(&tmp_dir, "dev-a", &rep_a.to_brushes_replica()).unwrap();
        write_device_swatches(&tmp_dir, "dev-a", &rep_a.to_swatches_replica()).unwrap();
        write_device_brushes(&tmp_dir, "dev-b", &rep_b.to_brushes_replica()).unwrap();
        write_device_swatches(&tmp_dir, "dev-b", &rep_b.to_swatches_replica()).unwrap();

        // Inject malformed file and future schema_version=99 file alongside an .icloud stub:
        // must be skipped cleanly without clobbering or crashing.
        let bad_dir = tmp_dir.join("devices").join("dev-bad");
        fs::create_dir_all(&bad_dir).unwrap();
        fs::write(bad_dir.join("brushes.v1.json"), b"{not valid json").unwrap();
        fs::write(
            bad_dir.join("swatches.v1.json"),
            br#"{"schema_version":99,"entries":{}}"#,
        )
        .unwrap();
        fs::write(bad_dir.join(".keymap.v1.json.icloud"), b"stub").unwrap();

        let mut merged_ab = ArtistLibraryState::default();
        let report_ab = load_and_merge_library_dir(&tmp_dir, &mut merged_ab, None);
        assert_eq!(report_ab.files_read, 4);
        assert_eq!(report_ab.warnings.len(), 2);

        // Idempotent second merge makes zero changes.
        let report_idem = load_and_merge_library_dir(&tmp_dir, &mut merged_ab, None);
        assert!(!report_idem.changed);

        // Reversed delivery order (B first, then A) converges to the exact same state.
        let mut merged_ba = ArtistLibraryState::default();
        merged_ba.merge_brushes(&rep_b.to_brushes_replica());
        merged_ba.merge_swatches(&rep_b.to_swatches_replica());
        merged_ba.merge_brushes(&rep_a.to_brushes_replica());
        merged_ba.merge_swatches(&rep_a.to_swatches_replica());

        assert_eq!(merged_ab.brushes, merged_ba.brushes);
        assert_eq!(merged_ab.swatches, merged_ba.swatches);

        // Tombstone kept Brush 0 deleted despite Device A still advertising it at t=100.
        let active_ids: Vec<&str> = merged_ab
            .active_brushes()
            .into_iter()
            .map(|e| e.preset.as_ref().unwrap().id.as_str())
            .collect();
        assert_eq!(active_ids, vec!["brush-a-1", "brush-b-2"]);

        // Tip & custom PNG icon survived roundtrip.
        let b1_entry = merged_ab
            .active_brushes()
            .into_iter()
            .find(|e| e.preset.as_ref().unwrap().id == "brush-a-1")
            .unwrap();
        assert_eq!(b1_entry.tip.as_ref(), Some(&tip1));
        assert_eq!(
            decode_icon_base64_to_rgba(b1_entry.icon_png_base64.as_deref().unwrap()),
            Some((2, 2, vec![255u8; 16]))
        );

        // Intentional empty swatches preserved after deleting both.
        merged_ab.record_swatch_delete([1.0, 0.0, 0.0, 1.0], stamp(300, 0, "dev-a"));
        merged_ab.record_swatch_delete([0.0, 0.0, 1.0, 1.0], stamp(301, 0, "dev-a"));
        assert!(merged_ab.active_swatches().is_empty());

        // Zero .lock or .tmp files inside device dirs.
        for dev in ["dev-a", "dev-b"] {
            let mut names: Vec<String> = fs::read_dir(tmp_dir.join("devices").join(dev))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            assert_eq!(names, vec!["brushes.v1.json", "swatches.v1.json"]);
        }

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
