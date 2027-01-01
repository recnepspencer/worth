//! The one immutable root of a home: home rows, every branch reference and the retained commit
//! graph. Readers clone an `Arc` of it; the writer fence replaces it whole.

use crate::{
    constraints::{stored_protection, AuthorityLanes, MembershipClosure},
    derived::{BranchDerived, DerivedHeads, DerivedState},
    git::{
        commit_id, BranchRef, CommitGraph, CommitKind, CommitNode, DurabilityPolicy, Sharing,
        Snapshot,
    },
    indexes::IndexSet,
    pages::{Pages, Spilled},
    rows::{BranchCatalog, ClusterSpec, RowSpace, StorageTier},
    schema::{InvariantSetDigest, Schema},
    Error,
};
use std::sync::Arc;
use worth_authz::BranchProtection;
use worth_id::{BranchId, CommitId, HomeId, HomeIncarnation};
use worth_merge::MergeAdvance;
use worth_store::RootPin;

/// `main`: the branch every home starts with.
pub const MAIN: BranchId = BranchId::new(0);

#[derive(Clone)]
// v2-guard: plain-data
pub struct DbRoot {
    pub home: HomeId,
    /// Runtime policy for operations that open work from a pinned root.
    /// Attached by the opening Home, never part of a checkpoint or commit.
    pub workers: Option<worth_exec::SharedWorkers>,
    pub home_rows: RowSpace,
    /// Group membership closed transitively over `home_rows`.
    pub membership: MembershipClosure,
    /// The authorization rows of `home_rows`, by the lane they decide.
    pub authority: AuthorityLanes,
    pub branches: BranchCatalog<BranchRef>,
    pub graph: CommitGraph,
    pub incarnation: HomeIncarnation,
    pub next_branch: u64,
    /// Each branch head's long-lived derived graph.
    pub derived: BranchCatalog<DerivedHeads>,
    /// Where every tree of this root keeps its nodes.
    pub pages: Pages,
    /// Keeps the checkpoint this root's cold pages came from alive while any root derived from
    /// it is held, so a later checkpoint never reclaims a page a reader can still reach.
    pub _pin: Option<Arc<RootPin>>,
}

impl DbRoot {
    pub fn worker_policy(&self) -> worth_exec::ExecutionRequestPolicy {
        self.workers
            .as_ref()
            .map(worth_exec::SharedWorkers::policy)
            .unwrap_or_else(worth_exec::ExecutionRequestPolicy::host_default)
    }

