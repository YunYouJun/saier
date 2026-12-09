use thiserror::Error;

/// Errors produced by [`crate::SaierProjectDb`].
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("json serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("zstd compression/decompression error: {0}")]
    Compression(#[from] std::io::Error),

    #[error("io error: {0}")]
    Io(std::io::Error),

    #[error("corrupt project data: {0}")]
    CorruptData(String),

    #[error("invalid interchange format: {0}")]
    InvalidFormat(String),

    #[error("project file '{}' changed on disk since load; refusing to overwrite with stale snapshot", .path.display())]
    ExternalConflict { path: std::path::PathBuf },
}
