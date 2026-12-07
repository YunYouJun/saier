//! Cross-platform video export (`FFmpeg H.264 MP4` -> `macOS avconvert H.264 MP4` -> `Pure-Rust Photo-JPEG MOV`)
//! plus on-demand `ffmpeg` discovery & standalone installation.

use std::io::{Cursor, Write};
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
    #[cfg(target_os = "macos")]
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
    #[cfg(all(unix, not(target_os = "macos")))]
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

/// Searches for a working `ffmpeg` executable in app-managed, bundled, common OS paths, and `PATH`.
#[must_use]
pub fn find_ffmpeg(custom_bin_dir: Option<&Path>) -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = custom_bin_dir {
        candidates.push(dir.join(exe_name));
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

fn verify_ffmpeg_executable(path: &Path) -> bool {
    Command::new(path)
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
    let mut child = Command::new(ffmpeg)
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
    let mut child = Command::new(ffmpeg)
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

        let tmp_dir = std::env::temp_dir().join(format!("saier-ffmpeg-dl-{}", std::process::id()));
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
        let ps = format!(
            "$ErrorActionPreference = 'Stop'; \
             $tmp = Join-Path $env:TEMP ('saier-ffmpeg-' + $PID); \
             New-Item -ItemType Directory -Force -Path $tmp | Out-Null; \
             $zip = Join-Path $tmp 'ffmpeg.zip'; \
             Invoke-WebRequest -Uri 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip' -OutFile $zip; \
             Expand-Archive -Path $zip -DestinationPath $tmp -Force; \
             $exe = Get-ChildItem -Path $tmp -Filter 'ffmpeg.exe' -Recurse | Select-Object -First 1; \
             if (-not $exe) {{ throw 'ffmpeg.exe not found in archive' }}; \
             Copy-Item -Path $exe.FullName -Destination '{}' -Force; \
             Remove-Item -Path $tmp -Recurse -Force",
            dest.display().to_string().replace('\'', "''")
        );
        let st = Command::new("powershell")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
            .status()
            .map_err(|e| format!("powershell ffmpeg install failed: {e}"))?;
        if !st.success() {
            return Err(format!("Windows ffmpeg installer exited with status {st}"));
        }
        if verify_ffmpeg_executable(&dest) {
            return Ok(dest);
        }
        return Err("installed ffmpeg.exe failed verification".to_owned());
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            _ => "amd64",
        };
        let url = format!(
            "https://johnvansickle.com/ffmpeg/releases/ffmpeg-release-{arch}-static.tar.xz"
        );
        let tmp_dir = std::env::temp_dir().join(format!("saier-ffmpeg-dl-{}", std::process::id()));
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

#[cfg(all(unix, not(target_os = "macos")))]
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
