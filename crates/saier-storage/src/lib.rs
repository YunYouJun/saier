//! SQLite WAL + `zstd` content-addressed incremental `.saier` project persistence.

pub mod error;
pub mod project;
pub mod psd;

pub use error::StorageError;
pub use project::{SaierProjectDb, SaveStats, StoredTimelapseFrame};
pub use psd::{
    decode_psd_bytes, encode_psd_bytes, export_psd_to_path, import_psd_from_path, PsdExportStats,
};
