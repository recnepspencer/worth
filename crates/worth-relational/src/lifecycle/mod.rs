//! The lifecycle registry: where a home stands ([`HomeLifecycle`]), the
//! tables stating how every operation passes through it
//! ([`CommitLifecycle`], [`HomeOperation`], [`EntityLifecycle`]), the
//! transition registry deciding which spine laws each state transition
//! obeys ([`Transition::laws`]), and the gate pass every mutating entry
//! point is admitted with.

mod checks;
mod commit_table;
mod entity;
mod home_table;
mod pass;
mod stage;
mod state;
mod transition;

pub use commit_table::CommitLifecycle;
pub use entity::{
    EditConflict, EntityLifecycle, EntityStageSpec, NameStanding, Restoration, Writability,
};
pub use home_table::HomeOperation;
pub use stage::{
    BranchPrecondition, CommitStageSpec, ConflictSurface, Fence, HomeStageSpec, PolicyCheck,
    PrincipalPolicy, ProtectionCheck, Publication, SourceRead,
};
pub use state::{HolderCensus, HomeLifecycle};

pub(crate) use pass::{
    admit, ActAsPrincipalOp, ActOp, AdoptGestureOp, BeginGestureOp, CancelGestureOp, CheckpointOp,
    CherryPickOp, ClaimEffectOp, CloseOp, CommitExpectedOp, CommitOp, CompleteEffectOp,
    DeleteBranchOp, DriveEffectsOp, EnvironmentForkOp, FireScheduleOp, ForkHistoryLineOp, ForkOp,
    GatePass, GatedOp, HoldSessionOp, KeyedRunOp, MemoPutOp, MergeBranchOp, OpenOp, PinSnapshotOp,
    PreviewMergeOp, ProgramTransitionOp, ReapplyMergeOp, ReconcileBranchOp, ReconcileEffectOp,
    RecordApprovalOp, RedoOp, RetireKeyedRunsOp, RevertCommitOp, SetEffectPostureOp, SetSharingOp,
    SettleEffectOp, StageBlobOp, SubscribeOp, TagFrontierOp, UndoOp, WriteRecordsOp,
};
pub(crate) use state::{Admission, Holder, Role};
pub(crate) use transition::{EdgeLaw, ManualLaw, ReconcileLaw, Transition, TransitionLaws};
