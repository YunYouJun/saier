//! Procreate-style commit-driven background timelapse + ultra-compact trajectory recorder.

pub mod document;
pub mod recorder;
pub mod trajectory;
pub mod video_io;
#[cfg(target_os = "windows")]
pub mod windows_mf;

pub use document::{
    remap_clip_base_ref, remap_recorded_stroke_layers, rgba8_to_sparse_tiles, NativeFillExtension,
    NativeStrokeExtension, RenderedTrajectoryLayer, RenderedTrajectoryLayers, TrajectoryAssets,
    TrajectoryBitmapAsset, TrajectoryBrushAsset, TrajectoryCanvas, TrajectoryColor,
    TrajectoryDirtyRect, TrajectoryDocument, TrajectoryEvent, TrajectoryFillExtensions,
    TrajectoryHoverPoint, TrajectoryLayerDesc, TrajectoryOperation, TrajectoryOperationResult,
    TrajectorySource, TrajectoryStrokeExtensions, TrajectorySummary, MAX_TRAJECTORY_OPERATIONS,
    SAIER_TRAJECTORY_FILE_EXT, SAIER_TRAJECTORY_SCHEMA,
};

pub use recorder::{
    ExportVideoReport, TimelapseConfig, TimelapseError, TimelapseFrame, TimelapseRecorder,
    TimelapseStats,
};
pub use trajectory::{
    bitmap_asset_key, encode_fill_alpha_rle, encode_fill_mask_rle, resolve_ancestor_clip_groups,
    resolve_clip_base_ref, AncestorClipGroup, ClipBaseRef, ClipGroupChild, ClipGroupSpec,
    RecordedBrushOverrides, RecordedFillOp, RecordedLayerMeta, RecordedMixKind, RecordedMixOp,
    RecordedSelectionClip, RecordedStroke, RecordedTipBitmap, TrajectoryPointDelta,
    TrajectoryRecorder, TrajectoryReplayOptions, TrajectoryReplayPlayer, TrajectoryStats,
};
#[cfg(target_os = "windows")]
pub use video_io::encode_png_frames_to_mp4_windows_mf;
pub use video_io::{
    compute_mf_h264_bitrate, default_app_bin_dir, detect_video_backend, encode_jpeg_frames_to_mov,
    encode_jpeg_frames_to_video_auto, encode_png_frames_to_video, encode_rgba_frames_to_video,
    find_ffmpeg, install_ffmpeg_on_demand, managed_ffmpeg_bin_dir, mp4_moov_precedes_mdat,
    normalize_even_video_dims, relocate_mp4_moov_before_mdat, relocate_mp4_moov_before_mdat_file,
    rgba8_to_nv12_bt709, set_managed_ffmpeg_bin_dir, transcode_mov_to_mp4_macos,
    VideoEncoderBackend, VideoExportOutcome,
};
#[cfg(target_os = "windows")]
pub use windows_mf::{
    encode_rgba_frames_to_mp4 as encode_rgba_frames_to_mp4_windows_mf,
    is_available as windows_media_foundation_available, WindowsMfMp4Writer,
};
