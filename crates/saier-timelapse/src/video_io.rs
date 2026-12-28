//! Cross-platform video export (`FFmpeg H.264 MP4` -> `macOS avconvert H.264 MP4` -> `Pure-Rust Photo-JPEG MOV`)
//! plus on-demand `ffmpeg` discovery & standalone installation.

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use saier_storage::encode_rgba8_to_jpeg;

/// Active video encoding backend used for timelapse and trajectory exports.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoEncoderBackend {
    /// System or app-managed `ffmpeg` binary (`libx264` + `yuv420p` + `+faststart` MP4).
    Ffmpeg,
    /// Built-in macOS `/usr/bin/avconvert` hardware VideoToolbox H.264 MP4 transcoder.
    MacOsAvConvert,
    /// Built-in Windows MediaFoundation (`IMFSinkWriter`) hardware/system H.264 MP4 encoder.
    WindowsMediaFoundation,
    /// Zero-dependency pure-Rust QuickTime Photo-JPEG `.mov` muxer.
    #[default]
    BuiltinMov,
}

impl VideoEncoderBackend {
    /// Short localized display badge describing this video encoder backend.
    #[must_use]
    pub fn label(self, zh: bool) -> &'static str {
        match self {
            Self::Ffmpeg => "FFmpeg H.264 MP4",
            Self::MacOsAvConvert => {
                if zh {
                    "macOS 原生硬件 MP4 (avconvert)"
                } else {
                    "macOS Native H.264 MP4 (avconvert)"
                }
            }
            Self::WindowsMediaFoundation => {
                if zh {
                    "Windows 原生硬件 MP4 (MediaFoundation)"
                } else {
                    "Windows Native H.264 MP4 (MediaFoundation)"
                }
            }
            Self::BuiltinMov => {
                if zh {
                    "内置零依赖 MOV (无需 FFmpeg)"
                } else {
                    "Built-in Zero-Dep MOV"
                }
            }
        }
    }
}

/// Normalizes video frame dimensions to positive even numbers required by H.264 / NV12 encoders.
#[must_use]
pub const fn normalize_even_video_dims(width: u32, height: u32) -> (u32, u32) {
    let w = if width < 2 { 2 } else { width & !1 };
    let h = if height < 2 { 2 } else { height & !1 };
    (w, h)
}

/// Computes an appropriate target H.264 average bitrate (bps) scaled by resolution and frame rate.
#[must_use]
pub fn compute_mf_h264_bitrate(width: u32, height: u32, fps: u32) -> u32 {
    let bps = f64::from(width.max(2)) * f64::from(height.max(2)) * f64::from(fps.max(1)) * 0.13;
    bps.round().clamp(1_500_000.0, 35_000_000.0) as u32
}

/// Converts packed top-down `RGBA8` pixels (even dimensions) to limited-range BT.709 `NV12`.
pub fn rgba8_to_nv12_bt709(rgba: &[u8], width: u32, height: u32, nv12_out: &mut Vec<u8>) {
    let w = (width & !1).max(2) as usize;
    let h = (height & !1).max(2) as usize;
    let y_len = w * h;
    let total_len = y_len + y_len / 2;
    nv12_out.clear();
    nv12_out.resize(total_len, 0);
    if rgba.len() < y_len * 4 {
        nv12_out[..y_len].fill(16);
        nv12_out[y_len..].fill(128);
        return;
    }

    let (y_plane, uv_plane) = nv12_out.split_at_mut(y_len);
    for row in 0..h {
        let src_row = row * w * 4;
        let dst_row = row * w;
        for col in 0..w {
            let p = src_row + col * 4;
            let r = i32::from(rgba[p]);
            let g = i32::from(rgba[p + 1]);
            let b = i32::from(rgba[p + 2]);
            let y = 16 + ((47 * r + 157 * g + 16 * b + 128) >> 8);
            y_plane[dst_row + col] = y.clamp(16, 235) as u8;
        }
    }

    let stride = w * 4;
    for row_pair in 0..(h / 2) {
        let r0 = (row_pair * 2) * stride;
        let r1 = r0 + stride;
        let uv_row = row_pair * w;
        for col_pair in 0..(w / 2) {
            let c0 = col_pair * 8;
            let c1 = c0 + 4;
            let r_avg = (i32::from(rgba[r0 + c0])
                + i32::from(rgba[r0 + c1])
                + i32::from(rgba[r1 + c0])
                + i32::from(rgba[r1 + c1])
                + 2)
                >> 2;
            let g_avg = (i32::from(rgba[r0 + c0 + 1])
                + i32::from(rgba[r0 + c1 + 1])
                + i32::from(rgba[r1 + c0 + 1])
                + i32::from(rgba[r1 + c1 + 1])
                + 2)
                >> 2;
            let b_avg = (i32::from(rgba[r0 + c0 + 2])
                + i32::from(rgba[r0 + c1 + 2])
                + i32::from(rgba[r1 + c0 + 2])
                + i32::from(rgba[r1 + c1 + 2])
                + 2)
                >> 2;
            let cb = 128 + ((-26 * r_avg - 86 * g_avg + 112 * b_avg + 128) >> 8);
            let cr = 128 + ((112 * r_avg - 102 * g_avg - 10 * b_avg + 128) >> 8);
            let dst = uv_row + col_pair * 2;
            uv_plane[dst] = cb.clamp(16, 240) as u8;
            uv_plane[dst + 1] = cr.clamp(16, 240) as u8;
        }
    }
}

/// Scans top-level ISO BMFF atoms and returns `true` when `moov` appears before `mdat` (`+faststart`).
#[must_use]
pub fn mp4_moov_precedes_mdat(bytes: &[u8]) -> bool {
    let mut offset = 0usize;
    let mut moov_offset: Option<usize> = None;
    let mut mdat_offset: Option<usize> = None;
    while let Some((_, box_len, tag)) = parse_bmff_box_bounds(bytes, offset) {
        if &tag == b"moov" && moov_offset.is_none() {
            moov_offset = Some(offset);
        } else if &tag == b"mdat" && mdat_offset.is_none() {
            mdat_offset = Some(offset);
        }
        offset += box_len;
    }
    matches!((moov_offset, mdat_offset), (Some(mv), Some(md)) if mv < md)
}

fn parse_bmff_box_bounds(bytes: &[u8], offset: usize) -> Option<(usize, usize, [u8; 4])> {
    if offset + 8 > bytes.len() {
        return None;
    }
    let size32 = u32::from_be_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ]);
    let tag: [u8; 4] = [
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ];
    let (hdr_len, total_len) = if size32 == 1 {
        if offset + 16 > bytes.len() {
            return None;
        }
        let size64 = u64::from_be_bytes([
            bytes[offset + 8],
            bytes[offset + 9],
            bytes[offset + 10],
            bytes[offset + 11],
            bytes[offset + 12],
            bytes[offset + 13],
            bytes[offset + 14],
            bytes[offset + 15],
        ]);
        let len = usize::try_from(size64).ok()?;
        if len < 16 {
            return None;
        }
        (16usize, len)
    } else if size32 == 0 {
        (8usize, bytes.len() - offset)
    } else {
        let len = size32 as usize;
        if len < 8 {
            return None;
        }
        (8usize, len)
    };
    if offset.checked_add(total_len)? > bytes.len() {
        return None;
    }
    Some((hdr_len, total_len, tag))
}

