//! M10-01 AI Lineart Cleanup engine for Saier Studio.
//!
//! Provides opt-in AI-assisted lineart cleanup over a smart ROI with aspect-ratio
//! padding, anti-drift alignment, transparent alpha extraction/decontamination,
//! OS-native secure credential storage, and pluggable providers (`Gemini`, `Codex`,
//! and deterministic `Mock` for offline tests).

use std::ffi::OsStr;
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use serde::{Deserialize, Serialize};

use saier_scene::{
    srgb_to_linear_f32, DocumentSnapshot, NodeId, RectU32, TilePool, VectorPoint, VectorStroke,
    VectorStrokeStyle, TILE_SIZE,
};

use crate::updater::{configure_silent_command, is_safe_http_url};

const AI_KEYCHAIN_SERVICE: &str = "fun.yunle.saier.ai";
const AI_KEYCHAIN_ACCOUNT: &str = "gemini_api_key";

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

// ---------------------------------------------------------------------------
// 1. Preferences & Enums
// ---------------------------------------------------------------------------

/// AI backend provider used for lineart cleanup.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiCleanupProviderKind {
    #[default]
    Gemini,
    Codex,
}

/// Target output resolution tier for Gemini image generation.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeminiImageSize {
    Size1K,
    #[default]
    Size2K,
    Size4K,
}

impl GeminiImageSize {
    /// Returns the API string expected by Gemini `imageConfig.imageSize`.
    #[must_use]
    pub const fn as_api_str(self) -> &'static str {
        match self {
            Self::Size1K => "1K",
            Self::Size2K => "2K",
            Self::Size4K => "4K",
        }
    }
}

/// Desired artistic ink/pencil cleanup style.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupLineStyle {
    #[default]
    CelClosed,
    MangaDynamic,
    SketchPencil,
    KeepHandDrawn,
}

/// Viewport comparison mode for inspecting AI cleanup proposals against the draft.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalCompareMode {
    #[default]
    Overlay,
    Split,
    RedBlue,
}

const fn default_true() -> bool {
    true
}

fn default_gemini_model() -> String {
    "gemini-nano-banana-3".to_owned()
}

fn default_gemini_base_url() -> String {
    "https://generativelanguage.googleapis.com".to_owned()
}

/// Non-secret user preferences for AI lineart cleanup.
///
/// API keys are never stored in this struct; they live in the OS keychain or
/// environment variables.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiAssistPrefs {
    pub enabled: bool,
    pub provider: AiCleanupProviderKind,
    #[serde(default = "default_gemini_model")]
    pub gemini_model: String,
    #[serde(default = "default_gemini_base_url")]
    pub gemini_base_url: String,
    pub gemini_image_size: GeminiImageSize,
    #[serde(default = "default_true")]
    pub gemini_thinking: bool,
    pub codex_model: String,
    pub codex_executable: String,
    pub line_style: CleanupLineStyle,
    #[serde(default = "default_true")]
    pub auto_align: bool,
    pub privacy_acknowledged: bool,
    #[serde(default = "default_true")]
    pub show_inking_animation: bool,
    pub timelapse_record_strokes: bool,
}

impl Default for AiAssistPrefs {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: AiCleanupProviderKind::Gemini,
            gemini_model: default_gemini_model(),
            gemini_base_url: default_gemini_base_url(),
            gemini_image_size: GeminiImageSize::Size2K,
            gemini_thinking: true,
            codex_model: String::new(),
            codex_executable: String::new(),
            line_style: CleanupLineStyle::CelClosed,
            auto_align: true,
            privacy_acknowledged: false,
            show_inking_animation: true,
            timelapse_record_strokes: false,
        }
    }
}

// ---------------------------------------------------------------------------
// 2. OS Secure Credential Storage
// ---------------------------------------------------------------------------

/// Origin from which the active Gemini API key was resolved.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CredentialSource {
    Keychain,
    Environment,
    None,
}

fn validate_credential_value(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("API key must not be empty".to_owned());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c == '"' || c == '\'' || c == '\\' || c == '\n' || c == '\r')
    {
        return Err(
            "API key contains invalid control characters, backslashes, or quotes".to_owned(),
        );
    }
    Ok(trimmed.to_owned())
}

