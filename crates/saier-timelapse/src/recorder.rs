use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::video_io::{
    decode_png_rgba8, encode_png_frames_to_video, resize_rgba_bilinear, VideoEncoderBackend,
};

use saier_command::{AuthorKind, CommitId, CommitObserver};
use saier_scene::{
    composite_roi_with_grid, DocumentSnapshot, RectU32, TileBuffer, TileId, TilePool,
};

/// Configuration for Procreate-style commit-driven timelapse recording.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelapseConfig {
    /// Maximum output dimension (width or height) for recorded frames.
    pub target_max_dim: u32,
    /// Only commits on this branch enter the recording (defaults to `"main"`).
    pub record_branch: String,
    /// Bounded worker queue capacity for backpressure protection.
    pub queue_capacity: usize,
}

impl Default for TimelapseConfig {
    fn default() -> Self {
        Self {
            target_max_dim: 512,
            record_branch: "main".to_owned(),
            queue_capacity: 64,
        }
    }
}

/// Single clean canvas frame rendered in the background at a commit boundary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelapseFrame {
    pub seq: u64,
    pub commit_id: CommitId,
    pub author_label: String,
    pub width: u32,
    pub height: u32,
    pub png_bytes: Vec<u8>,
}

/// Live recording statistics.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimelapseStats {
    pub recorded_frames: usize,
    pub dropped_frames: usize,
    pub compressed_bytes: usize,
}

/// Metadata summary returned by video exporters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ExportVideoReport {
    pub output_path: PathBuf,
    pub backend: VideoEncoderBackend,
    pub frame_count: usize,
    pub duration_secs: f32,
    pub file_bytes: u64,
}

/// Errors produced by [`TimelapseRecorder`].
#[derive(Debug, Error)]
pub enum TimelapseError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("png encoding error: {0}")]
    Png(String),

    #[error("ffmpeg invocation failed: {0}")]
    Ffmpeg(String),

    #[error("invalid trajectory document: {0}")]
    InvalidTrajectory(String),
}

#[derive(Default)]
struct FrameLog {
    completed: u64,
    frames: Vec<(u64, Arc<TimelapseFrame>)>,
}

#[derive(Default)]
struct RecordingEpoch {
    log: Mutex<FrameLog>,
    ready: Condvar,
}

/// Immutable cutoff in one recording. Replacing the recording starts a fresh epoch.
#[derive(Default, Clone)]
pub struct TimelapseCapture {
    epoch: Arc<RecordingEpoch>,
    enqueued_seq: u64,
}

impl TimelapseCapture {
    /// Wait only for captures accepted before this cutoff, including deduplicated frames.
    pub fn collect(&self) -> Vec<TimelapseFrame> {
        let log = self
            .epoch
            .ready
            .wait_while(self.epoch.log.lock().unwrap(), |log| {
                log.completed < self.enqueued_seq
            })
            .unwrap();
        let end = log
            .frames
            .partition_point(|(seq, _)| *seq <= self.enqueued_seq);
        let frames = log.frames[..end].to_vec();
        drop(log);
        frames
            .into_iter()
            .map(|(_, frame)| (*frame).clone())
            .collect()
    }
}

// Advance even on empty canvases, duplicate pixels and encoding failures.
struct CaptureCompletion(TimelapseCapture);
impl Drop for CaptureCompletion {
    fn drop(&mut self) {
        let epoch = &self.0.epoch;
        epoch.log.lock().unwrap().completed = self.0.enqueued_seq;
        epoch.ready.notify_all();
    }
}

enum WorkerMsg {
    Capture {
        capture: TimelapseCapture,
        commit_id: CommitId,
        author_label: String,
        snapshot: Box<DocumentSnapshot>,
        tiles: HashMap<TileId, Arc<TileBuffer>>,
    },
    ResetState {
        next_seq: u64,
        ack: mpsc::Sender<()>,
    },
    Shutdown,
}