fn patch_moov_chunk_offsets(
    slice: &mut [u8],
    delta: u64,
    patched_tables: &mut usize,
) -> Option<()> {
    let mut offset = 0usize;
    while offset < slice.len() {
        let (hdr_len, box_len, tag) = parse_bmff_box_bounds(slice, offset)?;
        let payload = &mut slice[offset + hdr_len..offset + box_len];
        match &tag {
            b"moov" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"edts" | b"dinf" | b"udta" => {
                patch_moov_chunk_offsets(payload, delta, patched_tables)?;
            }
            b"stco" => {
                if payload.len() < 8 {
                    return None;
                }
                let count =
                    u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
                let expected = count.checked_mul(4)?.checked_add(8)?;
                if payload.len() != expected {
                    return None;
                }
                for entry in payload[8..].as_chunks_mut::<4>().0 {
                    let old = u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]]);
                    let updated = u64::from(old).checked_add(delta)?;
                    let updated32 = u32::try_from(updated).ok()?;
                    entry.copy_from_slice(&updated32.to_be_bytes());
                }
                *patched_tables += 1;
            }
            b"co64" => {
                if payload.len() < 8 {
                    return None;
                }
                let count =
                    u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]) as usize;
                let expected = count.checked_mul(8)?.checked_add(8)?;
                if payload.len() != expected {
                    return None;
                }
                for entry in payload[8..].as_chunks_mut::<8>().0 {
                    let old = u64::from_be_bytes([
                        entry[0], entry[1], entry[2], entry[3], entry[4], entry[5], entry[6],
                        entry[7],
                    ]);
                    let updated = old.checked_add(delta)?;
                    entry.copy_from_slice(&updated.to_be_bytes());
                }
                *patched_tables += 1;
            }
            _ => {}
        }
        offset += box_len;
    }
    Some(())
}

/// Relocates a trailing `moov` atom before the first `mdat` atom and shifts all `stco` / `co64`
/// chunk offsets so the resulting MP4 is `+faststart` ready for browsers and messaging apps.
#[must_use]
pub fn relocate_mp4_moov_before_mdat(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut boxes: Vec<(usize, usize, [u8; 4])> = Vec::new();
    let mut offset = 0usize;
    while offset < bytes.len() {
        let (_, len, tag) = parse_bmff_box_bounds(bytes, offset)?;
        boxes.push((offset, len, tag));
        offset += len;
    }

    let first_mdat_idx = boxes.iter().position(|b| &b.2 == b"mdat")?;
    let mut moov_indices = boxes
        .iter()
        .enumerate()
        .filter_map(|(i, b)| (&b.2 == b"moov").then_some(i));
    let moov_idx = moov_indices.next()?;
    if moov_indices.next().is_some() || moov_idx < first_mdat_idx {
        return None;
    }
    if boxes[moov_idx + 1..].iter().any(|b| &b.2 == b"mdat") {
        return None;
    }

    let (moov_start, moov_len, _) = boxes[moov_idx];
    let mut moov_bytes = bytes[moov_start..moov_start + moov_len].to_vec();
    if moov_bytes.get(0..4) == Some(&[0, 0, 0, 0]) {
        let explicit_len = u32::try_from(moov_len).ok()?;
        moov_bytes[0..4].copy_from_slice(&explicit_len.to_be_bytes());
    }
    let mut patched_tables = 0usize;
    patch_moov_chunk_offsets(&mut moov_bytes, moov_len as u64, &mut patched_tables)?;
    if patched_tables == 0 {
        return None;
    }

    let mut out = Vec::with_capacity(bytes.len());
    for (idx, &(start, len, _)) in boxes.iter().enumerate() {
        if idx == first_mdat_idx {
            out.extend_from_slice(&moov_bytes);
        }
        if idx != moov_idx {
            out.extend_from_slice(&bytes[start..start + len]);
        }
    }
    if out.len() == bytes.len() {
        Some(out)
    } else {
        None
    }
}

fn read_bmff_file_box_header(
    file: &mut File,
    offset: u64,
    file_len: u64,
) -> Result<(u64, u64, [u8; 4]), String> {
    if offset.checked_add(8).is_none_or(|end| end > file_len) {
        return Err("truncated ISO BMFF box header".to_owned());
    }
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| format!("seek MP4 box header failed: {e}"))?;
    let mut hdr = [0u8; 8];
    file.read_exact(&mut hdr)
        .map_err(|e| format!("read MP4 box header failed: {e}"))?;
    let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
    let tag = [hdr[4], hdr[5], hdr[6], hdr[7]];
    let (hdr_len, total_len) = if size32 == 1 {
        if offset.checked_add(16).is_none_or(|end| end > file_len) {
            return Err("truncated ISO BMFF extended box size".to_owned());
        }
        let mut ext = [0u8; 8];
        file.read_exact(&mut ext)
            .map_err(|e| format!("read MP4 largesize failed: {e}"))?;
        let size64 = u64::from_be_bytes(ext);
        if size64 < 16 {
            return Err("invalid ISO BMFF extended box size < 16".to_owned());
        }
        (16u64, size64)
    } else if size32 == 0 {
        (8u64, file_len - offset)
    } else {
        let len = u64::from(size32);
        if len < 8 {
            return Err("invalid ISO BMFF box size < 8".to_owned());
        }
        (8u64, len)
    };
    if offset
        .checked_add(total_len)
        .is_none_or(|end| end > file_len)
    {
        return Err("ISO BMFF box extends past EOF".to_owned());
    }
    Ok((hdr_len, total_len, tag))
}

fn copy_file_range(
    src: &mut File,
    dst: &mut File,
    start: u64,
    len: u64,
    buf: &mut [u8],
) -> Result<(), String> {
    src.seek(SeekFrom::Start(start))
        .map_err(|e| format!("seek MP4 copy range failed: {e}"))?;
    let mut remaining = len;
    while remaining > 0 {
        let chunk = remaining.min(buf.len() as u64) as usize;
        src.read_exact(&mut buf[..chunk])
            .map_err(|e| format!("read MP4 copy chunk failed: {e}"))?;
        dst.write_all(&buf[..chunk])
            .map_err(|e| format!("write MP4 copy chunk failed: {e}"))?;
        remaining -= chunk as u64;
    }
    Ok(())
}