fn read_env_gemini_api_key() -> Option<String> {
    for var in ["GEMINI_API_KEY", "GOOGLE_API_KEY"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// Returns where the Gemini API key is currently sourced from without exposing its value.
#[must_use]
pub fn gemini_credential_source() -> CredentialSource {
    if read_keychain_gemini_api_key().is_some() {
        CredentialSource::Keychain
    } else if read_env_gemini_api_key().is_some() {
        CredentialSource::Environment
    } else {
        CredentialSource::None
    }
}

/// Resolves the Gemini API key, checking the OS keychain first and falling back
/// to `GEMINI_API_KEY` / `GOOGLE_API_KEY` environment variables.
#[must_use]
pub fn get_gemini_api_key() -> Option<String> {
    read_keychain_gemini_api_key().or_else(read_env_gemini_api_key)
}

/// Stores the Gemini API key in the OS secure credential store.
pub fn set_gemini_api_key(api_key: &str) -> Result<(), String> {
    let clean = validate_credential_value(api_key)?;
    write_keychain_gemini_api_key(&clean)
}

/// Removes the Gemini API key from the OS secure credential store.
pub fn delete_gemini_api_key() -> Result<(), String> {
    remove_keychain_gemini_api_key()
}

#[cfg(target_os = "macos")]
fn read_keychain_gemini_api_key() -> Option<String> {
    let mut cmd = Command::new("/usr/bin/security");
    configure_silent_command(&mut cmd);
    let out = cmd
        .args([
            "find-generic-password",
            "-s",
            AI_KEYCHAIN_SERVICE,
            "-a",
            AI_KEYCHAIN_ACCOUNT,
            "-w",
        ])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8(out.stdout).ok()?;
    let trimmed = val.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

#[cfg(target_os = "macos")]
fn write_keychain_gemini_api_key(key: &str) -> Result<(), String> {
    let mut cmd = Command::new("/usr/bin/security");
    configure_silent_command(&mut cmd);
    let mut child = cmd
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to launch macOS security tool: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let line = format!(
            "add-generic-password -U -s \"{AI_KEYCHAIN_SERVICE}\" -a \"{AI_KEYCHAIN_ACCOUNT}\" -w \"{key}\"\n"
        );
        stdin
            .write_all(line.as_bytes())
            .map_err(|e| format!("failed to write keychain command: {e}"))?;
    }

    let out = child
        .wait_with_output()
        .map_err(|e| format!("failed waiting for macOS security tool: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("macOS keychain write failed with {}", out.status)
        } else {
            format!("macOS keychain write failed: {stderr}")
        });
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn remove_keychain_gemini_api_key() -> Result<(), String> {
    let mut cmd = Command::new("/usr/bin/security");
    configure_silent_command(&mut cmd);
    let out = cmd
        .args([
            "delete-generic-password",
            "-s",
            AI_KEYCHAIN_SERVICE,
            "-a",
            AI_KEYCHAIN_ACCOUNT,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("failed to launch macOS security tool: {e}"))?;
    if out.status.success() || out.status.code() == Some(44) {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    if stderr.contains("could not be found") {
        return Ok(());
    }
    Err(if stderr.is_empty() {
        format!("macOS keychain delete failed with {}", out.status)
    } else {
        format!("macOS keychain delete failed: {stderr}")
    })
}

#[cfg(target_os = "windows")]
mod win_cred {
    use std::ffi::c_void;
    use std::ptr;

    use super::{AI_KEYCHAIN_ACCOUNT, AI_KEYCHAIN_SERVICE};

    const CRED_TYPE_GENERIC: u32 = 1;
    const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
    const ERROR_NOT_FOUND: i32 = 1168;

    #[repr(C)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    #[repr(C)]
    struct CredentialW {
        flags: u32,
        cred_type: u32,
        target_name: *mut u16,
        comment: *mut u16,
        last_written: FileTime,
        credential_blob_size: u32,
        credential_blob: *mut u8,
        persist: u32,
        attribute_count: u32,
        attributes: *mut c_void,
        target_alias: *mut u16,
        user_name: *mut u16,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn CredReadW(
            target_name: *const u16,
            cred_type: u32,
            flags: u32,
            credential: *mut *mut CredentialW,
        ) -> i32;
        fn CredWriteW(credential: *const CredentialW, flags: u32) -> i32;
        fn CredDeleteW(target_name: *const u16, cred_type: u32, flags: u32) -> i32;
        fn CredFree(buffer: *mut c_void);
    }

    fn target_utf16() -> Vec<u16> {
        format!("{AI_KEYCHAIN_SERVICE}:{AI_KEYCHAIN_ACCOUNT}")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    }

    fn account_utf16() -> Vec<u16> {
        AI_KEYCHAIN_ACCOUNT
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    }

    pub(super) fn read() -> Option<String> {
        let target = target_utf16();
        let mut cred_ptr: *mut CredentialW = ptr::null_mut();
        // SAFETY: `target` is NUL-terminated UTF-16 and `cred_ptr` is a valid out-pointer.
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
        if ok == 0 || cred_ptr.is_null() {
            return None;
        }
        // SAFETY: `cred_ptr` was allocated by `CredReadW` and is freed below via `CredFree`.
        let result = unsafe {
            let cred = &*cred_ptr;
            if cred.credential_blob.is_null() || cred.credential_blob_size == 0 {
                None
            } else {
                let bytes = std::slice::from_raw_parts(
                    cred.credential_blob,
                    cred.credential_blob_size as usize,
                );
                if bytes.len() % 2 == 0 {
                    let units: Vec<u16> = bytes
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    String::from_utf16(&units)
                        .ok()
                        .or_else(|| String::from_utf8(bytes.to_vec()).ok())
                } else {
                    String::from_utf8(bytes.to_vec()).ok()
                }
            }
        };
        // SAFETY: `cred_ptr` was returned by `CredReadW`.
        unsafe { CredFree(cred_ptr.cast::<c_void>()) };
        result.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        })
    }

    pub(super) fn write(key: &str) -> Result<(), String> {
        let mut target = target_utf16();
        let mut user = account_utf16();
        let mut blob: Vec<u8> = key.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let cred_len = u32::try_from(blob.len())
            .map_err(|_| "API key exceeds Windows credential size limit".to_owned())?;
        let cred = CredentialW {
            flags: 0,
            cred_type: CRED_TYPE_GENERIC,
            target_name: target.as_mut_ptr(),
            comment: ptr::null_mut(),
            last_written: FileTime {
                dw_low_date_time: 0,
                dw_high_date_time: 0,
            },
            credential_blob_size: cred_len,
            credential_blob: blob.as_mut_ptr(),
            persist: CRED_PERSIST_LOCAL_MACHINE,
            attribute_count: 0,
            attributes: ptr::null_mut(),
            target_alias: ptr::null_mut(),
            user_name: user.as_mut_ptr(),
        };
        // SAFETY: All pointers in `cred` remain valid for the duration of `CredWriteW`.
        let ok = unsafe { CredWriteW(&cred, 0) };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            return Err(format!("Windows Credential Manager write failed: {err}"));
        }
        Ok(())
    }

    pub(super) fn remove() -> Result<(), String> {
        let target = target_utf16();
        // SAFETY: `target` is NUL-terminated UTF-16.
        let ok = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NOT_FOUND) {
                return Ok(());
            }
            return Err(format!("Windows Credential Manager delete failed: {err}"));
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn read_keychain_gemini_api_key() -> Option<String> {
    win_cred::read()
}

#[cfg(target_os = "windows")]
fn write_keychain_gemini_api_key(key: &str) -> Result<(), String> {
    win_cred::write(key)
}

#[cfg(target_os = "windows")]
fn remove_keychain_gemini_api_key() -> Result<(), String> {
    win_cred::remove()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn read_keychain_gemini_api_key() -> Option<String> {
    let mut cmd = Command::new("secret-tool");
    configure_silent_command(&mut cmd);
    let out = cmd
        .args([
            "lookup",
            "service",
            AI_KEYCHAIN_SERVICE,
            "account",
            AI_KEYCHAIN_ACCOUNT,
        ])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let val = String::from_utf8(out.stdout).ok()?;
    let trimmed = val.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn write_keychain_gemini_api_key(key: &str) -> Result<(), String> {
    let mut cmd = Command::new("secret-tool");
    configure_silent_command(&mut cmd);
    let mut child = cmd
        .args([
            "store",
            "--label=Saier Gemini API Key",
            "service",
            AI_KEYCHAIN_SERVICE,
            "account",
            AI_KEYCHAIN_ACCOUNT,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("secret-tool unavailable for keyring storage: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(key.as_bytes())
            .map_err(|e| format!("failed writing key to secret-tool: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("failed waiting for secret-tool: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if stderr.is_empty() {
            format!("secret-tool store failed with {}", out.status)
        } else {
            format!("secret-tool store failed: {stderr}")
        });
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn remove_keychain_gemini_api_key() -> Result<(), String> {
    let mut cmd = Command::new("secret-tool");
    configure_silent_command(&mut cmd);
    match cmd
        .args([
            "clear",
            "service",
            AI_KEYCHAIN_SERVICE,
            "account",
            AI_KEYCHAIN_ACCOUNT,
        ])
        .stdin(Stdio::null())
        .output()
    {
        Ok(out) if out.status.success() => Ok(()),
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
            Err(if stderr.is_empty() {
                format!("secret-tool clear failed with {}", out.status)
            } else {
                format!("secret-tool clear failed: {stderr}")
            })
        }
        Err(e) => Err(format!("secret-tool unavailable for keyring removal: {e}")),
    }
}

// ---------------------------------------------------------------------------
// 3. Smart ROI, Aspect-Ratio Padding, Prompt Composition & Alignment
// ---------------------------------------------------------------------------

/// Active brush characteristics passed to AI cleanup prompts and vectorizers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BrushStyleContext {
    pub preset_id: String,
    pub preset_name: String,
    pub radius_px: f32,
    pub color_srgb: [f32; 4],
    #[serde(default)]
    pub color_linear: Option<[f32; 4]>,
    pub is_binary: bool,
    pub has_pencil_texture: bool,
    pub hardness: f32,
}

impl BrushStyleContext {
    /// Returns the stroke color in linear working space (falling back to sRGB→linear conversion).
    #[must_use]
    pub fn working_linear_color(&self) -> [f32; 4] {
        self.color_linear.unwrap_or_else(|| {
            [
                srgb_to_linear_f32(self.color_srgb[0]),
                srgb_to_linear_f32(self.color_srgb[1]),
                srgb_to_linear_f32(self.color_srgb[2]),
                self.color_srgb[3].clamp(0.0, 1.0),
            ]
        })
    }
}

/// Core target ROI and expanded context ROI in document pixel coordinates.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CleanupRoiPlan {
    pub core_roi: RectU32,
    pub context_roi: RectU32,
    pub padding_px: u32,
}

fn clamp_rect_to_canvas(rect: RectU32, cw: u32, ch: u32) -> Option<RectU32> {
    if rect.width == 0 || rect.height == 0 || rect.x >= cw || rect.y >= ch {
        return None;
    }
    let max_x = rect.x.saturating_add(rect.width).min(cw);
    let max_y = rect.y.saturating_add(rect.height).min(ch);
    let w = max_x.saturating_sub(rect.x);
    let h = max_y.saturating_sub(rect.y);
    if w == 0 || h == 0 {
        None
    } else {
        Some(RectU32::new(rect.x, rect.y, w, h))
    }
}

/// Computes the core cleanup ROI (from selection bounds or tight non-transparent
/// layer bounds) and an expanded context ROI clamped to the canvas.
#[must_use]
pub fn compute_cleanup_roi(
    snap: &DocumentSnapshot,
    pool: &TilePool,
    source_layer_id: NodeId,
    selection_bounds: Option<RectU32>,
) -> Option<CleanupRoiPlan> {
    let (cw, ch) = snap.canvas_size;
    if cw == 0 || ch == 0 {
        return None;
    }

    let core_roi = if let Some(sel) = selection_bounds.and_then(|r| clamp_rect_to_canvas(r, cw, ch))
    {
        sel
    } else {
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut found = false;

        if let Some(node) = snap.node(source_layer_id) {
            if let Some(tiles) = node.tiles() {
                for (coord, tile_id) in tiles.iter() {
                    let Some(tile) = pool.get(*tile_id) else {
                        continue;
                    };
                    if tile.is_empty() {
                        continue;
                    }
                    let (ox, oy) = coord.pixel_origin();
                    let pixels = tile.as_pixels();
                    for ly in 0..TILE_SIZE {
                        let dy = oy + ly as i32;
                        if dy < 0 || dy >= ch as i32 {
                            continue;
                        }
                        let row_off = (ly as usize) * (TILE_SIZE as usize);
                        for lx in 0..TILE_SIZE {
                            if pixels[row_off + (lx as usize)][3] == 0 {
                                continue;
                            }
                            let dx = ox + lx as i32;
                            if dx < 0 || dx >= cw as i32 {
                                continue;
                            }
                            let ux = dx as u32;
                            let uy = dy as u32;
                            min_x = min_x.min(ux);
                            min_y = min_y.min(uy);
                            max_x = max_x.max(ux.saturating_add(1));
                            max_y = max_y.max(uy.saturating_add(1));
                            found = true;
                        }
                    }
                }
            }
        }

        if found && max_x > min_x && max_y > min_y {
            RectU32::new(min_x, min_y, max_x - min_x, max_y - min_y)
        } else {
            return None;
        }
    };

    let long_side = core_roi.width.max(core_roi.height);
    let padding_px = ((long_side as f32) * 0.18).round().clamp(24.0, 256.0) as u32;
    let ctx_x = core_roi.x.saturating_sub(padding_px);
    let ctx_y = core_roi.y.saturating_sub(padding_px);
    let ctx_max_x = core_roi
        .x
        .saturating_add(core_roi.width)
        .saturating_add(padding_px)
        .min(cw);
    let ctx_max_y = core_roi
        .y
        .saturating_add(core_roi.height)
        .saturating_add(padding_px)
        .min(ch);
    let context_roi = RectU32::new(
        ctx_x,
        ctx_y,
        ctx_max_x.saturating_sub(ctx_x).max(1),
        ctx_max_y.saturating_sub(ctx_y).max(1),
    );

    Some(CleanupRoiPlan {
        core_roi,
        context_roi,
        padding_px,
    })
}

/// Aspect-ratio padded PNG payload ready for provider submission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedRoiImage {
    pub png_bytes: Vec<u8>,
    pub aspect_ratio_label: &'static str,
    pub padded_w: u32,
    pub padded_h: u32,
    pub inner_x: u32,
    pub inner_y: u32,
    pub inner_w: u32,
    pub inner_h: u32,
}

const GEMINI_ASPECT_RATIOS: [(&str, u32, u32); 10] = [
    ("1:1", 1, 1),
    ("4:3", 4, 3),
    ("3:4", 3, 4),
    ("3:2", 3, 2),
    ("2:3", 2, 3),
    ("16:9", 16, 9),
    ("9:16", 9, 16),
    ("4:5", 4, 5),
    ("5:4", 5, 4),
    ("21:9", 21, 9),
];

fn encode_rgba8_png(rgba: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let expected = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "PNG dimensions overflow".to_owned())?;
    if rgba.len() != expected {
        return Err(format!(
            "PNG byte count mismatch: expected {expected}, got {}",
            rgba.len()
        ));
    }
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG write_header failed: {e}"))?;
        writer
            .write_image_data(rgba)
            .map_err(|e| format!("PNG write_image_data failed: {e}"))?;
    }
    Ok(out)
}

const MAX_PROVIDER_IMAGE_DIM: u32 = 16_384;
const MAX_PROVIDER_IMAGE_PIXELS: usize = 64_000_000;

fn validate_provider_image_dims(width: u32, height: u32, label: &str) -> Result<usize, String> {
    if width == 0
        || height == 0
        || width > MAX_PROVIDER_IMAGE_DIM
        || height > MAX_PROVIDER_IMAGE_DIM
    {
        return Err(format!(
            "decoded {label} dimensions {width}x{height} invalid"
        ));
    }
    (width as usize)
        .checked_mul(height as usize)
        .filter(|&n| n <= MAX_PROVIDER_IMAGE_PIXELS)
        .ok_or_else(|| format!("decoded {label} pixel budget exceeded"))
}

fn sniff_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 3 < bytes.len() {
        while i < bytes.len() && bytes[i] != 0xFF {
            i += 1;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if (0xD0..=0xD7).contains(&marker) || marker == 0x01 {
            continue;
        }
        if i + 1 >= bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        let is_sof = matches!(
            marker,
            0xC0 | 0xC1
                | 0xC2
                | 0xC3
                | 0xC5
                | 0xC6
                | 0xC7
                | 0xC9
                | 0xCA
                | 0xCB
                | 0xCD
                | 0xCE
                | 0xCF
        );
        if is_sof && seg_len >= 7 {
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            return Some((w, h));
        }
        i += seg_len;
    }
    None
}

fn sniff_webp_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 30 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return None;
    }
    match &bytes[12..16] {
        b"VP8X" if bytes.len() >= 30 => {
            let w = 1
                + (u32::from(bytes[24])
                    | (u32::from(bytes[25]) << 8)
                    | (u32::from(bytes[26]) << 16));
            let h = 1
                + (u32::from(bytes[27])
                    | (u32::from(bytes[28]) << 8)
                    | (u32::from(bytes[29]) << 16));
            Some((w, h))
        }
        b"VP8 "
            if bytes.len() >= 30 && bytes[23] == 0x9D && bytes[24] == 0x01 && bytes[25] == 0x2A =>
        {
            let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3FFF);
            Some((w, h))
        }
        b"VP8L" if bytes.len() >= 25 && bytes[20] == 0x2F => {
            let bits = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            Some((w, h))
        }
        _ => None,
    }
}

fn decode_png_rgba8(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("decode PNG header failed: {e}"))?;
    let (width, height) = {
        let info = reader.info();
        (info.width, info.height)
    };
    let pixel_count = validate_provider_image_dims(width, height, "PNG")?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "decoded PNG buffer size overflow".to_owned())?;
    let mut buf = vec![0u8; buf_size];
    let frame = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("decode PNG frame failed: {e}"))?;
    if frame.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "unsupported PNG bit depth {:?} after normalization",
            frame.bit_depth
        ));
    }
    let raw = &buf[..frame.buffer_size()];
    let rgba8: Vec<u8> = match frame.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => raw
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        other => return Err(format!("unsupported PNG color type {other:?}")),
    };
    if rgba8.len() != pixel_count * 4 {
        return Err("decoded PNG byte count mismatch".to_owned());
    }
    Ok((width, height, rgba8))
}

fn decode_provider_image_rgba8(
    bytes: &[u8],
    mime_hint: Option<&str>,
) -> Result<(u32, u32, Vec<u8>), String> {
    const PNG_SIG: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.starts_with(&PNG_SIG) {
        // Never fall through to an unbounded decoder when a PNG fails limit/validation checks.
        return decode_png_rgba8(bytes);
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        if let Some((w, h)) = sniff_jpeg_dimensions(bytes) {
            let _ = validate_provider_image_dims(w, h, "JPEG")?;
        }
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        if let Some((w, h)) = sniff_webp_dimensions(bytes) {
            let _ = validate_provider_image_dims(w, h, "WebP")?;
        }
    } else if matches!(mime_hint, Some(m) if m.contains("png")) {
        return decode_png_rgba8(bytes);
    }
    let ext = match mime_hint {
        Some(m) if m.contains("jpeg") || m.contains("jpg") => "jpg",
        Some(m) if m.contains("webp") => "webp",
        _ if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) => "jpg",
        _ if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" => "webp",
        _ => {
            return Err(
                "unsupported provider image format (expected PNG, JPEG, or WebP)".to_owned(),
            )
        }
    };
    let dir = create_unique_temp_dir("saier-ai-img")?;
    let path = dir.path.join(format!("response.{ext}"));
    fs::write(&path, bytes).map_err(|e| format!("failed to stage provider image: {e}"))?;
    let (w, h, rgba) = saier_storage::decode_image_file_to_rgba8(&path)
        .map_err(|e| format!("failed to decode provider image ({ext}): {e}"))?;
    let expected = validate_provider_image_dims(w, h, ext)?;
    if rgba.len() != expected * 4 {
        return Err(format!("decoded {ext} byte count mismatch"));
    }
    Ok((w, h, rgba))
}

