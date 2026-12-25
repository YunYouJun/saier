//! Headless & live JSON-RPC stdio MCP server and AI collaboration primitives for Saier.

pub mod render;
pub mod router;
pub mod stdio_server;
pub mod tools;

pub use render::{decode_png_to_rgba, downscale_rgba, draw_bounds_overlay, encode_rgba_to_png};
pub use router::{McpError, McpToolRouter};
pub use stdio_server::{handle_json_rpc_line, serve_stdio, serve_stdio_with_version};
pub use tools::{
    CanvasCaptureViewParams, CaptureViewResult, LayerKindInput, LayerMutateAction,
    LayerMutateParams, LayerMutateResult, PointerMoveParams, PointerMoveResult, ProjectIoAction,
    ProjectIoParams, ProjectIoResult, ProposalBeginParams, ProposalBeginResult,
    ProposalCommitParams, ProposalDiscardParams, ProposalDiscardResult, RasterApplyPatchParams,
    RasterApplyPatchResult, RasterDrawStrokesParams, RasterDrawStrokesResult,
    RasterFillShapeParams, RasterFillShapeResult, RasterVectorizeToLayerParams,
    RasterVectorizeToLayerResult, RecordingConfigureParams, RecordingExportKind,
    RecordingExportParams, RecordingExportResult, RecordingGetStatusParams, RecordingImportMode,
    RecordingImportParams, RecordingImportResult, RecordingStatusResult, SceneGetOutlineParams,
    SceneQueryPointParams, SmartFloodFillParams, SmartFloodFillResult, StrokePointInput,
    VectorDrawStrokesParams, VectorDrawStrokesResult, VectorEraseIntersectionParams,
    VectorEraseIntersectionResult,
};
