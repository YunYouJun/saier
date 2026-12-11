//! Deterministic document-space brush dynamics, stabilizer, Catmull-Rom fitting, and dab rasterization.

pub mod input;
pub mod liquify;
pub mod media_physics;
pub mod package;
pub mod pigment;
pub mod predictor;
pub mod ring_buffer;
pub mod rng;
pub mod smudge;
pub mod stroke;
pub mod texture;
pub mod vector_edit;
pub mod vector_eraser;
pub mod vector_fit;
pub mod vectorize;

pub use input::{
    GlobalPressureCurve, PressureCurve, PressureCurvePreset, Stabilizer, StabilizerMode,
    StrokePoint,
};
pub use liquify::{apply_liquify_dab, LiquifyMode, LiquifyParams};
pub use media_physics::{
    diffuse_watercolor_buffers, diffuse_watercolor_tiles, diffuse_watercolor_tiles_with_solver,
    diffusion_step_count, dry_media_tile_buffer, sample_paper_height, stamp_media_dab,
    stamp_media_dab_with_alpha_lock, stamp_media_dab_with_tips_and_alpha_lock, MediaPhysicsParams,
    BACKRUN_CENTER_DILUTE, BACKRUN_EDGE_STRENGTH, DIFFUSION_BASE_RATE, DIFFUSION_PAPER_RESISTANCE,
    GRANULATION_MOD_STRENGTH, IMPASTO_RIDGE_BOOST, MAX_DIFFUSION_CHUNK_DIM,
};
pub use package::{
    export_single_preset_package, export_single_preset_package_with_tips, parse_brush_package_json,
    BrushBitmapAssetV1, BrushPackageError, BrushPackagePresetV1, BrushPackageV1,
    DecodedBrushPackage, SAIER_BRUSH_PACKAGE_FORMAT,
};
pub use pigment::{
    composite_pigment_over_premul, mix_linear_rgb_with_pigment, mix_pigment_linear_rgb,
    DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
};
pub use predictor::StrokePredictor;
pub use ring_buffer::{RingConsumer, RingProducer, SpscRingBuffer};
pub use rng::SplitMix64;
pub use smudge::{
    apply_blur_dab, apply_mixing_dab, apply_mixing_dab_with_dual_tip, apply_smudge_dab,
    apply_smudge_dab_masked, apply_smudge_dab_with_source, sample_tile_disk_color,
    touched_tile_range_for_disk, SmudgeConfig, SmudgeState,
};
pub use stroke::{
    apply_color_dynamics, canonical_dual_tip_strength, combine_dual_brush_alpha,
    effective_texture_strength, evaluate_tilt, rasterize_dab_into_tile,
    rasterize_dab_into_tile_with_options, rasterize_dab_into_tile_with_tip,
    rasterize_dab_into_tile_with_tips, subdivide_catmull_rom_segment, touched_tile_range_for_dab,
    touched_tiles_for_dab, transform_tilt_to_doc, BrushAuthor, BrushDab, BrushPreset, DabGenerator,
    DualBrushBlendMode, TiltSample, TILT_DEADZONE,
};
pub use texture::{sample_brush_texture, BrushTextureKind, CustomBrushTexture, CustomBrushTip};
pub use vector_edit::{
    evaluate_vector_stroke_samples, find_nearest_control_point, find_nearest_stroke_segment,
    join_vector_strokes, preset_for_vector_stroke, rasterize_vector_strokes_to_tiles,
    rasterize_vector_strokes_to_tiles_bounded, simplify_polyline_rdp,
    split_vector_stroke_at_anchor, transform_vector_stroke, VectorRasterBudgetError,
    VectorRasterLimits,
};
pub use vector_eraser::{erase_vector_strokes_at, VectorEraseMode};
pub use vector_fit::{
    sample_catmull_rom, sample_catmull_rom_with_closed, sample_catmull_rom_with_pressures,
    sample_path_with_corners, sample_polyline_with_pressures, PressureEnvelope,
};
pub use vectorize::{
    try_vectorize_rgba_to_strokes, try_vectorize_tiles_to_strokes, vectorize_rgba_to_strokes,
    vectorize_tiles_to_strokes, VectorizeError, VectorizeOptions, VectorizeResult,
    DEFAULT_MAX_VECTORIZE_PIXELS,
};