    /// A home with `main` at its empty root commit.
    pub fn genesis(schema: &Schema, home: HomeId, pages: &Pages) -> Result<Self, Error> {
        let root = commit_id(&[], 0, &[]);
        let mut graph = CommitGraph::new(pages);
        graph.insert(CommitNode {
            id: root,
            ordinal: 0,
            parents: Vec::new(),
            generation: 0,
            branch: MAIN,
            clock: 0,
            kind: CommitKind::Root,
            undo_group: 0,
            writes: Spilled::new(Vec::new()),
            derived_delta: None,
            effects: Vec::new(),
            snapshot: Snapshot {
                rows: RowSpace::new(pages),
                indexes: IndexSet::new(schema, pages)?,
                derived: None,
                gesture: None,
                derived_meta: None,
                sealed_changes: None,
            },
            reconciled: InvariantSetDigest::VACUOUS,
            relation_epoch: root,
            meta: crate::git::Attribution::default(),
        })?;
        let main = BranchRef {
            id: MAIN,
            execution: crate::git::Execution::Live,
            incarnation: HomeIncarnation::new(0),
            movement_generation: 0,
            head: root,
            sharing: Sharing::Private,
            durability: DurabilityPolicy::PowerLossDurable,
            redo_tip: None,
            undo_group: 0,
            clock: 0,
            rewinds: 0,
            undo_rewinds: 0,
            gesture: None,
            gesture_of: None,
            pinned: false,
            reconciled: InvariantSetDigest::VACUOUS,
        };
        Ok(Self {
            home,
            workers: None,
            home_rows: RowSpace::home(pages, MAIN),
            membership: MembershipClosure::default(),
            authority: AuthorityLanes::default(),
            branches: [(MAIN, main)].into_iter().collect(),
            graph,
            incarnation: HomeIncarnation::new(0),
            next_branch: 1,
            derived: BranchCatalog::default(),
            pages: pages.clone(),
            _pin: None,
        })
    }
    /// `branch`'s protection: its home row, else what its sharing says.
    pub fn protection(&self, branch: BranchId) -> Result<BranchProtection, Error> {
        let fallback = self.reference(branch)?.sharing.protection();
        stored_protection(&self.home_rows, branch, fallback)
    }
    pub fn reference(&self, branch: BranchId) -> Result<&BranchRef, Error> {
        self.branches
            .get(&branch)
            .ok_or(Error::UnknownBranch(branch))
    }
    /// Whether what was decided here from the heads of `branches` stands on `later`: each of
    /// those branches keeps its whole reference (head, movements, sharing and rules) and its
    /// grants, and the home keeps every authoritative row, so every principal, membership,
    /// grant, protection, approval and record. Only rows of the evictable tier may differ, which
    /// decide nothing: a memo written or dropped.
    pub fn stands_on(
        &self,
        later: &Self,
        branches: impl IntoIterator<Item = BranchId>,
    ) -> Result<bool, Error> {
        if self.home != later.home {
            return Ok(false);
        }
        for branch in branches {
            let reference = self.reference(branch)?;
            if later.branches.get(&branch) != Some(reference)
                || !self.home_rows.same_grants(&later.home_rows, branch)
            {
                return Ok(false);
            }
        }
        let mut only_memos = true;
        self.home_rows.diff(&later.home_rows, |row| {
            only_memos &= ClusterSpec::of(&row.key)?.tier == StorageTier::EvictableMemo;
            Ok(())
        })?;
        Ok(only_memos)
    }
    pub fn head(&self, branch: BranchId) -> Result<Arc<CommitNode>, Error> {
        self.graph.get(self.reference(branch)?.head)
    }
    pub fn commit(&self, id: CommitId) -> Result<Arc<CommitNode>, Error> {
        self.graph.get(id)
    }
    /// The clock a commit on `reference`'s branch takes: one past the branch clock, and for a
    /// merge one past its source's clock too (the Lamport merge clock). Every commit's clock
    /// then exceeds every ancestor's (the merge bases are ancestors of both parents), so along
    /// one history an aspect's stamp changes on every rewrite, and an unchanged stamp is an
    /// unchanged row.
    pub(crate) fn next_clock(
        &self,
        reference: &BranchRef,
        merge_source: Option<CommitId>,
    ) -> Result<u64, Error> {
        let source = match merge_source {
            Some(source) => self.commit(source)?.clock,
            None => 0,
        };
        Ok(reference.clock.max(source) + 1)
    }
    /// Commit `id` as part of `branch`'s history: reachable from its head, or from its redo tip.
    /// Any other commit, even one another branch holds, is refused exactly as an unknown one, so
    /// a reader of one branch learns nothing of another's.
    pub fn branch_commit(&self, branch: BranchId, id: CommitId) -> Result<Arc<CommitNode>, Error> {
        let reference = self.reference(branch)?;
        let node = self.commit(id)?;
        for tip in [Some(reference.head), reference.redo_tip]
            .into_iter()
            .flatten()
        {
            if tip == id || self.graph.advance(tip, id)?.0 == MergeAdvance::UpToDate {
                return Ok(node);
            }
        }
        Err(Error::UnknownCommit(id))
    }
}

// Publication shares the same indexed directory design for settled head
// state. Each slot is the one-branch scratch the derived engine consumes.
// Only checkpointing joins the slots into a whole-home forest.
impl BranchCatalog<DerivedHeads> {
    pub(super) fn scratch(&self, branch: BranchId) -> DerivedHeads {
        self.get(&branch).cloned().unwrap_or_default()
    }
    pub(crate) fn entry(&self, branch: BranchId) -> Option<&BranchDerived> {
        self.get(&branch)?.entry(branch)
    }
    pub(super) fn unaffected(
        &self,
        schema: &Schema,
        branch: BranchId,
        head: CommitId,
        changes: &[crate::rows::RowChange],
    ) -> Result<bool, Error> {
        self.get(&branch).map_or(Ok(false), |slot| {
            slot.unaffected(schema, branch, head, changes)
        })
    }
    pub(crate) fn state_at(
        &self,
        schema: &Schema,
        branch: BranchId,
        head: CommitId,
        rows: &RowSpace,
    ) -> Result<DerivedState, Error> {
        match self.get(&branch) {
            Some(slot) => slot.state_at(schema, branch, head, rows),
            None => DerivedHeads::default().state_at(schema, branch, head, rows),
        }
    }
    pub fn checkpoint_heads(&self) -> DerivedHeads {
        let mut heads = DerivedHeads::default();
        for (&branch, slot) in self.iter() {
            heads.put(branch, slot.entry(branch).cloned());
        }
        heads
    }
}