fn resample_rgba8_bilinear(src: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    }
    if src_w == dst_w && src_h == dst_h && src.len() == (src_w as usize) * (src_h as usize) * 4 {
        return src.to_vec();
    }

    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    let scale_x = (src_w as f32) / (dst_w as f32);
    let scale_y = (src_h as f32) / (dst_h as f32);

    // When downscaling significantly, use box/area averaging over the footprint.
    if scale_x > 1.5 || scale_y > 1.5 {
        for dy in 0..dst_h {
            let sy0 = ((dy as f32) * scale_y).floor().max(0.0) as u32;
            let sy1 = (((dy + 1) as f32) * scale_y)
                .ceil()
                .min(src_h as f32)
                .max((sy0 + 1) as f32) as u32;
            for dx in 0..dst_w {
                let sx0 = ((dx as f32) * scale_x).floor().max(0.0) as u32;
                let sx1 = (((dx + 1) as f32) * scale_x)
                    .ceil()
                    .min(src_w as f32)
                    .max((sx0 + 1) as f32) as u32;

                let mut acc = [0.0f32; 4];
                let mut count = 0.0f32;
                for sy in sy0..sy1.min(src_h) {
                    for sx in sx0..sx1.min(src_w) {
                        let idx = ((sy as usize) * (src_w as usize) + (sx as usize)) * 4;
                        let a = f32::from(src[idx + 3]) / 255.0;
                        acc[0] += f32::from(src[idx]) * a;
                        acc[1] += f32::from(src[idx + 1]) * a;
                        acc[2] += f32::from(src[idx + 2]) * a;
                        acc[3] += f32::from(src[idx + 3]);
                        count += 1.0;
                    }
                }
                let out_idx = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
                if count > 0.0 {
                    let avg_a = acc[3] / count;
                    let norm_a = avg_a / 255.0;
                    if norm_a > 1e-4 {
                        out[out_idx] = ((acc[0] / count) / norm_a).round().clamp(0.0, 255.0) as u8;
                        out[out_idx + 1] =
                            ((acc[1] / count) / norm_a).round().clamp(0.0, 255.0) as u8;
                        out[out_idx + 2] =
                            ((acc[2] / count) / norm_a).round().clamp(0.0, 255.0) as u8;
                        out[out_idx + 3] = avg_a.round().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        return out;
    }

    for dy in 0..dst_h {
        let fy = (((dy as f32) + 0.5) * scale_y - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let ty = fy - (y0 as f32);

        for dx in 0..dst_w {
            let fx = (((dx as f32) + 0.5) * scale_x - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let tx = fx - (x0 as f32);

            let i00 = ((y0 as usize) * (src_w as usize) + (x0 as usize)) * 4;
            let i10 = ((y0 as usize) * (src_w as usize) + (x1 as usize)) * 4;
            let i01 = ((y1 as usize) * (src_w as usize) + (x0 as usize)) * 4;
            let i11 = ((y1 as usize) * (src_w as usize) + (x1 as usize)) * 4;

            let w00 = (1.0 - tx) * (1.0 - ty);
            let w10 = tx * (1.0 - ty);
            let w01 = (1.0 - tx) * ty;
            let w11 = tx * ty;

            let a00 = f32::from(src[i00 + 3]) / 255.0;
            let a10 = f32::from(src[i10 + 3]) / 255.0;
            let a01 = f32::from(src[i01 + 3]) / 255.0;
            let a11 = f32::from(src[i11 + 3]) / 255.0;

            let alpha_sum = a00 * w00 + a10 * w10 + a01 * w01 + a11 * w11;
            let out_idx = ((dy as usize) * (dst_w as usize) + (dx as usize)) * 4;
            if alpha_sum > 1e-4 {
                for c in 0..3 {
                    let premul = f32::from(src[i00 + c]) * a00 * w00
                        + f32::from(src[i10 + c]) * a10 * w10
                        + f32::from(src[i01 + c]) * a01 * w01
                        + f32::from(src[i11 + c]) * a11 * w11;
                    out[out_idx + c] = (premul / alpha_sum).round().clamp(0.0, 255.0) as u8;
                }
                out[out_idx + 3] = (alpha_sum * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Pads an RGBA8 ROI into the closest Gemini-supported aspect ratio without
/// stretching, optionally downscaling to fit `max_dim`, and encodes as PNG.
pub fn prepare_aspect_padded_png(
    rgba: &[u8],
    w: u32,
    h: u32,
    max_dim: u32,
    pad_white: bool,
) -> Result<PreparedRoiImage, String> {
    if w == 0 || h == 0 || max_dim == 0 {
        return Err("ROI dimensions and max_dim must be non-zero".to_owned());
    }
    let expected = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "ROI dimensions overflow".to_owned())?;
    if rgba.len() != expected {
        return Err(format!(
            "ROI byte count mismatch: expected {expected}, got {}",
            rgba.len()
        ));
    }

    let src_ratio = f64::from(w) / f64::from(h);
    let mut best = GEMINI_ASPECT_RATIOS[0];
    let mut best_dist = f64::INFINITY;
    for candidate in GEMINI_ASPECT_RATIOS {
        let cand_ratio = f64::from(candidate.1) / f64::from(candidate.2);
        let dist = (src_ratio.ln() - cand_ratio.ln()).abs();
        if dist < best_dist {
            best_dist = dist;
            best = candidate;
        }
    }

    let (aspect_ratio_label, rw, rh) = best;
    let (pad_w, pad_h) = if u64::from(w) * u64::from(rh) >= u64::from(h) * u64::from(rw) {
        let pw = w.div_ceil(rw) * rw;
        let ph = (pw / rw) * rh;
        (pw, ph)
    } else {
        let ph = h.div_ceil(rh) * rh;
        let pw = (ph / rh) * rw;
        (pw, ph)
    };

    let off_x = (pad_w - w) / 2;
    let off_y = (pad_h - h) / 2;
    let fill = if pad_white {
        [255u8, 255, 255, 255]
    } else {
        [0u8, 0, 0, 0]
    };

    let mut padded = vec![0u8; (pad_w as usize) * (pad_h as usize) * 4];
    if pad_white {
        for px in padded.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&fill);
        }
    }
    for row in 0..h {
        let src_start = (row as usize) * (w as usize) * 4;
        let src_end = src_start + (w as usize) * 4;
        let dst_start = (((off_y + row) as usize) * (pad_w as usize) + (off_x as usize)) * 4;
        let dst_end = dst_start + (w as usize) * 4;
        padded[dst_start..dst_end].copy_from_slice(&rgba[src_start..src_end]);
    }

    let (final_w, final_h, inner_x, inner_y, inner_w, inner_h, final_rgba) =
        if pad_w.max(pad_h) > max_dim {
            let scale = f64::from(max_dim) / f64::from(pad_w.max(pad_h));
            let fw = ((f64::from(pad_w) * scale).round() as u32).max(1);
            let fh = ((f64::from(pad_h) * scale).round() as u32).max(1);
            let ix = ((f64::from(off_x) * scale).round() as u32).min(fw.saturating_sub(1));
            let iy = ((f64::from(off_y) * scale).round() as u32).min(fh.saturating_sub(1));
            let iw = ((f64::from(w) * scale).round() as u32)
                .max(1)
                .min(fw.saturating_sub(ix));
            let ih = ((f64::from(h) * scale).round() as u32)
                .max(1)
                .min(fh.saturating_sub(iy));
            let resampled = resample_rgba8_bilinear(&padded, pad_w, pad_h, fw, fh);
            (fw, fh, ix, iy, iw, ih, resampled)
        } else {
            (pad_w, pad_h, off_x, off_y, w, h, padded)
        };

    let png_bytes = encode_rgba8_png(&final_rgba, final_w, final_h)?;
    Ok(PreparedRoiImage {
        png_bytes,
        aspect_ratio_label,
        padded_w: final_w,
        padded_h: final_h,
        inner_x,
        inner_y,
        inner_w,
        inner_h,
    })
}

/// Crops out the aspect-ratio padding margins from a decoded provider image
/// and resamples the inner region back to `(target_w, target_h)`.
#[must_use]
pub fn unpad_and_resize_to_context(
    decoded_rgba: &[u8],
    dec_w: u32,
    dec_h: u32,
    prep: &PreparedRoiImage,
    target_w: u32,
    target_h: u32,
) -> Vec<u8> {
    if dec_w == 0
        || dec_h == 0
        || prep.padded_w == 0
        || prep.padded_h == 0
        || target_w == 0
        || target_h == 0
        || decoded_rgba.len() < (dec_w as usize) * (dec_h as usize) * 4
    {
        return vec![0u8; (target_w as usize) * (target_h as usize) * 4];
    }

    let sx = f64::from(dec_w) / f64::from(prep.padded_w);
    let sy = f64::from(dec_h) / f64::from(prep.padded_h);

    let crop_x = ((f64::from(prep.inner_x) * sx).round() as u32).min(dec_w.saturating_sub(1));
    let crop_y = ((f64::from(prep.inner_y) * sy).round() as u32).min(dec_h.saturating_sub(1));
    let crop_w = ((f64::from(prep.inner_w) * sx).round() as u32)
        .max(1)
        .min(dec_w.saturating_sub(crop_x));
    let crop_h = ((f64::from(prep.inner_h) * sy).round() as u32)
        .max(1)
        .min(dec_h.saturating_sub(crop_y));

    let cropped = crop_rgba_subrect(decoded_rgba, dec_w, dec_h, crop_x, crop_y, crop_w, crop_h);
    resample_rgba8_bilinear(&cropped, crop_w, crop_h, target_w, target_h)
}

/// Extracts a sub-rectangle `(sub_x, sub_y, sub_w, sub_h)` from an RGBA8 buffer after shifting
/// the source buffer by `(dx, dy)` pixels, preserving edge pixels from the surrounding context margin.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn crop_shifted_rgba_subrect(
    rgba: &[u8],
    w: u32,
    h: u32,
    sub_x: u32,
    sub_y: u32,
    sub_w: u32,
    sub_h: u32,
    dx: i32,
    dy: i32,
) -> Vec<u8> {
    let mut out = vec![0u8; (sub_w as usize) * (sub_h as usize) * 4];
    if w == 0 || h == 0 || sub_w == 0 || sub_h == 0 || rgba.len() < (w as usize) * (h as usize) * 4
    {
        return out;
    }
    let wi = w as i32;
    let hi = h as i32;
    for row in 0..sub_h {
        let src_y = (sub_y as i32) + (row as i32) - dy;
        if src_y < 0 || src_y >= hi {
            continue;
        }
        for col in 0..sub_w {
            let src_x = (sub_x as i32) + (col as i32) - dx;
            if src_x < 0 || src_x >= wi {
                continue;
            }
            let src_idx = ((src_y as usize) * (w as usize) + (src_x as usize)) * 4;
            let dst_idx = ((row as usize) * (sub_w as usize) + (col as usize)) * 4;
            out[dst_idx..dst_idx + 4].copy_from_slice(&rgba[src_idx..src_idx + 4]);
        }
    }
    out
}

/// Extracts a sub-rectangle `(sub_x, sub_y, sub_w, sub_h)` from an RGBA8 buffer.
#[must_use]
pub fn crop_rgba_subrect(
    rgba: &[u8],
    w: u32,
    h: u32,
    sub_x: u32,
    sub_y: u32,
    sub_w: u32,
    sub_h: u32,
) -> Vec<u8> {
    let mut out = vec![0u8; (sub_w as usize) * (sub_h as usize) * 4];
    if w == 0 || h == 0 || sub_w == 0 || sub_h == 0 || rgba.len() < (w as usize) * (h as usize) * 4
    {
        return out;
    }
    let copy_w = sub_w.min(w.saturating_sub(sub_x));
    let copy_h = sub_h.min(h.saturating_sub(sub_y));
    for row in 0..copy_h {
        let src_start = (((sub_y + row) as usize) * (w as usize) + (sub_x as usize)) * 4;
        let src_end = src_start + (copy_w as usize) * 4;
        let dst_start = (row as usize) * (sub_w as usize) * 4;
        let dst_end = dst_start + (copy_w as usize) * 4;
        out[dst_start..dst_end].copy_from_slice(&rgba[src_start..src_end]);
    }
    out
}

/// Returns `true` when the RGBA8 buffer contains a genuine transparent background
/// (`>= 5%` of pixels have `alpha < 245`).
#[must_use]
pub fn detect_has_native_alpha(rgba: &[u8]) -> bool {
    let total = rgba.len() / 4;
    if total == 0 {
        return false;
    }
    let transparent = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] < 245)
        .count();
    (transparent as f64) / (total as f64) >= 0.05
}

/// Extracts clean transparent lineart RGBA8 from a provider image.
///
/// Returns `(cleaned_rgba, used_native_alpha)`. When native alpha is present and
/// `force_luminance_to_alpha` is `false`, native alpha is preserved with stray
/// dust (`a <= 6`) zeroed. Otherwise, bright background luminance is converted to
/// transparent alpha while decontaminating white fringe from colored strokes.
#[must_use]
pub fn extract_clean_transparent_lineart(
    rgba: &[u8],
    w: u32,
    h: u32,
    force_luminance_to_alpha: bool,
) -> (Vec<u8>, bool) {
    let expected = (w as usize) * (h as usize) * 4;
    if rgba.len() < expected || expected == 0 {
        return (vec![0u8; expected], false);
    }

    if !force_luminance_to_alpha && detect_has_native_alpha(rgba) {
        let mut out = rgba[..expected].to_vec();
        for px in out.as_chunks_mut::<4>().0 {
            if px[3] <= 6 {
                px.copy_from_slice(&[0, 0, 0, 0]);
            }
        }
        return (out, true);
    }

    let mut out = vec![0u8; expected];
    for (src, dst) in rgba[..expected]
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        let r = f32::from(src[0]);
        let g = f32::from(src[1]);
        let b = f32::from(src[2]);
        let src_a = f32::from(src[3]) / 255.0;
        // Composite over white if partially transparent, then extract ink alpha.
        let rw = r * src_a + 255.0 * (1.0 - src_a);
        let gw = g * src_a + 255.0 * (1.0 - src_a);
        let bw = b * src_a + 255.0 * (1.0 - src_a);

        let lum = (0.2126 * rw + 0.7152 * gw + 0.0722 * bw) / 255.0;
        let alpha = if lum >= 0.96 {
            0.0
        } else {
            ((0.96 - lum) / 0.88).clamp(0.0, 1.0)
        };
        let a_u8 = (alpha * 255.0).round() as u8;
        if a_u8 <= 4 {
            dst.copy_from_slice(&[0, 0, 0, 0]);
        } else {
            // Decontaminate white background from stroke RGB.
            let a_eff = f32::from(a_u8) / 255.0;
            let dr = ((rw - (1.0 - a_eff) * 255.0) / a_eff)
                .round()
                .clamp(0.0, 255.0) as u8;
            let dg = ((gw - (1.0 - a_eff) * 255.0) / a_eff)
                .round()
                .clamp(0.0, 255.0) as u8;
            let db = ((bw - (1.0 - a_eff) * 255.0) / a_eff)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst.copy_from_slice(&[dr, dg, db, a_u8]);
        }
    }
    (out, false)
}

fn ink_density_map(rgba: &[u8], w: u32, h: u32) -> Vec<f32> {
    let n = (w as usize) * (h as usize);
    let mut map = vec![0.0f32; n];
    for (dst, px) in map.iter_mut().zip(rgba.as_chunks::<4>().0.iter()) {
        let a = f32::from(px[3]) / 255.0;
        if a <= 0.02 {
            *dst = 0.0;
        } else {
            let lum =
                (0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2]))
                    / 255.0;
            // Both dark ink on transparent and dark ink on white produce strong signal.
            let darkness = (1.0 - lum).max(0.15);
            *dst = a * darkness;
        }
    }
    map
}

fn sobel_magnitude_map(density: &[f32], w: u32, h: u32) -> Vec<f32> {
    let wi = w as usize;
    let hi = h as usize;
    let mut mag = vec![0.0f32; wi * hi];
    if wi < 3 || hi < 3 {
        return mag;
    }
    for y in 1..(hi - 1) {
        for x in 1..(wi - 1) {
            let p00 = density[(y - 1) * wi + (x - 1)];
            let p10 = density[(y - 1) * wi + x];
            let p20 = density[(y - 1) * wi + (x + 1)];
            let p01 = density[y * wi + (x - 1)];
            let p21 = density[y * wi + (x + 1)];
            let p02 = density[(y + 1) * wi + (x - 1)];
            let p12 = density[(y + 1) * wi + x];
            let p22 = density[(y + 1) * wi + (x + 1)];

            let gx = -p00 + p20 - 2.0 * p01 + 2.0 * p21 - p02 + p22;
            let gy = -p00 - 2.0 * p10 - p20 + p02 + 2.0 * p12 + p22;
            mag[y * wi + x] = (gx * gx + gy * gy).sqrt();
        }
    }
    mag
}

fn ncc_at_shift(a: &[f32], b: &[f32], w: u32, h: u32, dx: i32, dy: i32) -> f64 {
    let wi = w as i32;
    let hi = h as i32;
    let x_start = dx.max(0);
    let x_end = (wi + dx).min(wi);
    let y_start = dy.max(0);
    let y_end = (hi + dy).min(hi);
    if x_start >= x_end || y_start >= y_end {
        return 0.0;
    }

    let mut dot = 0.0f64;
    let mut norm_a = 0.0f64;
    let mut norm_b = 0.0f64;
    let wu = w as usize;

    for y in y_start..y_end {
        let by = (y - dy) as usize;
        let ay = y as usize;
        for x in x_start..x_end {
            let bx = (x - dx) as usize;
            let ax = x as usize;
            let va = f64::from(a[ay * wu + ax]);
            let vb = f64::from(b[by * wu + bx]);
            dot += va * vb;
            norm_a += va * va;
            norm_b += vb * vb;
        }
    }
    let denom = (norm_a * norm_b).sqrt();
    if denom <= 1e-9 {
        0.0
    } else {
        dot / denom
    }
}

/// Estimates the `(dx, dy)` pixel shift to apply to `lineart_rgba` so its
/// edges align maximally with `draft_rgba`.
///
/// Uses coarse-to-fine Sobel edge normalized cross-correlation (NCC) up to
/// `max_shift` pixels in each axis. Returns `(0, 0)` when images are blank or
/// alignment gain is negligible.
#[must_use]
pub fn estimate_alignment_offset(
    draft_rgba: &[u8],
    lineart_rgba: &[u8],
    w: u32,
    h: u32,
    max_shift: i32,
) -> (i32, i32) {
    let expected = (w as usize) * (h as usize) * 4;
    if w < 4
        || h < 4
        || max_shift <= 0
        || draft_rgba.len() < expected
        || lineart_rgba.len() < expected
    {
        return (0, 0);
    }

    let max_dim = w.max(h);
    let (coarse_dx, coarse_dy, fine_radius) = if max_dim > 256 {
        // Hierarchical coarse-to-fine pyramid so each refinement radius covers at least one full
        // quantized pixel of the previous level (even on 4K+ ROIs).
        let mut levels: Vec<u32> = Vec::new();
        let mut dim = 256u32;
        while dim < max_dim {
            levels.push(dim);
            dim = dim.saturating_mul(4);
        }

        let mut est_dx = 0i32;
        let mut est_dy = 0i32;
        let mut prev_step = max_shift;
        for (idx, level_max_dim) in levels.into_iter().enumerate() {
            let scale = f64::from(level_max_dim) / f64::from(max_dim);
            let lw = ((f64::from(w) * scale).round() as u32).max(16);
            let lh = ((f64::from(h) * scale).round() as u32).max(16);
            let d_small = resample_rgba8_bilinear(&draft_rgba[..expected], w, h, lw, lh);
            let l_small = resample_rgba8_bilinear(&lineart_rgba[..expected], w, h, lw, lh);
            let d_edges = sobel_magnitude_map(&ink_density_map(&d_small, lw, lh), lw, lh);
            let l_edges = sobel_magnitude_map(&ink_density_map(&l_small, lw, lh), lw, lh);
            let c_max = ((f64::from(max_shift) * scale).ceil() as i32).max(1);

            let (lx_lo, lx_hi, ly_lo, ly_hi) = if idx == 0 {
                (-c_max, c_max, -c_max, c_max)
            } else {
                let cx = (f64::from(est_dx) * scale).round() as i32;
                let cy = (f64::from(est_dy) * scale).round() as i32;
                let r = ((f64::from(prev_step) * scale).ceil() as i32 + 1).max(2);
                (
                    (cx - r).max(-c_max),
                    (cx + r).min(c_max),
                    (cy - r).max(-c_max),
                    (cy + r).min(c_max),
                )
            };

            let mut best_ncc = ncc_at_shift(&d_edges, &l_edges, lw, lh, 0, 0);
            let mut best_shift = (0, 0);
            for dy in ly_lo..=ly_hi {
                for dx in lx_lo..=lx_hi {
                    let score = ncc_at_shift(&d_edges, &l_edges, lw, lh, dx, dy);
                    if score > best_ncc {
                        best_ncc = score;
                        best_shift = (dx, dy);
                    }
                }
            }
            est_dx = (f64::from(best_shift.0) / scale).round() as i32;
            est_dy = (f64::from(best_shift.1) / scale).round() as i32;
            prev_step = ((1.0 / scale).ceil() as i32 + 1).max(2);
        }
        (est_dx, est_dy, prev_step.min(max_shift))
    } else {
        (0, 0, max_shift)
    };

    let d_edges = sobel_magnitude_map(&ink_density_map(&draft_rgba[..expected], w, h), w, h);
    let l_edges = sobel_magnitude_map(&ink_density_map(&lineart_rgba[..expected], w, h), w, h);

    let d_energy: f32 = d_edges.iter().map(|v| v * v).sum();
    let l_energy: f32 = l_edges.iter().map(|v| v * v).sum();
    if d_energy <= 1e-4 || l_energy <= 1e-4 {
        return (0, 0);
    }

    let zero_ncc = ncc_at_shift(&d_edges, &l_edges, w, h, 0, 0);
    let mut best_ncc = zero_ncc;
    let mut best_shift = (0, 0);

    let (x_lo, x_hi, y_lo, y_hi) = if max_dim > 256 {
        (
            (coarse_dx - fine_radius).max(-max_shift),
            (coarse_dx + fine_radius).min(max_shift),
            (coarse_dy - fine_radius).max(-max_shift),
            (coarse_dy + fine_radius).min(max_shift),
        )
    } else {
        (-max_shift, max_shift, -max_shift, max_shift)
    };

    for dy in y_lo..=y_hi {
        for dx in x_lo..=x_hi {
            let score = ncc_at_shift(&d_edges, &l_edges, w, h, dx, dy);
            if score > best_ncc {
                best_ncc = score;
                best_shift = (dx, dy);
            }
        }
    }

    if best_ncc < 0.05 || (best_ncc - zero_ncc) < 0.005 {
        (0, 0)
    } else {
        best_shift
    }
}

/// Shifts an RGBA8 buffer by `(dx, dy)` pixels, filling exposed edges with `[0, 0, 0, 0]`.
#[must_use]
pub fn shift_rgba(rgba: &[u8], w: u32, h: u32, dx: i32, dy: i32) -> Vec<u8> {
    let expected = (w as usize) * (h as usize) * 4;
    if rgba.len() < expected || expected == 0 {
        return vec![0u8; expected];
    }
    if dx == 0 && dy == 0 {
        return rgba[..expected].to_vec();
    }
    let mut out = vec![0u8; expected];
    let wi = w as i32;
    let hi = h as i32;
    for y in 0..hi {
        let sy = y - dy;
        if sy < 0 || sy >= hi {
            continue;
        }
        for x in 0..wi {
            let sx = x - dx;
            if sx < 0 || sx >= wi {
                continue;
            }
            let src_idx = ((sy as usize) * (w as usize) + (sx as usize)) * 4;
            let dst_idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
            out[dst_idx..dst_idx + 4].copy_from_slice(&rgba[src_idx..src_idx + 4]);
        }
    }
    out
}

/// Composes a detailed lineart-cleanup prompt incorporating style, brush
/// characteristics, ROI scale, and optional user guidance.
#[must_use]
pub fn compose_artist_style_prompt(
    style: CleanupLineStyle,
    brush: &BrushStyleContext,
    roi_short_side: u32,
    user_prompt: &str,
    has_surrounding_ink_ref: bool,
) -> String {
    let style_desc = match style {
        CleanupLineStyle::CelClosed => {
            "Clean, crisp, closed cel-shading anime ink lineart with uniform, intentional line weights and sealed contours ready for flat color fills."
        }
        CleanupLineStyle::MangaDynamic => {
            "Expressive variable-weight manga ink lineart with confident G-pen tapers, sharp corners, and crisp dynamic line hierarchy."
        }
        CleanupLineStyle::SketchPencil => {
            "Refined organic pencil lineart with subtle toothy graphite texture, delicate tapering, and clean readable construction."
        }
        CleanupLineStyle::KeepHandDrawn => {
            "Clean up stray construction marks and double lines while faithfully preserving the artist's loose hand-drawn character and organic rhythm."
        }
    };

    let r_u8 = (brush.color_srgb[0].clamp(0.0, 1.0) * 255.0).round() as u8;
    let g_u8 = (brush.color_srgb[1].clamp(0.0, 1.0) * 255.0).round() as u8;
    let b_u8 = (brush.color_srgb[2].clamp(0.0, 1.0) * 255.0).round() as u8;
    let hex_color = format!("#{r_u8:02X}{g_u8:02X}{b_u8:02X}");

    let stroke_diameter = (brush.radius_px * 2.0).max(0.5);
    let edge_desc = if brush.is_binary {
        "binary aliased pixel-crisp edges"
    } else if brush.has_pencil_texture {
        "subtle textured pencil grain"
    } else if brush.hardness >= 0.85 {
        "crisp anti-aliased ink edges"
    } else {
        "soft natural ink edges"
    };

    let mut prompt = format!(
        "Clean up the provided rough sketch into final production lineart.\n\
         Style: {style_desc}\n\
         Brush target: '{preset_name}' (diameter ~{stroke_diameter:.1}px on a {roi_short_side}px short-side ROI, color {hex_color}, {edge_desc}).\n\
         Strict spatial rule: Preserve the EXACT composition, pose, proportions, silhouettes, and placement of every element. Do NOT crop, zoom, pan, rotate, or invent new background objects.\n\
         Output only clean lineart on a pure transparent background (no shading, no color fills, no paper texture background).",
        preset_name = brush.preset_name,
    );

    if has_surrounding_ink_ref {
        prompt.push_str(
            "\nA second reference image shows existing finished ink on this artwork; match its stroke weight, nib feel, and line color seamlessly.",
        );
    }

    let extra = user_prompt.trim();
    if !extra.is_empty() {
        prompt.push_str("\nArtist note: ");
        prompt.push_str(extra);
    }

    prompt
}

// ---------------------------------------------------------------------------
// 4. Unified HttpTransport + CleanupProvider Trait
// ---------------------------------------------------------------------------

/// Raw HTTP response returned by [`HttpTransport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Abstract HTTP POST transport allowing deterministic in-memory mocking in tests.
pub trait HttpTransport: Send + Sync {
    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        timeout_secs: u64,
        cancel: &AtomicBool,
    ) -> Result<HttpResponse, String>;
}