/// Streams an on-disk MP4 file to `dst_path` with a trailing `moov` atom moved ahead of `mdat`
/// (`+faststart`) and updated `stco`/`co64` offsets, reading only headers and the `moov` box into RAM.
///
/// Returns `Ok(false)` when `moov` already precedes `mdat` (no rewrite performed), and `Ok(true)`
/// after writing the relocated `+faststart` MP4 to `dst_path`.
pub fn relocate_mp4_moov_before_mdat_file(
    src_path: &Path,
    dst_path: &Path,
) -> Result<bool, String> {
    const MAX_MOOV_BYTES: u64 = 64 * 1024 * 1024;
    const COPY_BUF_BYTES: usize = 256 * 1024;

    let mut src =
        File::open(src_path).map_err(|e| format!("open MP4 for faststart failed: {e}"))?;
    let file_len = src
        .metadata()
        .map_err(|e| format!("stat MP4 for faststart failed: {e}"))?
        .len();
    if file_len < 16 {
        return Err("MP4 file is too small for ISO BMFF relocation".to_owned());
    }

    let mut boxes: Vec<(u64, u64, [u8; 4])> = Vec::new();
    let mut offset = 0u64;
    while offset < file_len {
        let (_, len, tag) = read_bmff_file_box_header(&mut src, offset, file_len)?;
        boxes.push((offset, len, tag));
        offset += len;
    }

    let first_mdat_idx = boxes
        .iter()
        .position(|b| &b.2 == b"mdat")
        .ok_or_else(|| "MP4 contains no mdat box".to_owned())?;
    let mut moov_indices = boxes
        .iter()
        .enumerate()
        .filter_map(|(i, b)| (&b.2 == b"moov").then_some(i));
    let moov_idx = moov_indices
        .next()
        .ok_or_else(|| "MP4 contains no moov box".to_owned())?;
    if moov_indices.next().is_some() {
        return Err("MP4 contains multiple moov boxes".to_owned());
    }
    if moov_idx < first_mdat_idx {
        return Ok(false);
    }
    if boxes[moov_idx + 1..].iter().any(|b| &b.2 == b"mdat") {
        return Err("MP4 has mdat atoms after moov".to_owned());
    }

    let (moov_start, moov_len, _) = boxes[moov_idx];
    if moov_len > MAX_MOOV_BYTES {
        return Err(format!(
            "moov box size ({moov_len} bytes) exceeds 64 MiB streaming limit"
        ));
    }
    let moov_len_usize =
        usize::try_from(moov_len).map_err(|_| "moov box size overflows usize".to_owned())?;
    let mut moov_bytes = vec![0u8; moov_len_usize];
    src.seek(SeekFrom::Start(moov_start))
        .map_err(|e| format!("seek MP4 moov failed: {e}"))?;
    src.read_exact(&mut moov_bytes)
        .map_err(|e| format!("read MP4 moov failed: {e}"))?;
    if moov_bytes.get(0..4) == Some(&[0, 0, 0, 0]) {
        let explicit_len = u32::try_from(moov_len)
            .map_err(|_| "unbounded trailing moov exceeds 4 GiB".to_owned())?;
        moov_bytes[0..4].copy_from_slice(&explicit_len.to_be_bytes());
    }
    let mut patched_tables = 0usize;
    patch_moov_chunk_offsets(&mut moov_bytes, moov_len, &mut patched_tables)
        .ok_or_else(|| "patch stco/co64 offsets failed".to_owned())?;
    if patched_tables == 0 {
        return Err("MP4 moov contains no stco/co64 tables".to_owned());
    }

    let mut dst =
        File::create(dst_path).map_err(|e| format!("create faststart output MP4 failed: {e}"))?;
    let write_res: Result<(), String> = (|| {
        let mut copy_buf = vec![0u8; COPY_BUF_BYTES];
        for (idx, &(start, len, _)) in boxes.iter().enumerate() {
            if idx == first_mdat_idx {
                dst.write_all(&moov_bytes)
                    .map_err(|e| format!("write faststart moov failed: {e}"))?;
            }
            if idx != moov_idx {
                copy_file_range(&mut src, &mut dst, start, len, &mut copy_buf)?;
            }
        }
        dst.flush()
            .map_err(|e| format!("flush faststart MP4 failed: {e}"))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        drop(dst);
        let _ = std::fs::remove_file(dst_path);
        return Err(err);
    }
    Ok(true)
}

/// Summary of a completed video export.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoExportOutcome {
    pub output_path: PathBuf,
    pub backend: VideoEncoderBackend,
    pub frame_count: usize,
    pub duration_secs: f32,
    pub file_bytes: u64,
    pub fps: u32,
}

/// Returns the app-managed binary directory where on-demand `ffmpeg` is installed.
#[must_use]
pub fn default_app_bin_dir() -> PathBuf {
    #[cfg(target_vendor = "apple")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Saier Studio")
                .join("bin");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("Saier Studio").join("bin");
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join("Saier Studio")
                .join("bin");
        }
    }
    #[cfg(all(unix, not(target_vendor = "apple")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("saier-studio").join("bin");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("saier-studio")
                .join("bin");
        }
    }
    std::env::temp_dir().join("saier-studio-bin")
}

static MANAGED_FFMPEG_BIN_DIR: std::sync::OnceLock<std::sync::Mutex<Option<PathBuf>>> =
    std::sync::OnceLock::new();

/// Registers (or clears) the app-managed component bin directory consulted first by [`find_ffmpeg`].
pub fn set_managed_ffmpeg_bin_dir(dir: Option<PathBuf>) {
    let cell = MANAGED_FFMPEG_BIN_DIR.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(mut guard) = cell.lock() {
        *guard = dir;
    }
}

/// Returns the currently registered app-managed FFmpeg component bin directory, if any.
#[must_use]
pub fn managed_ffmpeg_bin_dir() -> Option<PathBuf> {
    let cell = MANAGED_FFMPEG_BIN_DIR.get_or_init(|| std::sync::Mutex::new(None));
    cell.lock().ok().and_then(|g| g.clone())
}

/// Searches for a working `ffmpeg` executable in app-managed, bundled, common OS paths, and `PATH`.
#[must_use]
pub fn find_ffmpeg(custom_bin_dir: Option<&Path>) -> Option<PathBuf> {
    #[cfg(target_os = "ios")]
    {
        let _ = custom_bin_dir;
        None
    }
    #[cfg(not(target_os = "ios"))]
    {
        let exe_name = if cfg!(windows) {
            "ffmpeg.exe"
        } else {
            "ffmpeg"
        };
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(dir) = custom_bin_dir {
            candidates.push(dir.join(exe_name));
        }
        if let Some(managed) = managed_ffmpeg_bin_dir() {
            candidates.push(managed.join(exe_name));
        }
        candidates.push(default_app_bin_dir().join(exe_name));

        if let Ok(cur_exe) = std::env::current_exe() {
            if let Some(parent) = cur_exe.parent() {
                candidates.push(parent.join(exe_name));
                if let Some(contents) = parent.parent() {
                    candidates.push(contents.join("Resources").join(exe_name));
                }
            }
        }

        #[cfg(unix)]
        {
            candidates.push(PathBuf::from("/opt/homebrew/bin/ffmpeg"));
            candidates.push(PathBuf::from("/usr/local/bin/ffmpeg"));
            candidates.push(PathBuf::from("/usr/bin/ffmpeg"));
        }

        #[cfg(windows)]
        {
            candidates.push(PathBuf::from(r"C:\ffmpeg\bin\ffmpeg.exe"));
            if let Ok(local) = std::env::var("LOCALAPPDATA") {
                candidates.push(
                    PathBuf::from(local)
                        .join("Microsoft")
                        .join("WinGet")
                        .join("Links")
                        .join("ffmpeg.exe"),
                );
            }
        }

        for cand in candidates {
            if cand.is_file() && verify_ffmpeg_executable(&cand) {
                return Some(cand);
            }
        }

        if verify_ffmpeg_executable(Path::new(exe_name)) {
            return Some(PathBuf::from(exe_name));
        }

        None
    }
}

