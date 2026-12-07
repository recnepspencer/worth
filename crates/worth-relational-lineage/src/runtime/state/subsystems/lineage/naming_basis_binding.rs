use std::cell::Cell;
use std::sync::RwLockReadGuard;

use crate::contracts::history::data::coordinates::{BranchId, CommitId};
use crate::contracts::identity::data::primitives::LineageId;
use crate::contracts::lineage::data::events::LineageSubject;
use crate::contracts::lineage::data::naming::{PersistentNameHolder, PersistentNameIdentity};
use crate::contracts::lineage::data::postures::LineageBasisView;
use crate::lineage::tiered::NamingReadScope;
use worth_relational_storage::internal_port::storage::substrate::owned_state::RuntimeOwnedState;

use super::naming_basis::{AuthoritativeLineageBasis, NamingBasisUnavailable};
pub use super::naming_fork::PreparedForkLineage;
use super::LineageState;

/// Zero-clone read-lock guard exposing `O(log N)` point lookups into one
/// branch's authoritative naming basis for commit finalization.
///
/// Rows faulted from cold pages live in the guard's own read scope. A failed
/// fault or an unavailable basis reads as absent and latches; every caller
/// settles the guard after its reads and refuses when it latched, so a
/// damaged page never reads as an absent name.
pub struct BranchNamingBasisGuard<'a> {
    guard: RwLockReadGuard<'a, LineageState>,
    branch_id: BranchId,
    scope: NamingReadScope<'static>,
    unavailable: Cell<Option<NamingBasisUnavailable>>,
}

impl BranchNamingBasisGuard<'_> {
    fn index(&self) -> Option<&crate::lineage::index::PersistentNameBranchIndex> {
        match self.name_index() {
            Ok(index) => index,
            Err(denial) => {
                self.latch(denial.into());
                None
            }
        }
    }

    fn latch(&self, denial: NamingBasisUnavailable) {
        if self.unavailable.get().is_none() {
            self.unavailable.set(Some(denial));
        }
    }

    /// Settles every read made through this guard: `Ok` only when no fault
    /// failed and the basis was available.
    pub fn settle(&self) -> Result<(), NamingBasisUnavailable> {
        if let Some(denial) = self.unavailable.get() {
            return Err(denial);
        }
        self.scope.settle().map_err(NamingBasisUnavailable::Storage)
    }

    /// The guard's read scope, for views built over its name index.
    pub fn scope(&self) -> &NamingReadScope<'static> {
        &self.scope
    }
}

impl LineageBasisView for BranchNamingBasisGuard<'_> {
    fn live_holder(&self, id: &PersistentNameIdentity) -> Option<PersistentNameHolder> {
        self.read_in(&self.scope).live_holder(id)
    }

    fn live_lineage(&self, holder: &PersistentNameHolder) -> Option<LineageId> {
        self.read_in(&self.scope).live_lineage(holder)
    }

    fn retired_lineage(&self, id: &PersistentNameIdentity) -> Option<(LineageSubject, LineageId)> {
        self.read_in(&self.scope).retired_lineage(id)
    }

    fn holder_name(&self, holder: &PersistentNameHolder) -> Option<PersistentNameIdentity> {
        self.read_in(&self.scope).holder_name(holder)
    }
}

/// Point reads under the same branch guard and the caller's naming payer.
#[derive(Clone, Copy)]
pub struct BranchNamingBasisRead<'s, 'guard> {
    guard: &'s BranchNamingBasisGuard<'guard>,
    scope: &'s NamingReadScope<'s>,
}

impl LineageBasisView for BranchNamingBasisRead<'_, '_> {
    fn live_holder(&self, id: &PersistentNameIdentity) -> Option<PersistentNameHolder> {
        self.guard.index()?.live_holder_in(*id, self.scope)
    }

    fn live_lineage(&self, holder: &PersistentNameHolder) -> Option<LineageId> {
        self.guard.index()?.live_lineage_in(holder, self.scope)
    }

    fn retired_lineage(&self, id: &PersistentNameIdentity) -> Option<(LineageSubject, LineageId)> {
        self.guard.index()?.retired_lineage_in(*id, self.scope)
    }

    fn holder_name(&self, holder: &PersistentNameHolder) -> Option<PersistentNameIdentity> {
        self.guard.index()?.holder_name_in(holder, self.scope)
    }
}

impl<'s> BranchNamingBasisRead<'s, '_> {
    pub fn group_state(
        &self,
    ) -> Result<
        Option<crate::lineage::groups::GroupStateRead<'s>>,
        &'s crate::lineage::groups::GroupStateDenial,
    > {
        Ok(self
            .guard
            .guard
            .branch_group_state(&self.guard.branch_id)?
            .map(|state| state.read(self.scope)))
    }

    pub fn holder_and_name_for_lineage(
        &self,
        lineage: LineageId,
    ) -> Option<(PersistentNameHolder, PersistentNameIdentity)> {
        self.guard.index()?.holder_and_name_in(lineage, self.scope)
    }
}

impl<'guard> BranchNamingBasisGuard<'guard> {
    pub fn read_in<'s>(
        &'s self,
        scope: &'s NamingReadScope<'s>,
    ) -> BranchNamingBasisRead<'s, 'guard> {
        BranchNamingBasisRead { guard: self, scope }
    }
}