struct TempFileGuard {
    path: PathBuf,
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

struct TempDirGuard {
    path: PathBuf,
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn create_unique_temp_dir(prefix: &str) -> Result<TempDirGuard, String> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for _ in 0..64 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = base.join(format!("{prefix}-{pid}-{nanos}-{seq}"));
        match fs::create_dir(&dir) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
                }
                return Ok(TempDirGuard { path: dir });
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("failed to create temp dir: {e}")),
        }
    }
    Err("failed to allocate unique temp directory".to_owned())
}

fn write_private_curl_config(headers: &[(&str, &str)]) -> Result<TempFileGuard, String> {
    let base = std::env::temp_dir();
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());

    let mut config_text = String::new();
    for (k, v) in headers {
        if k.chars().any(|c| c.is_control() || c == ':') || v.chars().any(char::is_control) {
            return Err("HTTP header contains invalid control characters".to_owned());
        }
        let escaped_k = k.replace('\\', "\\\\").replace('"', "\\\"");
        let escaped_v = v.replace('\\', "\\\\").replace('"', "\\\"");
        config_text.push_str(&format!("header = \"{escaped_k}: {escaped_v}\"\n"));
    }

    for _ in 0..64 {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!("saier-ai-hdr-{pid}-{nanos}-{seq}.cfg"));
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut f) => {
                let guard = TempFileGuard { path };
                f.write_all(config_text.as_bytes())
                    .map_err(|e| format!("failed to write curl header config: {e}"))?;
                f.flush()
                    .map_err(|e| format!("failed to flush curl header config: {e}"))?;
                return Ok(guard);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("failed to create curl header config: {e}")),
        }
    }
    Err("failed to allocate curl header config file".to_owned())
}

