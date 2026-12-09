//! Procreate-style commit-driven background timelapse + ultra-compact trajectory recorder.

pub mod recorder;
pub mod trajectory;
pub mod video_io;

pub use recorder::{
    ExportVideoReport, TimelapseConfig, TimelapseError, TimelapseFrame, TimelapseRecorder,
    TimelapseStats,
};
pub use trajectory::{
    encode_fill_alpha_rle, encode_fill_mask_rle, resolve_ancestor_clip_groups,
    resolve_clip_base_ref, AncestorClipGroup, ClipBaseRef, ClipGroupChild, ClipGroupSpec,
    RecordedBrushOverrides, RecordedFillOp, RecordedLayerMeta, RecordedMixKind, RecordedMixOp,
    RecordedStroke, TrajectoryPointDelta, TrajectoryRecorder, TrajectoryReplayOptions,
    TrajectoryStats,
};
pub use video_io::{
    default_app_bin_dir, detect_video_backend, encode_jpeg_frames_to_mov,
    encode_jpeg_frames_to_video_auto, encode_png_frames_to_video, encode_rgba_frames_to_video,
    find_ffmpeg, install_ffmpeg_on_demand, transcode_mov_to_mp4_macos, VideoEncoderBackend,
    VideoExportOutcome,
};
