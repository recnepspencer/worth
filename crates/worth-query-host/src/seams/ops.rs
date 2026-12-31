//! Operator session, branch, and ref-transaction runtime trait implementations.

use worth_authz::{FreshAuthProof, Grant, GrantTarget, Rights};
use worth_home::BranchIntent;
use worth_id::{BranchId, CommitId, EntityId};
use worth_merge::ApprovalDigest;
use worth_query_decl::{
    lowering::{FoldSubject, ReaderFold, ReleasedFold},
    Action, Declares, Entity, EntityRef, FieldRef, FieldType, Fold, Index, IndexProbe, Record,
    Reduced, WorthAction, WorthEntity, WorthFold, WorthIndex, WorthProgram, WorthRecord, WorthRow,
    WorthSettledRow,
};
use worth_query_runtime::{
    ChangesDriver, LiveFoldDriver, LiveId, LiveSettledDriver, RuntimeBranchesOps,
    RuntimeConflictReviewOps, RuntimeReadiness, RuntimeRefTxOps, RuntimeSessionOps,
    SignedMergeStatus, SignedPlanState, StagedSignedState, TagChange,
};
use worth_relational::{BranchHead, ExpectedSharingToken, Sharing};
use worth_value::Value;

use super::ops_live::{changes_driver, fold_driver, settled_driver};
use crate::disclose::DisclosedEntity;
use crate::home::{ApprovalProposal, ApprovalReadiness, Home};
use crate::live::{Frame, Pace};
use crate::read::{PreviewSnapshot, ReviewedHead, RowChange, Shown};
use crate::session::{Conflict, ConflictReview, RefTransaction, Session, SessionBranches};
use crate::write::{ActionPlan, Draft};
use crate::Error;

impl<P> RuntimeSessionOps<P> for Session<P> {
    type Shown = Shown<P>;
    type ReviewedHead = ReviewedHead;
    type Disclosed<E> = DisclosedEntity<E>;
    type Preview<'a> = PreviewSnapshot<'a, P>;
    type ActionPlan<A> = ActionPlan<A>;
    type Pace = Pace;
    type ChangesFrame = Frame<u64, Vec<RowChange>>;
    type FoldFrame<T> = Frame<T, T>;
    type Readiness = ApprovalReadiness;
    type Proposal = ApprovalProposal;

    fn runtime_wrap_proposal(raw: worth_home::ApprovalProposal) -> Self::Proposal {
        ApprovalProposal::new(raw)
    }