impl BranchNamingBasisGuard<'_> {
    /// The guarded branch's derived name index under the same read lock;
    /// `None` before its first named lineage. Read it through
    /// [`Self::scope`] and settle the guard afterwards.
    pub fn name_index(
        &self,
    ) -> Result<
        Option<&crate::lineage::index::PersistentNameBranchIndex>,
        &crate::lineage::index::PersistentNameIndexDenial,
    > {
        self.guard.name_indexes.read(&self.branch_id)
    }

    /// The latest commit represented by this branch's name index.
    /// A proposal may use this basis only through its selected commit.
    pub fn latest_basis_commit(&self) -> Option<CommitId> {
        self.index()?.head()
    }

    /// The guarded branch's group state; `None` before its first group
    /// lineage, and a refusal while it is unavailable.
    pub fn group_state(
        &self,
    ) -> Result<
        Option<crate::lineage::groups::GroupStateRead<'_>>,
        &crate::lineage::groups::GroupStateDenial,
    > {
        self.read_in(&self.scope).group_state()
    }

    /// `branch`'s group state exactly as of `commit`: the maintained state
    /// borrowed in O(1) at its head, else forked behind it (see
    /// `LineageState::group_state_at`).
    pub fn group_state_at(
        &self,
        branch: &BranchId,
        commit: CommitId,
    ) -> Result<crate::lineage::groups::GroupStateAt<'_>, crate::lineage::groups::GroupStateDenial>
    {
        self.guard.group_state_at(branch, commit)
    }

    /// Probes every cold naming-basis and derived name-index row that
    /// settlement will touch for `events`, `entity_bindings`,
    /// `relation_bindings` and `group_transitions`, latching any storage
    /// failure into this guard so preparation refuses before durable append.
    pub fn preflight_commit_settlement(
        &self,
        events: &[crate::contracts::lineage::data::events::LineageEventRecord],
        entity_bindings: &[(
            crate::contracts::identity::data::record_ids::EntityId,
            LineageId,
        )],
        relation_bindings: &[(
            crate::contracts::identity::data::record_ids::RelationId,
            LineageId,
        )],
        group_transitions: &[crate::lineage::groups::CommittedGroupTransition],
    ) {
        if let Some(index) = self.index() {
            index.preflight_commit(
                events,
                entity_bindings,
                relation_bindings,
                group_transitions,
                &self.scope,
            );
        }
    }

    /// The holder and name `lineage_id` carried on the guarded branch.
    pub fn holder_and_name_for_lineage(
        &self,
        lineage_id: LineageId,
    ) -> Option<(PersistentNameHolder, PersistentNameIdentity)> {
        self.read_in(&self.scope)
            .holder_and_name_for_lineage(lineage_id)
    }
}

/// Narrow read/fork-registration binding handed to `RelationalPreparationRuntime`
/// and `RelationalForkPort`.
#[derive(Debug)]
pub struct LineageNamingBasisBinding {
    state: RuntimeOwnedState<LineageState>,
}

impl Clone for LineageNamingBasisBinding {
    fn clone(&self) -> Self {
        Self {
            state: self.state.share(),
        }
    }
}

impl LineageNamingBasisBinding {
    pub(super) fn new(state: RuntimeOwnedState<LineageState>) -> Self {
        Self { state }
    }

    pub fn read_guard(&self, branch_id: BranchId) -> BranchNamingBasisGuard<'_> {
        BranchNamingBasisGuard {
            guard: self.state.read(),
            branch_id,
            scope: NamingReadScope::new(),
            unavailable: Cell::new(None),
        }
    }

    pub fn prepare_fork_ancestry(
        &self,
        target_branch: BranchId,
        source_branch: BranchId,
        fork_commit_id: CommitId,
    ) -> Result<PreparedForkLineage, NamingBasisUnavailable> {
        self.state
            .read()
            .prepare_fork_ancestry(target_branch, source_branch, fork_commit_id)
    }

    pub fn install_prepared_fork_ancestry(&self, prepared: PreparedForkLineage) {
        self.state.write().install_prepared_fork_ancestry(prepared);
    }

    pub fn register_fork_ancestry(
        &self,
        target_branch: BranchId,
        source_branch: BranchId,
        fork_commit_id: CommitId,
    ) {
        self.state
            .write()
            .register_fork_ancestry(target_branch, source_branch, fork_commit_id);
    }

    /// Prepares the naming a branch-head navigation from `from` to `to`
    /// installs; see [`super::naming_navigation`].
    pub fn prepare_head_navigation(
        &self,
        branch: &BranchId,
        from: CommitId,
        to: CommitId,
        inherited_from: Option<&BranchId>,
    ) -> Result<super::PreparedNamingNavigation, NamingBasisUnavailable> {
        self.state
            .read()
            .prepare_head_navigation(branch, from, to, inherited_from)
    }

    pub fn install_head_navigation(&self, prepared: super::PreparedNamingNavigation) {
        self.state.write().install_head_navigation(prepared);
    }

    /// A commit authored on `branch` abandons any navigation lead it holds.
    pub fn settle_branch_commit(&self, branch: &BranchId) {
        self.state.write().settle_branch_commit(branch);
    }

    /// After a checkpoint reopen: cuts each branch whose naming leads its head
    /// back to that head, keeping the reopened naming as its lead.
    pub fn navigation_tip(&self, branch: &BranchId) -> Option<CommitId> {
        self.state
            .read()
            .navigation_lead(branch)
            .map(|lead| lead.tip)
    }

    pub fn restore_navigated_heads(
        &self,
        heads: impl IntoIterator<Item = (BranchId, CommitId, CommitId)>,
    ) {
        self.state.write().restore_navigated_heads(heads);
    }

    /// Complexity: O(N) full scan; audits and courts only.
    pub fn authoritative_basis(&self, branch_id: &BranchId) -> AuthoritativeLineageBasis {
        self.state
            .read()
            .authoritative_branch_naming_basis(branch_id)
    }
}
