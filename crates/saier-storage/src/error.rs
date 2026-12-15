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

impl StorageError {
    /// Only replace an existing autosave when its database is damaged.
    /// A busy database or an I/O error must leave the last good file intact.
    #[must_use]
    pub fn is_database_corruption(&self) -> bool {
        matches!(self, Self::CorruptData(_))
            || matches!(self, Self::Sqlite(err) if matches!(
                err.sqlite_error_code(),
                Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
            ))
    }
}
