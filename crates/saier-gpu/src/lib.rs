//! GPU compute brush and canvas presentation engine backed by `wgpu` + WGSL.

pub mod engine;
pub mod pipeline;
pub mod telemetry;
pub mod tile_atlas;

pub use engine::{
    coalesce_overlapping_rects, effective_physical_zoom, mip_dimensions, mip_level_count_for_size,
    propagate_dirty_mip_rect, viewport_samples_nonzero_mip, GpuEngine, GpuError, GpuLiveDab,
    PresentFrame, PresentRenderer, PresentUniforms, MIP_LOD_BIAS,
};
pub use pipeline::{GpuConfig, SurfaceDescriptor, SwapchainLatencyMode};
pub use telemetry::{FrameTelemetry, TelemetrySummary};
pub use tile_atlas::{TileAtlasManager, TileUploadBatch, TileUploadOp};
