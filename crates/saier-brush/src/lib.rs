//! Deterministic document-space brush dynamics, stabilizer, Catmull-Rom fitting, and dab rasterization.

pub mod input;
pub mod package;
pub mod predictor;
pub mod ring_buffer;
pub mod rng;
pub mod smudge;
pub mod stroke;
pub mod texture;
pub mod vector_eraser;
pub mod vector_fit;

pub use input::{PressureCurve, Stabilizer, StabilizerMode, StrokePoint};
pub use package::{
    export_single_preset_package, parse_brush_package_json, BrushBitmapAssetV1, BrushPackageError,
    BrushPackagePresetV1, BrushPackageV1, DecodedBrushPackage, SAIER_BRUSH_PACKAGE_FORMAT,
};
pub use predictor::StrokePredictor;
pub use ring_buffer::{RingConsumer, RingProducer, SpscRingBuffer};
pub use rng::SplitMix64;
pub use smudge::{apply_smudge_dab, sample_tile_disk_color, SmudgeConfig, SmudgeState};
pub use stroke::{
    rasterize_dab_into_tile, rasterize_dab_into_tile_with_options,
    rasterize_dab_into_tile_with_tip, touched_tiles_for_dab, BrushAuthor, BrushDab, BrushPreset,
    DabGenerator,
};
pub use texture::{sample_brush_texture, BrushTextureKind, CustomBrushTexture, CustomBrushTip};
pub use vector_eraser::{erase_vector_strokes_at, VectorEraseMode};
pub use vector_fit::{sample_catmull_rom, PressureEnvelope};
