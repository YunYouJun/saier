//! SQLite WAL + `zstd` content-addressed incremental `.saier` project persistence.

pub mod error;
pub mod image_io;
pub mod project;
pub mod psd;

pub use error::StorageError;
pub use image_io::{
    decode_image_file_to_rgba8, encode_rgba8_to_compact_png, encode_rgba8_to_jpeg,
    encode_rgba8_to_png, export_rgba8_to_jpeg_path,
};
pub use project::{
    canonical_file_identity, file_identity_from_handle, is_hard_linked_file,
    project_file_fingerprint, resolve_canonical_project_path, ProjectFileIdentity,
    ProjectWriteLock, SaierProjectDb, SaveStats, StoredTimelapseFrame,
};
pub use psd::{
    decode_psd_bytes, encode_psd_bytes, export_psd_to_path, import_psd_from_path, PsdExportStats,
};
