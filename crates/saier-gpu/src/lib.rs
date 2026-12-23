//! GPU compute brush and canvas presentation engine backed by `wgpu` + WGSL.

pub mod engine;
pub mod media;
pub mod pipeline;
pub mod preview;
pub mod print_mockup_3d;
pub mod telemetry;
pub mod tile_atlas;
pub mod wet_mix;

pub use engine::{
    coalesce_overlapping_rects, effective_physical_zoom, mip_dimensions, mip_level_count_for_size,
    propagate_dirty_mip_rect, surface_output_color_space, viewport_samples_nonzero_mip,
    visible_tile_range, GpuColorManagement, GpuEngine, GpuError, GpuLiveDab, PresentFrame,
    PresentRenderer, PresentUniforms, MIP_LOD_BIAS, PROPOSAL_MODE_NORMAL, PROPOSAL_MODE_OFF,
    PROPOSAL_MODE_RED_BLUE,
};
pub use media::GpuMediaPhysicsPipelines;
pub use pipeline::{GpuConfig, SurfaceDescriptor, SwapchainLatencyMode};
pub use preview::{
    gpu_blend_mode_id, GpuFilterKind, GpuFilterPreviewSession, GpuFilterSpec, GpuLiquifyDab,
    GpuLiquifySession, GpuTransformPreviewSession, GpuTransformUniformData, PendingLiquifyTile,
    MAX_FILTER_PREVIEW_DIM,
};
pub use print_mockup_3d::{
    AcrylicPrintMode, PrintMockup3dFinish, PrintMockup3dParams, PrintMockup3dPreset,
    PrintMockup3dRenderer,
};
pub use telemetry::{FrameTelemetry, TelemetrySummary};
pub use tile_atlas::{
    compute_overview_dimensions, compute_visible_tile_range, PhysicalTileAtlas,
    PhysicalTileAtlasStats, TileAtlasBudget, TileAtlasManager, TileUploadBatch, TileUploadOp,
    ATLAS_TILE_SIZE, DEFAULT_ATLAS_SLOTS, MAX_TILED_CANVAS_DIM, OVERVIEW_MAX_DIM,
    PAGE_TABLE_UNMAPPED, TILED_CANVAS_THRESHOLD,
};
pub use wet_mix::{GpuWetMixSession, PendingWetMixTile};
