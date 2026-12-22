use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use saier_scene::{
    clamp_watercolor_fringe_radius, compute_tile_bounds, ColorProfile, DocumentSnapshot,
    ImpastoLighting, LayerBlendSpace, NodeContent, NodeId, PrintTemplateSpec, Rect, RevisionId,
    SceneNode, SemanticMeta, TileCoord, TileEvictionReport, TileId, TilePool, TilePoolBudget,
    TilePoolStats, VectorStroke, DEFAULT_WATERCOLOR_FRINGE_RADIUS,
};

use crate::command::{
    AuthorKind, CommitId, KernelCommand, NodeKind, NodePropsPatch, TreeOp, VectorOp,
};
use crate::error::CommandError;
use crate::merge::{merge_proposal, MergeReport, MergeStrategy};

/// Observer notified after a commit is appended to [`DocumentStore`].
pub trait CommitObserver: Send + Sync {
    fn on_commit(
        &self,
        branch: &str,
        commit_id: CommitId,
        author: &AuthorKind,
        snapshot: &DocumentSnapshot,
        pool: &TilePool,
    );
}

/// Monotonic id counters exported for persistence round-trips.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct StoreCounters {
    pub next_commit_id: u64,
    pub next_node_id: u64,
    pub next_stroke_id: u64,
    pub next_revision_id: u64,
}

/// Immutable commit node in the History DAG.
#[derive(Clone, Debug)]
pub struct CommitNode {
    pub id: CommitId,
    pub parent: Option<CommitId>,
    pub second_parent: Option<CommitId>,
    pub label: String,
    pub author: AuthorKind,
    pub command: KernelCommand,
    pub snapshot: DocumentSnapshot,
}

/// Central document state machine managing the TilePool, History DAG, branches, and Undo/Redo.
#[derive(Clone)]
pub struct DocumentStore {
    pool: TilePool,
    commits: HashMap<CommitId, CommitNode>,
    branches: BTreeMap<String, CommitId>,
    redo_stacks: HashMap<String, Vec<CommitId>>,
    observers: Vec<Arc<dyn CommitObserver>>,
    observers_paused: bool,
    next_commit_id: u64,
    next_node_id: u64,
    next_stroke_id: u64,
    next_revision_id: u64,
}

impl std::fmt::Debug for DocumentStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentStore")
            .field("pool_len", &self.pool.len())
            .field("commit_count", &self.commits.len())
            .field("branches", &self.branches)
            .field("observers_len", &self.observers.len())
            .finish()
    }
}

impl DocumentStore {
    /// Creates a new document store initialized with a `"main"` branch at commit `0`.
    #[must_use]
    pub fn new(width: u32, height: u32, color_profile: ColorProfile) -> Self {
        Self::new_with_layer_blend_space(width, height, color_profile, LayerBlendSpace::default())
    }

    /// Creates a document with the layer blending space required by its source format.
    #[must_use]
    pub fn new_with_layer_blend_space(
        width: u32,
        height: u32,
        color_profile: ColorProfile,
        layer_blend_space: LayerBlendSpace,
    ) -> Self {
        let mut snapshot = DocumentSnapshot::new_empty(width, height, color_profile);
        snapshot.layer_blend_space = layer_blend_space;
        let root_commit = CommitId(0);
        let commit_node = CommitNode {
            id: root_commit,
            parent: None,
            second_parent: None,
            label: "Initialize document".to_owned(),
            author: AuthorKind::Human,
            command: KernelCommand::Transaction {
                label: "Initialize document".to_owned(),
                author: AuthorKind::Human,
                commands: Vec::new(),
            },
            snapshot,
        };

        let mut commits = HashMap::new();
        commits.insert(root_commit, commit_node);

        let mut branches = BTreeMap::new();
        branches.insert("main".to_owned(), root_commit);

        Self {
            pool: TilePool::new(),
            commits,
            branches,
            redo_stacks: HashMap::new(),
            observers: Vec::new(),
            observers_paused: false,
            next_commit_id: 1,
            next_node_id: 1,
            next_stroke_id: 1,
            next_revision_id: 1,
        }
    }

    /// Reconstructs a [`DocumentStore`] from persisted storage state.
    #[must_use]
    pub fn from_persisted(
        pool: TilePool,
        commits: HashMap<CommitId, CommitNode>,
        branches: BTreeMap<String, CommitId>,
        counters: StoreCounters,
    ) -> Self {
        Self {
            pool,
            commits,
            branches,
            redo_stacks: HashMap::new(),
            observers: Vec::new(),
            observers_paused: false,
            next_commit_id: counters.next_commit_id,
            next_node_id: counters.next_node_id,
            next_stroke_id: counters.next_stroke_id,
            next_revision_id: counters.next_revision_id,
        }
    }

    /// Registers a commit observer (e.g., Procreate-style timelapse recorder).
    pub fn add_observer(&mut self, observer: Arc<dyn CommitObserver>) {
        self.observers.push(observer);
    }