    fn runtime_grant(&self, grant: &Grant) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.grant_inner(grant)
    }
    fn runtime_revoke(&self, target: GrantTarget, grant: EntityId) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.revoke_inner(target, grant)
    }
    fn runtime_add_member(&self, member: EntityId, group: EntityId) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.add_member_inner(member, group)
    }
    fn runtime_remove_member(&self, member: EntityId, group: EntityId) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.remove_member_inner(member, group)
    }
    fn runtime_record<R: WorthRecord>(
        &self,
        key: &[Value],
    ) -> Result<Option<Self::Disclosed<R>>, Error>
    where
        P: Declares<Record, R>,
    {
        self.record_inner(key)
    }
    fn runtime_is_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.is_nonce_spent_inner(space, digest)
    }
    fn runtime_home_row<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
    ) -> Result<Self::Disclosed<E>, Error>
    where
        P: Declares<Entity, E>,
    {
        self.home_row_inner(id)
    }
    fn runtime_is_speculative(&self) -> Result<bool, Error> {
        self.is_speculative_inner()
    }
    fn runtime_durable_branch_head(&self) -> Result<BranchHead, Error> {
        self.durable_branch_head_inner()
    }
    fn runtime_decode_reviewed_head(&self, bytes: &[u8]) -> Result<Self::ReviewedHead, Error> {
        self.decode_reviewed_head_inner(bytes)
    }
    fn runtime_durable_shown(&self) -> Result<Self::Shown, Error> {
        self.durable_shown_inner()
    }
    fn runtime_expected_sharing(&self) -> Result<ExpectedSharingToken, Error> {
        self.expected_sharing_inner()
    }
    fn runtime_has_unrestricted_read_disclosure(&self) -> Result<bool, Error> {
        self.has_unrestricted_read_disclosure_inner()
    }
    fn runtime_plan_branch_action<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow>(
        &self,
        source: BranchId,
        subject: EntityId,
        input: A,
        intent: &BranchIntent,
    ) -> Result<Self::ActionPlan<A>, Error>
    where
        P: WorthProgram + Declares<Action, A>,
    {
        self.plan_branch_action_inner(source, subject, input, intent)
    }

    fn runtime_changes(&self) -> Result<ChangesDriver<Self::ChangesFrame>, Error> {
        Ok(changes_driver(self.changes()?))
    }

    fn runtime_live_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFoldDriver<Self::FoldFrame<Reduced<F::Summary>>, Self::ChangesFrame>, Error>
    where
        P: Declares<Fold, F>,
    {
        Ok(fold_driver(self.live_fold_inner::<F>(root)?))
    }

    fn runtime_live_released<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFoldDriver<Self::FoldFrame<Option<F::Summary>>, Self::ChangesFrame>, Error>
    where
        P: Declares<Fold, F>,
    {
        Ok(fold_driver(self.live_released_inner::<F>(root)?))
    }

    fn runtime_live_settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: IndexProbe,
        pace: Self::Pace,
    ) -> Result<LiveSettledDriver<I::On, Self::Disclosed<I::On>, Self::ChangesFrame>, Error>
    where
        P: Declares<Index, I>,
    {
        Ok(settled_driver(self.live_settled_inner::<I>(probe, pace)?))
    }

    fn runtime_inspect_signed_merge<
        A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow,
        R,
    >(
        &self,
        plan: &SignedPlanState,
        inspect: impl FnOnce(&A, &Self::Preview<'_>) -> Result<R, Error>,
    ) -> Result<(Self::Readiness, R), Error>
    where
        P: WorthProgram + Declares<Action, A>,
    {
        self.inspect_signed_merge_inner(plan, inspect)
    }

    fn runtime_prepare_signed_merge<
        A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow,
        R,
    >(
        &self,
        plan: &SignedPlanState,
        proof: Option<&FreshAuthProof>,
        inspect: impl FnOnce(&Self::Preview<'_>) -> Result<R, Error>,
    ) -> Result<Result<(StagedSignedState, R), SignedMergeStatus>, Error>
    where
        P: WorthProgram + Declares<Action, A>,
    {
        self.prepare_signed_merge_inner::<A, R>(plan, proof, inspect)
    }

    fn runtime_publish_signed_merge(
        &self,
        staged: StagedSignedState,
    ) -> Result<SignedMergeStatus, Error>
    where
        P: WorthProgram,
    {
        self.publish_signed_merge_inner(staged)
    }

    fn runtime_signed_merge_status(
        &self,
        ticket: [u8; 32],
        expected: ApprovalDigest,
    ) -> Result<SignedMergeStatus, Error>
    where
        P: WorthProgram,
    {
        self.signed_merge_status_inner(ticket, expected)
    }

    fn runtime_live_impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Vec<LiveId>, Error>
    where
        P: Declares<Entity, E>,
    {
        let core = &self.inner.core;
        core.open_view(self.inner.branch()?, self.inner.reader(), None)?;
        let table = E::ENTITY.table();
        let aspect = core.lowered.layout(table)?.aspect_of(field.index())?;
        self.inner
            .watches
            .lock()?
            .impact(self.inner.reader(), table, aspect)
    }
}

impl RuntimeReadiness for ApprovalReadiness {
    fn runtime_readiness_raw(&self) -> &worth_home::ApprovalReadiness {
        &self.0
    }
}

impl<P> RuntimeBranchesOps<P> for SessionBranches<'_, P> {
    type Review
        = ConflictReview<P>
    where
        P: WorthProgram;
    type Readiness = ApprovalReadiness;

    fn runtime_tag(&self, branch: BranchId, slot: u32) -> Result<Option<CommitId>, Error> {
        self.tag_inner(branch, slot)
    }
    fn runtime_change_tag(
        &self,
        branch: BranchId,
        slot: u32,
        change: TagChange,
    ) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.change_tag_inner(branch, slot, change)
    }
    fn runtime_is_speculative(&self, branch: BranchId) -> Result<bool, Error> {
        self.is_speculative_inner(branch)
    }
    fn runtime_create_withholding(&self, name: &str, withheld: Rights) -> Result<BranchId, Error>
    where
        P: WorthProgram,
    {
        self.create_withholding_inner(name, withheld)
    }
    fn runtime_delete_expected(
        &self,
        branch: BranchId,
        head: &BranchHead,
        sharing: &ExpectedSharingToken,
    ) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.delete_expected_inner(branch, head, sharing)
    }
    fn runtime_save_merge_review_choices(
        &self,
        review: &Self::Review,
    ) -> Result<Self::Review, Error>
    where
        P: WorthProgram,
    {
        self.save_merge_review_choices_inner(review)
    }
    fn runtime_resume_merge_review(&self, source: BranchId) -> Result<Option<Self::Review>, Error>
    where
        P: WorthProgram,
    {
        self.resume_merge_review_inner(source)
    }
    fn runtime_discard_merge_review(&self, source: BranchId) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.discard_merge_review_inner(source)
    }
    fn runtime_readiness_for(
        &self,
        review: &Self::Review,
        lander: EntityId,
    ) -> Result<Self::Readiness, Error>
    where
        P: WorthProgram,
    {
        self.readiness_for_inner(review, lander)
    }
    fn runtime_reapply_undone_merge(&self, commit: CommitId) -> Result<worth_home::Receipt, Error>
    where
        P: WorthProgram,
    {
        self.reapply_undone_merge_inner(commit)
    }
}