pub(crate) fn configure_silent_command(cmd: &mut Command) -> &mut Command {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn verify_ffmpeg_executable(path: &Path) -> bool {
    let mut cmd = Command::new(path);
    configure_silent_command(&mut cmd)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Detects the best available video export backend on the current system.
#[must_use]
pub fn detect_video_backend() -> (VideoEncoderBackend, Option<PathBuf>) {
    if let Some(ffmpeg) = find_ffmpeg(None) {
        return (VideoEncoderBackend::Ffmpeg, Some(ffmpeg));
    }
    #[cfg(target_os = "macos")]
    {
        let avconvert = PathBuf::from("/usr/bin/avconvert");
        if avconvert.is_file() {
            return (VideoEncoderBackend::MacOsAvConvert, Some(avconvert));
        }
    }
    #[cfg(target_os = "windows")]
    {
        if crate::windows_mf::is_available() {
            return (VideoEncoderBackend::WindowsMediaFoundation, None);
        }
    }
    (VideoEncoderBackend::BuiltinMov, None)
}

/// Encodes PNG-compressed timelapse frames into an MP4 or MOV video using the best available backend.
pub fn encode_png_frames_to_video(
    png_frames: &[&[u8]],
    output_path: &Path,
    in_fps: f32,
    out_fps: u32,
) -> Result<VideoExportOutcome, String> {
    if png_frames.is_empty() {
        return Err("no frames recorded".to_owned());
    }
    let safe_out_fps = out_fps.max(1);
    let safe_in_fps = if in_fps.is_finite() && in_fps > 0.1 {
        in_fps
    } else {
        safe_out_fps as f32
    };

    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create output dir failed: {e}"))?;
        }
    }

    // Tier 1: FFmpeg (system or on-demand installed) -> H.264 MP4
    if let Some(ffmpeg) = find_ffmpeg(None) {
        match encode_png_frames_with_ffmpeg(
            &ffmpeg,
            png_frames,
            output_path,
            safe_in_fps,
            safe_out_fps,
        ) {
            Ok(outcome) => return Ok(outcome),
            Err(err) => {
                // Fall back cleanly if FFmpeg fails unexpectedly on an unusual host build.
                let _ = err;
            }
        }
    }

    // Tier 2 (Windows): Built-in MediaFoundation hardware/system H.264 MP4
    #[cfg(target_os = "windows")]
    {
        if crate::windows_mf::is_available() {
            if let Some(res) =
                try_encode_png_frames_windows_mf(png_frames, output_path, safe_in_fps, safe_out_fps)
            {
                return res;
            }
        }
    }

    // Decode PNG frames once for QuickTime Photo-JPEG muxing / macOS avconvert.
    let mut decoded_width = 0u32;
    let mut decoded_height = 0u32;
    let mut jpeg_frames = Vec::with_capacity(png_frames.len());
    for (idx, png_bytes) in png_frames.iter().enumerate() {
        let (rgba, w, h) = decode_png_rgba8(png_bytes)
            .map_err(|e| format!("decode png frame {idx} failed: {e}"))?;
        if idx == 0 {
            decoded_width = w;
            decoded_height = h;
        }
        let exact_rgba = if w == decoded_width && h == decoded_height {
            rgba
        } else {
            resize_rgba_bilinear(&rgba, w, h, decoded_width, decoded_height)
        };
        let jpg = encode_rgba8_to_jpeg(&exact_rgba, decoded_width, decoded_height, 90)
            .map_err(|e| format!("jpeg encode frame {idx} failed: {e}"))?;
        jpeg_frames.push(jpg);
    }

    let mov_fps = safe_in_fps.round().clamp(1.0, 60.0) as u32;
    let mov_bytes =
        encode_jpeg_frames_to_mov(&jpeg_frames, decoded_width, decoded_height, mov_fps)?;

    // Tier 2: macOS built-in `/usr/bin/avconvert` hardware VideoToolbox H.264 MP4
    #[cfg(target_os = "macos")]
    {
        if Path::new("/usr/bin/avconvert").is_file() {
            let tmp_mov = std::env::temp_dir().join(format!(
                "saier-avconvert-{}-{}.mov",
                std::process::id(),
                png_frames.len()
            ));
            if std::fs::write(&tmp_mov, &mov_bytes).is_ok() {
                let res = transcode_mov_to_mp4_macos(&tmp_mov, output_path);
                let _ = std::fs::remove_file(&tmp_mov);
                if let Ok(file_bytes) = res {
                    return Ok(VideoExportOutcome {
                        output_path: output_path.to_path_buf(),
                        backend: VideoEncoderBackend::MacOsAvConvert,
                        frame_count: png_frames.len(),
                        duration_secs: (png_frames.len() as f32) / safe_in_fps.max(1.0),
                        file_bytes,
                        fps: mov_fps,
                    });
                }
            }
        }
    }

    // Tier 3: Pure-Rust QuickTime Photo-JPEG .mov (zero external tools required)
    let mov_out_path = ensure_mov_extension(output_path);
    std::fs::write(&mov_out_path, &mov_bytes)
        .map_err(|e| format!("write mov video failed: {e}"))?;
    let file_bytes = mov_bytes.len() as u64;
    Ok(VideoExportOutcome {
        output_path: mov_out_path,
        backend: VideoEncoderBackend::BuiltinMov,
        frame_count: png_frames.len(),
        duration_secs: (png_frames.len() as f32) / (mov_fps.max(1) as f32),
        file_bytes,
        fps: mov_fps,
    })
}

/// Encodes already-rendered RGBA8 frames into MP4 or MOV video using the best available backend.
pub fn encode_rgba_frames_to_video(
    rgba_frames: &[&[u8]],
    width: u32,
    height: u32,
    fps: u32,
    output_path: &Path,
) -> Result<VideoExportOutcome, String> {
    if rgba_frames.is_empty() || width == 0 || height == 0 {
        return Err("no RGBA frames to encode".to_owned());
    }
    let out_fps = fps.max(1);
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create output dir failed: {e}"))?;
        }
    }

    // Tier 1: FFmpeg rawvideo stdin pipe
    if let Some(ffmpeg) = find_ffmpeg(None) {
        if let Ok(outcome) = encode_rgba_frames_with_ffmpeg(
            &ffmpeg,
            rgba_frames,
            width,
            height,
            out_fps,
            output_path,
        ) {
            return Ok(outcome);
        }
    }

    // Tier 2 (Windows): Built-in MediaFoundation H.264 MP4
    #[cfg(target_os = "windows")]
    {
        if let Ok(outcome) = crate::windows_mf::encode_rgba_frames_to_mp4(
            rgba_frames,
            width,
            height,
            out_fps.clamp(1, 60),
            output_path,
        ) {
            return Ok(outcome);
        }
    }

    let mut jpeg_frames = Vec::with_capacity(rgba_frames.len());
    for (idx, frame) in rgba_frames.iter().enumerate() {
        let jpg = encode_rgba8_to_jpeg(frame, width, height, 90)
            .map_err(|e| format!("jpeg encode frame {idx} failed: {e}"))?;
        jpeg_frames.push(jpg);
    }
    let mov_bytes = encode_jpeg_frames_to_mov(&jpeg_frames, width, height, out_fps)?;

    // Tier 2: macOS avconvert H.264 MP4
    #[cfg(target_os = "macos")]
    {
        if Path::new("/usr/bin/avconvert").is_file() {
            let tmp_mov = std::env::temp_dir().join(format!(
                "saier-traj-avconvert-{}-{}.mov",
                std::process::id(),
                rgba_frames.len()
            ));
            if std::fs::write(&tmp_mov, &mov_bytes).is_ok() {
                let res = transcode_mov_to_mp4_macos(&tmp_mov, output_path);
                let _ = std::fs::remove_file(&tmp_mov);
                if let Ok(file_bytes) = res {
                    return Ok(VideoExportOutcome {
                        output_path: output_path.to_path_buf(),
                        backend: VideoEncoderBackend::MacOsAvConvert,
                        frame_count: rgba_frames.len(),
                        duration_secs: (rgba_frames.len() as f32) / (out_fps as f32),
                        file_bytes,
                        fps: out_fps,
                    });
                }
            }
        }
    }

    // Tier 3: Pure-Rust QuickTime Photo-JPEG .mov
    let mov_out_path = ensure_mov_extension(output_path);
    std::fs::write(&mov_out_path, &mov_bytes)
        .map_err(|e| format!("write mov video failed: {e}"))?;
    let file_bytes = mov_bytes.len() as u64;
    Ok(VideoExportOutcome {
        output_path: mov_out_path,
        backend: VideoEncoderBackend::BuiltinMov,
        frame_count: rgba_frames.len(),
        duration_secs: (rgba_frames.len() as f32) / (out_fps as f32),
        file_bytes,
        fps: out_fps,
    })
}