impl From<DerivedHeads> for BranchCatalog<DerivedHeads> {
    fn from(heads: DerivedHeads) -> Self {
        heads
            .entries()
            .map(|(&branch, _)| (branch, heads.only(branch)))
            .collect()
    }
}

impl DbRoot {
    /// Undo walks first parents; redo traverses the same path in reverse.
    /// A forward move to another branch uses its already-settled head.
    pub(crate) fn move_derived(
        &self,
        schema: &Schema,
        branch: BranchId,
        to: CommitId,
        redo: bool,
        mut retain: impl FnMut(Arc<CommitNode>),
    ) -> Result<Option<BranchDerived>, Error> {
        let from = self.reference(branch)?.head;
        let from_node = self.commit(from)?;
        let entry = match self.derived.entry(branch) {
            Some(entry) if entry.head() == from => Some(entry),
            None if from_node.clock == 0 => None,
            _ => return Ok(None),
        };
        let mut derived = match entry {
            Some(entry) => entry.clone(),
            None => BranchDerived::empty(from, &self.pages),
        };
        let (mut at, stop) = if redo { (to, from) } else { (from, to) };
        let mut path = Vec::new();
        while at != stop {
            let node = self.commit(at)?;
            at = *node
                .parents
                .first()
                .ok_or(Error::Corrupt("derived history parent"))?;
            path.push((node, at));
        }
        if redo {
            path.reverse();
        }
        for (node, parent) in path {
            // Skip loading the writes when no footprint can move.
            if schema.has_footprints() {
                let destination = if redo {
                    node.clone()
                } else {
                    self.commit(parent)?
                };
                let writes = node.writes.load()?;
                derived.advance_footprints(
                    schema,
                    &destination.snapshot.rows,
                    writes.iter().map(|w| w.key),
                    None,
                )?;
            }
            let stamp = crate::rows::phase_stamp(node.clock, crate::rows::REPOINTED);
            let revision = derived.revision.max(stamp);
            if let Some(delta) = &node.derived_delta {
                let delta = delta.load()?;
                if !redo && delta.missing_prior(&self.commit(parent)?.snapshot.rows, &derived)? {
                    return Ok(None);
                }
                delta.apply(&mut derived, redo, revision)?;
            } else {
                let writes = node.writes.load()?;
                let parent_rows = &self.commit(parent)?.snapshot.rows;
                for w in writes.iter().filter(|w| {
                    w.key.scope() == crate::rows::Scope::Branch
                        && w.key.cluster() == crate::rows::SystemCluster::Directory.id()
                }) {
                    let has_derived = schema.has_derived_for_table(w.key.entity().table());
                    if has_derived && (redo || parent_rows.get(&w.key)?.is_some()) {
                        return Ok(None);
                    }
                }
                if !redo {
                    let delta = crate::derived::DerivedDelta::reverse_birth(
                        &derived,
                        schema,
                        (parent_rows, &node.snapshot.rows),
                        &writes,
                    )?;
                    if delta.has_changes() {
                        delta.apply(&mut derived, false, revision)?;
                        let mut captured = (*node).clone();
                        captured.derived_delta = Some(Spilled::new(delta));
                        retain(Arc::new(captured));
                    }
                }
            }
        }
        let to_clock = self.commit(to)?.clock;
        derived.head = to;
        derived.revision = if to_clock == 0 {
            worth_id::Stamp::ZERO
        } else {
            crate::rows::phase_stamp(to_clock, crate::rows::REPOINTED)
        };
        // Shared history can carry prior records and birth captures from a live-only graph.
        derived.replayable = false;
        Ok(Some(derived))
    }
    /// Whether every authority cluster (`DisclosureInput::Decides`) in
    /// `home_rows` has the exact same range stamp as in `other`, and each
    /// affected branch holds the exact same branch grants (`same_grants`).
    pub fn authority_unchanged(
        &self,
        other: &Self,
        branches: impl IntoIterator<Item = BranchId>,
    ) -> Result<bool, Error> {
        for branch in branches {
            if !self.home_rows.same_grants(&other.home_rows, branch) {
                return Ok(false);
            }
        }
        for cluster in crate::rows::SystemCluster::ALL {
            if cluster.spec().disclosure == crate::rows::DisclosureInput::Decides {
                let range =
                    crate::rows::RowKey::cluster_range(crate::rows::Scope::Home, cluster.id());
                if self.home_rows.range_stamp(&range)? != other.home_rows.range_stamp(&range)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}