impl<P: WorthProgram> RuntimeRefTxOps<P> for RefTransaction<'_, P> {
    type Home = Home<P>;
    type Review = ConflictReview<P>;
    type Draft<'d, A> = Draft<'d, P, A>;

    fn runtime_target_in(&self, home: &Self::Home) -> Option<BranchId> {
        self.target_in_inner(home)
    }
    fn runtime_set_sharing(self, branch: BranchId, sharing: Sharing) -> Self {
        self.set_sharing_inner(branch, sharing)
    }
    fn runtime_plan_signed_merge<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow>(
        self,
        reviewed: &Self::Review,
        ticket: [u8; 32],
        subject: EntityId,
        input: A,
        draft: impl FnOnce(&mut Self::Draft<'_, A>, &A) -> Result<(), Error>,
    ) -> Result<SignedPlanState, Error>
    where
        P: Declares<Action, A>,
    {
        self.plan_signed_merge_inner(reviewed, ticket, subject, input, draft)
    }
}

impl<P: WorthProgram> RuntimeConflictReviewOps<P> for ConflictReview<P> {
    type Conflict = Conflict;
    type Preview<'a> = PreviewSnapshot<'a, P>;

    fn runtime_fast_forward(&self) -> bool {
        self.fast_forward()
    }

    fn runtime_up_to_date(&self) -> bool {
        self.up_to_date()
    }

    fn runtime_clone_merge(&self) -> Result<Self, Error> {
        self.clone_merge()
    }

    fn runtime_carry_merge(&mut self, earlier: &Self) -> Result<Vec<Self::Conflict>, Error> {
        self.carry_merge(earlier)
    }

    fn runtime_revert_commits(&self) -> Result<(CommitId, CommitId, CommitId), Error> {
        self.revert_commits()
    }

    fn runtime_inspect_revert_sides<R>(
        &self,
        read: impl FnOnce(
            &Self::Preview<'_>,
            &Self::Preview<'_>,
            &Self::Preview<'_>,
        ) -> Result<R, Error>,
    ) -> Result<R, Error> {
        self.inspect_revert_sides(read)
    }
}