/// Zero-dependency [`HttpTransport`] backed by the OS `curl` binary.
///
/// Streams request bodies over stdin (`--data-binary @-`) and passes sensitive
/// headers via a `0o600` temp config file (`-K`) with an RAII drop guard so
/// neither image payloads nor API keys ever appear in process `argv`.
#[derive(Clone, Debug, Default)]
pub struct SystemCurlTransport;

impl HttpTransport for SystemCurlTransport {
    fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &[u8],
        timeout_secs: u64,
        cancel: &AtomicBool,
    ) -> Result<HttpResponse, String> {
        if !is_safe_http_url(url) {
            return Err(format!("refused unsafe URL: {url}"));
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("AI cleanup cancelled".to_owned());
        }

        let header_cfg = write_private_curl_config(headers)?;
        let timeout_str = timeout_secs.max(5).to_string();

        let bins: &[&str] = if cfg!(target_os = "windows") {
            &["curl.exe"]
        } else {
            &["/usr/bin/curl", "curl"]
        };

        let mut last_spawn_err = String::from("curl unavailable");
        let mut spawned = None;
        for bin in bins {
            let mut cmd = Command::new(bin);
            configure_silent_command(&mut cmd);
            cmd.args([
                "-q",
                "--silent",
                "--show-error",
                "--max-redirs",
                "0",
                "--connect-timeout",
                "15",
                "--max-time",
                &timeout_str,
                "-X",
                "POST",
                "-H",
                "Content-Type: application/json",
                "-K",
            ])
            .arg(&header_cfg.path)
            .args(["--data-binary", "@-", "-w", "\n%{http_code}", "--", url])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

            match cmd.spawn() {
                Ok(child) => {
                    spawned = Some(child);
                    break;
                }
                Err(e) => {
                    last_spawn_err = format!("{bin} spawn failed: {e}");
                }
            }
        }

        let mut child = spawned.ok_or(last_spawn_err)?;

        let stdin_handle = child.stdin.take();
        let body_owned = body.to_vec();
        let writer_thread = std::thread::spawn(move || {
            if let Some(mut stdin) = stdin_handle {
                let _ = stdin.write_all(&body_owned);
            }
        });

        let stdout_handle = child.stdout.take();
        let stderr_handle = child.stderr.take();
        let stdout_thread = std::thread::spawn(move || -> Vec<u8> {
            let mut buf = Vec::new();
            if let Some(mut out) = stdout_handle {
                let _ = out.read_to_end(&mut buf);
            }
            buf
        });
        let stderr_thread = std::thread::spawn(move || -> Vec<u8> {
            let mut buf = Vec::new();
            if let Some(mut err) = stderr_handle {
                let _ = err.read_to_end(&mut buf);
            }
            buf
        });

        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer_thread.join();
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                return Err("AI cleanup cancelled".to_owned());
            }
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => std::thread::sleep(Duration::from_millis(30)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = writer_thread.join();
                    let _ = stdout_thread.join();
                    let _ = stderr_thread.join();
                    return Err(format!("curl process wait failed: {e}"));
                }
            }
        };

        let _ = writer_thread.join();
        let stdout_bytes = stdout_thread.join().unwrap_or_default();
        let stderr_bytes = stderr_thread.join().unwrap_or_default();

        if !status.success() && stdout_bytes.is_empty() {
            let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_owned();
            return Err(if stderr.is_empty() {
                format!("curl exited with {status}")
            } else {
                format!("HTTP request failed: {stderr}")
            });
        }

        // Parse trailing `\n%{http_code}`.
        let (body_slice, code_slice) = match stdout_bytes.iter().rposition(|&b| b == b'\n') {
            Some(pos) => (&stdout_bytes[..pos], &stdout_bytes[pos + 1..]),
            None => (&stdout_bytes[..], &[][..]),
        };
        let code_str = String::from_utf8_lossy(code_slice).trim().to_owned();
        let http_status = code_str.parse::<u16>().map_err(|_| {
            let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_owned();
            if stderr.is_empty() {
                format!("failed to parse HTTP status code from curl output (exit {status})")
            } else {
                format!("HTTP request failed: {stderr}")
            }
        })?;

        Ok(HttpResponse {
            status: http_status,
            body: body_slice.to_vec(),
        })
    }
}

/// Execution stage reported during an AI cleanup run.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CleanupStage {
    PreparingRoi,
    CallingProvider,
    AligningAndExtracting,
    Vectorizing,
    Done,
}

/// Incremental progress update emitted by a [`CleanupProvider`].
#[derive(Clone, Debug)]
pub struct CleanupProgress {
    pub stage: CleanupStage,
    pub message: String,
    pub partial_strokes: Option<Vec<VectorStroke>>,
}

/// Input payload for an AI lineart cleanup job.
#[derive(Clone, Debug)]
pub struct CleanupRequest {
    pub draft_context_rgba: Vec<u8>,
    pub context_w: u32,
    pub context_h: u32,
    pub core_offset_x: u32,
    pub core_offset_y: u32,
    pub core_w: u32,
    pub core_h: u32,
    pub core_roi_doc: RectU32,
    pub existing_ink_context_rgba: Option<Vec<u8>>,
    pub brush: BrushStyleContext,
    pub style: CleanupLineStyle,
    pub user_prompt: String,
    pub auto_align: bool,
    pub force_luminance_to_alpha: bool,
}

/// Result produced by a [`CleanupProvider`].
#[derive(Clone, Debug)]
pub enum CleanupOutput {
    Raster {
        /// Full expanded context RGBA8 before core ROI cropping so alignment & manual nudge
        /// never clip drifted strokes at the selection edge.
        raw_context_rgba: Vec<u8>,
        context_w: u32,
        context_h: u32,
        core_offset_x: u32,
        core_offset_y: u32,
        cleaned_rgba: Vec<u8>,
        width: u32,
        height: u32,
        had_native_alpha: bool,
        auto_offset: (i32, i32),
        notes: Option<String>,
    },
    Vector {
        strokes: Vec<VectorStroke>,
        notes: Option<String>,
    },
}

/// Pluggable AI lineart cleanup backend.
pub trait CleanupProvider: Send + Sync {
    fn kind(&self) -> AiCleanupProviderKind;
    fn run(
        &self,
        req: &CleanupRequest,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(CleanupProgress),
    ) -> Result<CleanupOutput, String>;
}

// ---------------------------------------------------------------------------
// 5. Concrete Providers
// ---------------------------------------------------------------------------

/// Gemini `generateContent` image-to-image lineart cleanup provider.
pub struct GeminiCleanupProvider {
    pub api_key: String,
    pub model: String,
    pub base_url: String,
    pub image_size: GeminiImageSize,
    pub thinking: bool,
    pub transport: Arc<dyn HttpTransport>,
}

impl GeminiCleanupProvider {
    fn endpoint_url(&self) -> Result<String, String> {
        let base = self.base_url.trim().trim_end_matches('/');
        if !is_safe_http_url(base) {
            return Err(format!("unsafe Gemini base URL: {base}"));
        }
        let model = self.model.trim();
        if model.is_empty()
            || model
                .chars()
                .any(|c| c.is_control() || c.is_whitespace() || c == '/' || c == '?')
        {
            return Err("invalid Gemini model name".to_owned());
        }
        Ok(format!("{base}/v1beta/models/{model}:generateContent"))
    }
}

