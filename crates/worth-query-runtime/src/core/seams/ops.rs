//! Operator session, branch, ref-transaction, live, committed, and query-page
//! internal runtime seams implemented by `worth-query-host`.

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
use worth_relational::{BranchHead, DerivedReport, ExpectedSharingToken, Sharing};
use worth_value::Value;

use super::drivers::{
    ChangesDriver, LiveFoldDriver, LiveSettledDriver, SignedPlanState, StagedSignedState,
};
use crate::{Error, LiveId, LiveStats, QueryPlan, SignedMergeStatus, TagChange};

/// Internal seam implemented by `worth_query_host::Committed`.
// v2-guard: law-trait
pub trait RuntimeCommitted {
    fn runtime_lsn(&self) -> u64;
    fn runtime_attempts(&self) -> u8;
    fn runtime_derived(&self) -> DerivedReport;
}

/// Internal seam implemented by `worth_query_host::QueryPage<E>`.
// v2-guard: law-trait
pub trait RuntimeQueryPage {
    fn runtime_plan(&self) -> QueryPlan;
}

/// Internal seam implemented by `worth_query_host::Live<P, Q>`.
// v2-guard: law-trait
pub trait RuntimeLive {
    fn runtime_stats(&self) -> LiveStats;
    fn runtime_id(&self) -> LiveId;
}

/// Internal seam implemented by `worth_query_host::LiveGroup<P, Q, K>`.
// v2-guard: law-trait
pub trait RuntimeLiveGroup {
    fn runtime_stats(&self) -> LiveStats;
    fn runtime_id(&self) -> LiveId;
}

/// Internal seam implemented by `worth_query_host::ApprovalReadiness` to expose
/// full per-gate/per-rule approval details to `worth-query-ops`.
// v2-guard: law-trait
pub trait RuntimeReadiness {
    fn runtime_readiness_raw(&self) -> &worth_home::ApprovalReadiness;
}

/// Internal seam implemented by `worth_query_host::Session<P>` for operator extensions.
// v2-guard: law-trait
pub trait RuntimeSessionOps<P> {
    type Shown;
    type ReviewedHead;
    type Disclosed<E>;
    type Preview<'a>;
    type ActionPlan<A>;
    type Pace;
    type ChangesFrame;
    type FoldFrame<T>;
    type Readiness;
    type Proposal;

    fn runtime_wrap_proposal(raw: worth_home::ApprovalProposal) -> Self::Proposal;

    fn runtime_grant(&self, grant: &Grant) -> Result<(), Error>
    where
        P: WorthProgram;
    fn runtime_revoke(&self, target: GrantTarget, grant: EntityId) -> Result<(), Error>
    where
        P: WorthProgram;
    fn runtime_add_member(&self, member: EntityId, group: EntityId) -> Result<(), Error>
    where
        P: WorthProgram;
    fn runtime_remove_member(&self, member: EntityId, group: EntityId) -> Result<(), Error>
    where
        P: WorthProgram;

    fn runtime_record<R: WorthRecord>(
        &self,
        key: &[Value],
    ) -> Result<Option<Self::Disclosed<R>>, Error>
    where
        P: Declares<Record, R>;
    fn runtime_is_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error>;
    fn runtime_home_row<E: WorthEntity>(
        &self,
        id: EntityRef<E>,
    ) -> Result<Self::Disclosed<E>, Error>
    where
        P: Declares<Entity, E>;

    fn runtime_is_speculative(&self) -> Result<bool, Error>;
    fn runtime_durable_branch_head(&self) -> Result<BranchHead, Error>;
    fn runtime_decode_reviewed_head(&self, bytes: &[u8]) -> Result<Self::ReviewedHead, Error>;
    fn runtime_durable_shown(&self) -> Result<Self::Shown, Error>;
    fn runtime_expected_sharing(&self) -> Result<ExpectedSharingToken, Error>;
    fn runtime_has_unrestricted_read_disclosure(&self) -> Result<bool, Error>;

    fn runtime_plan_branch_action<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow>(
        &self,
        source: BranchId,
        subject: EntityId,
        input: A,
        intent: &BranchIntent,
    ) -> Result<Self::ActionPlan<A>, Error>
    where
        P: WorthProgram + Declares<Action, A>;

    fn runtime_changes(&self) -> Result<ChangesDriver<Self::ChangesFrame>, Error>;

    fn runtime_live_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFoldDriver<Self::FoldFrame<Reduced<F::Summary>>, Self::ChangesFrame>, Error>
    where
        P: Declares<Fold, F>;

    fn runtime_live_released<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFoldDriver<Self::FoldFrame<Option<F::Summary>>, Self::ChangesFrame>, Error>
    where
        P: Declares<Fold, F>;

