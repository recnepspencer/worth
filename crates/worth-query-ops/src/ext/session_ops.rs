//! Operator extension trait on [`Session`].

use worth_authz::{FreshAuthProof, Grant, GrantTarget};
use worth_home::BranchIntent;
use worth_id::{BranchId, CommitId, EntityId};
use worth_query_decl::lowering::{
    Action, Declares, Entity, FieldRef, FieldType, Fold, FoldSubject, Index, Latest, Observed,
    ProgramScope, ReaderFold, Record, Reduced, ReleasedFold, WorthAction, WorthAnswer, WorthEntity,
    WorthFold, WorthIndex, WorthObservedChannel, WorthRecord, WorthRow, WorthSettledRow, Writes,
};
use worth_query_decl::{EntityRef, WorthProgram};
use worth_query_host::{
    Acted, ActionPlan, ApprovalDigest, ApprovalReadiness, DisclosedEntity, Draft, Error, Pace,
    PreviewSnapshot, ReviewedHead, Shown,
};
use worth_query_runtime::{
    CommitLogPage, CommitRecord, LiveId, PlatformRecordGrant, SignedMergeStatus,
};
use worth_relational::{BranchHead, ExpectedSharingToken};
use worth_value::Timestamp;

use crate::{
    Changes, LiveFold, LiveSettled, SignedMergePlan, SignedMergePreparation, StagedSignedMerge,
};

/// A platform-installed job-supply operation executed by
/// [`OpsSessionExt::try_supply`] without exposing a caller `Draft` closure.
// v2-guard: law-trait
pub trait PlatformSupply<P: WorthProgram> {
    type Answer: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>;
    type Action: WorthAction + Writes<Self::Answer>;
    type Output;
    type Refusal: From<Error>;

    fn row(&self) -> EntityRef<Self::Answer>;

    fn apply(
        &mut self,
        draft: &mut Draft<'_, P, Self::Action>,
        grant: &PlatformRecordGrant<P>,
    ) -> Result<Self::Output, Self::Refusal>;
}

/// Operator extensions on [`Session`](worth_query_host::Session): replicas,
/// observed channels, live change/fold/settled feeds, signed merges, standing
/// governance, and platform-installed supply.
// v2-guard: law-trait
pub trait OpsSessionExt<P: ProgramScope> {
    fn replicated_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<E::View, Error>
    where
        P: Declares<Entity, E>;

    fn enroll_reporter<C: WorthObservedChannel>(
        &self,
        until: Timestamp,
    ) -> Result<worth_query_runtime::ReportConnection, Error>
    where
        P: Declares<Observed, C>;

    fn branch_effect_posture(&self) -> Result<worth_relational::EffectPosture, Error>;

    fn try_supply<U: PlatformSupply<P>>(
        &self,
        grant: &PlatformRecordGrant<P>,
        supply: U,
    ) -> Result<Acted<U::Output>, U::Refusal>
    where
        P: WorthProgram;

    fn grant(&self, grant: &Grant) -> Result<(), Error>
    where
        P: WorthProgram;
    fn revoke(&self, target: GrantTarget, grant: EntityId) -> Result<(), Error>
    where
        P: WorthProgram;
    fn add_member(&self, member: EntityId, group: EntityId) -> Result<(), Error>
    where
        P: WorthProgram;
    fn remove_member(&self, member: EntityId, group: EntityId) -> Result<(), Error>
    where
        P: WorthProgram;

    fn record<R: WorthRecord>(&self, key: &R::Key) -> Result<Option<DisclosedEntity<R>>, Error>
    where
        P: Declares<Record, R>;
    fn is_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error>;
    fn home_row<E: WorthEntity>(&self, id: EntityRef<E>) -> Result<DisclosedEntity<E>, Error>
    where
        P: Declares<Entity, E>;

    fn report<C: WorthObservedChannel>(
        &self,
        sequence: u64,
        value: C,
    ) -> Result<worth_query_runtime::ReportStatus, Error>
    where
        P: WorthProgram + Declares<Observed, C>;
    fn observed<C: WorthObservedChannel>(
        &self,
        subject: EntityId,
    ) -> Result<worth_query_runtime::ObservedValue<C>, Error>
    where
        P: WorthProgram + Declares<Observed, C>;

    fn is_speculative(&self) -> Result<bool, Error>;
    fn durable_branch_head(&self) -> Result<BranchHead, Error>;
    fn decode_reviewed_head(&self, bytes: &[u8]) -> Result<ReviewedHead, Error>;
    fn durable_shown(&self) -> Result<Shown<P>, Error>;
    fn expected_sharing(&self) -> Result<ExpectedSharingToken, Error>;
    fn has_unrestricted_read_disclosure(&self) -> Result<bool, Error>;

    fn plan_branch_action<A: WorthAction<Basis = Latest> + WorthRow>(
        &self,
        source: BranchId,
        input: A,
        intent: &BranchIntent,
    ) -> Result<ActionPlan<A>, Error>
    where
        P: WorthProgram + Declares<Action, A>;

    fn changes(&self) -> Result<Changes, Error>;

    fn live_fold<F: WorthFold<Audience = ReaderFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFold<Reduced<F::Summary>>, Error>
    where
        P: Declares<Fold, F>;

    fn live_released<F: WorthFold<Audience = ReleasedFold>>(
        &self,
        root: EntityRef<FoldSubject<F>>,
    ) -> Result<LiveFold<Option<F::Summary>>, Error>
    where
        P: Declares<Fold, F>;

    fn live_settled<I: WorthIndex<On: WorthSettledRow>>(
        &self,
        probe: impl Into<I::Probe>,
        pace: Pace,
    ) -> Result<LiveSettled<I::On>, Error>
    where
        P: Declares<Index, I>;

    fn inspect_signed_merge<A: WorthAction<Basis = Latest> + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        inspect: impl FnOnce(&A, &PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<(ApprovalReadiness, R), Error>
    where
        P: WorthProgram + Declares<Action, A>;

    fn prepare_signed_merge<A: WorthAction<Basis = Latest> + WorthRow, R>(
        &self,
        plan: &SignedMergePlan<P, A>,
        proof: Option<&FreshAuthProof>,
        inspect: impl FnOnce(&PreviewSnapshot<'_, P>) -> Result<R, Error>,
    ) -> Result<SignedMergePreparation<P, R>, Error>
    where
        P: WorthProgram + Declares<Action, A>;

    fn publish_signed_merge(
        &self,
        staged: StagedSignedMerge<P>,
    ) -> Result<SignedMergeStatus, Error>
    where
        P: WorthProgram;

    fn signed_merge_status(
        &self,
        ticket: [u8; 32],
        expected: ApprovalDigest,
    ) -> Result<SignedMergeStatus, Error>
    where
        P: WorthProgram;

    fn branch_moves(&self) -> worth_signal::DeliveryCursor<BranchId>;
    fn follows(&self, moves: &worth_signal::DeliveryCursor<BranchId>) -> bool;
    fn commit_log(&self, after: Option<CommitId>, limit: usize) -> Result<CommitLogPage, Error>;
    fn commit_info(&self, commit: CommitId) -> Result<Option<CommitRecord>, Error>;
    fn live_impact<E: WorthEntity, T: FieldType, const I: u16>(
        &self,
        field: FieldRef<E, T, I>,
    ) -> Result<Vec<LiveId>, Error>
    where
        P: Declares<Entity, E>;
}