/// Encodes already-compressed Baseline JPEG frames to H.264 `.mp4` (via macOS `avconvert` or FFmpeg)
/// or directly as a zero-dependency QuickTime Photo-JPEG `.mov`.
pub fn encode_jpeg_frames_to_video_auto(
    jpeg_frames: &[Vec<u8>],
    width: u32,
    height: u32,
    fps: u32,
    output_path: &Path,
) -> Result<VideoExportOutcome, String> {
    if jpeg_frames.is_empty() || width == 0 || height == 0 {
        return Err("no JPEG frames to encode".to_owned());
    }
    let out_fps = fps.max(1);
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create output dir failed: {e}"))?;
        }
    }

    let mov_bytes = encode_jpeg_frames_to_mov(jpeg_frames, width, height, out_fps)?;

    #[cfg(target_os = "macos")]
    {
        if Path::new("/usr/bin/avconvert").is_file() {
            let tmp_mov = std::env::temp_dir().join(format!(
                "saier-jpeg-avconvert-{}-{}.mov",
                std::process::id(),
                jpeg_frames.len()
            ));
            if std::fs::write(&tmp_mov, &mov_bytes).is_ok() {
                let res = transcode_mov_to_mp4_macos(&tmp_mov, output_path);
                let _ = std::fs::remove_file(&tmp_mov);
                if let Ok(file_bytes) = res {
                    return Ok(VideoExportOutcome {
                        output_path: output_path.to_path_buf(),
                        backend: VideoEncoderBackend::MacOsAvConvert,
                        frame_count: jpeg_frames.len(),
                        duration_secs: (jpeg_frames.len() as f32) / (out_fps as f32),
                        file_bytes,
                        fps: out_fps,
                    });
                }
            }
        }
    }

    let mov_out_path = ensure_mov_extension(output_path);
    std::fs::write(&mov_out_path, &mov_bytes)
        .map_err(|e| format!("write mov video failed: {e}"))?;
    let file_bytes = mov_bytes.len() as u64;
    Ok(VideoExportOutcome {
        output_path: mov_out_path,
        backend: VideoEncoderBackend::BuiltinMov,
        frame_count: jpeg_frames.len(),
        duration_secs: (jpeg_frames.len() as f32) / (out_fps as f32),
        file_bytes,
        fps: out_fps,
    })
}

fn encode_png_frames_with_ffmpeg(
    ffmpeg: &Path,
    png_frames: &[&[u8]],
    output_path: &Path,
    in_fps: f32,
    out_fps: u32,
) -> Result<VideoExportOutcome, String> {
    let in_fps_str = format!("{in_fps:.2}");
    let out_fps_str = out_fps.to_string();
    let mut cmd = Command::new(ffmpeg);
    let mut child = configure_silent_command(&mut cmd)
        .args([
            "-y",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-framerate",
            &in_fps_str,
            "-i",
            "-",
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-r",
            &out_fps_str,
            "-c:v",
            "libx264",
            "-crf",
            "23",
            "-preset",
            "medium",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            &output_path.to_string_lossy(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("launch ffmpeg failed: {e}"))?;

    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "missing ffmpeg stdin".to_owned())?;
        for frame in png_frames {
            stdin
                .write_all(frame)
                .map_err(|e| format!("write frame to ffmpeg stdin failed: {e}"))?;
        }
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait ffmpeg failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ffmpeg failed ({}): {stderr}", output.status));
    }
    let file_bytes = std::fs::metadata(output_path).map_or(0, |m| m.len());
    Ok(VideoExportOutcome {
        output_path: output_path.to_path_buf(),
        backend: VideoEncoderBackend::Ffmpeg,
        frame_count: png_frames.len(),
        duration_secs: (png_frames.len() as f32) / in_fps.max(1.0),
        file_bytes,
        fps: out_fps,
    })
}

fn encode_rgba_frames_with_ffmpeg(
    ffmpeg: &Path,
    rgba_frames: &[&[u8]],
    width: u32,
    height: u32,
    fps: u32,
    output_path: &Path,
) -> Result<VideoExportOutcome, String> {
    let fps_str = fps.to_string();
    let mut cmd = Command::new(ffmpeg);
    let mut child = configure_silent_command(&mut cmd)
        .args([
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &format!("{width}x{height}"),
            "-r",
            &fps_str,
            "-i",
            "-",
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2",
            "-c:v",
            "libx264",
            "-crf",
            "22",
            "-preset",
            "medium",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
            &output_path.to_string_lossy(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("launch ffmpeg failed: {e}"))?;

    let expected_len = (width as usize) * (height as usize) * 4;
    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "missing ffmpeg stdin".to_owned())?;
        for frame in rgba_frames {
            if frame.len() == expected_len {
                stdin
                    .write_all(frame)
                    .map_err(|e| format!("write RGBA frame to ffmpeg failed: {e}"))?;
            } else {
                let mut padded = vec![255u8; expected_len];
                let n = frame.len().min(expected_len);
                padded[..n].copy_from_slice(&frame[..n]);
                stdin
                    .write_all(&padded)
                    .map_err(|e| format!("write padded RGBA frame to ffmpeg failed: {e}"))?;
            }
        }
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait ffmpeg failed: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("ffmpeg failed ({}): {stderr}", output.status));
    }
    let file_bytes = std::fs::metadata(output_path).map_or(0, |m| m.len());
    Ok(VideoExportOutcome {
        output_path: output_path.to_path_buf(),
        backend: VideoEncoderBackend::Ffmpeg,
        frame_count: rgba_frames.len(),
        duration_secs: (rgba_frames.len() as f32) / (fps.max(1) as f32),
        file_bytes,
        fps,
    })
}

/// Converts a Photo-JPEG `.mov` into a hardware H.264 `.mp4` on macOS using built-in `/usr/bin/avconvert`.
pub fn transcode_mov_to_mp4_macos(mov_path: &Path, mp4_path: &Path) -> Result<u64, String> {
    let out = Command::new("/usr/bin/avconvert")
        .args([
            "--source",
            &mov_path.to_string_lossy(),
            "--preset",
            "PresetHighestQuality",
            "--output",
            &mp4_path.to_string_lossy(),
            "--replace",
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("launch avconvert failed: {e}"))?;

    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        return Err(format!(
            "avconvert failed ({}): {stderr} {stdout}",
            out.status
        ));
    }
    let meta = std::fs::metadata(mp4_path).map_err(|e| format!("avconvert output missing: {e}"))?;
    if meta.len() == 0 {
        return Err("avconvert produced empty file".to_owned());
    }
    Ok(meta.len())
}

fn ensure_mov_extension(path: &Path) -> PathBuf {
    let is_mov = path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mov"));
    if is_mov {
        path.to_path_buf()
    } else {
        path.with_extension("mov")
    }
}

