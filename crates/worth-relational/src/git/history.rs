//! The retained commit graph. A commit is content-addressed by its parents
//! and the canonical digest of its branch delta, never by when it arrived,
//! so equal histories name equal commits on every thread and every replay.

use std::sync::Arc;

use sha2::{Digest, Sha256};
use worth_id::{BranchId, CommitId};
use worth_merge::{exclusive_commits, maximal_common_ancestors, RetainedCommit, RetainedHistory};
use worth_ptree::{Count, Edit, HeapNodeStore, PTree};

use crate::indexes::IndexSet;
use crate::rows::{LoggedWrite, RowSpace};
use crate::Error;

/// The most commits one ancestry walk may visit.
const WALK_BUDGET: usize = 1 << 22;

/// A branch head's full state: its rows and the indexes fed by them.
#[derive(Clone)]
pub(crate) struct Snapshot {
    pub(crate) rows: RowSpace,
    pub(crate) indexes: IndexSet,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitKind {
    Root,
    User,
    Merge,
    GestureAdopt,
    Revert,
    CherryPick,
    ProgramTransition,
}

pub(crate) struct CommitNode {
    pub(crate) id: CommitId,
    pub(crate) ordinal: u64,
    /// The mainline parent first; a merge's source second.
    pub(crate) parents: Vec<CommitId>,
    pub(crate) generation: u64,
    pub(crate) branch: BranchId,
    pub(crate) clock: u64,
    pub(crate) kind: CommitKind,
    pub(crate) undo_group: u64,
    pub(crate) writes: Arc<[LoggedWrite]>,
    pub(crate) effects: Vec<u64>,
    pub(crate) snapshot: Snapshot,
}

/// A commit's identity: its parents and the digest of everything it
/// records — branch, branch clock, kind, row writes, home writes and
/// effects — so equal ids mean equal commits.
pub(crate) fn commit_id(parents: &[CommitId], clock: u64, record: &[u8]) -> CommitId {
    let mut hash = Sha256::new();
    hash.update(b"worth.relational.commit\0");
    hash.update(clock.to_le_bytes());
    hash.update((record.len() as u64).to_le_bytes());
    hash.update(record);
    CommitId::derive(parents, hash.finalize().into())
}

#[derive(Clone)]
pub(crate) struct CommitGraph {
    by_id: PTree<CommitId, u64, Count>,
    by_ordinal: PTree<u64, Arc<CommitNode>, Count>,
}

impl Default for CommitGraph {
    fn default() -> Self {
        Self {
            by_id: PTree::new(HeapNodeStore::new()),
            by_ordinal: PTree::new(HeapNodeStore::new()),
        }
    }
}

impl CommitGraph {
    pub(crate) fn get(&self, id: CommitId) -> Result<&Arc<CommitNode>, Error> {
        let ordinal = self.by_id.get(&id).ok_or(Error::UnknownCommit(id))?;
        self.by_ordinal.get(ordinal).ok_or(Error::UnknownCommit(id))
    }

    pub(crate) fn next_ordinal(&self) -> u64 {
        self.by_ordinal.len() as u64
    }

    /// The generation a commit with `parents` takes: one past the newest.
    pub(crate) fn generation_after(&self, parents: &[CommitId]) -> Result<u64, Error> {
        let mut newest = 0;
        for parent in parents {
            newest = newest.max(self.get(*parent)?.generation + 1);
        }
        Ok(newest)
    }

    /// Retains `node`; a commit already retained keeps its first node.
    pub(crate) fn insert(&mut self, node: CommitNode) -> Arc<CommitNode> {
        if let Ok(existing) = self.get(node.id) {
            return existing.clone();
        }
        let node = Arc::new(node);
        self.by_id.edit_batch([Edit::Put(node.id, node.ordinal)]);
        self.by_ordinal
            .edit_batch([Edit::Put(node.ordinal, node.clone())]);
        node
    }

    pub(crate) fn nodes(&self) -> impl Iterator<Item = &Arc<CommitNode>> {
        self.by_ordinal.iter().map(|(_, node)| node)
    }

    fn ordinal(&self, id: CommitId) -> Result<u64, Error> {
        self.by_id.get(&id).copied().ok_or(Error::UnknownCommit(id))
    }

    fn id_of(&self, ordinal: u64) -> CommitId {
        self.by_ordinal
            .get(&ordinal)
            .map(|node| node.id)
            .expect("walks return retained ordinals")
    }

    /// The maximal common ancestors of two commits, by worth-merge's
    /// verified walk.
    pub(crate) fn merge_bases(
        &self,
        left: CommitId,
        right: CommitId,
    ) -> Result<Vec<CommitId>, Error> {
        let bases = maximal_common_ancestors(
            &self.history(),
            self.ordinal(left)?,
            self.ordinal(right)?,
            WALK_BUDGET,
        )?;
        let mut bases: Vec<_> = bases
            .commits
            .iter()
            .map(|ordinal| self.id_of(*ordinal))
            .collect();
        bases.sort_unstable();
        Ok(bases)
    }

    /// The commits reachable from `head` but not from `below`, oldest first.
    pub(crate) fn exclusive(
        &self,
        head: CommitId,
        below: CommitId,
    ) -> Result<Vec<Arc<CommitNode>>, Error> {
        let walked = exclusive_commits(
            &self.history(),
            self.ordinal(head)?,
            self.ordinal(below)?,
            WALK_BUDGET,
        )?;
        let mut nodes: Vec<_> = walked
            .commits
            .iter()
            .map(|ordinal| {
                self.by_ordinal
                    .get(ordinal)
                    .cloned()
                    .expect("walks return retained ordinals")
            })
            .collect();
        nodes.sort_by_key(|node| (node.generation, node.ordinal));
        Ok(nodes)
    }

    fn history(&self) -> GraphHistory<'_> {
        GraphHistory(self)
    }
}

struct GraphHistory<'a>(&'a CommitGraph);

impl RetainedHistory for GraphHistory<'_> {
    fn read(&self, commit: u64) -> Option<RetainedCommit> {
        let node = self.0.by_ordinal.get(&commit)?;
        let parent = |at: usize| {
            node.parents
                .get(at)
                .and_then(|id| self.0.by_id.get(id).copied())
        };
        Some(RetainedCommit {
            generation: node.generation,
            mainline: parent(0),
            source: parent(1),
        })
    }
}