/// Non-blocking commit-driven background timelapse recorder.
///
/// Implements [`CommitObserver`]: when a commit lands on `record_branch` (typically `"main"`),
/// it clones only O(1) `Arc` handles and dispatches compositing + PNG encoding to a background thread.
pub struct TimelapseRecorder {
    config: TimelapseConfig,
    tx: mpsc::SyncSender<WorkerMsg>,
    capture: Mutex<TimelapseCapture>,
    enabled: Arc<AtomicBool>,
    recorded_frames: Arc<AtomicUsize>,
    dropped_frames: Arc<AtomicUsize>,
    compressed_bytes: Arc<AtomicUsize>,
    worker: Option<JoinHandle<()>>,
}

impl TimelapseRecorder {
    /// Spawns a background timelapse worker thread with the given configuration.
    #[must_use]
    pub fn start(config: TimelapseConfig) -> Self {
        let cap = config.queue_capacity.max(2);
        let (tx, rx) = mpsc::sync_channel::<WorkerMsg>(cap);
        let enabled = Arc::new(AtomicBool::new(true));
        let recorded_frames = Arc::new(AtomicUsize::new(0));
        let dropped_frames = Arc::new(AtomicUsize::new(0));
        let compressed_bytes = Arc::new(AtomicUsize::new(0));
        let rec_ref = Arc::clone(&recorded_frames);
        let bytes_ref = Arc::clone(&compressed_bytes);
        let max_dim = config.target_max_dim;

        let worker = std::thread::Builder::new()
            .name("saier-timelapse-worker".to_owned())
            .spawn(move || {
                let mut seq = 1u64;
                let mut last_hash: Option<u64> = None;
                while let Ok(msg) = rx.recv() {
                    match msg {
                        WorkerMsg::Capture {
                            capture,
                            commit_id,
                            author_label,
                            snapshot,
                            tiles,
                        } => {
                            let done = CaptureCompletion(capture);
                            let (cw, ch) = snapshot.canvas_size;
                            if cw == 0 || ch == 0 {
                                continue;
                            }
                            let (scaled, out_w, out_h) = if cw.max(ch) > 4096 {
                                let scale = f64::from(max_dim.max(1)) / f64::from(cw.max(ch));
                                let tw = ((f64::from(cw) * scale).round() as u32)
                                    .clamp(1, max_dim.max(1));
                                let th = ((f64::from(ch) * scale).round() as u32)
                                    .clamp(1, max_dim.max(1));
                                let buf = saier_scene::compositor::sample_flat_preview(
                                    &snapshot, &tiles, tw, th,
                                )
                                .unwrap_or_else(|| {
                                    let mut buf = vec![0u8; (tw as usize) * (th as usize) * 4];
                                    for dy in 0..th {
                                        let py = ((((dy as f64) + 0.5) / f64::from(th))
                                            * f64::from(ch))
                                        .floor()
                                            as u32;
                                        let py = py.min(ch - 1);
                                        for dx in 0..tw {
                                            let px = ((((dx as f64) + 0.5) / f64::from(tw))
                                                * f64::from(cw))
                                            .floor()
                                                as u32;
                                            let px = px.min(cw - 1);
                                            let sample = saier_scene::composite_roi(
                                                &snapshot,
                                                &tiles,
                                                RectU32::new(px, py, 1, 1),
                                            );
                                            if sample.len() >= 4 {
                                                let idx = ((dy * tw + dx) as usize) * 4;
                                                buf[idx..idx + 4].copy_from_slice(&sample[..4]);
                                            }
                                        }
                                    }
                                    buf
                                });
                                (buf, tw, th)
                            } else {
                                let full = composite_roi_with_grid(
                                    &snapshot,
                                    &tiles,
                                    RectU32::new(0, 0, cw, ch),
                                    None,
                                );
                                downscale_rgba(&full, cw, ch, max_dim)
                            };
                            let frame_hash = fnv1a_bytes(&scaled);
                            if last_hash == Some(frame_hash) {
                                continue;
                            }
                            last_hash = Some(frame_hash);

                            if let Ok(png_bytes) = encode_png(&scaled, out_w, out_h) {
                                let byte_len = png_bytes.len();
                                if let Ok(mut guard) = done.0.epoch.log.lock() {
                                    guard.frames.push((
                                        done.0.enqueued_seq,
                                        Arc::new(TimelapseFrame {
                                            seq,
                                            commit_id,
                                            author_label,
                                            width: out_w,
                                            height: out_h,
                                            png_bytes,
                                        }),
                                    ));
                                    seq += 1;
                                    rec_ref.fetch_add(1, Ordering::Relaxed);
                                    bytes_ref.fetch_add(byte_len, Ordering::Relaxed);
                                }
                            }
                        }
                        WorkerMsg::ResetState { next_seq, ack } => {
                            last_hash = None;
                            seq = next_seq;
                            let _ = ack.send(());
                        }
                        WorkerMsg::Shutdown => break,
                    }
                }
            })
            .expect("spawn timelapse worker thread");

        Self {
            config,
            tx,
            capture: Mutex::default(),
            enabled,
            recorded_frames,
            dropped_frames,
            compressed_bytes,
            worker: Some(worker),
        }
    }