    /// Temporarily pauses or resumes notifying registered [`CommitObserver`]s on commit.
    pub fn set_observers_paused(&mut self, paused: bool) {
        self.observers_paused = paused;
    }

    /// Returns monotonic id counters for persistence.
    #[must_use]
    pub const fn counters(&self) -> StoreCounters {
        StoreCounters {
            next_commit_id: self.next_commit_id,
            next_node_id: self.next_node_id,
            next_stroke_id: self.next_stroke_id,
            next_revision_id: self.next_revision_id,
        }
    }

    /// Iterates over all commits in the History DAG.
    pub fn all_commits(&self) -> impl Iterator<Item = &CommitNode> {
        self.commits.values()
    }

    /// Returns active branch heads.
    #[must_use]
    pub const fn branch_heads(&self) -> &BTreeMap<String, CommitId> {
        &self.branches
    }

    /// Allocates a monotonic [`NodeId`].
    pub fn alloc_node_id(&mut self) -> NodeId {
        let id = NodeId(self.next_node_id);
        self.next_node_id += 1;
        id
    }

    /// Allocates a monotonic vector stroke id.
    pub fn alloc_stroke_id(&mut self) -> u64 {
        let id = self.next_stroke_id;
        self.next_stroke_id += 1;
        id
    }

    /// Read-only access to the CoW [`TilePool`].
    #[must_use]
    pub const fn pool(&self) -> &TilePool {
        &self.pool
    }

    /// Mutable access to the CoW [`TilePool`].
    pub fn pool_mut(&mut self) -> &mut TilePool {
        &mut self.pool
    }

    /// Lists active branch names.
    #[must_use]
    pub fn branches(&self) -> Vec<String> {
        self.branches.keys().cloned().collect()
    }

    /// Returns the head [`CommitId`] of `branch`.
    pub fn head_commit_id(&self, branch: &str) -> Result<CommitId, CommandError> {
        self.branches
            .get(branch)
            .copied()
            .ok_or_else(|| CommandError::BranchNotFound(branch.to_owned()))
    }

    /// Looks up a [`CommitNode`] by [`CommitId`].
    #[must_use]
    pub fn commit_node(&self, id: CommitId) -> Option<&CommitNode> {
        self.commits.get(&id)
    }

    /// Returns an O(1) cloned [`DocumentSnapshot`] at `branch`'s current head.
    pub fn snapshot(&self, branch: &str) -> Result<DocumentSnapshot, CommandError> {
        let head = self.head_commit_id(branch)?;
        Ok(self.commits[&head].snapshot.clone())
    }

    /// Creates a new branch pointing to the current head of `from_branch`.
    pub fn create_branch(
        &mut self,
        name: impl Into<String>,
        from_branch: &str,
    ) -> Result<CommitId, CommandError> {
        let name = name.into();
        if self.branches.contains_key(&name) {
            return Err(CommandError::BranchAlreadyExists(name));
        }
        let head = self.head_commit_id(from_branch)?;
        self.branches.insert(name, head);
        Ok(head)
    }

    /// Discards a non-main branch (such as a rejected AI proposal).
    pub fn discard_branch(&mut self, name: &str) -> Result<(), CommandError> {
        if name == "main" {
            return Err(CommandError::CannotDeleteMainBranch);
        }
        if self.branches.remove(name).is_none() {
            return Err(CommandError::BranchNotFound(name.to_owned()));
        }
        self.redo_stacks.remove(name);
        Ok(())
    }

    /// Applies `command` to `branch` and appends a commit to the History DAG.
    pub fn commit(
        &mut self,
        branch: &str,
        label: impl Into<String>,
        author: AuthorKind,
        command: KernelCommand,
    ) -> Result<CommitId, CommandError> {
        self.commit_with_second_parent(branch, label, author, command, None)
    }

    pub(crate) fn commit_with_second_parent(
        &mut self,
        branch: &str,
        label: impl Into<String>,
        author: AuthorKind,
        command: KernelCommand,
        second_parent: Option<CommitId>,
    ) -> Result<CommitId, CommandError> {
        let parent_id = self.head_commit_id(branch)?;
        let mut next_snapshot = self.commits[&parent_id].snapshot.clone();
        self.apply_command(&mut next_snapshot, &command)?;

        next_snapshot.revision_id = RevisionId(self.next_revision_id);
        self.next_revision_id += 1;

        let commit_id = CommitId(self.next_commit_id);
        self.next_commit_id += 1;

        let node = CommitNode {
            id: commit_id,
            parent: Some(parent_id),
            second_parent,
            label: label.into(),
            author: author.clone(),
            command,
            snapshot: next_snapshot.clone(),
        };

        self.commits.insert(commit_id, node);
        self.branches.insert(branch.to_owned(), commit_id);
        if let Some(redo) = self.redo_stacks.get_mut(branch) {
            redo.clear();
        }
        if !self.observers_paused {
            for observer in &self.observers {
                observer.on_commit(branch, commit_id, &author, &next_snapshot, &self.pool);
            }
        }
        self.enforce_tile_budget_if_needed();
        Ok(commit_id)
    }

