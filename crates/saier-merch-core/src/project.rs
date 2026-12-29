//! Self-contained `.saiermerch` project format (ZIP STORE container) and immutable print undo stack.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::artwork::PrintArtworkTransform;
use crate::delivery::BleedFillMode;
use crate::motion::{MotionAction, VideoShape};
use crate::png_meta::crc32;
use crate::template::{PrintGuideRole, PrintTemplateSpec};
use crate::turntable::TurntablePreferences;
use crate::MerchCoreError;

/// Current manifest schema identifier for `.saiermerch` project archives.
pub const MERCH_PROJECT_SCHEMA: &str = "saier.merch-project.v1";

/// Default maximum number of print undo snapshots retained in memory.
pub const DEFAULT_UNDO_LIMIT: usize = 40;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MerchFinish {
    #[default]
    Gloss,
    Matte,
    Holo,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MerchFoil {
    #[default]
    None,
    Gold,
    Silver,
    Rose,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MerchPalette {
    #[default]
    Sakura,
    Sky,
    Oat,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PosterScene {
    #[default]
    Card,
    Bag,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PosterShape {
    #[default]
    Portrait,
    Square,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShowcaseStyling {
    pub finish: MerchFinish,
    pub foil: MerchFoil,
    pub shadow: bool,
    pub ring: bool,
    pub yaw: f64,
    pub gloss: f64,
}

impl Default for ShowcaseStyling {
    fn default() -> Self {
        Self {
            finish: MerchFinish::Gloss,
            foil: MerchFoil::None,
            shadow: true,
            ring: true,
            yaw: -12.0,
            gloss: 68.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PosterSettings {
    pub scene: PosterScene,
    pub palette: MerchPalette,
    pub shape: PosterShape,
    pub title: String,
    pub author: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MotionPreferences {
    pub action: MotionAction,
    pub cutout: bool,
    pub video_shape: VideoShape,
}

impl Default for MotionPreferences {
    fn default() -> Self {
        Self {
            action: MotionAction::Peel,
            cutout: true,
            video_shape: VideoShape::Portrait,
        }
    }
}

/// Optional asset archive entry paths recorded inside `manifest.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MerchAssetRefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foil_mask_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_path: Option<String>,
}

/// Top-level JSON manifest stored at `manifest.json` inside a `.saiermerch` archive.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchProjectManifest {
    pub schema: String,
    pub spec: PrintTemplateSpec,
    pub transform: PrintArtworkTransform,
    #[serde(default)]
    pub hidden_guides: Vec<PrintGuideRole>,
    #[serde(default = "default_true")]
    pub die_cut_enabled: bool,
    #[serde(default)]
    pub bleed_fill: BleedFillMode,
    /// Measured item thickness in millimeters remembered per template ID (outside print undo).
    #[serde(default)]
    pub thicknesses_mm: BTreeMap<String, f64>,
    #[serde(default)]
    pub styling: ShowcaseStyling,
    #[serde(default)]
    pub poster: PosterSettings,
    #[serde(default)]
    pub motion: MotionPreferences,
    #[serde(default)]
    pub turntable: TurntablePreferences,
    #[serde(default)]
    pub assets: MerchAssetRefs,
}

const fn default_true() -> bool {
    true
}

/// Raw binary asset payloads bundled with a `.saiermerch` project.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct MerchProjectAssets {
    pub artwork: Option<Vec<u8>>,
    pub foil_mask: Option<Vec<u8>>,
    pub preview_png: Option<Vec<u8>>,
}

/// Complete in-memory `.saiermerch` project.
#[derive(Clone, Debug, PartialEq)]
pub struct MerchProject {
    pub manifest: MerchProjectManifest,
    pub assets: MerchProjectAssets,
}

const ZIP_LOCAL_SIG: u32 = 0x0403_4B50;
const ZIP_CENTRAL_SIG: u32 = 0x0201_4B50;
const ZIP_EOCD_SIG: u32 = 0x0605_4B50;
const ZIP_VERSION: u16 = 20;
const ZIP_METHOD_STORE: u16 = 0;

fn validate_entry_path(name: &str) -> Result<(), MerchCoreError> {
    if name.is_empty()
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains('\\')
        || name.contains('\0')
        || name
            .split('/')
            .any(|seg| seg.is_empty() || seg == ".." || seg == ".")
    {
        return Err(MerchCoreError::Archive(format!(
            "Unsafe archive entry path: {name}"
        )));
    }
    Ok(())
}

pub(crate) fn write_zip_store(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, MerchCoreError> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    const ZIP_UTF8_FLAG: u16 = 0x0800;

    for &(name, data) in entries {
        validate_entry_path(name)?;
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len())
            .map_err(|_| MerchCoreError::Archive("Entry name too long".to_owned()))?;
        let data_len = u32::try_from(data.len())
            .map_err(|_| MerchCoreError::Archive("Entry exceeds 4 GiB ZIP limit".to_owned()))?;
        let local_offset = u32::try_from(out.len())
            .map_err(|_| MerchCoreError::Archive("Archive exceeds 4 GiB ZIP limit".to_owned()))?;
        let checksum = crc32(data);

        // Local file header
        out.extend_from_slice(&ZIP_LOCAL_SIG.to_le_bytes());
        out.extend_from_slice(&ZIP_VERSION.to_le_bytes());
        out.extend_from_slice(&ZIP_UTF8_FLAG.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&ZIP_METHOD_STORE.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0u16.to_le_bytes()); // mod date
        out.extend_from_slice(&checksum.to_le_bytes());
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        // Central directory header
        central.extend_from_slice(&ZIP_CENTRAL_SIG.to_le_bytes());
        central.extend_from_slice(&ZIP_VERSION.to_le_bytes());
        central.extend_from_slice(&ZIP_VERSION.to_le_bytes());
        central.extend_from_slice(&ZIP_UTF8_FLAG.to_le_bytes());
        central.extend_from_slice(&ZIP_METHOD_STORE.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&checksum.to_le_bytes());
        central.extend_from_slice(&data_len.to_le_bytes());
        central.extend_from_slice(&data_len.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let central_offset = u32::try_from(out.len())
        .map_err(|_| MerchCoreError::Archive("Archive exceeds 4 GiB ZIP limit".to_owned()))?;
    let central_size = u32::try_from(central.len())
        .map_err(|_| MerchCoreError::Archive("Central directory too large".to_owned()))?;
    let entry_count = u16::try_from(entries.len())
        .map_err(|_| MerchCoreError::Archive("Too many archive entries".to_owned()))?;

    out.extend_from_slice(&central);

    // End of central directory record
    out.extend_from_slice(&ZIP_EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number
    out.extend_from_slice(&0u16.to_le_bytes()); // central dir disk
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&entry_count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len

    Ok(out)
}

fn read_u16_le(bytes: &[u8], off: usize) -> Result<u16, MerchCoreError> {
    let slice = bytes
        .get(off..off + 2)
        .ok_or_else(|| MerchCoreError::Archive("Truncated ZIP archive".to_owned()))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Result<u32, MerchCoreError> {
    let slice = bytes
        .get(off..off + 4)
        .ok_or_else(|| MerchCoreError::Archive("Truncated ZIP archive".to_owned()))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_zip_store(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>, MerchCoreError> {
    if bytes.len() < 22 {
        return Err(MerchCoreError::Archive("Archive too short".to_owned()));
    }
    let search_start = bytes.len().saturating_sub(22 + 65_535);
    let mut eocd_off = None;
    for i in (search_start..=bytes.len() - 22).rev() {
        if read_u32_le(bytes, i)? == ZIP_EOCD_SIG {
            eocd_off = Some(i);
            break;
        }
    }
    let eocd = eocd_off.ok_or_else(|| {
        MerchCoreError::Archive("Missing ZIP end-of-central-directory".to_owned())
    })?;
    let total_entries = read_u16_le(bytes, eocd + 10)? as usize;
    let cd_offset = read_u32_le(bytes, eocd + 16)? as usize;

    let mut pos = cd_offset;
    let mut entries = BTreeMap::new();
    for _ in 0..total_entries {
        if read_u32_le(bytes, pos)? != ZIP_CENTRAL_SIG {
            return Err(MerchCoreError::Archive(
                "Invalid ZIP central directory header".to_owned(),
            ));
        }
        let method = read_u16_le(bytes, pos + 10)?;
        if method != ZIP_METHOD_STORE {
            return Err(MerchCoreError::Archive(format!(
                "Unsupported ZIP compression method: {method}"
            )));
        }
        let expected_crc = read_u32_le(bytes, pos + 16)?;
        let comp_size = read_u32_le(bytes, pos + 20)? as usize;
        let uncomp_size = read_u32_le(bytes, pos + 24)? as usize;
        if comp_size != uncomp_size {
            return Err(MerchCoreError::Archive(
                "Mismatched stored entry sizes".to_owned(),
            ));
        }
        let name_len = read_u16_le(bytes, pos + 28)? as usize;
        let extra_len = read_u16_le(bytes, pos + 30)? as usize;
        let comment_len = read_u16_le(bytes, pos + 32)? as usize;
        let local_offset = read_u32_le(bytes, pos + 42)? as usize;

        let name_bytes = bytes
            .get(pos + 46..pos + 46 + name_len)
            .ok_or_else(|| MerchCoreError::Archive("Truncated entry name".to_owned()))?;
        let name = std::str::from_utf8(name_bytes)
            .map_err(|_| MerchCoreError::Archive("Entry name is not valid UTF-8".to_owned()))?;
        validate_entry_path(name)?;

        if read_u32_le(bytes, local_offset)? != ZIP_LOCAL_SIG {
            return Err(MerchCoreError::Archive(
                "Invalid ZIP local file header".to_owned(),
            ));
        }
        let local_name_len = read_u16_le(bytes, local_offset + 26)? as usize;
        let local_extra_len = read_u16_le(bytes, local_offset + 28)? as usize;
        let data_start = local_offset
            .checked_add(30 + local_name_len + local_extra_len)
            .ok_or_else(|| MerchCoreError::Archive("ZIP offset overflow".to_owned()))?;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or_else(|| MerchCoreError::Archive("ZIP size overflow".to_owned()))?;
        let data = bytes
            .get(data_start..data_end)
            .ok_or_else(|| MerchCoreError::Archive("Truncated entry payload".to_owned()))?;

        let actual_crc = crc32(data);
        if actual_crc != expected_crc {
            return Err(MerchCoreError::Archive(format!(
                "CRC-32 mismatch for entry '{name}': expected {expected_crc:#010x}, got {actual_crc:#010x}"
            )));
        }

        entries.insert(name.to_owned(), data.to_vec());
        pos = pos
            .checked_add(46 + name_len + extra_len + comment_len)
            .ok_or_else(|| MerchCoreError::Archive("Central directory overflow".to_owned()))?;
    }

    Ok(entries)
}

impl MerchProject {
    /// Serialize the project and its bundled assets into a `.saiermerch` ZIP STORE archive.
    pub fn to_zip_bytes(&self) -> Result<Vec<u8>, MerchCoreError> {
        if self.manifest.schema != MERCH_PROJECT_SCHEMA {
            return Err(MerchCoreError::InvalidInput(format!(
                "Unsupported project schema: {}",
                self.manifest.schema
            )));
        }
        let mut manifest = self.manifest.clone();
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();

        if let Some(ref artwork) = self.assets.artwork {
            let path = manifest
                .assets
                .artwork_path
                .clone()
                .unwrap_or_else(|| "assets/artwork.bin".to_owned());
            validate_entry_path(&path)?;
            manifest.assets.artwork_path = Some(path.clone());
            entries.push((path, artwork.clone()));
        } else {
            manifest.assets.artwork_path = None;
        }

        if let Some(ref mask) = self.assets.foil_mask {
            let path = manifest
                .assets
                .foil_mask_path
                .clone()
                .unwrap_or_else(|| "assets/foil-mask.bin".to_owned());
            validate_entry_path(&path)?;
            manifest.assets.foil_mask_path = Some(path.clone());
            entries.push((path, mask.clone()));
        } else {
            manifest.assets.foil_mask_path = None;
        }

        if let Some(ref preview) = self.assets.preview_png {
            let path = manifest
                .assets
                .preview_path
                .clone()
                .unwrap_or_else(|| "preview.png".to_owned());
            validate_entry_path(&path)?;
            manifest.assets.preview_path = Some(path.clone());
            entries.push((path, preview.clone()));
        } else {
            manifest.assets.preview_path = None;
        }

        let manifest_json = serde_json::to_vec_pretty(&manifest)?;
        let mut refs: Vec<(&str, &[u8])> = Vec::with_capacity(entries.len() + 1);
        refs.push(("manifest.json", &manifest_json));
        for (name, data) in &entries {
            refs.push((name.as_str(), data.as_slice()));
        }
        write_zip_store(&refs)
    }

    /// Deserialize and CRC-verify a `.saiermerch` ZIP STORE archive.
    pub fn from_zip_bytes(bytes: &[u8]) -> Result<Self, MerchCoreError> {
        let mut entries = read_zip_store(bytes)?;
        let manifest_bytes = entries
            .remove("manifest.json")
            .ok_or_else(|| MerchCoreError::Archive("Missing manifest.json".to_owned()))?;
        let manifest: MerchProjectManifest = serde_json::from_slice(&manifest_bytes)?;
        if manifest.schema != MERCH_PROJECT_SCHEMA {
            return Err(MerchCoreError::Archive(format!(
                "Unsupported project schema: {}",
                manifest.schema
            )));
        }

        let take_opt = |path: &Option<String>,
                        map: &mut BTreeMap<String, Vec<u8>>|
         -> Result<Option<Vec<u8>>, MerchCoreError> {
            match path {
                Some(p) => {
                    validate_entry_path(p)?;
                    map.remove(p)
                        .map(Some)
                        .ok_or_else(|| MerchCoreError::Archive(format!("Missing asset entry: {p}")))
                }
                None => Ok(None),
            }
        };

        let artwork = take_opt(&manifest.assets.artwork_path, &mut entries)?;
        let foil_mask = take_opt(&manifest.assets.foil_mask_path, &mut entries)?;
        let preview_png = take_opt(&manifest.assets.preview_path, &mut entries)?;

        Ok(Self {
            manifest,
            assets: MerchProjectAssets {
                artwork,
                foil_mask,
                preview_png,
            },
        })
    }
}

/// Immutable print design state tracked in [`MerchUndoStack`].
/// Display preferences (finish, foil, thickness, poster copy, motion) deliberately live outside.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchDesignSnapshot {
    pub spec: PrintTemplateSpec,
    pub transform: PrintArtworkTransform,
    pub hidden_guides: Vec<PrintGuideRole>,
    pub die_cut_enabled: bool,
    #[serde(default)]
    pub bleed_fill: BleedFillMode,
    pub artwork_id: Option<String>,
}

impl MerchDesignSnapshot {
    /// Equality check treating sub-nanometer floating-point transform drift as unchanged.
    #[must_use]
    pub fn approx_eq(&self, other: &Self) -> bool {
        const EPS: f64 = 1e-9;
        self.spec == other.spec
            && self.hidden_guides == other.hidden_guides
            && self.die_cut_enabled == other.die_cut_enabled
            && self.bleed_fill == other.bleed_fill
            && self.artwork_id == other.artwork_id
            && (self.transform.offset_x - other.transform.offset_x).abs() <= EPS
            && (self.transform.offset_y - other.transform.offset_y).abs() <= EPS
            && (self.transform.scale - other.transform.scale).abs() <= EPS
            && (self.transform.rotation - other.transform.rotation).abs() <= EPS
    }
}

/// Bounded undo/redo stack holding only lightweight immutable design snapshots.
#[derive(Clone, Debug)]
pub struct MerchUndoStack {
    max_steps: usize,
    current: MerchDesignSnapshot,
    past: Vec<MerchDesignSnapshot>,
    future: Vec<MerchDesignSnapshot>,
}

impl MerchUndoStack {
    #[must_use]
    pub fn new(initial: MerchDesignSnapshot, max_steps: usize) -> Self {
        Self {
            max_steps: max_steps.max(1),
            current: initial,
            past: Vec::new(),
            future: Vec::new(),
        }
    }

    #[must_use]
    pub const fn current(&self) -> &MerchDesignSnapshot {
        &self.current
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    #[must_use]
    pub fn past_len(&self) -> usize {
        self.past.len()
    }

    /// Record a new design state if it differs from the current snapshot.
    pub fn commit(&mut self, next: MerchDesignSnapshot) {
        if next == self.current {
            return;
        }
        let prev = std::mem::replace(&mut self.current, next);
        self.past.push(prev);
        if self.past.len() > self.max_steps {
            let overflow = self.past.len() - self.max_steps;
            self.past.drain(0..overflow);
        }
        self.future.clear();
    }

    /// Replace the current snapshot in place without pushing an undo step (live gestures).
    pub fn replace_current(&mut self, next: MerchDesignSnapshot) {
        self.current = next;
    }

    /// Commit an active live gesture by pushing `previous` once if state actually changed.
    pub fn commit_from(&mut self, previous: MerchDesignSnapshot) {
        if previous.approx_eq(&self.current) {
            self.current = previous;
            return;
        }
        self.past.push(previous);
        if self.past.len() > self.max_steps {
            let overflow = self.past.len() - self.max_steps;
            self.past.drain(0..overflow);
        }
        self.future.clear();
    }

    /// Step backward one commit, returning the restored snapshot if available.
    pub fn undo(&mut self) -> Option<&MerchDesignSnapshot> {
        let prev = self.past.pop()?;
        let cur = std::mem::replace(&mut self.current, prev);
        self.future.push(cur);
        Some(&self.current)
    }

    /// Step forward one commit, returning the restored snapshot if available.
    pub fn redo(&mut self) -> Option<&MerchDesignSnapshot> {
        let next = self.future.pop()?;
        let cur = std::mem::replace(&mut self.current, next);
        self.past.push(cur);
        Some(&self.current)
    }

    /// Clear undo and redo history (e.g. when importing a new artwork).
    pub fn clear(&mut self, reset_to: Option<MerchDesignSnapshot>) {
        if let Some(next) = reset_to {
            self.current = next;
        }
        self.past.clear();
        self.future.clear();
    }
}
