use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

use saier_brush::{BrushDab, BrushPreset, DabGenerator, StrokePoint};

use saier_storage::encode_rgba8_to_jpeg;

use crate::recorder::{downscale_rgba, ExportVideoReport, TimelapseError};
use crate::video_io::{encode_jpeg_frames_to_video_auto, find_ffmpeg, VideoEncoderBackend};

/// Single delta-quantized stroke point (`0.25 px` spatial resolution).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrajectoryPointDelta {
    pub dx_q: i16,
    pub dy_q: i16,
    pub pressure_u8: u8,
    pub dt_ms: u16,
}

/// Compact delta-encoded representation of a single human stroke.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedStroke {
    pub seq: u64,
    pub layer_id: u64,
    pub preset_id: String,
    pub color_srgb: [u8; 4],
    pub radius_q: u16,
    pub opacity_u8: u8,
    pub hardness_u8: u8,
    pub erase: bool,
    pub start_x_q: i32,
    pub start_y_q: i32,
    pub start_pressure_u8: u8,
    pub deltas: Vec<TrajectoryPointDelta>,
}

impl RecordedStroke {
    #[must_use]
    pub fn point_count(&self) -> usize {
        1 + self.deltas.len()
    }

    #[must_use]
    pub fn to_points(&self) -> Vec<StrokePoint> {
        let mut out = Vec::with_capacity(self.point_count());
        let mut x_q = self.start_x_q;
        let mut y_q = self.start_y_q;
        let mut time_ms = 0.0_f64;
        out.push(StrokePoint {
            x: (x_q as f32) * 0.25,
            y: (y_q as f32) * 0.25,
            pressure: f32::from(self.start_pressure_u8) / 255.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms,
        });
        for d in &self.deltas {
            x_q += i32::from(d.dx_q);
            y_q += i32::from(d.dy_q);
            time_ms += f64::from(d.dt_ms);
            out.push(StrokePoint {
                x: (x_q as f32) * 0.25,
                y: (y_q as f32) * 0.25,
                pressure: f32::from(d.pressure_u8) / 255.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms,
            });
        }
        out
    }

    fn build_preset(&self) -> BrushPreset {
        let radius = (f32::from(self.radius_q) / 10.0).max(0.5);
        let mut preset = BrushPreset::from_id(&self.preset_id, radius);
        preset.opacity = (f32::from(self.opacity_u8) / 255.0).clamp(0.05, 1.0);
        preset.hardness = (f32::from(self.hardness_u8) / 255.0).clamp(0.0, 1.0);
        preset
    }

    fn color_f32(&self) -> [f32; 4] {
        [
            f32::from(self.color_srgb[0]) / 255.0,
            f32::from(self.color_srgb[1]) / 255.0,
            f32::from(self.color_srgb[2]) / 255.0,
            f32::from(self.color_srgb[3]) / 255.0,
        ]
    }
}

/// Summary footprint metrics for recorded brush trajectories.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrajectoryStats {
    pub stroke_count: usize,
    pub total_points: usize,
    pub raw_bytes: usize,
    pub compressed_bytes: usize,
}

/// Ultra-compact delta + zstd stroke trajectory recorder & deterministic video/scrubbing replayer.
#[derive(Clone, Debug, Default)]
pub struct TrajectoryRecorder {
    strokes: Vec<RecordedStroke>,
    next_seq: u64,
    cached_raw_bytes: usize,
    cached_compressed_bytes: usize,
}

