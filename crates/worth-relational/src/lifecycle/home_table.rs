//! The home-scoped operations — holders, branch refs, home rows, the
//! effect ledger and maintenance — and the one table stating how each
//! passes through the lifecycle.

use super::stage::{Fence as F, HomeStageSpec, PrincipalPolicy as P, ProtectionCheck as X};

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
    /// `Home::discard_merge_review`.
    WriteRecords,
    /// `Home::record_approval`.
    RecordApproval,
    /// `Home::resume_probe`.
    ResumeProbe,
    /// `Home::report`.
    ReportEffect,
    /// `Home::drive_effects`, before each claim and provider question.
    DriveEffects,
    /// `Home::retire_keyed_runs`.
    RetireKeyedRuns,
    /// `Home::retire_memos`.
    RetireMemos,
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
        Self::ResumeProbe,
        Self::ReportEffect,
        Self::DriveEffects,
        Self::RetireKeyedRuns,
        Self::RetireMemos,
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
            },
            Self::PinSnapshot | Self::Subscribe => HomeStageSpec {
                fence: F::HolderEntry,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::HoldSession | Self::StageBlob => HomeStageSpec {
                fence: F::HolderEntry,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::Fork => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::BranchFrom,
            },
            Self::ForkHistoryLine => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::DeleteBranch => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::Delete,
            },
            Self::SetSharing => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::BeginGesture => HomeStageSpec {
                fence: F::EntryThenPublication,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::CancelGesture => HomeStageSpec {
                fence: F::Drain,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::TagFrontier
            | Self::WriteRecords
            | Self::ResumeProbe
            | Self::RetireKeyedRuns
            | Self::RetireMemos
            | Self::SetEffectPosture => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::None,
            },
            // The approval names one plan of one merge: the plan is decided
            // and the approver judged on the newest root, under the writer
            // lock, so a target or source that moved refuses it.
            Self::RecordApproval => HomeStageSpec {
                fence: F::Publication,
                principal: P::Approver,
                protection: X::None,
            },
            Self::MemoPut => HomeStageSpec {
                fence: F::Publication,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::ReportEffect => HomeStageSpec {
                fence: F::Drain,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::DriveEffects => HomeStageSpec {
                fence: F::EntryThenPublication,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::EnvironmentFork => HomeStageSpec {
                fence: F::WriterOnly,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::Checkpoint => HomeStageSpec {
                fence: F::WriterOnly,
                principal: P::Trusted,
                protection: X::None,
            },
            Self::Close => HomeStageSpec {
                fence: F::CloseItself,
                principal: P::Trusted,
                protection: X::None,
            },
        }
    }
}
