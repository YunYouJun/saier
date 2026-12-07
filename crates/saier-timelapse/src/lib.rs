//! Procreate-style commit-driven background timelapse + ultra-compact trajectory recorder.

pub mod recorder;
pub mod trajectory;

pub use recorder::{
    ExportVideoReport, TimelapseConfig, TimelapseError, TimelapseFrame, TimelapseRecorder,
    TimelapseStats,
};
pub use trajectory::{RecordedStroke, TrajectoryPointDelta, TrajectoryRecorder, TrajectoryStats};