#[cfg(target_os = "windows")]
/// Encodes packed PNG frames directly to a `+faststart` H.264 `.mp4` via Windows MediaFoundation.
pub fn encode_png_frames_to_mp4_windows_mf(
    png_frames: &[&[u8]],
    output_path: &Path,
    in_fps: f32,
    out_fps: u32,
) -> Result<VideoExportOutcome, String> {
    if png_frames.is_empty() {
        return Err("no frames supplied for Windows MediaFoundation PNG export".to_owned());
    }
    let (first_rgba, w0, h0) =
        decode_png_rgba8(png_frames[0]).map_err(|e| format!("decode png frame 0 failed: {e}"))?;
    let mf_fps = out_fps.clamp(1, 60);
    let in_fps_f = if in_fps.is_finite() && in_fps > 0.0 {
        f64::from(in_fps)
    } else {
        1.0
    };
    let mut writer = crate::windows_mf::WindowsMfMp4Writer::create(output_path, w0, h0, mf_fps)?;

    let mut emitted_frames = 0usize;
    for (idx, png_bytes) in png_frames.iter().enumerate() {
        let target_end = ((((idx + 1) as f64) * f64::from(mf_fps)) / in_fps_f).round() as usize;
        let mut repeat_count = target_end.saturating_sub(emitted_frames);
        if repeat_count == 0 && idx + 1 == png_frames.len() && emitted_frames == 0 {
            repeat_count = 1;
        }
        if repeat_count == 0 {
            continue;
        }
        let decoded_next;
        let (rgba_slice, w, h): (&[u8], u32, u32) = if idx == 0 {
            (&first_rgba, w0, h0)
        } else {
            decoded_next = decode_png_rgba8(png_bytes)
                .map_err(|e| format!("decode png frame {idx} failed: {e}"))?;
            (&decoded_next.0, decoded_next.1, decoded_next.2)
        };
        writer.push_rgba_frame_repeated(rgba_slice, w, h, repeat_count)?;
        emitted_frames += repeat_count;
    }

    writer.finish()
}

#[cfg(target_os = "windows")]
fn try_encode_png_frames_windows_mf(
    png_frames: &[&[u8]],
    output_path: &Path,
    in_fps: f32,
    out_fps: u32,
) -> Option<Result<VideoExportOutcome, String>> {
    match encode_png_frames_to_mp4_windows_mf(png_frames, output_path, in_fps, out_fps) {
        Ok(outcome) => Some(Ok(outcome)),
        Err(e) if e.starts_with("decode png frame ") => Some(Err(e)),
        Err(_) => None,
    }
}

