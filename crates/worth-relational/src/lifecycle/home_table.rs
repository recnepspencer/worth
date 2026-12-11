//! The home-scoped operations — holders, branch refs, home rows, the
//! effect ledger and maintenance — and the one table stating how each
//! passes through the lifecycle.

use super::stage::{
    BranchPrecondition as B, ConflictSurface as C, Fence as F, HomeStageSpec, PrincipalPolicy as P,
    ProtectionCheck as X, Publication as U,
};

/// A home-scoped operation: it moves no branch head.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum HomeOperation {
    /// The new incarnation `Home::open` records.
    Open,
    /// `Home::hold_session`: a front door's session, counted until dropped.
    HoldSession,
    /// `Home::view`.
    PinSnapshot,
    /// `Home::subscribe` and `Home::subscribe_range`.
    Subscribe,
    /// `Home::stage_blob`.
    StageBlob,
    /// `Home::fork` with an
    /// inherited or a set protection.
    Fork,
    /// `Home::fork` of a history line: a line of the source's own
    /// history, which no protection flag of the source refuses.
    ForkHistoryLine,
    /// `Home::delete_branch`.
    DeleteBranch,
    /// `Home::set_sharing`.
    SetSharing,
    /// `Home::begin_gesture`.
    BeginGesture,
    /// `Home::cancel_gesture`.
    CancelGesture,
    /// `Home::tag_frontier_expected`.
    TagFrontier,
    /// `Home::memo_put`.
    MemoPut,
    /// `Home::edit_records`.
    WriteRecords,
    /// `Home::record_approval`.
    RecordApproval,
    /// `Home::claim_effect`.
    ClaimEffect,
    /// `Home::settle_effect`.
    SettleEffect,
    /// `Home::reconcile_effect`.
    ReconcileEffect,
    /// `Home::complete_effect`.
    CompleteEffect,
    /// `Home::drive_effects`, before each claim and provider question.
    DriveEffects,
    /// `Home::retire_keyed_runs`.
    RetireKeyedRuns,
    /// `Home::set_effect_posture`.
    SetEffectPosture,
    /// `Home::environment_fork`.
    EnvironmentFork,
    /// `Home::checkpoint`.
    Checkpoint,
    /// `Home::close`: it refuses no protection, and leaves each memory-only
    /// branch whose protection forbids deleting it rather than discard it.
    Close,
}

impl HomeOperation {
    pub const ALL: &'static [Self] = &[
        Self::Open,
        Self::HoldSession,
        Self::PinSnapshot,
        Self::Subscribe,
        Self::StageBlob,
        Self::Fork,
        Self::ForkHistoryLine,
        Self::DeleteBranch,
        Self::SetSharing,
        Self::BeginGesture,
        Self::CancelGesture,
        Self::TagFrontier,
        Self::MemoPut,
        Self::WriteRecords,
        Self::RecordApproval,
        Self::ClaimEffect,
        Self::SettleEffect,
        Self::ReconcileEffect,
        Self::CompleteEffect,
        Self::DriveEffects,
        Self::RetireKeyedRuns,
        Self::SetEffectPosture,
        Self::EnvironmentFork,
        Self::Checkpoint,
        Self::Close,
    ];

    /// How this operation passes through the lifecycle. Only recording an
    /// approval consults a principal, the approver's own; every other
    /// home-scoped operation trusts the caller of the home.
    pub const fn spec(self) -> HomeStageSpec {
        match self {
            Self::Open => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::None,
                branch: B::None,
                publishes: U::Incarnation,
                conflict: C::None,
            },
            Self::PinSnapshot | Self::Subscribe => HomeStageSpec {
                fence: F::HolderEntry,
                principal: P::Trusted,
                protection: X::None,
                branch: B::Exists,
                publishes: U::Nothing,
                conflict: C::None,
            },
            Self::HoldSession | Self::StageBlob => HomeStageSpec {
                fence: F::HolderEntry,
                principal: P::Trusted,
                protection: X::None,
                branch: B::None,
                publishes: U::Nothing,
                conflict: C::None,
            },
            Self::Fork => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::BranchFrom,
                branch: B::Exists,
                publishes: U::Fork,
                conflict: C::NewestRoot,
            },
            Self::ForkHistoryLine => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::None,
                branch: B::Exists,
                publishes: U::Fork,
                conflict: C::NewestRoot,
            },
            Self::DeleteBranch => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::Delete,
                branch: B::DeletableNotMain,
                publishes: U::BranchDelete,
                conflict: C::NewestRoot,
            },
            Self::SetSharing => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::None,
                branch: B::Exists,
                publishes: U::Sharing,
                conflict: C::NewestRoot,
            },
            Self::BeginGesture => HomeStageSpec {
                fence: F::EntryThenPublication,
                principal: P::Trusted,
                protection: X::None,
                branch: B::NoOpenGesture,
                publishes: U::Fork,
                conflict: C::NewestRoot,
            },
            Self::CancelGesture => HomeStageSpec {
                fence: F::Drain,
                principal: P::Trusted,
                protection: X::None,
                branch: B::IsGesture,
                publishes: U::BranchDelete,
                conflict: C::NewestRoot,
            },
            Self::TagFrontier
            | Self::WriteRecords
            | Self::ClaimEffect
            | Self::RetireKeyedRuns
            | Self::SetEffectPosture => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::None,
                branch: B::None,
                publishes: U::HomeRows,
                conflict: C::NewestRoot,
            },
            // The approval names one plan of one merge: the plan is decided
            // and the approver judged on the newest root, under the writer
            // lock, so a target or source that moved refuses it.
            Self::RecordApproval => HomeStageSpec {
                fence: F::Publication,
                principal: P::Approver,
                protection: X::None,
                branch: B::HeadAtPlan,
                publishes: U::HomeRows,
                conflict: C::NewestRoot,
            },
            Self::MemoPut => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::None,
                branch: B::None,
                publishes: U::HomeRows,
                conflict: C::None,
            },
            Self::SettleEffect | Self::ReconcileEffect | Self::CompleteEffect => HomeStageSpec {
                fence: F::Drain,
                principal: P::Trusted,
                protection: X::None,
                branch: B::None,
                publishes: U::HomeRows,
                conflict: C::NewestRoot,
            },
            Self::DriveEffects => HomeStageSpec {
                fence: F::EntryThenPublication,
                principal: P::Trusted,
                protection: X::None,
                branch: B::None,
                publishes: U::HomeRows,
                conflict: C::NewestRoot,
            },
            Self::EnvironmentFork => HomeStageSpec {
                fence: F::WriterOnly,
                principal: P::Trusted,
                protection: X::None,
                branch: B::None,
                publishes: U::Environment,
                conflict: C::None,
            },
            Self::Checkpoint => HomeStageSpec {
                fence: F::WriterOnly,
                principal: P::Trusted,
                protection: X::None,
                branch: B::None,
                publishes: U::Checkpoint,
                conflict: C::None,
            },
            Self::Close => HomeStageSpec {
                fence: F::CloseItself,
                principal: P::Trusted,
                protection: X::None,
                branch: B::None,
                publishes: U::DiscardsThenCheckpoint,
                conflict: C::None,
            },
        }
    }
}
