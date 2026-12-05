//! Ancestry between two observed heads, and patches of observed commits.
use super::*;
use crate::history::{
    CompositeMergeBaseDenial, CompositeRuntimeWorldCommit, DirectedPatchDenial,
    PatchStandingReport, RetainedCommitRange, RetainedDirectedPatch, RetainedFastForward,
    RetainedMergeBases,
};
use crate::identity::CompositeCommitIdentity;
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIncarnationDomain;
use worth_foundational::Sha256Digest;

impl<D, I, E, Ctx, T> crate::lifecycle::ports::RuntimeWorldAncestryService
    for RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    fn observe_mainline_revision(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        revision: u64,
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial> {
        use CompositeMergeBaseDenial as Denial;
        self.owner_identity()
            .admit_branch_authority(head.lifecycle_incarnation().owner_identity())
            .map_err(|_| Denial::HistoryUnavailable)?;
        let cell = self
            .state
            .branches
            .branch_cell_by_lifecycle(head.lifecycle_incarnation())
            .filter(|cell| !cell.is_retired_or_retiring())
            .ok_or(Denial::HistoryUnavailable)?;
        if revision < cell.initial_generation().get() {
            return Err(Denial::HistoryUnavailable);
        }
        let distance = head
            .reference_generation()
            .get()
            .checked_sub(revision)
            .ok_or(Denial::HistoryUnavailable)?;
        let commit =
            self.state
                .history
                .mainline_position(request, head.selected_commit(), distance)?;
        let branch = (head.branch_identity(), head.lifecycle_incarnation());
        let generation = crate::identity::ProductBranchReferenceGeneration::readmitted(revision);
        history::observe_retained(self, branch, generation, commit)
            .map_err(|_| Denial::HistoryUnavailable)
    }

    fn provenance_since(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        after_revision: u64,
    ) -> Result<
        worth_execution::ExecutionArray<crate::history::RetainedCommitProvenance>,
        CompositeMergeBaseDenial,
    > {
        self.owner_identity()
            .admit_branch_authority(head.lifecycle_incarnation().owner_identity())
            .map_err(|_| CompositeMergeBaseDenial::HistoryUnavailable)?;
        let cell = self
            .state
            .branches
            .branch_cell_by_lifecycle(head.lifecycle_incarnation())
            .filter(|cell| !cell.is_retired_or_retiring())
            .ok_or(CompositeMergeBaseDenial::HistoryUnavailable)?;
        let floor = cell.initial_generation().get().saturating_sub(1);
        self.state.history.provenance_since(
            request,
            head.selected_commit(),
            head.reference_generation().get(),
            after_revision.max(floor),
        )
    }

    fn observe_archive_ancestor(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        (domain, ordinal): (HomeIncarnationDomain, u64),
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial> {
        if domain != self.event_domain() {
            return Err(CompositeMergeBaseDenial::EmptyIntersection);
        }
        let commit = CompositeCommitIdentity::issued(self.owner_identity(), ordinal);
        self.observe_ancestor(request, head, &commit)
    }

    fn archived_commit(
        &self,
        request: &ExecutionRequest<'_, '_>,
        (domain, ordinal): (HomeIncarnationDomain, u64),
    ) -> Result<Option<RetainedMergeBases>, CompositeMergeBaseDenial> {
        if domain != self.event_domain() {
            return Ok(None);
        }
        let commit = CompositeCommitIdentity::issued(self.owner_identity(), ordinal);
        let history = &self.state.history;
        match history.maximal_common_ancestors(request, &commit, &commit) {
            Ok(itself) => Ok(Some(itself)),
            Err(CompositeMergeBaseDenial::HistoryUnavailable) => Ok(None),
            Err(cause) => Err(cause),
        }
    }

    fn observe_recorded_step(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        ordinal: u64,
        budget: NonZeroUsize,
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial> {
        let commit = CompositeCommitIdentity::issued(self.owner_identity(), ordinal);
        match self.observe_line_step(request, head, &commit, budget, LineStep::Back) {
            Ok(ancestor) => Ok(ancestor),
            Err(_) => self.observe_redo_step(request, head, &commit, budget),
        }
    }

    fn observe_redo_step(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        commit: &CompositeCommitIdentity,
        budget: NonZeroUsize,
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial> {
        self.observe_line_step(request, head, commit, budget, LineStep::Forward)
    }

    fn observe_ancestor(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        commit: &CompositeCommitIdentity,
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial> {
        use CompositeMergeBaseDenial as Denial;
        let history = &self.state.history;
        let bases = history.maximal_common_ancestors(request, head.selected_commit(), commit)?;
        // A commit is the only base of itself and what descends from it.
        let ancestor = bases.named(commit).ok_or(Denial::EmptyIntersection)?;
        let observed = history::observe_retained(
            self,
            (head.branch_identity(), head.lifecycle_incarnation()),
            head.reference_generation(),
            ancestor,
        );
        observed.map_err(|_| Denial::HistoryUnavailable)
    }

    fn merge_bases(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
    ) -> Result<RetainedMergeBases, CompositeMergeBaseDenial> {
        self.state.history.maximal_common_ancestors(
            request,
            target.selected_commit(),
            source.selected_commit(),
        )
    }

    fn merge_bases_of_retained(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &CompositeRuntimeWorldCommit,
        source: &CompositeRuntimeWorldCommit,
    ) -> Result<RetainedMergeBases, CompositeMergeBaseDenial> {
        self.state
            .history
            .maximal_common_ancestors(request, target.identity(), source.identity())
    }

    fn exclusive_range(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        below: &CompositeRuntimeWorldCommit,
        budget: NonZeroUsize,
    ) -> Result<RetainedCommitRange, CompositeMergeBaseDenial> {
        self.state.history.exclusive_range(
            request,
            self.event_domain(),
            head.selected_commit(),
            below.identity(),
            budget,
        )
    }

    fn directed_patch(
        &self,
        request: &ExecutionRequest<'_, '_>,
        commit: &ProductBranchObservation,
        named: Option<u8>,
        budget: NonZeroUsize,
    ) -> Result<RetainedDirectedPatch, DirectedPatchDenial> {
        self.state.history.directed_patch(
            request,
            self.event_domain(),
            commit.selected_commit(),
            named,
            budget,
        )
    }

    fn patch_standing(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        (commit, parent): (&ProductBranchObservation, &CompositeRuntimeWorldCommit),
        budget: NonZeroUsize,
    ) -> Result<PatchStandingReport, CompositeMergeBaseDenial> {
        self.state.history.patch_standing(
            request,
            target.selected_commit(),
            (commit.selected_commit(), parent.identity()),
            budget,
        )
    }

    fn fast_forward_relation(
        &self,
        request: &ExecutionRequest<'_, '_>,
        target: &ProductBranchObservation,
        source: &ProductBranchObservation,
        budget: Option<NonZeroUsize>,
    ) -> Result<RetainedFastForward, CompositeMergeBaseDenial> {
        self.state.history.first_parent_fast_forward(
            request,
            target.selected_commit(),
            source.selected_commit(),
            budget,
        )
    }
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// The domain this World's events are authored in. A memory World has no
    /// recorded domain, and no other World in its process has its owner.
    fn event_domain(&self) -> HomeIncarnationDomain {
        let recorded = self
            .state
            .durable
            .as_ref()
            .and_then(|durable| durable.binding().incarnation_domain());
        recorded.unwrap_or_else(|| {
            let mut digest = Sha256Digest::default();
            digest.update(b"worth.ephemeral-world-domain.v1\0");
            digest.update(&self.owner_identity().get().to_le_bytes());
            HomeIncarnationDomain::from_entropy(digest.finish())
                .expect("a digest is not the zero digest")
        })
    }
}

/// Which way along the head's first-parent line a step looks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LineStep {
    /// To a commit the head descends from by first parents.
    Back,
    /// To a retained commit descending from the head by first parents.
    Forward,
}

impl<D, I, E, Ctx, T> RuntimeWorldOwnerRoot<D, I, E, Ctx, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    /// `commit` observed on `head`'s reference, where it is on the head's own
    /// first-parent line. Only the line between the two is walked, so a step
    /// back to a commit whose own parents history no longer holds still
    /// observes.
    fn observe_line_step(
        &self,
        request: &ExecutionRequest<'_, '_>,
        head: &ProductBranchObservation,
        commit: &CompositeCommitIdentity,
        budget: NonZeroUsize,
        way: LineStep,
    ) -> Result<ProductBranchObservation, CompositeMergeBaseDenial> {
        use crate::history::FastForwardRelation::FastForward;
        use CompositeMergeBaseDenial as Denial;
        let history = &self.state.history;
        let (older, newer) = match way {
            LineStep::Back => (commit, head.selected_commit()),
            LineStep::Forward => (head.selected_commit(), commit),
        };
        let line = history.first_parent_fast_forward(request, older, newer, Some(budget))?;
        if line.relation() != FastForward {
            return Err(Denial::EmptyIntersection);
        }
        let itself = history.maximal_common_ancestors(request, commit, commit)?;
        let step = itself.named(commit).ok_or(Denial::HistoryUnavailable)?;
        history::observe_retained(
            self,
            (head.branch_identity(), head.lifecycle_incarnation()),
            head.reference_generation(),
            step,
        )
        .map_err(|_| Denial::HistoryUnavailable)
    }
}
