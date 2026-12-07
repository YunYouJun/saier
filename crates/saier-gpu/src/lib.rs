//! GPU compute brush and canvas presentation engine backed by `wgpu` + WGSL.

pub mod engine;
pub mod pipeline;
pub mod telemetry;
pub mod tile_atlas;

pub use engine::{GpuEngine, GpuError, GpuLiveDab, PresentFrame, PresentRenderer, PresentUniforms};
pub use pipeline::{GpuConfig, SurfaceDescriptor, SwapchainLatencyMode};
pub use telemetry::{FrameTelemetry, TelemetrySummary};
pub use tile_atlas::{TileAtlasManager, TileUploadBatch, TileUploadOp};
