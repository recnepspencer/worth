//! The one immutable root of a home: home rows, every branch reference and
//! the retained commit graph. Readers clone an `Arc` of it; the writer
//! fence replaces it whole.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{BranchId, CommitId, HomeId, HomeIncarnation};

use crate::git::{
    commit_id, BranchRef, CommitGraph, CommitKind, CommitNode, DurabilityPolicy, Sharing, Snapshot,
};
use crate::indexes::IndexSet;
use crate::rows::RowSpace;
use crate::schema::Schema;
use crate::Error;

/// `main`: the branch every home starts with.
pub const MAIN: BranchId = BranchId::new(0);

#[derive(Clone)]
pub(crate) struct DbRoot {
    pub(crate) home: HomeId,
    pub(crate) home_rows: RowSpace,
    pub(crate) branches: BTreeMap<BranchId, BranchRef>,
    pub(crate) graph: CommitGraph,
    pub(crate) incarnation: HomeIncarnation,
    pub(crate) next_branch: u64,
}

impl DbRoot {
    /// A home with `main` at its empty root commit.
    pub(crate) fn genesis(schema: &Schema, home: HomeId) -> Result<Self, Error> {
        let root = commit_id(&[], 0, &[]);
        let mut graph = CommitGraph::default();
        graph.insert(CommitNode {
            id: root,
            ordinal: 0,
            parents: Vec::new(),
            generation: 0,
            branch: MAIN,
            clock: 0,
            kind: CommitKind::Root,
            undo_group: 0,
            writes: Arc::from(Vec::new()),
            effects: Vec::new(),
            snapshot: Snapshot {
                rows: RowSpace::default(),
                indexes: IndexSet::new(schema)?,
            },
        });
        let main = BranchRef {
            id: MAIN,
            incarnation: HomeIncarnation::new(0),
            movement_generation: 0,
            head: root,
            sharing: Sharing::Private,
            durability: DurabilityPolicy::PowerLossDurable,
            redo_tip: None,
            undo_group: 0,
            clock: 0,
            rewinds: 0,
            gesture: None,
            gesture_of: None,
        };
        Ok(Self {
            home,
            home_rows: RowSpace::default(),
            branches: BTreeMap::from([(MAIN, main)]),
            graph,
            incarnation: HomeIncarnation::new(0),
            next_branch: 1,
        })
    }

    /// A placeholder sharing `root`'s incarnation, replaced before use.
    pub(crate) fn empty_like(root: &DbRoot) -> Self {
        Self {
            home: root.home,
            home_rows: RowSpace::default(),
            branches: BTreeMap::new(),
            graph: CommitGraph::default(),
            incarnation: root.incarnation,
            next_branch: root.next_branch,
        }
    }

    pub(crate) fn reference(&self, branch: BranchId) -> Result<&BranchRef, Error> {
        self.branches
            .get(&branch)
            .ok_or(Error::UnknownBranch(branch))
    }

    pub(crate) fn head(&self, branch: BranchId) -> Result<&Arc<CommitNode>, Error> {
        self.graph.get(self.reference(branch)?.head)
    }

    pub(crate) fn commit(&self, id: CommitId) -> Result<&Arc<CommitNode>, Error> {
        self.graph.get(id)
    }
}