impl TrajectoryRecorder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Quantizes and appends a completed stroke, refreshing the cached zstd byte footprint.
    #[allow(clippy::too_many_arguments)]
    pub fn record_stroke(
        &mut self,
        layer_id: u64,
        preset_id: &str,
        color_srgb: [f32; 4],
        radius: f32,
        opacity: f32,
        hardness: f32,
        erase: bool,
        points: &[StrokePoint],
    ) {
        let Some(&first) = points.first() else {
            return;
        };
        let mut prev_x_q = (first.x * 4.0).round() as i32;
        let mut prev_y_q = (first.y * 4.0).round() as i32;
        let mut prev_p_u8 = (first.pressure.clamp(0.0, 1.0) * 255.0).round() as u8;
        let mut prev_t = first.time_ms;

        let start_x_q = prev_x_q;
        let start_y_q = prev_y_q;
        let start_pressure_u8 = prev_p_u8;

        let mut deltas = Vec::with_capacity(points.len().saturating_sub(1));
        for (idx, pt) in points.iter().enumerate().skip(1) {
            let x_q = (pt.x * 4.0).round() as i32;
            let y_q = (pt.y * 4.0).round() as i32;
            let p_u8 = (pt.pressure.clamp(0.0, 1.0) * 255.0).round() as u8;
            let dx = x_q - prev_x_q;
            let dy = y_q - prev_y_q;
            let is_last = idx + 1 == points.len();
            if !is_last && dx == 0 && dy == 0 && p_u8.abs_diff(prev_p_u8) <= 1 {
                continue;
            }
            let dt_ms = (pt.time_ms - prev_t)
                .clamp(0.0, f64::from(u16::MAX))
                .round() as u16;
            deltas.push(TrajectoryPointDelta {
                dx_q: dx.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                dy_q: dy.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                pressure_u8: p_u8,
                dt_ms,
            });
            prev_x_q = x_q;
            prev_y_q = y_q;
            prev_p_u8 = p_u8;
            prev_t = pt.time_ms;
        }

        self.next_seq += 1;
        self.strokes.push(RecordedStroke {
            seq: self.next_seq,
            layer_id,
            preset_id: preset_id.to_owned(),
            color_srgb: [
                (color_srgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (color_srgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (color_srgb[2].clamp(0.0, 1.0) * 255.0).round() as u8,
                (color_srgb[3].clamp(0.0, 1.0) * 255.0).round() as u8,
            ],
            radius_q: (radius.clamp(0.5, 500.0) * 10.0).round() as u16,
            opacity_u8: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            hardness_u8: (hardness.clamp(0.0, 1.0) * 255.0).round() as u8,
            erase,
            start_x_q,
            start_y_q,
            start_pressure_u8,
            deltas,
        });
        self.recompute_sizes();
    }

    pub fn replace_strokes(&mut self, strokes: Vec<RecordedStroke>) {
        self.next_seq = strokes.iter().map(|s| s.seq).max().unwrap_or(0);
        self.strokes = strokes;
        self.recompute_sizes();
    }

    #[must_use]
    pub fn strokes(&self) -> &[RecordedStroke] {
        &self.strokes
    }

    #[must_use]
    pub fn stats(&self) -> TrajectoryStats {
        let total_points = self.strokes.iter().map(RecordedStroke::point_count).sum();
        TrajectoryStats {
            stroke_count: self.strokes.len(),
            total_points,
            raw_bytes: self.cached_raw_bytes,
            compressed_bytes: self.cached_compressed_bytes,
        }
    }

    /// Serializes and zstd-compresses all recorded strokes into a tiny binary payload.
    pub fn encode_zstd(&self) -> Result<Vec<u8>, TimelapseError> {
        let json = serde_json::to_vec(&self.strokes)
            .map_err(|e| TimelapseError::Png(format!("serialize trajectory: {e}")))?;
        zstd::encode_all(json.as_slice(), 6).map_err(TimelapseError::Io)
    }

    /// Decodes a zstd-compressed stroke trajectory blob produced by [`Self::encode_zstd`].
    pub fn decode_zstd(bytes: &[u8]) -> Result<Vec<RecordedStroke>, TimelapseError> {
        let raw = zstd::decode_all(bytes).map_err(TimelapseError::Io)?;
        serde_json::from_slice(&raw)
            .map_err(|e| TimelapseError::Png(format!("decode trajectory: {e}")))
    }

    fn recompute_sizes(&mut self) {
        if self.strokes.is_empty() {
            self.cached_raw_bytes = 0;
            self.cached_compressed_bytes = 0;
            return;
        }
        if let Ok(json) = serde_json::to_vec(&self.strokes) {
            self.cached_raw_bytes = json.len();
            if let Ok(z) = zstd::encode_all(json.as_slice(), 6) {
                self.cached_compressed_bytes = z.len();
            }
        }
    }

    /// Deterministically renders a flat RGBA8 frame representing trajectory progress in `0.0..=1.0`.
    #[must_use]
    pub fn render_replay_rgba(
        &self,
        canvas_w: u32,
        canvas_h: u32,
        progress_01: f32,
        paper_rgba: [u8; 4],
    ) -> Vec<u8> {
        let px_count = (canvas_w as usize) * (canvas_h as usize);
        let mut ink = vec![0u8; px_count * 4];
        let total_units: usize = self.strokes.iter().map(RecordedStroke::point_count).sum();
        if total_units > 0 && progress_01 > 0.0 {
            let target_units = ((progress_01.clamp(0.0, 1.0) * (total_units as f32)).ceil()
                as usize)
                .min(total_units);
            let mut cursor = 0usize;
            for stroke in &self.strokes {
                if cursor >= target_units {
                    break;
                }
                let pts = stroke.to_points();
                let take_n = pts.len().min(target_units - cursor);
                cursor += pts.len();

                let preset = stroke.build_preset();
                let color = stroke.color_f32();
                let mut dg = DabGenerator::new();
                dg.begin_stroke();
                for &pt in &pts[..take_n] {
                    for dab in dg.add_point(&preset, color, pt) {
                        stamp_dab_rgba(&mut ink, canvas_w, canvas_h, &dab, stroke.erase);
                    }
                }
                if take_n == pts.len() {
                    for dab in dg.finish_stroke(&preset, color) {
                        stamp_dab_rgba(&mut ink, canvas_w, canvas_h, &dab, stroke.erase);
                    }
                }
            }
        }
        composite_over_paper(&ink, paper_rgba)
    }

    /// Exports progressive stroke-by-stroke replay video using FFmpeg streaming when available,
    /// falling back seamlessly to macOS `avconvert` H.264 MP4 or built-in QuickTime Photo-JPEG `.mov`.
    #[allow(clippy::too_many_arguments)]
    pub fn export_trajectory_mp4(
        &self,
        output_path: &Path,
        canvas_w: u32,
        canvas_h: u32,
        out_max_dim: u32,
        target_seconds: u32,
        fps: u32,
        paper_rgba: [u8; 4],
    ) -> Result<ExportVideoReport, TimelapseError> {
        let total_units: usize = self.strokes.iter().map(RecordedStroke::point_count).sum();
        if total_units == 0 {
            return Err(TimelapseError::Ffmpeg(
                "no trajectory strokes recorded".to_owned(),
            ));
        }
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let out_fps = fps.max(1);
        let max_dim = out_max_dim.max(64);
        let scale = (max_dim as f32) / (canvas_w.max(canvas_h).max(1) as f32);
        let (out_w, out_h) = if scale < 1.0 {
            (
                ((canvas_w as f32) * scale).round().max(2.0) as u32 & !1,
                ((canvas_h as f32) * scale).round().max(2.0) as u32 & !1,
            )
        } else {
            ((canvas_w & !1).max(2), (canvas_h & !1).max(2))
        };

        let target_frames = ((target_seconds.max(1) as usize) * (out_fps as usize))
            .min(total_units.max(out_fps as usize))
            .max(15);

        if let Some(ffmpeg_path) = find_ffmpeg(None) {
            if let Ok(report) = self.export_trajectory_via_ffmpeg(
                &ffmpeg_path,
                output_path,
                canvas_w,
                canvas_h,
                out_w,
                out_h,
                out_fps,
                target_frames,
                total_units,
                paper_rgba,
            ) {
                return Ok(report);
            }
        }

        // Zero-dependency path: render scaled frames incrementally & compress to JPEG (~20MB in RAM max)
        let mut ink = vec![0u8; (canvas_w as usize) * (canvas_h as usize) * 4];
        let mut current_unit = 0usize;
        let mut frame_idx = 0usize;
        let mut next_emit_unit = 1usize;
        let mut jpeg_frames: Vec<Vec<u8>> = Vec::with_capacity(target_frames + 16);

        for stroke in &self.strokes {
            let pts = stroke.to_points();
            let preset = stroke.build_preset();
            let color = stroke.color_f32();
            let mut dg = DabGenerator::new();
            dg.begin_stroke();

            for &pt in &pts {
                for dab in dg.add_point(&preset, color, pt) {
                    stamp_dab_rgba(&mut ink, canvas_w, canvas_h, &dab, stroke.erase);
                }
                current_unit += 1;
                if current_unit >= next_emit_unit || current_unit == total_units {
                    let composited = composite_over_paper(&ink, paper_rgba);
                    let (scaled, _, _) =
                        downscale_rgba(&composited, canvas_w, canvas_h, out_w.max(out_h));
                    let exact = fit_even_rgba(&scaled, out_w, out_h);
                    let jpg = encode_rgba8_to_jpeg(&exact, out_w, out_h, 88)
                        .map_err(|e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")))?;
                    jpeg_frames.push(jpg);
                    frame_idx += 1;
                    next_emit_unit = ((frame_idx + 1) * total_units) / target_frames.max(1);
                    if next_emit_unit <= current_unit && current_unit < total_units {
                        next_emit_unit = current_unit + 1;
                    }
                }
            }
            for dab in dg.finish_stroke(&preset, color) {
                stamp_dab_rgba(&mut ink, canvas_w, canvas_h, &dab, stroke.erase);
            }
        }

        let final_jpg = {
            let composited = composite_over_paper(&ink, paper_rgba);
            let (scaled, _, _) = downscale_rgba(&composited, canvas_w, canvas_h, out_w.max(out_h));
            let exact = fit_even_rgba(&scaled, out_w, out_h);
            encode_rgba8_to_jpeg(&exact, out_w, out_h, 90)
                .map_err(|e| TimelapseError::Ffmpeg(format!("jpeg encode: {e}")))?
        };
        let hold_frames = (out_fps / 2).max(4) as usize;
        for _ in 0..hold_frames {
            jpeg_frames.push(final_jpg.clone());
        }

        let outcome =
            encode_jpeg_frames_to_video_auto(&jpeg_frames, out_w, out_h, out_fps, output_path)
                .map_err(TimelapseError::Ffmpeg)?;
        Ok(ExportVideoReport {
            output_path: outcome.output_path,
            backend: outcome.backend,
            frame_count: outcome.frame_count,
            duration_secs: outcome.duration_secs,
            file_bytes: outcome.file_bytes,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn export_trajectory_via_ffmpeg(
        &self,
        ffmpeg_path: &Path,
        output_path: &Path,
        canvas_w: u32,
        canvas_h: u32,
        out_w: u32,
        out_h: u32,
        out_fps: u32,
        target_frames: usize,
        total_units: usize,
        paper_rgba: [u8; 4],
    ) -> Result<ExportVideoReport, TimelapseError> {
        let mut child = Command::new(ffmpeg_path)
            .args([
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                &format!("{out_w}x{out_h}"),
                "-r",
                &out_fps.to_string(),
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
            .map_err(|e| TimelapseError::Ffmpeg(format!("failed to launch ffmpeg: {e}")))?;

        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| TimelapseError::Ffmpeg("missing ffmpeg stdin".to_owned()))?;

        let mut ink = vec![0u8; (canvas_w as usize) * (canvas_h as usize) * 4];
        let mut current_unit = 0usize;
        let mut frame_idx = 0usize;
        let mut next_emit_unit = 1usize;

        for stroke in &self.strokes {
            let pts = stroke.to_points();
            let preset = stroke.build_preset();
            let color = stroke.color_f32();
            let mut dg = DabGenerator::new();
            dg.begin_stroke();

            for &pt in &pts {
                for dab in dg.add_point(&preset, color, pt) {
                    stamp_dab_rgba(&mut ink, canvas_w, canvas_h, &dab, stroke.erase);
                }
                current_unit += 1;
                if current_unit >= next_emit_unit || current_unit == total_units {
                    let composited = composite_over_paper(&ink, paper_rgba);
                    let (scaled, _, _) =
                        downscale_rgba(&composited, canvas_w, canvas_h, out_w.max(out_h));
                    let exact = fit_even_rgba(&scaled, out_w, out_h);
                    stdin.write_all(&exact)?;
                    frame_idx += 1;
                    next_emit_unit = ((frame_idx + 1) * total_units) / target_frames.max(1);
                    if next_emit_unit <= current_unit && current_unit < total_units {
                        next_emit_unit = current_unit + 1;
                    }
                }
            }
            for dab in dg.finish_stroke(&preset, color) {
                stamp_dab_rgba(&mut ink, canvas_w, canvas_h, &dab, stroke.erase);
            }
        }

        let final_frame = {
            let composited = composite_over_paper(&ink, paper_rgba);
            let (scaled, _, _) = downscale_rgba(&composited, canvas_w, canvas_h, out_w.max(out_h));
            fit_even_rgba(&scaled, out_w, out_h)
        };
        let hold_frames = (out_fps / 2).max(4) as usize;
        for _ in 0..hold_frames {
            stdin.write_all(&final_frame)?;
            frame_idx += 1;
        }

        drop(stdin);
        let output = child.wait_with_output()?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(TimelapseError::Ffmpeg(format!(
                "ffmpeg failed ({}): {err}",
                output.status
            )));
        }

        let file_bytes = std::fs::metadata(output_path).map_or(0, |m| m.len());
        Ok(ExportVideoReport {
            output_path: output_path.to_path_buf(),
            backend: VideoEncoderBackend::Ffmpeg,
            frame_count: frame_idx,
            duration_secs: (frame_idx as f32) / (out_fps as f32),
            file_bytes,
        })
    }
}

fn fit_even_rgba(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    let expected = (w as usize) * (h as usize) * 4;
    if src.len() == expected {
        return src.to_vec();
    }
    let mut out = vec![255u8; expected];
    let n = src.len().min(expected);
    out[..n].copy_from_slice(&src[..n]);
    out
}

fn composite_over_paper(ink: &[u8], paper_rgba: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::with_capacity(ink.len());
    let pr = f32::from(paper_rgba[0]);
    let pg = f32::from(paper_rgba[1]);
    let pb = f32::from(paper_rgba[2]);
    for px in ink.as_chunks::<4>().0 {
        let a = f32::from(px[3]) / 255.0;
        let inv = 1.0 - a;
        out.push((f32::from(px[0]) * a + pr * inv).round() as u8);
        out.push((f32::from(px[1]) * a + pg * inv).round() as u8);
        out.push((f32::from(px[2]) * a + pb * inv).round() as u8);
        out.push(255);
    }
    out
}

fn stamp_dab_rgba(buf: &mut [u8], width: u32, height: u32, dab: &BrushDab, erase: bool) {
    let pad = dab.radius.ceil() as i32 + 1;
    let x0 = (dab.x.floor() as i32 - pad).max(0);
    let x1 = (dab.x.ceil() as i32 + pad).min(width as i32 - 1);
    let y0 = (dab.y.floor() as i32 - pad).max(0);
    let y1 = (dab.y.ceil() as i32 + pad).min(height as i32 - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }

    let r = dab.radius.max(0.5);
    let inner_r = r * dab.hardness.clamp(0.0, 0.99);
    let sr = (dab.color[0].clamp(0.0, 1.0) * 255.0).round();
    let sg = (dab.color[1].clamp(0.0, 1.0) * 255.0).round();
    let sb = (dab.color[2].clamp(0.0, 1.0) * 255.0).round();

    for py in y0..=y1 {
        let dy = (py as f32 + 0.5) - dab.y;
        for px in x0..=x1 {
            let dx = (px as f32 + 0.5) - dab.x;
            let dist = dx.hypot(dy);
            if dist >= r + 0.5 {
                continue;
            }
            let falloff = if dist <= inner_r {
                1.0
            } else {
                let t = ((dist - inner_r) / (r + 0.5 - inner_r).max(0.5)).clamp(0.0, 1.0);
                1.0 - t * t * (3.0 - 2.0 * t)
            };
            let tex_mul = saier_brush::sample_brush_texture(
                dab.texture_kind,
                px,
                py,
                dab.texture_scale,
                dab.texture_strength,
                None,
            );
            let sa = (dab.opacity * falloff * tex_mul).clamp(0.0, 1.0);
            if sa <= 0.0 {
                continue;
            }
            let idx = ((py as u32 * width + px as u32) as usize) * 4;
            if erase {
                let keep = 1.0 - sa;
                buf[idx + 3] = (f32::from(buf[idx + 3]) * keep).round() as u8;
            } else {
                let da = f32::from(buf[idx + 3]) / 255.0;
                let out_a = sa + da * (1.0 - sa);
                if out_a > 1e-4 {
                    buf[idx] = ((sr * sa + f32::from(buf[idx]) * da * (1.0 - sa)) / out_a)
                        .clamp(0.0, 255.0) as u8;
                    buf[idx + 1] = ((sg * sa + f32::from(buf[idx + 1]) * da * (1.0 - sa)) / out_a)
                        .clamp(0.0, 255.0) as u8;
                    buf[idx + 2] = ((sb * sa + f32::from(buf[idx + 2]) * da * (1.0 - sa)) / out_a)
                        .clamp(0.0, 255.0) as u8;
                    buf[idx + 3] = (out_a * 255.0).round() as u8;
                }
            }
        }
    }
}
