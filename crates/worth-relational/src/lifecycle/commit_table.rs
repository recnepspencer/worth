//! The operations that publish a commit or move a branch, and the one
//! table stating how each passes through the lifecycle.

use super::stage::{
    BranchPrecondition as B, CommitStageSpec, ConflictSurface as C, Fence as F, PolicyCheck as G,
    PrincipalPolicy as P, ProtectionCheck as X, Publication as U, SourceRead as S,
};

/// An operation that publishes a commit or moves a branch.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CommitLifecycle {
    /// `Home::act`, and `Home::begin` without a principal with `Home::commit`.
    Act,
    /// `Home::begin` with a principal, then `Home::commit`.
    ActAsPrincipal,
    /// `Home::commit` with an expected head.
    CommitExpected,
    /// `Home::merge_branch`.
    MergeBranch,
    /// `Home::preview_merge`.
    PreviewMerge,
    /// `Home::cherry_pick`.
    CherryPick,
    /// `Home::revert_commit`.
    RevertCommit,
    /// `Home::reapply_undone_merge`.
    ReapplyMerge,
    /// `Home::undo`, by a principal or trusted.
    Undo,
    /// `Home::redo`, by a principal or trusted.
    Redo,
    /// `Home::adopt_gesture`.
    AdoptGesture,
    /// `Home::with_program_transition`.
    ProgramTransition,
    /// `Home::run_with_key`.
    KeyedRun,
    /// One firing of `Home::fire_due`.
    FireSchedule,
    /// `Home::reconcile_branch`.
    ReconcileBranch,
}

impl CommitLifecycle {
    pub const ALL: &'static [Self] = &[
        Self::Act,
        Self::ActAsPrincipal,
        Self::CommitExpected,
        Self::MergeBranch,
        Self::PreviewMerge,
        Self::CherryPick,
        Self::RevertCommit,
        Self::ReapplyMerge,
        Self::Undo,
        Self::Redo,
        Self::AdoptGesture,
        Self::ProgramTransition,
        Self::KeyedRun,
        Self::FireSchedule,
        Self::ReconcileBranch,
    ];

    /// How this operation passes through the lifecycle.
    pub const fn spec(self) -> CommitStageSpec {
        match self {
            Self::Act => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::Trusted,
                source_read: S::NotApplicable,
                protection: X::None,
                branch: B::Exists,
                publishes: U::Commit,
                conflict: C::ReadSet,
                policy: G::GatesAtSeal,
            },
            Self::ActAsPrincipal | Self::KeyedRun | Self::FireSchedule => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::ActorIfPresent,
                source_read: S::NotApplicable,
                protection: X::DirectWriteWithActor,
                branch: B::Exists,
                publishes: U::Commit,
                conflict: C::ReadSet,
                policy: G::GatesAtSeal,
            },
            Self::CommitExpected => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::ActorIfPresent,
                source_read: S::NotApplicable,
                protection: X::DirectWriteWithActor,
                branch: B::HeadAtExpected,
                publishes: U::Commit,
                conflict: C::ExpectedHead,
                policy: G::GatesAtSeal,
            },
            Self::MergeBranch => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::MergeGate,
                source_read: S::WhenPrincipalBound,
                protection: X::MergeIntoAndSource,
                branch: B::HeadAtPlan,
                publishes: U::CommitOrFastForward,
                conflict: C::MergePlan,
                policy: G::GatesAndQuorum,
            },
            Self::PreviewMerge => CommitStageSpec {
                fence: F::HolderEntry,
                principal: P::Trusted,
                source_read: S::NotApplicable,
                protection: X::None,
                branch: B::Exists,
                publishes: U::Nothing,
                conflict: C::None,
                policy: G::None,
            },
            // A principal-bound replay (`by: Some(ReplayAs)`) must read its
            // source and is admitted on the target as the actor's own
            // commit; one bound to no principal is trusted.
            Self::CherryPick | Self::RevertCommit | Self::ReapplyMerge => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::ActorIfPresent,
                source_read: S::WhenPrincipalBound,
                protection: X::DirectWriteWithActor,
                branch: B::Exists,
                publishes: U::Commit,
                conflict: C::ThreeWayThenReadSet,
                policy: G::GatesAtSeal,
            },
            // A rewind moves the ref past rows the mover writes back: bound to
            // a principal, it is that principal's direct write of every row
            // the rewound commits wrote, decided under the writer lock; the
            // gates decide the head it lands on.
            Self::Undo => CommitStageSpec {
                fence: F::Publication,
                principal: P::ActorIfPresent,
                source_read: S::NotApplicable,
                protection: X::DirectWriteWithActor,
                branch: B::HasUndo,
                publishes: U::BranchMove,
                conflict: C::NewestRoot,
                policy: G::GatesUnderLock,
            },
            Self::Redo => CommitStageSpec {
                fence: F::Publication,
                principal: P::ActorIfPresent,
                source_read: S::NotApplicable,
                protection: X::DirectWriteWithActor,
                branch: B::HasRedo,
                publishes: U::BranchMove,
                conflict: C::NewestRoot,
                policy: G::GatesUnderLock,
            },
            // Bound to a principal, the adopted change is that principal's
            // direct write onto the branch the gesture was opened over.
            Self::AdoptGesture => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::ActorIfPresent,
                source_read: S::NotApplicable,
                protection: X::DirectWriteWithActor,
                branch: B::IsGesture,
                publishes: U::Commit,
                conflict: C::ThreeWayThenReadSet,
                policy: G::GatesAtSeal,
            },
            // Checks every rule over the head under the branch's lane, so the
            // head it checked is the head it stamps.
            Self::ReconcileBranch => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::Trusted,
                source_read: S::NotApplicable,
                protection: X::None,
                branch: B::Exists,
                publishes: U::Commit,
                conflict: C::ReadSet,
                policy: G::GatesAtSeal,
            },
            Self::ProgramTransition => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::BranchCapability,
                source_read: S::NotApplicable,
                protection: X::None,
                branch: B::HeadAtExpected,
                publishes: U::Commit,
                conflict: C::ExpectedHead,
                policy: G::GatesAtSeal,
            },
        }
    }
}