    /// Squashes all linear primary-parent commits made on `branch` strictly after `base_commit`
    /// into a single [`KernelCommand::Transaction`] commit and notifies observers once (unless paused).
    /// Returns `Ok(None)` if `branch` is still at `base_commit`.
    pub fn squash_branch_commits_since(
        &mut self,
        branch: &str,
        base_commit: CommitId,
        label: impl Into<String>,
        author: AuthorKind,
    ) -> Result<Option<(CommitId, Vec<CommitId>)>, CommandError> {
        let head = self.head_commit_id(branch)?;
        if head == base_commit {
            return Ok(None);
        }

        let mut chain_rev = Vec::new();
        let mut cursor = Some(head);
        let mut reached_base = false;
        while let Some(cid) = cursor {
            if cid == base_commit {
                reached_base = true;
                break;
            }
            let node = self
                .commits
                .get(&cid)
                .ok_or(CommandError::CommitNotFound(cid))?;
            chain_rev.push(cid);
            cursor = node.parent;
        }
        if !reached_base {
            return Err(CommandError::CommitNotFound(base_commit));
        }

        chain_rev.reverse();
        let replaced_ids = chain_rev;
        let commands: Vec<KernelCommand> = replaced_ids
            .iter()
            .map(|cid| self.commits[cid].command.clone())
            .collect();
        let mut final_snapshot = self.commits[&head].snapshot.clone();
        final_snapshot.revision_id = RevisionId(self.next_revision_id);
        self.next_revision_id += 1;

        let squashed_id = CommitId(self.next_commit_id);
        self.next_commit_id += 1;

        let label_str = label.into();
        let squashed_node = CommitNode {
            id: squashed_id,
            parent: Some(base_commit),
            second_parent: None,
            label: label_str.clone(),
            author: author.clone(),
            command: KernelCommand::Transaction {
                label: label_str,
                author: author.clone(),
                commands,
            },
            snapshot: final_snapshot.clone(),
        };

        let protected = self.collect_protected_commits(branch);
        for cid in &replaced_ids {
            if !protected.contains(cid) {
                self.commits.remove(cid);
            }
        }

        self.commits.insert(squashed_id, squashed_node);
        self.branches.insert(branch.to_owned(), squashed_id);
        if let Some(redo) = self.redo_stacks.get_mut(branch) {
            redo.clear();
        }
        if !self.observers_paused {
            for observer in &self.observers {
                observer.on_commit(branch, squashed_id, &author, &final_snapshot, &self.pool);
            }
        }
        self.gc_unreferenced_pool_tiles();
        self.enforce_tile_budget_if_needed();
        Ok(Some((squashed_id, replaced_ids)))
    }

    /// Rolls back `branch` to `target_commit` and removes intermediate commits created strictly after it.
    pub fn rollback_branch_to(
        &mut self,
        branch: &str,
        target_commit: CommitId,
    ) -> Result<(), CommandError> {
        let head = self.head_commit_id(branch)?;
        if head == target_commit {
            return Ok(());
        }

        let mut to_remove = Vec::new();
        let mut cursor = Some(head);
        let mut reached_target = false;
        while let Some(cid) = cursor {
            if cid == target_commit {
                reached_target = true;
                break;
            }
            let node = self
                .commits
                .get(&cid)
                .ok_or(CommandError::CommitNotFound(cid))?;
            to_remove.push(cid);
            cursor = node.parent;
        }
        if !reached_target {
            return Err(CommandError::CommitNotFound(target_commit));
        }

        let protected = self.collect_protected_commits(branch);
        self.branches.insert(branch.to_owned(), target_commit);
        if let Some(redo) = self.redo_stacks.get_mut(branch) {
            redo.clear();
        }
        for cid in to_remove {
            if !protected.contains(&cid) {
                self.commits.remove(&cid);
            }
        }
        self.gc_unreferenced_pool_tiles();
        self.enforce_tile_budget_if_needed();
        Ok(())
    }

    fn collect_protected_commits(&self, excluding_branch: &str) -> HashSet<CommitId> {
        let mut protected = HashSet::new();
        let mut stack: Vec<CommitId> = self
            .branches
            .iter()
            .filter(|(b, _)| b.as_str() != excluding_branch)
            .map(|(_, &cid)| cid)
            .chain(self.redo_stacks.values().flatten().copied())
            .collect();
        while let Some(cid) = stack.pop() {
            if !protected.insert(cid) {
                continue;
            }
            if let Some(node) = self.commits.get(&cid) {
                if let Some(p) = node.parent {
                    stack.push(p);
                }
                if let Some(p2) = node.second_parent {
                    stack.push(p2);
                }
            }
        }
        protected
    }

