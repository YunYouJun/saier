//! Deterministic document-space brush dynamics, stabilizer, Catmull-Rom fitting, and dab rasterization.

pub mod abr;
pub mod input;
pub mod liquify;
pub mod media_physics;
pub mod package;
pub mod pigment;
pub mod predictor;
pub mod preview;
pub mod ring_buffer;
pub mod rng;
pub mod sai2_brush;
pub mod smudge;
pub mod stroke;
pub mod texture;
pub mod vector_edit;
pub mod vector_eraser;
pub mod vector_fit;
pub mod vectorize;

pub use abr::{parse_abr_bytes, AbrExtractOptions, AbrExtractResult, AbrParseError};
pub use input::{
    GlobalPressureCurve, PressureCurve, PressureCurvePreset, Stabilizer, StabilizerMode,
    StrokePoint,
};
pub use liquify::{apply_liquify_dab, LiquifyMode, LiquifyParams};
pub use media_physics::{
    diffuse_watercolor_buffers, diffuse_watercolor_tiles, diffuse_watercolor_tiles_with_solver,
    diffusion_step_count, dry_media_tile_buffer, sample_paper_height, stamp_media_dab,
    stamp_media_dab_with_alpha_lock, stamp_media_dab_with_tips_alpha_lock_and_version,
    stamp_media_dab_with_tips_and_alpha_lock, MediaPhysicsParams, BACKRUN_CENTER_DILUTE,
    BACKRUN_EDGE_STRENGTH, DIFFUSION_BASE_RATE, DIFFUSION_PAPER_RESISTANCE,
    GRANULATION_MOD_STRENGTH, IMPASTO_RIDGE_BOOST, MAX_DIFFUSION_CHUNK_DIM,
};
pub use package::{
    compute_brush_package_digest_from_raw_json, export_brush_package_with_assets,
    export_single_preset_package, export_single_preset_package_with_assets,
    export_single_preset_package_with_tips, extract_json_array_element_slices,
    extract_json_object_field_slices, parse_brush_package_json, BrushBitmapAssetV1,
    BrushPackageCurvePointV1, BrushPackageError, BrushPackageIntegrityV1, BrushPackagePresetV1,
    BrushPackagePressureCurveV1, BrushPackageV1, DecodedBrushPackage, MAX_BRUSH_ASSETS_PER_KIND,
    MAX_BRUSH_ASSET_DIM, MAX_BRUSH_PACKAGE_BYTES, SAIER_BRUSH_PACKAGE_FORMAT,
};
pub use pigment::{
    composite_pigment_over_premul, composite_srgb_over_premul, mix_linear_rgb_with_pigment,
    mix_pigment_linear_rgb, mix_srgb_linear_rgb, ColorMixSpace, DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
};
pub use predictor::StrokePredictor;
pub use preview::render_brush_package_preview_rgba;
pub use ring_buffer::{RingConsumer, RingProducer, SpscRingBuffer};
pub use rng::SplitMix64;
pub use sai2_brush::{
    decode_bmp_grayscale, decode_sai2_text, normalize_sai2_tip_alpha, parse_sai2_brush_ini,
    pick_unique_case_insensitive_match, resolve_sai2_asset_relative_path,
    rgba8_to_grayscale_normalized, rgba8_to_tip_alpha_normalized, sai2_preset_id_with_assets,
    ParsedSai2BrushIni, Sai2BrushError,
};
pub use smudge::{
    apply_blur_dab, apply_mixing_dab, apply_mixing_dab_with_dual_tip,
    apply_mixing_dab_with_dual_tip_and_version, apply_smudge_dab, apply_smudge_dab_masked,
    apply_smudge_dab_with_source, sample_tile_disk_color, touched_tile_range_for_disk,
    SmudgeConfig, SmudgeState,
};
pub use stroke::{
    apply_color_dynamics, canonical_dual_tip_strength, classify_support_platform,
    combine_dual_brush_alpha, effective_texture_strength, evaluate_tilt, extract_https_host,
    normalize_support_links, rasterize_dab_into_tile, rasterize_dab_into_tile_with_options,
    rasterize_dab_into_tile_with_tip, rasterize_dab_into_tile_with_tips,
    rasterize_dab_into_tile_with_version, sanitize_https_url, subdivide_catmull_rom_segment,
    touched_tile_range_for_dab, touched_tiles_for_dab, transform_tilt_to_doc, BrushAuthor,
    BrushDab, BrushDistributionMode, BrushPreset, BrushSupportLink, BrushSupportPlatform,
    DabGenerator, DualBrushBlendMode, TiltSample, MAX_EXTERNAL_URL_LEN, MAX_FULL_PACK_LABEL_LEN,
    MAX_SUPPORT_LINKS, TILT_DEADZONE,
};
pub use texture::{
    fnv1a_64_hex, normalize_grayscale_dimensions, sample_brush_texture, BrushTextureKind,
    CustomBrushTexture, CustomBrushTip,
};
pub use vector_edit::{
    evaluate_vector_stroke_samples, find_nearest_control_point, find_nearest_stroke_segment,
    join_vector_strokes, preset_for_vector_stroke, rasterize_vector_strokes_to_tiles,
    rasterize_vector_strokes_to_tiles_bounded, simplify_polyline_rdp,
    split_vector_stroke_at_anchor, transform_vector_stroke, VectorRasterBudgetError,
    VectorRasterLimits,
};
pub use vector_eraser::{
    erase_vector_strokes_along_segment, erase_vector_strokes_at, VectorEraseMode,
};
pub use vector_fit::{
    sample_catmull_rom, sample_catmull_rom_with_closed, sample_catmull_rom_with_pressures,
    sample_path_with_corners, sample_polyline_with_pressures, PressureEnvelope,
};
pub use vectorize::{
    try_vectorize_rgba_to_strokes, try_vectorize_tiles_to_strokes, vectorize_rgba_to_strokes,
    vectorize_tiles_to_strokes, VectorizeError, VectorizeOptions, VectorizeResult,
    DEFAULT_MAX_VECTORIZE_PIXELS,
};