    /// Returns the recorder configuration.
    #[must_use]
    pub const fn config(&self) -> &TimelapseConfig {
        &self.config
    }

    /// Enables or pauses commit-driven timelapse frame capture.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// Returns whether commit-driven timelapse frame capture is currently enabled.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Clears all recorded timelapse frames and byte counters after resetting worker state.
    pub fn clear(&self) {
        self.replace_frames(Vec::new());
    }

    /// Replaces recorded frames (used when restoring a saved `.saier` project or autosave).
    pub fn replace_frames(&self, frames: Vec<TimelapseFrame>) {
        let mut current = self.capture.lock().unwrap();
        let next_seq = frames.iter().map(|f| f.seq).max().unwrap_or(0) + 1;
        let (ack_tx, ack_rx) = mpsc::channel();
        if self
            .tx
            .send(WorkerMsg::ResetState {
                next_seq,
                ack: ack_tx,
            })
            .is_ok()
        {
            let _ = ack_rx.recv();
        }
        let total_bytes: usize = frames.iter().map(|f| f.png_bytes.len()).sum();
        let count = frames.len();
        *current = TimelapseCapture::default();
        current.epoch.log.lock().unwrap().frames =
            frames.into_iter().map(|f| (0, Arc::new(f))).collect();
        self.recorded_frames.store(count, Ordering::Relaxed);
        self.dropped_frames.store(0, Ordering::Relaxed);
        self.compressed_bytes.store(total_bytes, Ordering::Relaxed);
    }

