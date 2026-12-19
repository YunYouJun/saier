//! SQLite WAL + `zstd` content-addressed incremental `.saier` project persistence.

pub mod error;
pub mod image_io;
pub mod project;
pub mod psd;
pub mod sai2;
pub mod sha256;

pub use error::StorageError;
pub use image_io::{
    decode_image_file_to_rgba8, decode_image_file_to_rgba8_bounded, decode_image_file_with_icc,
    decode_png_bytes_to_rgba8_bounded, encode_rgba8_to_compact_png, encode_rgba8_to_jpeg,
    encode_rgba8_to_jpeg_with_dpi, encode_rgba8_to_jpeg_with_profile, encode_rgba8_to_png,
    encode_rgba8_to_png_with_dpi, encode_rgba8_to_png_with_profile, export_rgba8_to_jpeg_path,
    export_rgba8_to_jpeg_path_with_dpi, export_rgba8_to_jpeg_path_with_profile,
    extract_jpeg_icc_profile, DecodedImage,
};
pub use project::{
    canonical_file_identity, file_identity_from_handle, is_hard_linked_file,
    project_file_fingerprint, resolve_canonical_project_path, AutosaveMetadata,
    ProjectFileIdentity, ProjectLoadLimits, ProjectWriteLock, SaierProjectDb, SaveStats,
    StagedProjectDir, StoredTimelapseFrame,
};
pub use psd::{
    decode_psd_bytes, encode_psd_bytes, export_psd_to_path, import_psd_from_path,
    inspect_psd_export_warnings, PsdExportStats, PsdExportWarning,
};
pub use sai2::{
    decode_sai2_bytes, decode_sai2_bytes_with_limits, import_sai2_from_path,
    import_sai2_from_path_with_limits, Sai2DecodeLimits, Sai2ImportDiagnostic,
    Sai2ImportDiagnosticSeverity, Sai2ImportOutcome, Sai2ImportReport,
};
pub use sha256::{sha256_hex, Sha256};