fn extract_gemini_error_message(body: &[u8]) -> Option<String> {
    let val: serde_json::Value = serde_json::from_slice(body).ok()?;
    val.get("error")
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

impl CleanupProvider for GeminiCleanupProvider {
    fn kind(&self) -> AiCleanupProviderKind {
        AiCleanupProviderKind::Gemini
    }

    fn run(
        &self,
        req: &CleanupRequest,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(CleanupProgress),
    ) -> Result<CleanupOutput, String> {
        if self.api_key.trim().is_empty() {
            return Err(
                "Gemini API key is missing. Set it in AI Settings or GEMINI_API_KEY.".to_owned(),
            );
        }
        let url = self.endpoint_url()?;

        on_progress(CleanupProgress {
            stage: CleanupStage::PreparingRoi,
            message: "Preparing ROI for Gemini...".to_owned(),
            partial_strokes: None,
        });

        let prep = prepare_aspect_padded_png(
            &req.draft_context_rgba,
            req.context_w,
            req.context_h,
            2048,
            true,
        )?;
        let draft_b64 = BASE64.encode(&prep.png_bytes);

        let has_ink_ref = req.existing_ink_context_rgba.is_some();
        let prompt = compose_artist_style_prompt(
            req.style,
            &req.brush,
            req.core_w.min(req.core_h),
            &req.user_prompt,
            has_ink_ref,
        );

        let mut parts = vec![
            serde_json::json!({ "text": prompt }),
            serde_json::json!({
                "inlineData": {
                    "mimeType": "image/png",
                    "data": draft_b64,
                }
            }),
        ];

        if let Some(ref ink_rgba) = req.existing_ink_context_rgba {
            let ink_prep =
                prepare_aspect_padded_png(ink_rgba, req.context_w, req.context_h, 2048, true)?;
            parts.push(serde_json::json!({
                "inlineData": {
                    "mimeType": "image/png",
                    "data": BASE64.encode(&ink_prep.png_bytes),
                }
            }));
        }

        let is_nano_banana_3 = self.model.contains("nano-banana-3");
        let mut image_config = serde_json::Map::new();
        image_config.insert(
            "aspectRatio".to_owned(),
            serde_json::Value::String(prep.aspect_ratio_label.to_owned()),
        );
        image_config.insert(
            "imageSize".to_owned(),
            serde_json::Value::String(self.image_size.as_api_str().to_owned()),
        );
        if is_nano_banana_3 {
            image_config.insert(
                "background".to_owned(),
                serde_json::Value::String("TRANSPARENT".to_owned()),
            );
        }

        let mut gen_config = serde_json::Map::new();
        gen_config.insert(
            "responseModalities".to_owned(),
            serde_json::json!(["TEXT", "IMAGE"]),
        );
        gen_config.insert(
            "imageConfig".to_owned(),
            serde_json::Value::Object(image_config),
        );
        if is_nano_banana_3 && self.thinking {
            gen_config.insert(
                "thinkingConfig".to_owned(),
                serde_json::json!({
                    "thinkingLevel": "MEDIUM",
                    "includeThoughts": false,
                }),
            );
        }

        let payload = serde_json::json!({
            "contents": [{ "parts": parts }],
            "generationConfig": serde_json::Value::Object(gen_config),
        });
        let body_bytes =
            serde_json::to_vec(&payload).map_err(|e| format!("serialize Gemini payload: {e}"))?;

        on_progress(CleanupProgress {
            stage: CleanupStage::CallingProvider,
            message: format!("Calling {}...", self.model),
            partial_strokes: None,
        });

        let headers = [("x-goog-api-key", self.api_key.as_str())];
        let resp = self
            .transport
            .post_json(&url, &headers, &body_bytes, 120, cancel)?;

        match resp.status {
            200..=299 => {}
            401 | 403 => {
                let detail = extract_gemini_error_message(&resp.body).unwrap_or_default();
                return Err(if detail.is_empty() {
                    "Gemini API key was rejected (HTTP 401/403). Please check your API key."
                        .to_owned()
                } else {
                    format!(
                        "Gemini API key was rejected (HTTP {}): {detail}",
                        resp.status
                    )
                });
            }
            402 => {
                let detail = extract_gemini_error_message(&resp.body).unwrap_or_default();
                return Err(if detail.is_empty() {
                    "Gemini billing credits are depleted (HTTP 402). Please check billing in Google AI Studio."
                        .to_owned()
                } else {
                    format!("Gemini billing error (HTTP 402): {detail}")
                });
            }
            429 => {
                let detail = extract_gemini_error_message(&resp.body).unwrap_or_default();
                return Err(if detail.is_empty() {
                    "Gemini rate limit or quota exceeded (HTTP 429). Please retry shortly."
                        .to_owned()
                } else {
                    format!("Gemini quota/rate limit exceeded (HTTP 429): {detail}")
                });
            }
            400 => {
                let detail = extract_gemini_error_message(&resp.body)
                    .unwrap_or_else(|| "invalid request parameters or model".to_owned());
                return Err(format!("Gemini request error (HTTP 400): {detail}"));
            }
            other => {
                let detail = extract_gemini_error_message(&resp.body).unwrap_or_default();
                return Err(if detail.is_empty() {
                    format!("Gemini API returned HTTP {other}")
                } else {
                    format!("Gemini API returned HTTP {other}: {detail}")
                });
            }
        }

        let json: serde_json::Value = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("invalid Gemini JSON response: {e}"))?;

        if let Some(reason) = json
            .get("promptFeedback")
            .and_then(|f| f.get("blockReason"))
            .and_then(|r| r.as_str())
        {
            return Err(format!("Gemini blocked the prompt ({reason})."));
        }

        let candidate = json
            .get("candidates")
            .and_then(|c| c.as_array())
            .and_then(|arr| arr.first())
            .ok_or_else(|| "Gemini response contained no candidates".to_owned())?;

        if candidate.get("finishReason").and_then(|r| r.as_str()) == Some("SAFETY") {
            return Err("Gemini blocked the generated output due to safety filters.".to_owned());
        }

        let resp_parts = candidate
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(|p| p.as_array())
            .ok_or_else(|| "Gemini candidate contained no content parts".to_owned())?;

        let mut notes: Option<String> = None;
        let mut image_b64: Option<String> = None;
        let mut image_mime: Option<String> = None;

        for part in resp_parts {
            // Skip intermediate Visual Thinking parts (e.g. Nano Banana 3 thought previews).
            if part.get("thought").and_then(serde_json::Value::as_bool) == Some(true) {
                continue;
            }
            if let Some(txt) = part.get("text").and_then(|t| t.as_str()) {
                let trimmed = txt.trim();
                if !trimmed.is_empty() {
                    notes = Some(trimmed.to_owned());
                }
            }
            let inline = part.get("inlineData").or_else(|| part.get("inline_data"));
            if let Some(obj) = inline {
                if let Some(data) = obj.get("data").and_then(|d| d.as_str()) {
                    // Prefer the last non-thought generated image part.
                    image_b64 = Some(data.to_owned());
                    image_mime = obj
                        .get("mimeType")
                        .or_else(|| obj.get("mime_type"))
                        .and_then(|m| m.as_str())
                        .map(str::to_owned);
                }
            }
        }

        let b64 = image_b64
            .ok_or_else(|| "Gemini response did not include a generated image".to_owned())?;
        let img_bytes = BASE64
            .decode(b64.trim())
            .map_err(|e| format!("invalid base64 image in Gemini response: {e}"))?;

        on_progress(CleanupProgress {
            stage: CleanupStage::AligningAndExtracting,
            message: "Extracting transparent lineart & aligning...".to_owned(),
            partial_strokes: None,
        });

        let (dec_w, dec_h, dec_rgba) =
            decode_provider_image_rgba8(&img_bytes, image_mime.as_deref())?;
        let context_rgba = unpad_and_resize_to_context(
            &dec_rgba,
            dec_w,
            dec_h,
            &prep,
            req.context_w,
            req.context_h,
        );

        let (cleaned_context_rgba, had_native_alpha) = extract_clean_transparent_lineart(
            &context_rgba,
            req.context_w,
            req.context_h,
            req.force_luminance_to_alpha,
        );

        let mut auto_offset = (0, 0);
        if req.auto_align {
            let max_shift = ((req.core_w.min(req.core_h) as i32) / 16).clamp(4, 24);
            auto_offset = estimate_alignment_offset(
                &req.draft_context_rgba,
                &cleaned_context_rgba,
                req.context_w,
                req.context_h,
                max_shift,
            );
        }

        let cleaned_rgba = crop_shifted_rgba_subrect(
            &cleaned_context_rgba,
            req.context_w,
            req.context_h,
            req.core_offset_x,
            req.core_offset_y,
            req.core_w,
            req.core_h,
            auto_offset.0,
            auto_offset.1,
        );

        on_progress(CleanupProgress {
            stage: CleanupStage::Done,
            message: "Cleanup complete".to_owned(),
            partial_strokes: None,
        });

        Ok(CleanupOutput::Raster {
            raw_context_rgba: context_rgba,
            context_w: req.context_w,
            context_h: req.context_h,
            core_offset_x: req.core_offset_x,
            core_offset_y: req.core_offset_y,
            cleaned_rgba,
            width: req.core_w,
            height: req.core_h,
            had_native_alpha,
            auto_offset,
            notes,
        })
    }
}

/// Codex CLI vector stroke-plan cleanup provider.
pub struct CodexCleanupProvider {
    pub executable: Option<String>,
    pub model: Option<String>,
    pub working_dir: Option<PathBuf>,
}

fn is_executable_file(path: &Path) -> bool {
    path.is_file()
}

fn resolve_codex_binary(override_exe: Option<&str>) -> Result<PathBuf, String> {
    if let Some(raw) = override_exe {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if is_executable_file(&p) {
                return Ok(p);
            }
            return Err(format!("configured codex executable not found: {trimmed}"));
        }
    }

    let exe_name = if cfg!(target_os = "windows") {
        "codex.exe"
    } else {
        "codex"
    };

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(exe_name);
            if is_executable_file(&cand) {
                return Ok(cand);
            }
            #[cfg(target_os = "windows")]
            {
                let cmd_cand = dir.join("codex.cmd");
                if is_executable_file(&cmd_cand) {
                    return Ok(cmd_cand);
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    for fallback in ["/opt/homebrew/bin/codex", "/usr/local/bin/codex"] {
        let p = Path::new(fallback);
        if is_executable_file(p) {
            return Ok(p.to_path_buf());
        }
    }

    Err("codex CLI binary not found on PATH".to_owned())
}

#[derive(Deserialize)]
struct CodexStrokePlanRaw {
    #[serde(default)]
    notes: Option<String>,
    strokes: Vec<CodexStrokeRaw>,
}

#[derive(Deserialize)]
struct CodexStrokeRaw {
    #[serde(default)]
    role: String,
    #[serde(default)]
    closed: bool,
    points: Vec<CodexPointRaw>,
}

#[derive(Deserialize)]
struct CodexPointRaw {
    x: f32,
    y: f32,
    #[serde(default = "default_point_pressure")]
    pressure: f32,
}

const fn default_point_pressure() -> f32 {
    0.75
}

const fn stroke_role_priority(role: &str) -> u8 {
    if role.eq_ignore_ascii_case("contour") {
        0
    } else if role.eq_ignore_ascii_case("inner") {
        1
    } else {
        2
    }
}

/// Parses a Codex structured JSON stroke plan into document-space [`VectorStroke`]s
/// sorted by painterly priority (`contour` -> `inner` -> `detail`).
pub fn parse_codex_stroke_plan_json(
    json_str: &str,
    core_roi_doc: RectU32,
    brush: &BrushStyleContext,
) -> Result<(Vec<VectorStroke>, Option<String>), String> {
    let plan: CodexStrokePlanRaw = serde_json::from_str(json_str)
        .map_err(|e| format!("invalid Codex stroke plan JSON: {e}"))?;

    let mut indexed: Vec<(u8, usize, CodexStrokeRaw)> = plan
        .strokes
        .into_iter()
        .enumerate()
        .filter(|(_, s)| !s.points.is_empty())
        .map(|(idx, s)| (stroke_role_priority(s.role.trim()), idx, s))
        .collect();

    if indexed.is_empty() {
        return Err("Codex stroke plan contained no valid strokes".to_owned());
    }

    indexed.sort_by_key(|(prio, idx, _)| (*prio, *idx));

    let ox = core_roi_doc.x as f32;
    let oy = core_roi_doc.y as f32;
    let rw = core_roi_doc.width.max(1) as f32;
    let rh = core_roi_doc.height.max(1) as f32;
    let stroke_width = (brush.radius_px * 2.0).max(0.5);

    let mut strokes = Vec::with_capacity(indexed.len());
    for (i, (_, _, raw_stroke)) in indexed.into_iter().enumerate() {
        let mut pts: Vec<VectorPoint> = raw_stroke
            .points
            .into_iter()
            .filter(|p| p.x.is_finite() && p.y.is_finite())
            .map(|p| VectorPoint {
                x: ox + p.x.clamp(0.0, 1.0) * rw,
                y: oy + p.y.clamp(0.0, 1.0) * rh,
                pressure: if p.pressure.is_finite() {
                    p.pressure.clamp(0.05, 1.0)
                } else {
                    0.75
                },
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
            })
            .collect();

        if pts.is_empty() {
            continue;
        }
        if raw_stroke.closed && pts.len() >= 2 {
            let first = pts[0];
            let last = pts[pts.len() - 1];
            if (first.x - last.x).abs() > 0.01 || (first.y - last.y).abs() > 0.01 {
                pts.push(first);
            }
        }

        strokes.push(VectorStroke {
            id: (i as u64) + 1,
            brush_preset_id: brush.preset_id.clone(),
            color: brush.working_linear_color(),
            width: stroke_width,
            opacity: None,
            style: Some(VectorStrokeStyle {
                hardness: Some(brush.hardness),
                ..Default::default()
            }),
            points: Arc::new(pts),
        });
    }

    if strokes.is_empty() {
        return Err("Codex stroke plan had no finite stroke points".to_owned());
    }

    let notes = plan
        .notes
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    Ok((strokes, notes))
}

fn codex_stroke_plan_schema() -> &'static str {
    r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["notes", "strokes"],
  "properties": {
    "notes": { "type": "string" },
    "strokes": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["role", "closed", "points"],
        "properties": {
          "role": { "type": "string", "enum": ["contour", "inner", "detail"] },
          "closed": { "type": "boolean" },
          "points": {
            "type": "array",
            "minItems": 2,
            "items": {
              "type": "object",
              "additionalProperties": false,
              "required": ["x", "y", "pressure"],
              "properties": {
                "x": { "type": "number", "minimum": 0, "maximum": 1 },
                "y": { "type": "number", "minimum": 0, "maximum": 1 },
                "pressure": { "type": "number", "minimum": 0.05, "maximum": 1 }
              }
            }
          }
        }
      }
    }
  }
}"#
}

impl CleanupProvider for CodexCleanupProvider {
    fn kind(&self) -> AiCleanupProviderKind {
        AiCleanupProviderKind::Codex
    }

