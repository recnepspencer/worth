//! The retained commit graph. A commit is content-addressed by its parents
//! and the canonical digest of its branch delta, never by when it arrived,
//! so equal histories name equal commits on every thread and every replay.

use std::cell::RefCell;
use std::sync::Arc;

use worth_id::{usize_to_u64, BranchId, CommitId, Derivation, Domain};
use worth_merge::{
    exclusive_commits, maximal_common_ancestors, merge_advance, successor_generation, MergeAdvance,
    RetainedCommit, RetainedHistory,
};
use worth_ptree::{Count, Edit, PTree};

use super::Attribution;
use crate::derived::DerivedState;
use crate::indexes::IndexSet;
use crate::pages::{PagedTreeStore, Pages, Spilled};
use crate::rows::{CommitWrite, RowSpace};
use crate::schema::InvariantSetDigest;
use crate::Error;

/// Per-operation limits installed on the open home's commit graph.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RelationalLimits {
    /// Visits in an ancestry walk, including shared counter replay walks.
    pub history_visits: usize,
    /// Commits inspected for an entity approval, including replay origins.
    pub author_commits: usize,
    /// Children across all incoming class relations in one scope move.
    pub class_move_children: u64,
}

impl Default for RelationalLimits {
    fn default() -> Self {
        Self {
            history_visits: 1 << 22,
            author_commits: 1024,
            class_move_children: 512,
        }
    }
}

/// Branch rows and indexes. A prepared snapshot also carries the
/// settlement until publication transfers it into the branch catalog.
#[derive(Clone)]
// v2-guard: plain-data
pub struct Snapshot {
    pub rows: RowSpace,
    pub indexes: IndexSet,
    pub derived: Option<DerivedState>,
    pub(crate) gesture: Option<Arc<crate::derived::Gesture>>,
    pub(crate) derived_meta: Option<Box<(bool, crate::derived::wave::FootprintIndex)>>,
    pub(crate) sealed_changes: Option<Arc<Vec<crate::rows::RowChange>>>,
}

impl Snapshot {
    /// Release the working settlement graph while keeping its deferred flag and
    /// updated footprint index for incremental paged head advancement.
    pub(crate) fn release_derived(&mut self) {
        if let Some(state) = self.derived.take() {
            self.derived_meta = Some(Box::new((state.has_deferred(), state.footprints)));
        }
    }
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
    /// A commit that writes nothing and records that its branch's rows were
    /// checked against the program's whole rule set.
    Reconcile,
}

/// A commit kind's stable tag in the write-ahead log and on commit pages.
pub(crate) fn kind_tag(kind: CommitKind) -> u8 {
    match kind {
        CommitKind::Root => 0,
        CommitKind::User => 1,
        CommitKind::Merge => 2,
        CommitKind::GestureAdopt => 3,
        CommitKind::Revert => 4,
        CommitKind::CherryPick => 5,
        CommitKind::ProgramTransition => 6,
        CommitKind::Reconcile => 7,
    }
}

/// The commit kind `tag` names.
pub(crate) fn kind_of(tag: u8) -> Result<CommitKind, worth_value::Error> {
    Ok(match tag {
        0 => CommitKind::Root,
        1 => CommitKind::User,
        2 => CommitKind::Merge,
        3 => CommitKind::GestureAdopt,
        4 => CommitKind::Revert,
        5 => CommitKind::CherryPick,
        6 => CommitKind::ProgramTransition,
        7 => CommitKind::Reconcile,
        _ => {
            return Err(worth_value::Error::OutOfRange {
                what: "commit kind",
            })
        }
    })
}

#[derive(Clone)]
// v2-guard: plain-data
pub struct CommitNode {
    pub id: CommitId,
    pub ordinal: u64,
    /// The mainline parent first; a merge's source second.
    pub parents: Vec<CommitId>,
    pub generation: u64,
    pub branch: BranchId,
    pub clock: u64,
    pub kind: CommitKind,
    pub undo_group: u64,
    /// The commit's row writes, on their own pages once checkpointed.
    pub writes: Spilled<Vec<CommitWrite>>,
    pub derived_delta: Option<Spilled<crate::derived::DerivedDelta>>,
    pub effects: Vec<u64>,
    pub snapshot: Snapshot,
    /// The rule set the commit's rows are known to keep.
    pub reconciled: InvariantSetDigest,
    /// The newest commit of this commit's history, itself included, whose
    /// rows moved a placement or a relation edge authorization follows
    /// ([`DisclosureInput::DecidesOnBranch`](crate::rows::DisclosureInput)):
    /// two commits with one epoch hold the same such rows.
    pub relation_epoch: CommitId,
    /// The front door's account of the commit, when it gave one.
    pub meta: Attribution,
}

