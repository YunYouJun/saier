//! Dual-track command engine, live stroke session, history DAG, and MVCC 3-way tile merge.

pub mod command;
pub mod error;
pub mod merge;
pub mod session;
pub mod store;

pub use command::{
    AuthorKind, CommitId, KernelCommand, NodeKind, NodePropsPatch, StrokeMeta, TileDelta, TreeOp,
    VectorOp,
};
pub use error::CommandError;
pub use merge::{merge_proposal, MergeReport, MergeStrategy};
pub use session::LiveStrokeSession;
pub use store::{CommitNode, CommitObserver, DocumentStore, StoreCounters};