    /// Lock-free frame count suitable for UI polling.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.recorded_frames.load(Ordering::Relaxed)
    }

    /// Decodes the recorded frame nearest `progress_01` (`0.0..=1.0`) to RGBA8 sized `(target_w, target_h)` for in-app replay.
    #[must_use]
    pub fn render_frame_at_progress(
        &self,
        progress_01: f32,
        target_w: u32,
        target_h: u32,
    ) -> Option<Vec<u8>> {
        if target_w == 0 || target_h == 0 {
            return None;
        }
        let png_bytes = {
            let capture = self.capture_boundary();
            let log = capture.epoch.log.lock().ok()?;
            let guard = &log.frames;
            if guard.is_empty() {
                return None;
            }
            let idx = ((guard.len() - 1) as f32 * progress_01.clamp(0.0, 1.0)).round() as usize;
            guard[idx.min(guard.len() - 1)].1.png_bytes.clone()
        };
        let (rgba, w, h) = decode_png_rgba8(&png_bytes).ok()?;
        if w == target_w && h == target_h {
            Some(rgba)
        } else {
            Some(resize_rgba_bilinear(&rgba, w, h, target_w, target_h))
        }
    }

    /// Waits for all queued frames to finish rendering and returns a snapshot of recorded frames.
    pub fn flush_and_collect(&self) -> Vec<TimelapseFrame> {
        self.capture_boundary().collect()
    }

    /// Capture an O(1) boundary without waiting for compositing or PNG encoding.
    #[must_use]
    pub fn capture_boundary(&self) -> TimelapseCapture {
        self.capture.lock().unwrap().clone()
    }

    /// Lock-free O(1) stats read safe to call on every 120Hz UI frame.
    #[must_use]
    pub fn stats_nonblocking(&self) -> TimelapseStats {
        TimelapseStats {
            recorded_frames: self.recorded_frames.load(Ordering::Relaxed),
            dropped_frames: self.dropped_frames.load(Ordering::Relaxed),
            compressed_bytes: self.compressed_bytes.load(Ordering::Relaxed),
        }
    }

    /// Returns recorded and dropped frame counts after flushing pending work.
    pub fn stats(&self) -> TimelapseStats {
        let recorded_frames = self.flush_and_collect().len();
        TimelapseStats {
            recorded_frames,
            dropped_frames: self.dropped_frames.load(Ordering::Relaxed),
            compressed_bytes: self.compressed_bytes.load(Ordering::Relaxed),
        }
    }

    /// Writes all recorded frames to `output_dir` as `frame_000001.png`, `frame_000002.png`, ...
    pub fn export_png_sequence(&self, output_dir: &Path) -> Result<usize, TimelapseError> {
        let frames = self.flush_and_collect();
        std::fs::create_dir_all(output_dir)?;
        for (idx, frame) in frames.iter().enumerate() {
            let filename = format!("frame_{:06}.png", idx + 1);
            std::fs::write(output_dir.join(filename), &frame.png_bytes)?;
        }
        Ok(frames.len())
    }

    /// Convenience exporter invoking system `ffmpeg` (when installed) to produce an MP4 video.
    pub fn export_mp4_via_ffmpeg(
        &self,
        output_path: &Path,
        fps: u32,
    ) -> Result<(), TimelapseError> {
        self.export_mp4_smart(output_path, None, fps).map(|_| ())
    }

    /// Smart Procreate-style video exporter: when `target_seconds` is `Some(30)`, automatically
    /// samples/paces the timeline into a smooth ~30s video using the best available backend
    /// (`FFmpeg` H.264 MP4 -> `macOS avconvert` H.264 MP4 -> pure-Rust Photo-JPEG MOV).
    pub fn export_mp4_smart(
        &self,
        output_path: &Path,
        target_seconds: Option<u32>,
        fps: u32,
    ) -> Result<ExportVideoReport, TimelapseError> {
        let frames = self.flush_and_collect();
        if frames.is_empty() {
            return Err(TimelapseError::Ffmpeg("no frames recorded".to_owned()));
        }
        let out_fps = fps.max(1);
        let selected: Vec<&TimelapseFrame> = if let Some(secs) = target_seconds {
            let max_frames = ((secs.max(1) as usize) * (out_fps as usize)).max(1);
            if frames.len() <= max_frames {
                frames.iter().collect()
            } else {
                (0..max_frames)
                    .map(|i| {
                        let idx = (i * (frames.len() - 1)) / (max_frames - 1).max(1);
                        &frames[idx]
                    })
                    .collect()
            }
        } else {
            frames.iter().collect()
        };

        let out_fps_f = out_fps as f32;
        let in_fps = if let Some(secs) = target_seconds {
            if selected.len() < (secs.max(1) as usize) * (out_fps as usize) {
                let min_fps = 2.0_f32.min(out_fps_f);
                ((selected.len() as f32) / (secs.max(1) as f32)).clamp(min_fps, out_fps_f)
            } else {
                out_fps_f
            }
        } else {
            out_fps_f.clamp(1.0, 12.0)
        };

        let png_slices: Vec<&[u8]> = selected.iter().map(|f| f.png_bytes.as_slice()).collect();
        let outcome = encode_png_frames_to_video(&png_slices, output_path, in_fps, out_fps)
            .map_err(TimelapseError::Ffmpeg)?;

        Ok(ExportVideoReport {
            output_path: outcome.output_path,
            backend: outcome.backend,
            frame_count: outcome.frame_count,
            duration_secs: outcome.duration_secs,
            file_bytes: outcome.file_bytes,
        })
    }
}