    /// Moves `branch` back one commit along its primary parent chain.
    pub fn undo(&mut self, branch: &str) -> Result<CommitId, CommandError> {
        let head = self.head_commit_id(branch)?;
        let parent = self.commits[&head]
            .parent
            .ok_or_else(|| CommandError::NothingToUndo(branch.to_owned()))?;
        self.redo_stacks
            .entry(branch.to_owned())
            .or_default()
            .push(head);
        self.branches.insert(branch.to_owned(), parent);
        self.enforce_tile_budget_if_needed();
        Ok(parent)
    }

    /// Returns `true` if `branch` currently has at least one commit available to redo.
    #[must_use]
    pub fn can_redo(&self, branch: &str) -> bool {
        self.redo_stacks
            .get(branch)
            .is_some_and(|stack| !stack.is_empty())
    }

    /// Clones the current redo stack for `branch` (used to preserve redo history across atomic rollbacks).
    #[must_use]
    pub fn snapshot_redo_stack(&self, branch: &str) -> Vec<CommitId> {
        self.redo_stacks.get(branch).cloned().unwrap_or_default()
    }

    /// Restores a previously snapshotted redo stack for `branch`.
    pub fn restore_redo_stack(&mut self, branch: &str, stack: Vec<CommitId>) {
        if stack.is_empty() {
            self.redo_stacks.remove(branch);
        } else {
            self.redo_stacks.insert(branch.to_owned(), stack);
        }
    }

    /// Re-applies the most recently undone commit on `branch`.
    pub fn redo(&mut self, branch: &str) -> Result<CommitId, CommandError> {
        if !self.branches.contains_key(branch) {
            return Err(CommandError::BranchNotFound(branch.to_owned()));
        }
        let next = self
            .redo_stacks
            .get_mut(branch)
            .and_then(Vec::pop)
            .ok_or_else(|| CommandError::NothingToRedo(branch.to_owned()))?;
        self.branches.insert(branch.to_owned(), next);
        self.enforce_tile_budget_if_needed();
        Ok(next)
    }

    /// Updates the memory and disk spill budget for the underlying [`TilePool`] and enforces it.
    pub fn set_tile_pool_budget(&mut self, budget: TilePoolBudget) -> TileEvictionReport {
        self.pool.set_budget(budget);
        self.enforce_tile_budget()
    }

    /// Returns live residency/compression/spill telemetry for the underlying [`TilePool`].
    #[must_use]
    pub fn tile_pool_stats(&self) -> TilePoolStats {
        self.pool.stats()
    }

    /// Compresses and/or spills cold historical tiles while pinning all active branch heads in RAM.
    pub fn enforce_tile_budget(&self) -> TileEvictionReport {
        let mut pinned = HashSet::new();
        for &head_id in self.branches.values() {
            if let Some(node) = self.commits.get(&head_id) {
                node.snapshot.collect_live_tile_ids(&mut pinned);
            }
        }
        self.pool.enforce_budget(&pinned)
    }

    fn enforce_tile_budget_if_needed(&self) {
        if self.pool.needs_budget_enforcement() {
            let _ = self.enforce_tile_budget();
        }
    }

    /// Performs a tile-granularity 3-way merge from `proposal_branch` into `target_branch`.
    pub fn merge_proposal(
        &mut self,
        proposal_branch: &str,
        target_branch: &str,
        strategy: MergeStrategy,
    ) -> Result<MergeReport, CommandError> {
        merge_proposal(self, proposal_branch, target_branch, strategy)
    }

    /// Garbage-collects tiles in the pool not referenced by any commit currently in `self.commits`.
    fn gc_unreferenced_pool_tiles(&mut self) -> usize {
        let mut live_tiles = HashSet::new();
        for node in self.commits.values() {
            node.snapshot.collect_live_tile_ids(&mut live_tiles);
        }
        self.pool.gc(&live_tiles)
    }

    /// Garbage-collects tiles not referenced by any commit reachable from active
    /// branch heads or undo/redo stacks.
    pub fn gc_unreachable_tiles(&mut self) -> usize {
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();

        for &head in self.branches.values() {
            if visited.insert(head) {
                queue.push_back(head);
            }
        }
        for stack in self.redo_stacks.values() {
            for &commit_id in stack {
                if visited.insert(commit_id) {
                    queue.push_back(commit_id);
                }
            }
        }

        let mut live_tiles = HashSet::new();
        while let Some(cid) = queue.pop_front() {
            if let Some(node) = self.commits.get(&cid) {
                node.snapshot.collect_live_tile_ids(&mut live_tiles);
                if let Some(p) = node.parent {
                    if visited.insert(p) {
                        queue.push_back(p);
                    }
                }
                if let Some(p2) = node.second_parent {
                    if visited.insert(p2) {
                        queue.push_back(p2);
                    }
                }
            }
        }

        // Prune unreachable commits as well so they don't accumulate indefinitely.
        self.commits.retain(|id, _| visited.contains(id));
        self.pool.gc(&live_tiles)
    }