/// Decodes a PNG buffer into packed RGBA8 bytes plus `(width, height)`.
pub fn decode_png_rgba8(png_bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("read png info: {e}"))?;
    let out_len = reader
        .output_buffer_size()
        .ok_or_else(|| "png output buffer size overflow".to_owned())?;
    let mut buf = vec![0u8; out_len];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("decode png frame: {e}"))?;
    let raw = &buf[..info.buffer_size()];
    let pixel_count = (info.width as usize) * (info.height as usize);
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for rgb in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for ga in raw.as_chunks::<2>().0 {
                out.extend_from_slice(&[ga[0], ga[0], ga[0], ga[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => {
            return Err("indexed PNG color type unsupported after EXPAND".to_owned());
        }
    };
    Ok((rgba, info.width, info.height))
}

/// Resizes RGBA8 buffer using aspect-preserving fit centered on a warm-paper background or exact bilinear resample.
#[must_use]
pub fn resize_rgba_bilinear(src: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return vec![255u8; (dst_w as usize) * (dst_h as usize) * 4];
    }
    if src_w == dst_w && src_h == dst_h && src.len() == (dst_w as usize) * (dst_h as usize) * 4 {
        return src.to_vec();
    }
    let mut out = vec![0u8; (dst_w as usize) * (dst_h as usize) * 4];
    let sx_ratio = (src_w as f32) / (dst_w as f32);
    let sy_ratio = (src_h as f32) / (dst_h as f32);
    for dy in 0..dst_h {
        let sy_f = ((dy as f32 + 0.5) * sy_ratio - 0.5).clamp(0.0, (src_h - 1) as f32);
        let y0 = sy_f.floor() as u32;
        let y1 = (y0 + 1).min(src_h - 1);
        let fy = sy_f - (y0 as f32);

        for dx in 0..dst_w {
            let sx_f = ((dx as f32 + 0.5) * sx_ratio - 0.5).clamp(0.0, (src_w - 1) as f32);
            let x0 = sx_f.floor() as u32;
            let x1 = (x0 + 1).min(src_w - 1);
            let fx = sx_f - (x0 as f32);

            let i00 = ((y0 * src_w + x0) as usize) * 4;
            let i10 = ((y0 * src_w + x1) as usize) * 4;
            let i01 = ((y1 * src_w + x0) as usize) * 4;
            let i11 = ((y1 * src_w + x1) as usize) * 4;

            let dst_idx = ((dy * dst_w + dx) as usize) * 4;
            for c in 0..4 {
                let p00 = f32::from(src[i00 + c]);
                let p10 = f32::from(src[i10 + c]);
                let p01 = f32::from(src[i01 + c]);
                let p11 = f32::from(src[i11 + c]);
                let top = p00 + (p10 - p00) * fx;
                let bot = p01 + (p11 - p01) * fx;
                out[dst_idx + c] = (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Pure-Rust QuickTime Photo-JPEG `.mov` container muxer (no external libraries required).
///
/// Produces a standard `ftyp qt  ` + `mdat` + `moov` QuickTime movie whose video track uses
/// `'jpeg'` (`Photo-JPEG`) sample entries readable by QuickTime Player, macOS `avconvert`,
/// VLC, Windows Media Player, and FFmpeg.
pub fn encode_jpeg_frames_to_mov(
    jpeg_frames: &[Vec<u8>],
    width: u32,
    height: u32,
    fps: u32,
) -> Result<Vec<u8>, String> {
    if jpeg_frames.is_empty() {
        return Err("no JPEG frames provided".to_owned());
    }
    if width == 0 || height == 0 || width > u32::from(u16::MAX) || height > u32::from(u16::MAX) {
        return Err(format!("invalid video dimensions {width}x{height}"));
    }
    let safe_fps = fps.clamp(1, 120);
    let timescale = safe_fps * 100;
    let sample_delta = 100u32;
    let duration = (jpeg_frames.len() as u64) * u64::from(sample_delta);

    let ftyp = make_atom(b"ftyp", |buf| {
        buf.extend_from_slice(b"qt  ");
        buf.extend_from_slice(&0x0000_0200u32.to_be_bytes());
        buf.extend_from_slice(b"qt  ");
    });

    let mdat_payload_len: u64 = jpeg_frames.iter().map(|f| f.len() as u64).sum();
    let mdat_use_64 = mdat_payload_len + 8 > u64::from(u32::MAX);
    let mdat_header_len = if mdat_use_64 { 16u64 } else { 8u64 };

    let mut offsets: Vec<u64> = Vec::with_capacity(jpeg_frames.len());
    let mut cursor = (ftyp.len() as u64) + mdat_header_len;
    for frame in jpeg_frames {
        offsets.push(cursor);
        cursor += frame.len() as u64;
    }

    let mvhd = make_full_atom(b"mvhd", 0, 0, |buf| {
        buf.extend_from_slice(&0u32.to_be_bytes()); // creation time
        buf.extend_from_slice(&0u32.to_be_bytes()); // modification time
        buf.extend_from_slice(&timescale.to_be_bytes());
        buf.extend_from_slice(&(duration.min(u64::from(u32::MAX)) as u32).to_be_bytes());
        buf.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // preferred rate 1.0
        buf.extend_from_slice(&0x0100u16.to_be_bytes()); // preferred volume 1.0
        buf.extend_from_slice(&[0u8; 10]); // reserved
        push_unity_matrix(buf);
        buf.extend_from_slice(&[0u8; 24]); // preview / poster / selection / current time
        buf.extend_from_slice(&2u32.to_be_bytes()); // next track ID
    });

    let tkhd = make_full_atom(b"tkhd", 0, 0x00_0003, |buf| {
        buf.extend_from_slice(&0u32.to_be_bytes()); // creation time
        buf.extend_from_slice(&0u32.to_be_bytes()); // modification time
        buf.extend_from_slice(&1u32.to_be_bytes()); // track ID
        buf.extend_from_slice(&0u32.to_be_bytes()); // reserved
        buf.extend_from_slice(&(duration.min(u64::from(u32::MAX)) as u32).to_be_bytes());
        buf.extend_from_slice(&[0u8; 8]); // reserved
        buf.extend_from_slice(&0i16.to_be_bytes()); // layer
        buf.extend_from_slice(&0i16.to_be_bytes()); // alternate group
        buf.extend_from_slice(&0i16.to_be_bytes()); // volume (video = 0)
        buf.extend_from_slice(&0u16.to_be_bytes()); // reserved
        push_unity_matrix(buf);
        buf.extend_from_slice(&(width << 16).to_be_bytes());
        buf.extend_from_slice(&(height << 16).to_be_bytes());
    });

    let mdhd = make_full_atom(b"mdhd", 0, 0, |buf| {
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&timescale.to_be_bytes());
        buf.extend_from_slice(&(duration.min(u64::from(u32::MAX)) as u32).to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes()); // language
        buf.extend_from_slice(&0i16.to_be_bytes()); // quality
    });

    let hdlr_mdia = make_full_atom(b"hdlr", 0, 0, |buf| {
        buf.extend_from_slice(b"mhlr");
        buf.extend_from_slice(b"vide");
        buf.extend_from_slice(b"appl");
        buf.extend_from_slice(&0u32.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes());
        let name = b"VideoHandler";
        buf.push(name.len() as u8);
        buf.extend_from_slice(name);
    });

    let vmhd = make_full_atom(b"vmhd", 0, 1, |buf| {
        buf.extend_from_slice(&0u16.to_be_bytes()); // graphicsmode
        buf.extend_from_slice(&[0u8; 6]); // opcolor
    });

    let alis = make_full_atom(b"alis", 0, 1, |_| {});
    let dref = make_full_atom(b"dref", 0, 0, |buf| {
        buf.extend_from_slice(&1u32.to_be_bytes()); // entry count
        buf.extend_from_slice(&alis);
    });
    let dinf = make_atom(b"dinf", |buf| {
        buf.extend_from_slice(&dref);
    });

    let jpeg_sample_entry = make_atom(b"jpeg", |buf| {
        buf.extend_from_slice(&[0u8; 6]); // reserved
        buf.extend_from_slice(&1u16.to_be_bytes()); // data reference index
        buf.extend_from_slice(&0u16.to_be_bytes()); // version
        buf.extend_from_slice(&0u16.to_be_bytes()); // revision level
        buf.extend_from_slice(b"appl"); // vendor
        buf.extend_from_slice(&0u32.to_be_bytes()); // temporal quality
        buf.extend_from_slice(&0x0000_0200u32.to_be_bytes()); // spatial quality
        buf.extend_from_slice(&(width as u16).to_be_bytes());
        buf.extend_from_slice(&(height as u16).to_be_bytes());
        buf.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // 72 dpi horiz
        buf.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // 72 dpi vert
        buf.extend_from_slice(&0u32.to_be_bytes()); // data size (0)
        buf.extend_from_slice(&1u16.to_be_bytes()); // frame count
        let mut comp_name = [0u8; 32];
        let label = b"Photo - JPEG";
        comp_name[0] = label.len() as u8;
        comp_name[1..=label.len()].copy_from_slice(label);
        buf.extend_from_slice(&comp_name);
        buf.extend_from_slice(&24u16.to_be_bytes()); // depth
        buf.extend_from_slice(&(-1i16).to_be_bytes()); // color table ID (-1 = none)
    });

    let stsd = make_full_atom(b"stsd", 0, 0, |buf| {
        buf.extend_from_slice(&1u32.to_be_bytes());
        buf.extend_from_slice(&jpeg_sample_entry);
    });

    let stts = make_full_atom(b"stts", 0, 0, |buf| {
        buf.extend_from_slice(&1u32.to_be_bytes());
        buf.extend_from_slice(&(jpeg_frames.len() as u32).to_be_bytes());
        buf.extend_from_slice(&sample_delta.to_be_bytes());
    });

    let stsc = make_full_atom(b"stsc", 0, 0, |buf| {
        buf.extend_from_slice(&1u32.to_be_bytes());
        buf.extend_from_slice(&1u32.to_be_bytes()); // first chunk
        buf.extend_from_slice(&1u32.to_be_bytes()); // samples per chunk
        buf.extend_from_slice(&1u32.to_be_bytes()); // sample desc index
    });

    let stsz = make_full_atom(b"stsz", 0, 0, |buf| {
        buf.extend_from_slice(&0u32.to_be_bytes()); // uniform size = 0 (variable)
        buf.extend_from_slice(&(jpeg_frames.len() as u32).to_be_bytes());
        for frame in jpeg_frames {
            buf.extend_from_slice(&(frame.len() as u32).to_be_bytes());
        }
    });

    let needs_co64 = offsets.last().copied().unwrap_or(0) > u64::from(u32::MAX);
    let chunk_offset_atom = if needs_co64 {
        make_full_atom(b"co64", 0, 0, |buf| {
            buf.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
            for off in &offsets {
                buf.extend_from_slice(&off.to_be_bytes());
            }
        })
    } else {
        make_full_atom(b"stco", 0, 0, |buf| {
            buf.extend_from_slice(&(offsets.len() as u32).to_be_bytes());
            for off in &offsets {
                buf.extend_from_slice(&(*off as u32).to_be_bytes());
            }
        })
    };

    let stbl = make_atom(b"stbl", |buf| {
        buf.extend_from_slice(&stsd);
        buf.extend_from_slice(&stts);
        buf.extend_from_slice(&stsc);
        buf.extend_from_slice(&stsz);
        buf.extend_from_slice(&chunk_offset_atom);
    });

    let minf = make_atom(b"minf", |buf| {
        buf.extend_from_slice(&vmhd);
        buf.extend_from_slice(&dinf);
        buf.extend_from_slice(&stbl);
    });

    let mdia = make_atom(b"mdia", |buf| {
        buf.extend_from_slice(&mdhd);
        buf.extend_from_slice(&hdlr_mdia);
        buf.extend_from_slice(&minf);
    });

    let trak = make_atom(b"trak", |buf| {
        buf.extend_from_slice(&tkhd);
        buf.extend_from_slice(&mdia);
    });

    let moov = make_atom(b"moov", |buf| {
        buf.extend_from_slice(&mvhd);
        buf.extend_from_slice(&trak);
    });

    let total_size =
        ftyp.len() + (mdat_header_len as usize) + (mdat_payload_len as usize) + moov.len();
    let mut out = Vec::with_capacity(total_size);
    out.extend_from_slice(&ftyp);
    if mdat_use_64 {
        out.extend_from_slice(&1u32.to_be_bytes());
        out.extend_from_slice(b"mdat");
        out.extend_from_slice(&(mdat_payload_len + 16).to_be_bytes());
    } else {
        out.extend_from_slice(&((mdat_payload_len as u32) + 8).to_be_bytes());
        out.extend_from_slice(b"mdat");
    }
    for frame in jpeg_frames {
        out.extend_from_slice(frame);
    }
    out.extend_from_slice(&moov);
    Ok(out)
}

fn push_unity_matrix(buf: &mut Vec<u8>) {
    let vals: [u32; 9] = [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000];
    for v in vals {
        buf.extend_from_slice(&v.to_be_bytes());
    }
}

fn make_atom(tag: &[u8; 4], fill: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut body = Vec::new();
    fill(&mut body);
    let size = (body.len() + 8) as u32;
    let mut out = Vec::with_capacity(body.len() + 8);
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(&body);
    out
}

fn make_full_atom(
    tag: &[u8; 4],
    version: u8,
    flags: u32,
    fill: impl FnOnce(&mut Vec<u8>),
) -> Vec<u8> {
    make_atom(tag, |buf| {
        let vf = (u32::from(version) << 24) | (flags & 0x00FF_FFFF);
        buf.extend_from_slice(&vf.to_be_bytes());
        fill(buf);
    })
}

/// Installs standalone `ffmpeg` on demand into `target_dir.unwrap_or(&default_app_bin_dir())`.
pub fn install_ffmpeg_on_demand(target_dir: Option<&Path>) -> Result<PathBuf, String> {
    #[cfg(target_os = "ios")]
    {
        let _ = target_dir;
        Err("On-demand FFmpeg install is unsupported on iOS; use AVFoundation export.".to_owned())
    }
    #[cfg(not(target_os = "ios"))]
    {
        if let Some(existing) = find_ffmpeg(target_dir) {
            return Ok(existing);
        }

        let bin_dir = target_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(default_app_bin_dir);
        std::fs::create_dir_all(&bin_dir)
            .map_err(|e| format!("create ffmpeg bin dir {} failed: {e}", bin_dir.display()))?;

        #[cfg(target_os = "macos")]
        {
            for brew in ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"] {
                if Path::new(brew).is_file() {
                    if let Ok(st) = Command::new(brew).args(["install", "ffmpeg"]).status() {
                        if st.success() {
                            if let Some(found) = find_ffmpeg(Some(&bin_dir)) {
                                return Ok(found);
                            }
                        }
                    }
                }
            }

            let tmp_dir =
                std::env::temp_dir().join(format!("saier-ffmpeg-dl-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp_dir);
            std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("mkdir temp failed: {e}"))?;
            let zip_path = tmp_dir.join("ffmpeg.zip");

            let dl = Command::new("/usr/bin/curl")
                .args([
                    "-fL",
                    "--retry",
                    "2",
                    "https://evermeet.cx/ffmpeg/getrelease/zip",
                    "-o",
                ])
                .arg(&zip_path)
                .status()
                .map_err(|e| format!("curl ffmpeg download failed: {e}"))?;
            if !dl.success() {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(format!("ffmpeg download exited with status {dl}"));
            }

            let uz = Command::new("/usr/bin/unzip")
                .arg("-o")
                .arg(&zip_path)
                .arg("-d")
                .arg(&tmp_dir)
                .status()
                .map_err(|e| format!("unzip ffmpeg failed: {e}"))?;
            if !uz.success() {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(format!("unzip ffmpeg exited with status {uz}"));
            }

            let extracted = tmp_dir.join("ffmpeg");
            if !extracted.is_file() {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err("downloaded archive did not contain ffmpeg binary".to_owned());
            }
            let dest = bin_dir.join("ffmpeg");
            std::fs::copy(&extracted, &dest).map_err(|e| format!("copy ffmpeg failed: {e}"))?;
            let _ = std::fs::remove_dir_all(&tmp_dir);

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
            }

            if verify_ffmpeg_executable(&dest) {
                return Ok(dest);
            }
            Err("installed ffmpeg failed -version verification".to_owned())
        }

        #[cfg(target_os = "windows")]
        {
            let dest = bin_dir.join("ffmpeg.exe");
            let ps = "$ErrorActionPreference = 'Stop'; \
             $ProgressPreference = 'SilentlyContinue'; \
             try { [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false) } catch {}; \
             $tmp = Join-Path $env:TEMP ('saier-ffmpeg-' + $PID); \
             New-Item -ItemType Directory -Force -Path $tmp | Out-Null; \
             try { \
                 $zip = Join-Path $tmp 'ffmpeg.zip'; \
                 Invoke-WebRequest -UseBasicParsing -TimeoutSec 120 -Uri 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip' -OutFile $zip; \
                 Expand-Archive -LiteralPath $zip -DestinationPath $tmp -Force; \
                 $exe = Get-ChildItem -LiteralPath $tmp -Filter 'ffmpeg.exe' -Recurse | Select-Object -First 1; \
                 if (-not $exe) { throw 'ffmpeg.exe not found in archive' }; \
                 Copy-Item -LiteralPath $exe.FullName -Destination $env:SAIER_FFMPEG_DEST -Force; \
             } finally { \
                 if (Test-Path -LiteralPath $tmp) { Remove-Item -LiteralPath $tmp -Recurse -Force } \
             }";
            let mut cmd = Command::new("powershell");
            let out = configure_silent_command(&mut cmd)
                .env("SAIER_FFMPEG_DEST", &dest)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    ps,
                ])
                .stdin(Stdio::null())
                .output()
                .map_err(|e| format!("powershell ffmpeg install failed: {e}"))?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_owned();
                return Err(if stderr.is_empty() {
                    format!("Windows ffmpeg installer exited with status {}", out.status)
                } else {
                    format!(
                        "Windows ffmpeg installer exited with status {}: {stderr}",
                        out.status
                    )
                });
            }
            if verify_ffmpeg_executable(&dest) {
                return Ok(dest);
            }
            Err("installed ffmpeg.exe failed verification".to_owned())
        }

        #[cfg(all(unix, not(target_vendor = "apple")))]
        {
            let arch = match std::env::consts::ARCH {
                "aarch64" => "arm64",
                _ => "amd64",
            };
            let url = format!(
                "https://johnvansickle.com/ffmpeg/releases/ffmpeg-release-{arch}-static.tar.xz"
            );
            let tmp_dir =
                std::env::temp_dir().join(format!("saier-ffmpeg-dl-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&tmp_dir);
            std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("mkdir temp failed: {e}"))?;
            let archive = tmp_dir.join("ffmpeg.tar.xz");
            let dl = Command::new("curl")
                .args(["-fL", "--retry", "2", &url, "-o"])
                .arg(&archive)
                .status()
                .map_err(|e| format!("curl ffmpeg failed: {e}"))?;
            if !dl.success() {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(format!(
                "FFmpeg download failed ({dl}). Install via distro package manager (apt/dnf/pacman)."
            ));
            }
            let ex = Command::new("tar")
                .arg("-xf")
                .arg(&archive)
                .arg("-C")
                .arg(&tmp_dir)
                .status()
                .map_err(|e| format!("extract ffmpeg failed: {e}"))?;
            if !ex.success() {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(format!("tar extraction exited with status {ex}"));
            }
            let found = find_file_named(&tmp_dir, "ffmpeg")
                .ok_or_else(|| "ffmpeg binary missing in downloaded tar archive".to_owned())?;
            let dest = bin_dir.join("ffmpeg");
            std::fs::copy(&found, &dest).map_err(|e| format!("copy ffmpeg failed: {e}"))?;
            let _ = std::fs::remove_dir_all(&tmp_dir);
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
            if verify_ffmpeg_executable(&dest) {
                return Ok(dest);
            }
            Err("installed ffmpeg failed -version verification".to_owned())
        }
    }
}

#[cfg(all(unix, not(target_vendor = "apple")))]
fn find_file_named(dir: &Path, name: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = find_file_named(&p, name) {
                return Some(found);
            }
        } else if p.file_name().and_then(|s| s.to_str()) == Some(name) {
            return Some(p);
        }
    }
    None
}
