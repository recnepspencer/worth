//! The operations that publish a commit or move a branch, and the one
//! table stating how each passes through the lifecycle.

use super::stage::{
    BranchPrecondition as B, CommitStageSpec, ConflictSurface as C, Fence as F,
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
    /// `Home::undo`.
    Undo,
    /// `Home::redo`.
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
            },
            Self::ActAsPrincipal | Self::KeyedRun | Self::FireSchedule => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::ActorIfPresent,
                source_read: S::NotApplicable,
                protection: X::DirectWriteWithActor,
                branch: B::Exists,
                publishes: U::Commit,
                conflict: C::ReadSet,
            },
            Self::CommitExpected => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::ActorIfPresent,
                source_read: S::NotApplicable,
                protection: X::DirectWriteWithActor,
                branch: B::HeadAtExpected,
                publishes: U::Commit,
                conflict: C::ExpectedHead,
            },
            Self::MergeBranch => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::MergeGate,
                source_read: S::WhenPrincipalBound,
                protection: X::MergeIntoAndSource,
                branch: B::HeadAtPlan,
                publishes: U::CommitOrFastForward,
                conflict: C::MergePlan,
            },
            Self::PreviewMerge => CommitStageSpec {
                fence: F::HolderEntry,
                principal: P::Trusted,
                source_read: S::NotApplicable,
                protection: X::None,
                branch: B::Exists,
                publishes: U::Nothing,
                conflict: C::None,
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
            },
            Self::Undo => CommitStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                source_read: S::NotApplicable,
                protection: X::None,
                branch: B::HasUndo,
                publishes: U::BranchMove,
                conflict: C::NewestRoot,
            },
            Self::Redo => CommitStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                source_read: S::NotApplicable,
                protection: X::None,
                branch: B::HasRedo,
                publishes: U::BranchMove,
                conflict: C::NewestRoot,
            },
            Self::AdoptGesture => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::Trusted,
                source_read: S::NotApplicable,
                protection: X::None,
                branch: B::IsGesture,
                publishes: U::Commit,
                conflict: C::ThreeWayThenReadSet,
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
            },
            Self::ProgramTransition => CommitStageSpec {
                fence: F::SessionThenPublication,
                principal: P::BranchCapability,
                source_read: S::NotApplicable,
                protection: X::None,
                branch: B::HeadAtExpected,
                publishes: U::Commit,
                conflict: C::ExpectedHead,
            },
        }
    }
}