/// A commit's identity: its parents and the digest of everything it
/// records — branch, branch clock, kind, row writes, home writes and
/// effects — so equal ids mean equal commits.
pub fn commit_id(parents: &[CommitId], clock: u64, record: &[u8]) -> CommitId {
    let record = Derivation::new(Domain::CommitRecord)
        .fixed(&clock.to_le_bytes())
        .framed(record);
    CommitId::derive(parents, record.finish())
}

pub(crate) type CommitIds = PTree<CommitId, u64, Count, PagedTreeStore<CommitId, u64, Count>>;
pub(crate) type CommitNodes =
    PTree<u64, Arc<CommitNode>, Count, PagedTreeStore<u64, Arc<CommitNode>, Count>>;

/// Every retained commit, by id and by arrival ordinal. A commit's node is
/// loaded from its page on each lookup once checkpointed, never kept.
#[derive(Clone)]
// v2-guard: plain-data
pub struct CommitGraph {
    /// Runtime policy, excluded from checkpoint and commit identities.
    pub limits: RelationalLimits,
    pub by_id: CommitIds,
    pub by_ordinal: CommitNodes,
}

impl CommitGraph {
    pub(crate) fn new(pages: &Pages) -> Self {
        Self {
            limits: RelationalLimits::default(),
            by_id: PTree::new(PagedTreeStore::over(pages)),
            by_ordinal: PTree::new(PagedTreeStore::over(pages)),
        }
    }

    pub(crate) fn get(&self, id: CommitId) -> Result<Arc<CommitNode>, Error> {
        let ordinal = self.ordinal(id)?;
        self.node(ordinal)?.ok_or(Error::UnknownCommit(id))
    }

    fn node(&self, ordinal: u64) -> Result<Option<Arc<CommitNode>>, Error> {
        Ok(self.by_ordinal.get(&ordinal)?.map(|node| Arc::clone(&node)))
    }

    /// One past the newest ordinal. Ordinals are unique, not dense: a root
    /// readers saw while an earlier durable commit still awaited its sync
    /// lacks that commit but holds later ones, past `len` — so does an
    /// environment forked from it. Only those are visited.
    pub(crate) fn next_ordinal(&self) -> Result<u64, Error> {
        let mut next = usize_to_u64(self.by_ordinal.len());
        self.by_ordinal
            .visit(next.., |_| true, |ordinal, _| next = next.max(ordinal + 1))?;
        Ok(next)
    }

    /// The generation a commit with `parents` takes: 0 for a root, else
    /// one past the newest parent, by worth-merge's proved successor rule.
    pub fn generation_after(&self, parents: &[CommitId]) -> Result<u64, Error> {
        let generation = |parent: &CommitId| Ok::<_, Error>(self.get(*parent)?.generation);
        let next = match parents {
            [] => return Ok(0),
            [mainline] => successor_generation(generation(mainline)?, None),
            [mainline, source] => {
                successor_generation(generation(mainline)?, Some(generation(source)?))
            }
            _ => return Err(Error::Corrupt("a commit has at most two parents")),
        };
        next.ok_or(Error::Corrupt("commit generations ran out"))
    }

    /// Retains `node`; a commit already retained keeps its first node.
    pub(crate) fn insert(&mut self, node: CommitNode) -> Result<Arc<CommitNode>, Error> {
        self.insert_shared(Arc::new(node))
    }

    /// [`CommitGraph::insert`] of a node another root already retains,
    /// under the ordinal it was built with.
    pub(crate) fn insert_shared(
        &mut self,
        node: Arc<CommitNode>,
    ) -> Result<Arc<CommitNode>, Error> {
        if let Some(ordinal) = self.by_id.get(&node.id)?.map(|found| *found) {
            return self.node(ordinal)?.ok_or(Error::UnknownCommit(node.id));
        }
        self.by_id = self.by_id.edit_batch([Edit::Put(node.id, node.ordinal)])?;
        self.by_ordinal = self
            .by_ordinal
            .edit_batch([Edit::Put(node.ordinal, node.clone())])?;
        Ok(node)
    }

    pub(super) fn ordinal(&self, id: CommitId) -> Result<u64, Error> {
        self.by_id
            .get(&id)?
            .map(|ordinal| *ordinal)
            .ok_or(Error::UnknownCommit(id))
    }