    fn apply_command(
        &mut self,
        snapshot: &mut DocumentSnapshot,
        command: &KernelCommand,
    ) -> Result<(), CommandError> {
        let mut nodes = (*snapshot.nodes).clone();
        let mut canvas_size = snapshot.canvas_size;
        let mut dpi = snapshot.dpi;
        let mut color_profile = snapshot.color_profile;
        let mut impasto_lighting = snapshot.impasto_lighting;
        let mut print_template = snapshot.print_template.clone();
        self.apply_command_to_map(
            &mut nodes,
            snapshot.root_id,
            &mut canvas_size,
            &mut dpi,
            &mut color_profile,
            &mut impasto_lighting,
            &mut print_template,
            command,
        )?;
        snapshot.nodes = Arc::new(nodes);
        snapshot.canvas_size = canvas_size;
        snapshot.dpi = dpi;
        snapshot.color_profile = color_profile;
        snapshot.impasto_lighting = impasto_lighting;
        snapshot.print_template = print_template;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_command_to_map(
        &mut self,
        nodes: &mut BTreeMap<NodeId, Arc<SceneNode>>,
        root_id: NodeId,
        canvas_size: &mut (u32, u32),
        dpi: &mut f32,
        color_profile: &mut ColorProfile,
        impasto_lighting: &mut ImpastoLighting,
        print_template: &mut Option<PrintTemplateSpec>,
        command: &KernelCommand,
    ) -> Result<(), CommandError> {
        match command {
            KernelCommand::PatchRasterTiles {
                layer_id, deltas, ..
            } => {
                let existing = nodes
                    .get(layer_id)
                    .ok_or(CommandError::NodeNotFound(*layer_id))?;
                let mut updated = (**existing).clone();
                let tiles_arc = match &mut updated.content {
                    NodeContent::Raster { tiles } => tiles,
                    _ => {
                        return Err(CommandError::InvalidNodeKind {
                            id: *layer_id,
                            expected: "Raster",
                        });
                    }
                };
                let mut tile_map = (**tiles_arc).clone();
                for delta in deltas {
                    match delta.after {
                        Some(tile_id) => {
                            tile_map.insert(delta.coord, tile_id);
                        }
                        None => {
                            tile_map.remove(&delta.coord);
                        }
                    }
                }
                updated.bounds = compute_tile_bounds(&tile_map);
                *tiles_arc = Arc::new(tile_map);
                nodes.insert(*layer_id, Arc::new(updated));
            }
            KernelCommand::PatchLayerMaskTiles { layer_id, deltas } => {
                let existing = nodes
                    .get(layer_id)
                    .ok_or(CommandError::NodeNotFound(*layer_id))?;
                let mut updated = (**existing).clone();
                let mut mask_map = updated
                    .mask_tiles
                    .as_ref()
                    .map(|m| (**m).clone())
                    .unwrap_or_default();
                for delta in deltas {
                    match delta.after {
                        Some(tile_id) => {
                            mask_map.insert(delta.coord, tile_id);
                        }
                        None => {
                            mask_map.remove(&delta.coord);
                        }
                    }
                }
                updated.mask_tiles = Some(Arc::new(mask_map));
                nodes.insert(*layer_id, Arc::new(updated));
            }
            KernelCommand::PatchLayerMediaTiles { layer_id, deltas } => {
                let existing = nodes
                    .get(layer_id)
                    .ok_or(CommandError::NodeNotFound(*layer_id))?;
                let mut updated = (**existing).clone();
                let mut media_map = updated
                    .media_tiles
                    .as_ref()
                    .map(|m| (**m).clone())
                    .unwrap_or_default();
                for delta in deltas {
                    match delta.after {
                        Some(tile_id) => {
                            media_map.insert(delta.coord, tile_id);
                        }
                        None => {
                            media_map.remove(&delta.coord);
                        }
                    }
                }
                updated.media_tiles = if media_map.is_empty() {
                    None
                } else {
                    Some(Arc::new(media_map))
                };
                nodes.insert(*layer_id, Arc::new(updated));
            }
            KernelCommand::MutateVectorStrokes {
                layer_id,
                ops,
                tile_deltas,
            } => {
                let existing = nodes
                    .get(layer_id)
                    .ok_or(CommandError::NodeNotFound(*layer_id))?;
                let mut updated = (**existing).clone();
                let (strokes_arc, cached_arc) = match &mut updated.content {
                    NodeContent::Vector {
                        strokes,
                        cached_tiles,
                    } => (strokes, cached_tiles),
                    _ => {
                        return Err(CommandError::InvalidNodeKind {
                            id: *layer_id,
                            expected: "Vector",
                        });
                    }
                };

                let mut strokes = (**strokes_arc).clone();
                for op in ops {
                    match op {
                        VectorOp::AddStroke(stroke) => {
                            if stroke.id >= self.next_stroke_id {
                                self.next_stroke_id = stroke.id + 1;
                            }
                            strokes.push(stroke.clone());
                        }
                        VectorOp::RemoveStroke { stroke_id } => {
                            strokes.retain(|s| s.id != *stroke_id);
                        }
                        VectorOp::ReplaceStroke(stroke) => {
                            if let Some(slot) = strokes.iter_mut().find(|s| s.id == stroke.id) {
                                *slot = stroke.clone();
                            } else {
                                strokes.push(stroke.clone());
                            }
                        }
                    }
                }

                let mut tile_map = (**cached_arc).clone();
                for delta in tile_deltas {
                    match delta.after {
                        Some(tile_id) => {
                            tile_map.insert(delta.coord, tile_id);
                        }
                        None => {
                            tile_map.remove(&delta.coord);
                        }
                    }
                }

                updated.bounds = compute_vector_bounds(&strokes, &tile_map);
                *strokes_arc = Arc::new(strokes);
                *cached_arc = Arc::new(tile_map);
                nodes.insert(*layer_id, Arc::new(updated));
            }
            KernelCommand::MutateSceneTree(tree_op) => {
                self.apply_tree_op(nodes, root_id, tree_op)?;
            }
            KernelCommand::SetCanvasSize { width, height } => {
                *canvas_size = ((*width).max(1), (*height).max(1));
            }
            KernelCommand::SetCanvasDpi { dpi: next_dpi } => {
                *dpi = if next_dpi.is_finite() {
                    next_dpi.clamp(1.0, 2400.0)
                } else {
                    300.0
                };
            }
            KernelCommand::SetColorProfile {
                color_profile: next_profile,
            } => {
                *color_profile = *next_profile;
            }
            KernelCommand::SetImpastoLighting { lighting } => {
                *impasto_lighting = lighting.sanitized();
            }
            KernelCommand::SetPrintTemplate { template } => {
                *print_template = template.as_ref().map(PrintTemplateSpec::sanitized);
            }
            KernelCommand::Transaction { commands, .. } => {
                for cmd in commands {
                    self.apply_command_to_map(
                        nodes,
                        root_id,
                        canvas_size,
                        dpi,
                        color_profile,
                        impasto_lighting,
                        print_template,
                        cmd,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn apply_tree_op(
        &mut self,
        nodes: &mut BTreeMap<NodeId, Arc<SceneNode>>,
        root_id: NodeId,
        op: &TreeOp,
    ) -> Result<(), CommandError> {
        match op {
            TreeOp::CreateNode {
                id,
                parent,
                index,
                name,
                kind,
                semantic,
            } => {
                if nodes.contains_key(id) {
                    return Err(CommandError::NodeAlreadyExists(*id));
                }
                let parent_arc = nodes
                    .get(parent)
                    .ok_or(CommandError::InvalidParent(*parent))?;
                if !matches!(parent_arc.content, NodeContent::Group) {
                    return Err(CommandError::InvalidParent(*parent));
                }

                if id.0 >= self.next_node_id {
                    self.next_node_id = id.0 + 1;
                }

                let mut parent_node = (**parent_arc).clone();
                let insert_at = index.map_or(parent_node.children.len(), |idx| {
                    idx.min(parent_node.children.len())
                });
                parent_node.children.insert(insert_at, *id);
                nodes.insert(*parent, Arc::new(parent_node));

                let content = match kind {
                    NodeKind::Group => NodeContent::Group,
                    NodeKind::Raster => NodeContent::Raster {
                        tiles: Arc::new(BTreeMap::new()),
                    },
                    NodeKind::Vector => NodeContent::Vector {
                        strokes: Arc::new(Vec::new()),
                        cached_tiles: Arc::new(BTreeMap::new()),
                    },
                    NodeKind::Adjustment(spec) => NodeContent::Adjustment(spec.clone()),
                    NodeKind::Text(spec) => NodeContent::Text {
                        spec: spec.clone(),
                        cached_tiles: Arc::new(BTreeMap::new()),
                    },
                    NodeKind::Ruler(spec) => NodeContent::Ruler(spec.clone()),
                };

                let new_node = SceneNode {
                    id: *id,
                    name: name.clone(),
                    parent: Some(*parent),
                    children: Vec::new(),
                    visible: true,
                    opacity: 1.0,
                    blend_mode: saier_scene::BlendMode::Normal,
                    clipping_mask: false,
                    lock_alpha: false,
                    transform: saier_scene::Affine2D::IDENTITY,
                    bounds: Rect::EMPTY,
                    mask_tiles: None,
                    media_tiles: None,
                    mask_enabled: true,
                    watercolor_fringe: 0.0,
                    watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
                    locked: false,
                    selection_source: false,
                    paper_texture: None,
                    semantic: semantic.clone(),
                    content,
                };
                nodes.insert(*id, Arc::new(new_node));
            }
            TreeOp::DeleteNode { node_id } => {
                if *node_id == root_id {
                    return Err(CommandError::CannotDeleteRoot);
                }
                let target = nodes
                    .get(node_id)
                    .ok_or(CommandError::NodeNotFound(*node_id))?
                    .clone();
                if let Some(parent_id) = target.parent {
                    if let Some(parent_arc) = nodes.get(&parent_id) {
                        let mut parent = (**parent_arc).clone();
                        parent.children.retain(|c| c != node_id);
                        nodes.insert(parent_id, Arc::new(parent));
                    }
                }
                remove_subtree(nodes, *node_id);
            }
            TreeOp::ReorderNode {
                node_id,
                new_parent,
                new_index,
            } => {
                if *node_id == root_id {
                    return Err(CommandError::CannotDeleteRoot);
                }
                if *node_id == *new_parent {
                    return Err(CommandError::InvalidParent(*new_parent));
                }
                let existing = nodes
                    .get(node_id)
                    .ok_or(CommandError::NodeNotFound(*node_id))?
                    .clone();
                let parent_arc = nodes
                    .get(new_parent)
                    .ok_or(CommandError::InvalidParent(*new_parent))?;
                if !matches!(parent_arc.content, NodeContent::Group) {
                    return Err(CommandError::InvalidParent(*new_parent));
                }
                let mut visited = HashSet::new();
                let mut ancestor = Some(*new_parent);
                while let Some(aid) = ancestor {
                    if aid == *node_id || !visited.insert(aid) {
                        return Err(CommandError::InvalidParent(*new_parent));
                    }
                    ancestor = nodes.get(&aid).and_then(|n| n.parent);
                }

                if let Some(old_parent_id) = existing.parent {
                    if let Some(old_parent_arc) = nodes.get(&old_parent_id) {
                        let mut old_parent = (**old_parent_arc).clone();
                        old_parent.children.retain(|c| c != node_id);
                        nodes.insert(old_parent_id, Arc::new(old_parent));
                    }
                }

                let target_parent_arc = nodes
                    .get(new_parent)
                    .ok_or(CommandError::InvalidParent(*new_parent))?;
                let mut target_parent = (**target_parent_arc).clone();
                let idx = (*new_index).min(target_parent.children.len());
                target_parent.children.insert(idx, *node_id);
                nodes.insert(*new_parent, Arc::new(target_parent));

                let mut updated = (*existing).clone();
                updated.parent = Some(*new_parent);
                nodes.insert(*node_id, Arc::new(updated));
            }
            TreeOp::SetNodeProps { node_id, patch } => {
                let existing = nodes
                    .get(node_id)
                    .ok_or(CommandError::NodeNotFound(*node_id))?;
                let mut updated = (**existing).clone();
                apply_props_patch(&mut updated, patch);
                nodes.insert(*node_id, Arc::new(updated));
            }
            TreeOp::SetSemantic { node_id, semantic } => {
                let existing = nodes
                    .get(node_id)
                    .ok_or(CommandError::NodeNotFound(*node_id))?;
                let mut updated = (**existing).clone();
                updated.semantic = semantic.clone();
                nodes.insert(*node_id, Arc::new(updated));
            }
            TreeOp::SetLayerMask {
                node_id,
                enabled,
                clear_mask,
                init_fill_tiles,
            } => {
                let existing = nodes
                    .get(node_id)
                    .ok_or(CommandError::NodeNotFound(*node_id))?;
                let mut updated = (**existing).clone();
                updated.mask_enabled = *enabled;
                if *clear_mask {
                    updated.mask_tiles = None;
                } else if let Some(fill_tiles) = init_fill_tiles {
                    updated.mask_tiles = Some(Arc::new(fill_tiles.iter().copied().collect()));
                }
                nodes.insert(*node_id, Arc::new(updated));
            }
            TreeOp::SetAdjustmentSpec { node_id, spec } => {
                let existing = nodes
                    .get(node_id)
                    .ok_or(CommandError::NodeNotFound(*node_id))?;
                let mut updated = (**existing).clone();
                match &mut updated.content {
                    NodeContent::Adjustment(existing_spec) => {
                        *existing_spec = spec.clone();
                    }
                    _ => {
                        return Err(CommandError::InvalidNodeKind {
                            id: *node_id,
                            expected: "Adjustment",
                        });
                    }
                }
                nodes.insert(*node_id, Arc::new(updated));
            }
            TreeOp::SetTextSpec {
                node_id,
                spec,
                tile_deltas,
            } => {
                let existing = nodes
                    .get(node_id)
                    .ok_or(CommandError::NodeNotFound(*node_id))?;
                let mut updated = (**existing).clone();
                match &mut updated.content {
                    NodeContent::Text {
                        spec: existing_spec,
                        cached_tiles,
                    } => {
                        *existing_spec = spec.clone();
                        let mut tile_map = (**cached_tiles).clone();
                        for delta in tile_deltas {
                            match delta.after {
                                Some(tid) => {
                                    tile_map.insert(delta.coord, tid);
                                }
                                None => {
                                    tile_map.remove(&delta.coord);
                                }
                            }
                        }
                        updated.bounds = compute_tile_bounds(&tile_map);
                        *cached_tiles = Arc::new(tile_map);
                    }
                    _ => {
                        return Err(CommandError::InvalidNodeKind {
                            id: *node_id,
                            expected: "Text",
                        });
                    }
                }
                nodes.insert(*node_id, Arc::new(updated));
            }
            TreeOp::SetRulerSpec { node_id, spec } => {
                let existing = nodes
                    .get(node_id)
                    .ok_or(CommandError::NodeNotFound(*node_id))?;
                let mut updated = (**existing).clone();
                match &mut updated.content {
                    NodeContent::Ruler(existing_spec) => {
                        *existing_spec = spec.clone();
                    }
                    _ => {
                        return Err(CommandError::InvalidNodeKind {
                            id: *node_id,
                            expected: "Ruler",
                        });
                    }
                }
                nodes.insert(*node_id, Arc::new(updated));
            }
        }
        Ok(())
    }
}

fn remove_subtree(nodes: &mut BTreeMap<NodeId, Arc<SceneNode>>, node_id: NodeId) {
    if let Some(node) = nodes.remove(&node_id) {
        for child_id in &node.children {
            remove_subtree(nodes, *child_id);
        }
    }
}

fn apply_props_patch(node: &mut SceneNode, patch: &NodePropsPatch) {
    if let Some(name) = &patch.name {
        node.name = name.clone();
    }
    if let Some(visible) = patch.visible {
        node.visible = visible;
    }
    if let Some(opacity) = patch.opacity {
        node.opacity = opacity.clamp(0.0, 1.0);
    }
    if let Some(blend_mode) = patch.blend_mode {
        node.blend_mode = blend_mode;
    }
    if let Some(clipping_mask) = patch.clipping_mask {
        node.clipping_mask = clipping_mask;
    }
    if let Some(lock_alpha) = patch.lock_alpha {
        node.lock_alpha = lock_alpha;
    }
    if let Some(transform) = patch.transform {
        node.transform = transform;
    }
    if let Some(watercolor_fringe) = patch.watercolor_fringe {
        node.watercolor_fringe = watercolor_fringe.clamp(0.0, 1.0);
    }
    if let Some(radius) = patch.watercolor_fringe_radius {
        node.watercolor_fringe_radius = clamp_watercolor_fringe_radius(radius);
    }
    if let Some(locked) = patch.locked {
        node.locked = locked;
    }
    if let Some(selection_source) = patch.selection_source {
        node.selection_source = selection_source;
    }
    if let Some(paper_texture) = &patch.paper_texture {
        node.paper_texture = paper_texture.clone();
    }
}

fn compute_vector_bounds(strokes: &[VectorStroke], tiles: &BTreeMap<TileCoord, TileId>) -> Rect {
    let mut bounds = compute_tile_bounds(tiles);
    for stroke in strokes {
        let pad = stroke.width * 0.5 + 1.0;
        for pt in stroke.points.iter() {
            bounds = bounds.union(Rect {
                x: pt.x - pad,
                y: pt.y - pad,
                width: pad * 2.0,
                height: pad * 2.0,
            });
        }
    }
    bounds
}

/// Computes a [`NodePropsPatch`] capturing properties that differ between `before` and `after`.
pub(crate) fn diff_node_props(before: &SceneNode, after: &SceneNode) -> Option<NodePropsPatch> {
    let patch = NodePropsPatch {
        name: (before.name != after.name).then(|| after.name.clone()),
        visible: (before.visible != after.visible).then_some(after.visible),
        opacity: ((before.opacity - after.opacity).abs() > f32::EPSILON).then_some(after.opacity),
        blend_mode: (before.blend_mode != after.blend_mode).then_some(after.blend_mode),
        clipping_mask: (before.clipping_mask != after.clipping_mask).then_some(after.clipping_mask),
        lock_alpha: (before.lock_alpha != after.lock_alpha).then_some(after.lock_alpha),
        transform: (before.transform != after.transform).then_some(after.transform),
        watercolor_fringe: ((before.watercolor_fringe - after.watercolor_fringe).abs()
            > f32::EPSILON)
            .then_some(after.watercolor_fringe),
        watercolor_fringe_radius: ((before.watercolor_fringe_radius
            - after.watercolor_fringe_radius)
            .abs()
            > f32::EPSILON)
            .then_some(after.watercolor_fringe_radius),
        locked: (before.locked != after.locked).then_some(after.locked),
        selection_source: (before.selection_source != after.selection_source)
            .then_some(after.selection_source),
        paper_texture: (before.paper_texture != after.paper_texture)
            .then(|| after.paper_texture.clone()),
    };
    if patch == NodePropsPatch::default() {
        None
    } else {
        Some(patch)
    }
}

/// Checks if a node's semantic metadata changed.
pub(crate) fn diff_semantic(before: &SceneNode, after: &SceneNode) -> Option<SemanticMeta> {
    (before.semantic != after.semantic).then(|| after.semantic.clone())
}
