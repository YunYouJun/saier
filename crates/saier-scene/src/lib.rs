//! Immutable hybrid scene graph, copy-on-write tile pool, and deterministic CPU compositor.

pub mod color;
pub mod compositor;
pub mod flood_fill;
pub mod lz4;
pub mod node;
pub mod print_template;
pub mod selection;
pub mod snapshot;
pub mod tile;
pub mod types;

pub use color::{
    build_icc_profile_bytes, classify_chromaticities, composite_roi_encoded_for_gamut,
    encoded_to_linear_gamut, encoded_u8_to_linear_gamut, gamut_to_gamut_matrix,
    linear_to_encoded_gamut, linear_to_encoded_u8_gamut, mul_mat3, reencode_srgb_rgba8_to_gamut,
    soft_proof_linear_rgb, working_to_output_matrix, IccCurve, ParsedIccProfile,
    PreparedIccTransform,
};
pub use compositor::{
    apply_impasto_relief_to_buffer, apply_watercolor_fringe_to_linear_buffer, blend_layer_pixel,
    blend_premul_pixel, build_curve_lut, composite_node_linear_unmasked_roi, composite_roi,
    composite_roi_split_around_layer, composite_roi_with_grid, composite_roi_with_layer_override,
    composite_roi_with_media_override, composite_roi_with_overrides, evaluate_gradient_map,
    sample_curve_lut, sample_layer_paper_texture_factor, ActiveLayerCompositeCache, LevelsLut,
};
pub use flood_fill::{
    compute_fill_spread_field, compute_flood_fill_mask_rgba,
    compute_flood_fill_mask_rgba_in_bounds,
    compute_flood_fill_mask_rgba_in_bounds_with_reference_color, eval_fill_spread_alpha,
    max_channel_diff_u8, paint_polygon_union, rasterize_filled_polygon,
    resolve_contracted_sample_roi, resolve_working_roi, sample_reference_rgba,
    sample_reference_rgba_with_override, smart_flood_fill, FillShapeParams, FillSpreadField,
    FloodFillMaskResult, FloodFillOutput, FloodFillParams, PolygonPaint, PolygonPaintOutput,
};
pub use lz4::{
    compress_block, compress_tile_buffer, decompress_block, decompress_tile_buffer, Lz4Error,
};
pub use node::{
    clamp_watercolor_fringe_radius, compute_tile_bounds, AdjustmentSpec, LayerPaperTexture,
    NodeContent, RulerLayerKind, RulerLayerSpec, SceneNode, TextAlign, TextLayerSpec,
    TextOrientation, VectorPoint, VectorPressureCurve, VectorStroke, VectorStrokeStyle,
    VectorStrokeTexture, VectorStrokeTip, DEFAULT_WATERCOLOR_FRINGE_RADIUS,
    LEGACY_WATERCOLOR_FRINGE_RADIUS, MAX_LAYER_PAPER_SCALE, MAX_WATERCOLOR_FRINGE_RADIUS,
    MIN_LAYER_PAPER_SCALE, MIN_WATERCOLOR_FRINGE_RADIUS,
};
pub use print_template::{
    build_print_template_geometry, builtin_print_templates, mm_to_px, resolve_canvas_size,
    PrintGuidePath, PrintGuideRole, PrintTemplateCategory, PrintTemplateGeometry,
    PrintTemplatePreset, PrintTemplateShape, PrintTemplateSpec, PunchHoleSpec, StandeeSlotSpec,
    MM_PER_INCH, PRINT_TEMPLATE_SCHEMA,
};
pub use selection::{SelectionMask, SelectionOp};
pub use snapshot::{DocumentSnapshot, OutlineNode, PointHit, SceneOutline};
pub use tile::{
    build_tiles_thumbnail_rgba8_area, compute_tile_thumbnail_contrib, downsample_rgba8_area,
    downsample_rgba8_area_subrect, f32_to_u16, finalize_thumbnail_accum, linear_to_srgb_f32,
    linear_to_srgb_u8, srgb_to_linear_f32, srgb_u8_to_linear, u16_to_f32, TileBuffer, TileEntry,
    TileEvictionReport, TilePool, TilePoolBudget, TilePoolStats, TileResidency, TileSource,
    UnpromotedTileSource, MEDIA_CH_GLOSS, MEDIA_CH_HEIGHT, MEDIA_CH_PRESENCE, MEDIA_CH_WETNESS,
    TILE_CPU_BYTES,
};
pub use types::{
    Affine2D, BlendMode, ColorGamut, ColorProfile, ImpastoLighting, LayerBlendSpace, NodeId,
    OutputColorSpace, Rect, RectU32, RenderingIntent, RevisionId, SemanticMeta, SemanticRole,
    SoftProofConfig, SoftProofProfile, TileCoord, TileId, TILE_SIZE,
};