impl Drop for TimelapseRecorder {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl CommitObserver for TimelapseRecorder {
    fn on_commit(
        &self,
        branch: &str,
        commit_id: CommitId,
        author: &AuthorKind,
        snapshot: &DocumentSnapshot,
        pool: &TilePool,
    ) {
        if !self.enabled.load(Ordering::Relaxed) || branch != self.config.record_branch {
            return;
        }
        let author_label = match author {
            AuthorKind::Human => "human".to_owned(),
            AuthorKind::Agent { agent_id } => format!("agent:{agent_id}"),
        };
        let tiles = snapshot.collect_tile_arcs(pool);
        let mut current = self.capture.lock().unwrap();
        let mut capture = current.clone();
        capture.enqueued_seq += 1;
        let msg = WorkerMsg::Capture {
            capture,
            commit_id,
            author_label,
            snapshot: Box::new(snapshot.clone()),
            tiles,
        };
        if self.tx.try_send(msg).is_err() {
            self.dropped_frames.fetch_add(1, Ordering::Relaxed);
        } else {
            current.enqueued_seq += 1;
        }
    }
}

fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, TimelapseError> {
    saier_storage::encode_rgba8_to_compact_png(rgba, width, height)
        .map_err(|e| TimelapseError::Png(e.to_string()))
}

pub(crate) fn downscale_rgba(
    rgba: &[u8],
    src_w: u32,
    src_h: u32,
    max_dim: u32,
) -> (Vec<u8>, u32, u32) {
    let max_src = src_w.max(src_h);
    if max_dim == 0 || max_src <= max_dim || src_w == 0 || src_h == 0 {
        return (rgba.to_vec(), src_w, src_h);
    }

    let scale = (max_dim as f32) / (max_src as f32);
    let dst_w = ((src_w as f32) * scale).round().max(1.0) as u32;
    let dst_h = ((src_h as f32) * scale).round().max(1.0) as u32;
    let mut out = Vec::with_capacity((dst_w as usize) * (dst_h as usize) * 4);

    for dy in 0..dst_h {
        let sy0 = ((dy as f32) * (src_h as f32) / (dst_h as f32)).floor() as u32;
        let sy1 = (((dy + 1) as f32) * (src_h as f32) / (dst_h as f32))
            .ceil()
            .min(src_h as f32) as u32;
        let sy1 = sy1.max(sy0 + 1).min(src_h);

        for dx in 0..dst_w {
            let sx0 = ((dx as f32) * (src_w as f32) / (dst_w as f32)).floor() as u32;
            let sx1 = (((dx + 1) as f32) * (src_w as f32) / (dst_w as f32))
                .ceil()
                .min(src_w as f32) as u32;
            let sx1 = sx1.max(sx0 + 1).min(src_w);

            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let idx = ((sy * src_w + sx) as usize) * 4;
                    sum[0] += u32::from(rgba[idx]);
                    sum[1] += u32::from(rgba[idx + 1]);
                    sum[2] += u32::from(rgba[idx + 2]);
                    sum[3] += u32::from(rgba[idx + 3]);
                    count += 1;
                }
            }
            let c = count.max(1);
            out.push((sum[0] / c) as u8);
            out.push((sum[1] / c) as u8);
            out.push((sum[2] / c) as u8);
            out.push((sum[3] / c) as u8);
        }
    }

    (out, dst_w, dst_h)
}
