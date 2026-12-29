//! Pure-CPU merchandise & print core shared across native Apple, Windows, and headless hosts.
//!
//! This crate intentionally has zero dependency on `wgpu`, OS APIs, or any heavy painting crate
//! in the workspace (`saier-scene`, `saier-brush`, `saier-studio`, etc.), preserving a clean
//! unidirectional boundary so the merch studio can evolve or split out independently.

pub mod artwork;
pub mod audio;
pub mod cmyk;
pub mod delivery;
pub mod die_cut;
pub mod export;
pub mod motion;
pub mod pdf;
pub mod png_meta;
pub mod preflight;
pub mod project;
pub mod psd;
pub mod shaker;
pub mod template;
pub mod turntable;

use thiserror::Error;

/// Errors returned by `saier-merch-core` operations.
#[derive(Debug, Error)]
pub enum MerchCoreError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("PNG error: {0}")]
    Png(String),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Archive error: {0}")]
    Archive(String),
}