    fn id_of(&self, ordinal: u64) -> Result<CommitId, Error> {
        self.node(ordinal)?
            .map(|node| node.id)
            .ok_or(Error::Corrupt(
                "a walk returned an ordinal the graph does not retain",
            ))
    }

    /// The maximal common ancestors of two commits, by worth-merge's
    /// verified walk.
    pub fn merge_bases(&self, left: CommitId, right: CommitId) -> Result<Vec<CommitId>, Error> {
        Ok(self.advance(left, right)?.1)
    }

    /// How merging `source` into `target` moves the target, by
    /// worth-merge's one fast-forward rule, and their maximal common
    /// ancestors, by its verified walk.
    pub fn advance(
        &self,
        target: CommitId,
        source: CommitId,
    ) -> Result<(MergeAdvance, Vec<CommitId>), Error> {
        let mut remaining = self.limits.history_visits;
        self.advance_with_budget(target, source, &mut remaining)
    }

    /// Nested reconciliations share their caller's visit limit.
    pub(crate) fn advance_with_budget(
        &self,
        target: CommitId,
        source: CommitId,
        remaining: &mut usize,
    ) -> Result<(MergeAdvance, Vec<CommitId>), Error> {
        let (target, source) = (self.ordinal(target)?, self.ordinal(source)?);
        let history = self.history();
        let walked = maximal_common_ancestors(&history, target, source, *remaining);
        history.settle()?;
        let walked = walked?;
        *remaining -= walked.visited;
        let advance = merge_advance(&history, &walked, target, source);
        let mut bases = (walked.commits.iter())
            .map(|ordinal| self.id_of(*ordinal))
            .collect::<Result<Vec<_>, Error>>()?;
        bases.sort_unstable();
        Ok((advance, bases))
    }

    /// The commits reachable from `head` but not from `below`, oldest first.
    pub fn exclusive(
        &self,
        head: CommitId,
        below: CommitId,
    ) -> Result<Vec<Arc<CommitNode>>, Error> {
        let mut remaining = self.limits.history_visits;
        self.exclusive_with_budget(head, below, &mut remaining)
    }

    /// Charge the verified walk's visits against a caller's shared limit.
    pub(crate) fn exclusive_with_budget(
        &self,
        head: CommitId,
        below: CommitId,
        remaining: &mut usize,
    ) -> Result<Vec<Arc<CommitNode>>, Error> {
        let (head, below) = (self.ordinal(head)?, self.ordinal(below)?);
        let history = self.history();
        let walked = exclusive_commits(&history, head, below, *remaining);
        history.settle()?;
        let walked = walked?;
        *remaining -= walked.visited;
        let mut nodes = walked
            .commits
            .iter()
            .map(|ordinal| {
                self.node(*ordinal)?.ok_or(Error::Corrupt(
                    "a walk returned an ordinal the graph does not retain",
                ))
            })
            .collect::<Result<Vec<_>, Error>>()?;
        nodes.sort_by_key(|node| (node.generation, node.ordinal));
        Ok(nodes)
    }

    fn history(&self) -> GraphHistory<'_> {
        GraphHistory {
            graph: self,
            failure: RefCell::new(None),
        }
    }
}

/// The graph as worth-merge walks it. A page that fails to load ends the
/// walk as an unknown commit and is reported by [`GraphHistory::settle`],
/// so a storage error never reads as a missing ancestor.
struct GraphHistory<'a> {
    graph: &'a CommitGraph,
    failure: RefCell<Option<Error>>,
}

impl GraphHistory<'_> {
    fn settle(&self) -> Result<(), Error> {
        self.failure.take().map_or(Ok(()), Err)
    }

    fn retained(&self, commit: u64) -> Result<Option<RetainedCommit>, Error> {
        let Some(node) = self.graph.node(commit)? else {
            return Ok(None);
        };
        let parent = |at: usize| -> Result<Option<u64>, Error> {
            match node.parents.get(at) {
                Some(id) => Ok(Some(self.graph.ordinal(*id)?)),
                None => Ok(None),
            }
        };
        Ok(Some(RetainedCommit {
            generation: node.generation,
            mainline: parent(0)?,
            source: parent(1)?,
        }))
    }
}

impl RetainedHistory for GraphHistory<'_> {
    fn read(&self, commit: u64) -> Option<RetainedCommit> {
        match self.retained(commit) {
            Ok(found) => found,
            Err(error) => {
                self.failure.borrow_mut().get_or_insert(error);
                None
            }
        }
    }
}