    fn run(
        &self,
        req: &CleanupRequest,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(CleanupProgress),
    ) -> Result<CleanupOutput, String> {
        let bin = resolve_codex_binary(self.executable.as_deref())?;

        on_progress(CleanupProgress {
            stage: CleanupStage::PreparingRoi,
            message: "Preparing ROI for Codex...".to_owned(),
            partial_strokes: None,
        });

        let temp_dir = create_unique_temp_dir("saier-codex-cleanup")?;
        let draft_core = crop_rgba_subrect(
            &req.draft_context_rgba,
            req.context_w,
            req.context_h,
            req.core_offset_x,
            req.core_offset_y,
            req.core_w,
            req.core_h,
        );

        let (png_w, png_h, png_rgba) = if req.core_w.max(req.core_h) > 1024 {
            let scale = 1024.0 / f64::from(req.core_w.max(req.core_h));
            let nw = ((f64::from(req.core_w) * scale).round() as u32).max(1);
            let nh = ((f64::from(req.core_h) * scale).round() as u32).max(1);
            (
                nw,
                nh,
                resample_rgba8_bilinear(&draft_core, req.core_w, req.core_h, nw, nh),
            )
        } else {
            (req.core_w, req.core_h, draft_core)
        };

        let draft_png_path = temp_dir.path.join("draft_roi.png");
        let schema_path = temp_dir.path.join("stroke_plan_schema.json");
        let out_json_path = temp_dir.path.join("out.json");

        let png_bytes = encode_rgba8_png(&png_rgba, png_w, png_h)?;
        fs::write(&draft_png_path, &png_bytes)
            .map_err(|e| format!("failed to write draft_roi.png: {e}"))?;
        fs::write(&schema_path, codex_stroke_plan_schema())
            .map_err(|e| format!("failed to write stroke_plan_schema.json: {e}"))?;

        let style_prompt = compose_artist_style_prompt(
            req.style,
            &req.brush,
            req.core_w.min(req.core_h),
            &req.user_prompt,
            false,
        );
        let full_prompt = format!(
            "{style_prompt}\n\n\
             Trace clean vector lineart strokes over `draft_roi.png` using normalized [0..1] \
             coordinates (top-left (0,0), bottom-right (1,1)) and pen pressure [0.05..1.0]. \
             Order contours first (`contour`), then structural interior lines (`inner`), then fine details (`detail`)."
        );

        on_progress(CleanupProgress {
            stage: CleanupStage::Vectorizing,
            message: "Running Codex vector lineart trace...".to_owned(),
            partial_strokes: None,
        });

        let mut cmd = Command::new(&bin);
        configure_silent_command(&mut cmd);
        let isolated_wd = self.working_dir.as_deref().unwrap_or(&temp_dir.path);
        cmd.current_dir(isolated_wd);
        cmd.args([
            "exec",
            "--ephemeral",
            "--skip-git-repo-check",
            "--ignore-user-config",
            "--ignore-rules",
            "-s",
            "read-only",
            "-c",
            "model_reasoning_effort=\"low\"",
            "--json",
            "-C",
        ])
        .arg(isolated_wd)
        .arg("-i")
        .arg(&draft_png_path)
        .arg("--output-schema")
        .arg(&schema_path)
        .arg("-o")
        .arg(&out_json_path);

        if let Some(ref model) = self.model {
            let trimmed = model.trim();
            if !trimmed.is_empty() {
                cmd.arg("-m").arg(trimmed);
            }
        }

        cmd.arg("--")
            .arg(OsStr::new(&full_prompt))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to spawn codex CLI: {e}"))?;

        let (tx, rx) = mpsc::channel::<String>();
        let stdout_handle = child.stdout.take();
        let reader_thread = std::thread::spawn(move || {
            if let Some(out) = stdout_handle {
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim().to_owned();
                    if !trimmed.is_empty() {
                        let _ = tx.send(trimmed);
                    }
                }
            }
        });

        let stderr_handle = child.stderr.take();
        let stderr_thread = std::thread::spawn(move || -> String {
            let mut buf = String::new();
            if let Some(mut err) = stderr_handle {
                let _ = err.read_to_string(&mut buf);
            }
            buf
        });

        let status = loop {
            while let Ok(line) = rx.try_recv() {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) {
                    if let Some(kind) = val.get("type").and_then(|t| t.as_str()) {
                        on_progress(CleanupProgress {
                            stage: CleanupStage::Vectorizing,
                            message: format!("Codex: {kind}"),
                            partial_strokes: None,
                        });
                    }
                }
            }

            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader_thread.join();
                let _ = stderr_thread.join();
                return Err("AI cleanup cancelled".to_owned());
            }

            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = reader_thread.join();
                    let _ = stderr_thread.join();
                    return Err(format!("codex CLI wait failed: {e}"));
                }
            }
        };

        let _ = reader_thread.join();
        let stderr_text = stderr_thread.join().unwrap_or_default();

        if !status.success() {
            let trimmed_err = stderr_text.trim();
            return Err(if trimmed_err.is_empty() {
                format!("codex CLI exited with {status}")
            } else {
                format!("codex CLI failed: {trimmed_err}")
            });
        }

        let out_json = fs::read_to_string(&out_json_path)
            .map_err(|e| format!("codex CLI did not produce out.json: {e}"))?;
        let (strokes, notes) =
            parse_codex_stroke_plan_json(&out_json, req.core_roi_doc, &req.brush)?;

        on_progress(CleanupProgress {
            stage: CleanupStage::Done,
            message: format!("Generated {} vector strokes", strokes.len()),
            partial_strokes: Some(strokes.clone()),
        });

        Ok(CleanupOutput::Vector { strokes, notes })
    }
}

/// Deterministic mock behavior for offline tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MockCleanupMode {
    RasterWithShift(i32, i32),
    VectorStrokes,
}

/// Deterministic offline [`CleanupProvider`] for unit and integration tests.
#[derive(Clone, Debug)]
pub struct MockCleanupProvider {
    pub mode: MockCleanupMode,
}

impl CleanupProvider for MockCleanupProvider {
    fn kind(&self) -> AiCleanupProviderKind {
        match self.mode {
            MockCleanupMode::RasterWithShift(_, _) => AiCleanupProviderKind::Gemini,
            MockCleanupMode::VectorStrokes => AiCleanupProviderKind::Codex,
        }
    }

