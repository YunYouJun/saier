use saier_scene::{NodeId, TileCoord};
use thiserror::Error;

use crate::command::CommitId;

/// Errors produced by [`crate::DocumentStore`], [`crate::LiveStrokeSession`], and merge operations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum CommandError {
    #[error("branch not found: {0}")]
    BranchNotFound(String),

    #[error("branch already exists: {0}")]
    BranchAlreadyExists(String),

    #[error("cannot delete the main branch")]
    CannotDeleteMainBranch,

    #[error("scene node not found: {0:?}")]
    NodeNotFound(NodeId),

    #[error("scene node already exists: {0:?}")]
    NodeAlreadyExists(NodeId),

    #[error("invalid node kind for {id:?}: expected {expected}")]
    InvalidNodeKind { id: NodeId, expected: &'static str },

    #[error("invalid parent node: {0:?}")]
    InvalidParent(NodeId),

    #[error("cannot delete root node")]
    CannotDeleteRoot,

    #[error("merge conflict on layer {layer_id:?} across {} tile(s)", conflicting_tiles.len())]
    MergeConflict {
        layer_id: NodeId,
        conflicting_tiles: Vec<TileCoord>,
    },

    #[error("nothing to undo on branch: {0}")]
    NothingToUndo(String),

    #[error("nothing to redo on branch: {0}")]
    NothingToRedo(String),

    #[error("commit not found on branch primary chain: {0:?}")]
    CommitNotFound(CommitId),
}