    fn runtime_live_settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: IndexProbe,
        pace: Self::Pace,
    ) -> Result<LiveSettledDriver<I::On, Self::Disclosed<I::On>, Self::ChangesFrame>, Error>
    where
        P: Declares<Index, I>;

    fn runtime_inspect_signed_merge<
        A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow,
        R,
    >(
        &self,
        plan: &SignedPlanState,
        inspect: impl FnOnce(&A, &Self::Preview<'_>) -> Result<R, Error>,
    ) -> Result<(Self::Readiness, R), Error>
    where
        P: WorthProgram + Declares<Action, A>;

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
        P: WorthProgram + Declares<Action, A>;

    fn runtime_publish_signed_merge(
        &self,
        staged: StagedSignedState,
    ) -> Result<SignedMergeStatus, Error>
    where
        P: WorthProgram;

    fn runtime_signed_merge_status(
        &self,
        ticket: [u8; 32],
        expected: ApprovalDigest,
    ) -> Result<SignedMergeStatus, Error>
    where
        P: WorthProgram;

    fn runtime_live_impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Vec<LiveId>, Error>
    where
        P: Declares<Entity, E>;
}

/// Internal seam implemented by `worth_query_host::SessionBranches<'_, P>`.
// v2-guard: law-trait
pub trait RuntimeBranchesOps<P> {
    type Review
    where
        P: WorthProgram;
    type Readiness;

    fn runtime_tag(&self, branch: BranchId, slot: u32) -> Result<Option<CommitId>, Error>;
    fn runtime_change_tag(
        &self,
        branch: BranchId,
        slot: u32,
        change: TagChange,
    ) -> Result<(), Error>
    where
        P: WorthProgram;
    fn runtime_is_speculative(&self, branch: BranchId) -> Result<bool, Error>;
    fn runtime_create_withholding(&self, name: &str, withheld: Rights) -> Result<BranchId, Error>
    where
        P: WorthProgram;
    fn runtime_delete_expected(
        &self,
        branch: BranchId,
        head: &BranchHead,
        sharing: &ExpectedSharingToken,
    ) -> Result<(), Error>
    where
        P: WorthProgram;
    fn runtime_save_merge_review_choices(
        &self,
        review: &Self::Review,
    ) -> Result<Self::Review, Error>
    where
        P: WorthProgram;
    fn runtime_resume_merge_review(&self, source: BranchId) -> Result<Option<Self::Review>, Error>
    where
        P: WorthProgram;
    fn runtime_discard_merge_review(&self, source: BranchId) -> Result<(), Error>
    where
        P: WorthProgram;
    fn runtime_readiness_for(
        &self,
        review: &Self::Review,
        lander: EntityId,
    ) -> Result<Self::Readiness, Error>
    where
        P: WorthProgram;
    fn runtime_reapply_undone_merge(&self, commit: CommitId) -> Result<worth_home::Receipt, Error>
    where
        P: WorthProgram;
}

/// Internal seam implemented by `worth_query_host::RefTransaction<'_, P>`.
// v2-guard: law-trait
pub trait RuntimeRefTxOps<P: WorthProgram>: Sized {
    type Home;
    type Review;
    type Draft<'d, A>;

    fn runtime_target_in(&self, home: &Self::Home) -> Option<BranchId>;
    fn runtime_set_sharing(self, branch: BranchId, sharing: Sharing) -> Self;
    fn runtime_plan_signed_merge<A: WorthAction<Basis = worth_query_decl::Latest> + WorthRow>(
        self,
        reviewed: &Self::Review,
        ticket: [u8; 32],
        subject: EntityId,
        input: A,
        draft: impl FnOnce(&mut Self::Draft<'_, A>, &A) -> Result<(), Error>,
    ) -> Result<SignedPlanState, Error>
    where
        P: Declares<Action, A>;
}

/// Internal seam implemented by `worth_query_host::ConflictReview<P>` for
/// advanced merge/revert inspection and choice carrying.
// v2-guard: law-trait
pub trait RuntimeConflictReviewOps<P: WorthProgram>: Sized {
    type Conflict;
    type Preview<'a>;

    fn runtime_fast_forward(&self) -> bool;
    fn runtime_up_to_date(&self) -> bool;
    fn runtime_clone_merge(&self) -> Result<Self, Error>;
    fn runtime_carry_merge(&mut self, earlier: &Self) -> Result<Vec<Self::Conflict>, Error>;
    fn runtime_revert_commits(&self) -> Result<(CommitId, CommitId, CommitId), Error>;
    fn runtime_inspect_revert_sides<R>(
        &self,
        read: impl FnOnce(
            &Self::Preview<'_>,
            &Self::Preview<'_>,
            &Self::Preview<'_>,
        ) -> Result<R, Error>,
    ) -> Result<R, Error>;
}