    fn run(
        &self,
        req: &CleanupRequest,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(CleanupProgress),
    ) -> Result<CleanupOutput, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("AI cleanup cancelled".to_owned());
        }
        on_progress(CleanupProgress {
            stage: CleanupStage::PreparingRoi,
            message: "Mock preparing ROI".to_owned(),
            partial_strokes: None,
        });

        match self.mode {
            MockCleanupMode::RasterWithShift(dx, dy) => {
                let shifted_ctx = shift_rgba(
                    &req.draft_context_rgba,
                    req.context_w,
                    req.context_h,
                    dx,
                    dy,
                );
                let (cleaned_ctx, had_native_alpha) = extract_clean_transparent_lineart(
                    &shifted_ctx,
                    req.context_w,
                    req.context_h,
                    req.force_luminance_to_alpha,
                );
                let mut auto_offset = (0, 0);
                if req.auto_align {
                    let max_shift = ((req.core_w.min(req.core_h) as i32) / 8).clamp(4, 24);
                    auto_offset = estimate_alignment_offset(
                        &req.draft_context_rgba,
                        &cleaned_ctx,
                        req.context_w,
                        req.context_h,
                        max_shift,
                    );
                }
                let cleaned_rgba = crop_shifted_rgba_subrect(
                    &cleaned_ctx,
                    req.context_w,
                    req.context_h,
                    req.core_offset_x,
                    req.core_offset_y,
                    req.core_w,
                    req.core_h,
                    auto_offset.0,
                    auto_offset.1,
                );
                on_progress(CleanupProgress {
                    stage: CleanupStage::Done,
                    message: "Mock raster cleanup done".to_owned(),
                    partial_strokes: None,
                });
                Ok(CleanupOutput::Raster {
                    raw_context_rgba: shifted_ctx,
                    context_w: req.context_w,
                    context_h: req.context_h,
                    core_offset_x: req.core_offset_x,
                    core_offset_y: req.core_offset_y,
                    cleaned_rgba,
                    width: req.core_w,
                    height: req.core_h,
                    had_native_alpha,
                    auto_offset,
                    notes: Some("mock raster".to_owned()),
                })
            }
            MockCleanupMode::VectorStrokes => {
                let ox = req.core_roi_doc.x as f32;
                let oy = req.core_roi_doc.y as f32;
                let rw = req.core_roi_doc.width.max(1) as f32;
                let rh = req.core_roi_doc.height.max(1) as f32;
                let stroke = VectorStroke {
                    id: 1,
                    brush_preset_id: req.brush.preset_id.clone(),
                    color: req.brush.working_linear_color(),
                    width: (req.brush.radius_px * 2.0).max(0.5),
                    opacity: None,
                    style: Some(VectorStrokeStyle {
                        hardness: Some(req.brush.hardness),
                        ..Default::default()
                    }),
                    points: Arc::new(vec![
                        VectorPoint {
                            x: ox + rw * 0.2,
                            y: oy + rh * 0.2,
                            pressure: 0.6,
                            tilt_x: 0.0,
                            tilt_y: 0.0,
                            corner: false,
                        },
                        VectorPoint {
                            x: ox + rw * 0.8,
                            y: oy + rh * 0.8,
                            pressure: 0.8,
                            tilt_x: 0.0,
                            tilt_y: 0.0,
                            corner: false,
                        },
                    ]),
                };
                on_progress(CleanupProgress {
                    stage: CleanupStage::Done,
                    message: "Mock vector cleanup done".to_owned(),
                    partial_strokes: Some(vec![stroke.clone()]),
                });
                Ok(CleanupOutput::Vector {
                    strokes: vec![stroke],
                    notes: Some("mock vector".to_owned()),
                })
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 6. Comprehensive Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn sample_brush() -> BrushStyleContext {
        BrushStyleContext {
            preset_id: "g_pen".to_owned(),
            preset_name: "G-Pen".to_owned(),
            radius_px: 2.5,
            color_srgb: [0.05, 0.05, 0.08, 1.0],
            color_linear: None,
            is_binary: false,
            has_pencil_texture: false,
            hardness: 0.95,
        }
    }

    fn draw_synthetic_sketch(w: u32, h: u32, opaque_white_bg: bool) -> Vec<u8> {
        let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
        if opaque_white_bg {
            for px in rgba.as_chunks_mut::<4>().0 {
                px.copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        let mut put = |x: i32, y: i32, color: [u8; 4]| {
            if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
                let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
                rgba[idx..idx + 4].copy_from_slice(&color);
            }
        };
        // Draw a rectangle + diagonal stroke so both X and Y gradients are strong.
        let x0 = (w as i32) / 4;
        let x1 = ((w as i32) * 3) / 4;
        let y0 = (h as i32) / 4;
        let y1 = ((h as i32) * 3) / 4;
        for x in x0..=x1 {
            for t in -1..=1 {
                put(x, y0 + t, [20, 24, 40, 255]);
                put(x, y1 + t, [20, 24, 40, 255]);
            }
        }
        for y in y0..=y1 {
            for t in -1..=1 {
                put(x0 + t, y, [20, 24, 40, 255]);
                put(x1 + t, y, [20, 24, 40, 255]);
            }
        }
        let steps = (x1 - x0).max(y1 - y0).max(1);
        for i in 0..=steps {
            let fx = x0 + (i * (x1 - x0)) / steps;
            let fy = y0 + (i * (y1 - y0)) / steps;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    put(fx + dx, fy + dy, [20, 24, 40, 255]);
                }
            }
        }
        rgba
    }

    #[test]
    fn padding_and_unpadding_roundtrip_preserves_dimensions_and_content() {
        for (w, h) in [(120u32, 60u32), (64, 128), (96, 96)] {
            let src = draw_synthetic_sketch(w, h, false);
            let prep = prepare_aspect_padded_png(&src, w, h, 2048, true).expect("prepare png");
            let (dec_w, dec_h, dec_rgba) = decode_png_rgba8(&prep.png_bytes).expect("decode png");
            assert_eq!(dec_w, prep.padded_w);
            assert_eq!(dec_h, prep.padded_h);

            let restored = unpad_and_resize_to_context(&dec_rgba, dec_w, dec_h, &prep, w, h);
            assert_eq!(restored.len(), src.len());

            // Center ink pixel at (w/2, h/2) should remain dark after round-trip.
            let mid = (((h / 2) as usize) * (w as usize) + ((w / 2) as usize)) * 4;
            assert!(
                restored[mid] < 80 && restored[mid + 3] > 200,
                "expected preserved dark ink at center for {w}x{h}, got {:?}",
                &restored[mid..mid + 4]
            );
        }
    }

    #[test]
    fn alignment_offset_recovers_known_shifts() {
        let w = 128u32;
        let h = 128u32;
        let draft = draw_synthetic_sketch(w, h, false);

        for (shift_x, shift_y) in [(4i32, -3i32), (-5, 6)] {
            // Simulate provider output drifted by (-shift_x, -shift_y) so shifting by (+shift_x, +shift_y) restores it.
            let drifted = shift_rgba(&draft, w, h, -shift_x, -shift_y);
            let est = estimate_alignment_offset(&draft, &drifted, w, h, 10);
            assert_eq!(
                est,
                (shift_x, shift_y),
                "expected shift ({shift_x}, {shift_y}), got {est:?}"
            );
        }
    }

    #[test]
    fn extract_clean_transparent_lineart_handles_native_alpha_and_opaque_white_bg() {
        // 1) Native alpha RGBA: keeps colored strokes & removes tiny dust (a <= 6).
        let w = 16u32;
        let h = 16u32;
        let mut native = vec![0u8; (w as usize) * (h as usize) * 4];
        native[0..4].copy_from_slice(&[180, 40, 220, 220]); // colored stroke
        native[4..8].copy_from_slice(&[100, 100, 100, 5]); // dust <= 6

        let (cleaned_native, used_native) = extract_clean_transparent_lineart(&native, w, h, false);
        assert!(used_native);
        assert_eq!(&cleaned_native[0..4], &[180, 40, 220, 220]);
        assert_eq!(&cleaned_native[4..8], &[0, 0, 0, 0]);

        // 2) Opaque white background -> luminance-to-alpha conversion.
        let opaque = draw_synthetic_sketch(32, 32, true);
        let (cleaned_luma, used_native_2) =
            extract_clean_transparent_lineart(&opaque, 32, 32, false);
        assert!(!used_native_2);
        // Corner (0, 0) was white -> should now be transparent.
        assert_eq!(cleaned_luma[3], 0);
        // Center (16, 16) had dark stroke -> should be opaque ink.
        let mid = (16 * 32 + 16) * 4;
        assert!(cleaned_luma[mid + 3] > 200);
    }

    struct RecordedCall {
        url: String,
        headers: Vec<(String, String)>,
        body: serde_json::Value,
    }

    struct MockHttpTransport {
        status: u16,
        response_body: Vec<u8>,
        calls: Mutex<Vec<RecordedCall>>,
    }

    impl MockHttpTransport {
        fn ok_with_png(png_bytes: &[u8]) -> Self {
            let b64 = BASE64.encode(png_bytes);
            let resp = serde_json::json!({
                "candidates": [{
                    "content": {
                        "parts": [
                            { "text": "Cleaned lineart." },
                            {
                                "inlineData": {
                                    "mimeType": "image/png",
                                    "data": b64
                                }
                            }
                        ]
                    }
                }]
            });
            Self {
                status: 200,
                response_body: serde_json::to_vec(&resp).unwrap(),
                calls: Mutex::new(Vec::new()),
            }
        }

        fn with_status(status: u16, message: &str) -> Self {
            let resp = serde_json::json!({
                "error": { "message": message }
            });
            Self {
                status,
                response_body: serde_json::to_vec(&resp).unwrap(),
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl HttpTransport for MockHttpTransport {
        fn post_json(
            &self,
            url: &str,
            headers: &[(&str, &str)],
            body: &[u8],
            _timeout_secs: u64,
            _cancel: &AtomicBool,
        ) -> Result<HttpResponse, String> {
            let json_body: serde_json::Value = serde_json::from_slice(body).unwrap();
            self.calls.lock().unwrap().push(RecordedCall {
                url: url.to_owned(),
                headers: headers
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
                body: json_body,
            });
            Ok(HttpResponse {
                status: self.status,
                body: self.response_body.clone(),
            })
        }
    }

    fn make_test_cleanup_request(w: u32, h: u32) -> CleanupRequest {
        CleanupRequest {
            draft_context_rgba: draw_synthetic_sketch(w, h, false),
            context_w: w,
            context_h: h,
            core_offset_x: 0,
            core_offset_y: 0,
            core_w: w,
            core_h: h,
            core_roi_doc: RectU32::new(100, 200, w, h),
            existing_ink_context_rgba: None,
            brush: sample_brush(),
            style: CleanupLineStyle::CelClosed,
            user_prompt: String::new(),
            auto_align: true,
            force_luminance_to_alpha: false,
        }
    }

    #[test]
    fn gemini_provider_payload_decoding_alignment_and_error_mapping() {
        let w = 96u32;
        let h = 96u32;
        let req = make_test_cleanup_request(w, h);
        // Create a drifted response PNG (shifted by (-3, +2) so auto-align recovers (+3, -2)).
        let drifted = shift_rgba(&req.draft_context_rgba, w, h, -3, 2);
        let prep = prepare_aspect_padded_png(&drifted, w, h, 2048, false).unwrap();

        let transport_nb3 = Arc::new(MockHttpTransport::ok_with_png(&prep.png_bytes));
        let provider_nb3 = GeminiCleanupProvider {
            api_key: "test-secret-key".to_owned(),
            model: "gemini-nano-banana-3".to_owned(),
            base_url: "https://generativelanguage.googleapis.com".to_owned(),
            image_size: GeminiImageSize::Size2K,
            thinking: true,
            transport: transport_nb3.clone(),
        };

        let cancel = AtomicBool::new(false);
        let mut stages = Vec::new();
        let out = provider_nb3
            .run(&req, &cancel, &mut |p| stages.push(p.stage))
            .expect("gemini nb3 run");

        match out {
            CleanupOutput::Raster {
                width,
                height,
                had_native_alpha,
                auto_offset,
                notes,
                ..
            } => {
                assert_eq!((width, height), (w, h));
                assert!(had_native_alpha);
                assert_eq!(auto_offset, (3, -2));
                assert_eq!(notes.as_deref(), Some("Cleaned lineart."));
            }
            CleanupOutput::Vector { .. } => panic!("expected raster output"),
        }

        let calls = transport_nb3.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-nano-banana-3:generateContent"
        );
        assert!(calls[0]
            .headers
            .iter()
            .any(|(k, v)| k == "x-goog-api-key" && v == "test-secret-key"));
        assert_eq!(
            calls[0].body["generationConfig"]["imageConfig"]["background"],
            "TRANSPARENT"
        );
        assert_eq!(
            calls[0].body["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "MEDIUM"
        );

        // Verify nano-banana-2.1 omits `background: "TRANSPARENT"`.
        let transport_nb2 = Arc::new(MockHttpTransport::ok_with_png(&prep.png_bytes));
        let provider_nb2 = GeminiCleanupProvider {
            api_key: "test-secret-key".to_owned(),
            model: "gemini-nano-banana-2.1".to_owned(),
            base_url: "https://generativelanguage.googleapis.com".to_owned(),
            image_size: GeminiImageSize::Size1K,
            thinking: true,
            transport: transport_nb2.clone(),
        };
        provider_nb2
            .run(&req, &cancel, &mut |_| {})
            .expect("gemini nb2.1 run");
        let calls_2 = transport_nb2.calls.lock().unwrap();
        assert!(calls_2[0].body["generationConfig"]["imageConfig"]
            .get("background")
            .is_none());

        // Verify 401 and 429 error mapping.
        let p401 = GeminiCleanupProvider {
            api_key: "bad".to_owned(),
            model: "gemini-nano-banana-3".to_owned(),
            base_url: "https://generativelanguage.googleapis.com".to_owned(),
            image_size: GeminiImageSize::Size2K,
            thinking: false,
            transport: Arc::new(MockHttpTransport::with_status(401, "API key not valid")),
        };
        let err401 = p401.run(&req, &cancel, &mut |_| {}).unwrap_err();
        assert!(err401.contains("401") && err401.contains("API key not valid"));

        let p429 = GeminiCleanupProvider {
            api_key: "ok".to_owned(),
            model: "gemini-nano-banana-3".to_owned(),
            base_url: "https://generativelanguage.googleapis.com".to_owned(),
            image_size: GeminiImageSize::Size2K,
            thinking: false,
            transport: Arc::new(MockHttpTransport::with_status(429, "Quota exceeded")),
        };
        let err429 = p429.run(&req, &cancel, &mut |_| {}).unwrap_err();
        assert!(err429.contains("429") && err429.contains("Quota exceeded"));
    }

    #[test]
    fn parse_codex_stroke_plan_maps_coordinates_sorts_roles_and_rejects_invalid() {
        let json = r#"{
            "notes": "Clean ink trace",
            "strokes": [
                {
                    "role": "detail",
                    "closed": false,
                    "points": [
                        { "x": 0.5, "y": 0.5, "pressure": 0.4 },
                        { "x": 1.5, "y": -0.2, "pressure": 2.0 }
                    ]
                },
                {
                    "role": "contour",
                    "closed": true,
                    "points": [
                        { "x": 0.1, "y": 0.2, "pressure": 0.8 },
                        { "x": 0.9, "y": 0.2, "pressure": 0.8 },
                        { "x": 0.9, "y": 0.8, "pressure": 0.8 }
                    ]
                },
                {
                    "role": "inner",
                    "closed": false,
                    "points": [
                        { "x": 0.25, "y": 0.5, "pressure": 0.01 },
                        { "x": 0.75, "y": 0.5, "pressure": 0.7 }
                    ]
                }
            ]
        }"#;

        let roi = RectU32::new(100, 200, 400, 200);
        let brush = sample_brush();
        let (strokes, notes) =
            parse_codex_stroke_plan_json(json, roi, &brush).expect("parse stroke plan");

        assert_eq!(notes.as_deref(), Some("Clean ink trace"));
        assert_eq!(strokes.len(), 3);

        // Contour should be sorted first and closed (3 -> 4 points).
        assert_eq!(strokes[0].points.len(), 4);
        assert!((strokes[0].points[0].x - 140.0).abs() < 1e-3);
        assert!((strokes[0].points[0].y - 240.0).abs() < 1e-3);
        assert_eq!(strokes[0].points[0], strokes[0].points[3]);

        // Inner should be second, pressure clamped to [0.05, 1.0].
        assert_eq!(strokes[1].points.len(), 2);
        assert!((strokes[1].points[0].pressure - 0.05).abs() < 1e-5);

        // Detail should be third, coordinates clamped to ROI bounds.
        assert_eq!(strokes[2].points.len(), 2);
        assert!((strokes[2].points[1].x - 500.0).abs() < 1e-3);
        assert!((strokes[2].points[1].y - 200.0).abs() < 1e-3);
        assert!((strokes[2].points[1].pressure - 1.0).abs() < 1e-5);

        assert!(parse_codex_stroke_plan_json("not json", roi, &brush).is_err());
        assert!(parse_codex_stroke_plan_json(r#"{"notes":"","strokes":[]}"#, roi, &brush).is_err());

        // Midtone sRGB brush color must be converted to linear working space (0.5 sRGB -> ~0.214 linear).
        let mut mid_brush = sample_brush();
        mid_brush.color_srgb = [0.5, 0.5, 0.5, 1.0];
        mid_brush.color_linear = None;
        let (mid_strokes, _) =
            parse_codex_stroke_plan_json(json, roi, &mid_brush).expect("parse midtone plan");
        assert!(
            (mid_strokes[0].color[0] - srgb_to_linear_f32(0.5)).abs() < 1e-4,
            "expected linear working color, got {:?}",
            mid_strokes[0].color
        );
    }

    #[test]
    fn alignment_refinement_scales_on_4k_roi_and_png_limits_do_not_fallthrough() {
        let (w, h) = (4096u32, 320u32);
        let mut src = vec![0u8; (w as usize) * (h as usize) * 4];
        for y in 80..190 {
            for x in 100..110 {
                src[((y * w + x) * 4 + 3) as usize] = 255;
            }
        }
        for y in 180..220 {
            for x in 105..130 {
                src[((y * w + x) * 4 + 3) as usize] = 255;
            }
        }
        for dx in [2, 5, 7, 8, 16, 19] {
            let shifted = shift_rgba(&src, w, h, dx, 0);
            let recovered = estimate_alignment_offset(&src, &shifted, w, h, 24);
            assert_eq!(
                recovered,
                (-dx, 0),
                "expected exact recovery for dx={dx} on 4096x320 ROI"
            );
        }

        // Crafted PNG signature + IHDR with 20000x20000 must fail immediately without fallback decode.
        let mut fake_huge_png = vec![0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];
        fake_huge_png.extend_from_slice(&13u32.to_be_bytes());
        fake_huge_png.extend_from_slice(b"IHDR");
        fake_huge_png.extend_from_slice(&20_000u32.to_be_bytes());
        fake_huge_png.extend_from_slice(&20_000u32.to_be_bytes());
        fake_huge_png.extend_from_slice(&[8, 6, 0, 0, 0]);
        fake_huge_png.extend_from_slice(&[0, 0, 0, 0]);
        let err = decode_provider_image_rgba8(&fake_huge_png, Some("image/png"))
            .expect_err("oversized PNG header must be rejected");
        assert!(
            err.contains("PNG") || err.contains("invalid") || err.contains("header"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn ai_assist_prefs_defaults_and_no_secret_fields() {
        let prefs = AiAssistPrefs::default();
        assert!(!prefs.enabled);
        assert_eq!(prefs.gemini_model, "gemini-nano-banana-3");
        assert_eq!(prefs.provider, AiCleanupProviderKind::Gemini);
        assert_eq!(prefs.gemini_image_size, GeminiImageSize::Size2K);

        let serialized = serde_json::to_string(&prefs).expect("serialize prefs");
        assert!(!serialized.contains("api_key"));
        assert!(!serialized.contains("AIza"));

        let roundtrip: AiAssistPrefs = serde_json::from_str("{}").expect("deserialize empty");
        assert_eq!(roundtrip, prefs);
    }
}
