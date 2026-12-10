//! The gate pass: proof that an operation was admitted by the lifecycle.
//! Only [`admit`] mints one, after checking the operation's fence against
//! the home's state; the doors that count a holder, open a session,
//! publish or commit demand it, and re-check its fence where they decide.

use std::marker::PhantomData;

use worth_authz::{Audience, BranchProtection, FactReader, RebacPolicy};
use worth_id::BranchId;

use super::checks::Gated;
use super::commit_table::CommitLifecycle;
use super::home_table::HomeOperation;
use super::stage::Fence;
use super::state::Admission;
use crate::Error;

mod sealed {
    /// Only this module's markers are gated operations.
    pub(crate) trait Sealed {}
}

/// A zero-sized marker naming one row of the lifecycle tables.
pub(crate) trait GatedOp: sealed::Sealed {
    const LIFECYCLE: Gated;
}

macro_rules! gated_ops {
    ($($marker:ident => $row:expr;)*) => {
        $(
            pub(crate) struct $marker;
            impl sealed::Sealed for $marker {}
            impl GatedOp for $marker {
                const LIFECYCLE: Gated = $row;
            }
        )*
    };
}

gated_ops! {
    ActOp => Gated::Commit(CommitLifecycle::Act);
    ActAsPrincipalOp => Gated::Commit(CommitLifecycle::ActAsPrincipal);
    CommitExpectedOp => Gated::Commit(CommitLifecycle::CommitExpected);
    MergeBranchOp => Gated::Commit(CommitLifecycle::MergeBranch);
    PreviewMergeOp => Gated::Commit(CommitLifecycle::PreviewMerge);
    CherryPickOp => Gated::Commit(CommitLifecycle::CherryPick);
    RevertCommitOp => Gated::Commit(CommitLifecycle::RevertCommit);
    ReapplyMergeOp => Gated::Commit(CommitLifecycle::ReapplyMerge);
    UndoOp => Gated::Commit(CommitLifecycle::Undo);
    RedoOp => Gated::Commit(CommitLifecycle::Redo);
    AdoptGestureOp => Gated::Commit(CommitLifecycle::AdoptGesture);
    ProgramTransitionOp => Gated::Commit(CommitLifecycle::ProgramTransition);
    KeyedRunOp => Gated::Commit(CommitLifecycle::KeyedRun);
    FireScheduleOp => Gated::Commit(CommitLifecycle::FireSchedule);
    ReconcileBranchOp => Gated::Commit(CommitLifecycle::ReconcileBranch);
    OpenOp => Gated::Home(HomeOperation::Open);
    HoldSessionOp => Gated::Home(HomeOperation::HoldSession);
    PinSnapshotOp => Gated::Home(HomeOperation::PinSnapshot);
    SubscribeOp => Gated::Home(HomeOperation::Subscribe);
    StageBlobOp => Gated::Home(HomeOperation::StageBlob);
    ForkOp => Gated::Home(HomeOperation::Fork);
    ForkHistoryLineOp => Gated::Home(HomeOperation::ForkHistoryLine);
    DeleteBranchOp => Gated::Home(HomeOperation::DeleteBranch);
    SetSharingOp => Gated::Home(HomeOperation::SetSharing);
    BeginGestureOp => Gated::Home(HomeOperation::BeginGesture);
    CancelGestureOp => Gated::Home(HomeOperation::CancelGesture);
    TagFrontierOp => Gated::Home(HomeOperation::TagFrontier);
    MemoPutOp => Gated::Home(HomeOperation::MemoPut);
    WriteRecordsOp => Gated::Home(HomeOperation::WriteRecords);
    RecordApprovalOp => Gated::Home(HomeOperation::RecordApproval);
    ClaimEffectOp => Gated::Home(HomeOperation::ClaimEffect);
    SettleEffectOp => Gated::Home(HomeOperation::SettleEffect);
    ReconcileEffectOp => Gated::Home(HomeOperation::ReconcileEffect);
    CompleteEffectOp => Gated::Home(HomeOperation::CompleteEffect);
    DriveEffectsOp => Gated::Home(HomeOperation::DriveEffects);
    RetireKeyedRunsOp => Gated::Home(HomeOperation::RetireKeyedRuns);
    SetEffectPostureOp => Gated::Home(HomeOperation::SetEffectPosture);
    EnvironmentForkOp => Gated::Home(HomeOperation::EnvironmentFork);
    CheckpointOp => Gated::Home(HomeOperation::Checkpoint);
    CloseOp => Gated::Home(HomeOperation::Close);
}

/// Proof that `Op` was admitted by [`admit`]; it cannot be built
/// anywhere else.
pub(crate) struct GatePass<Op: GatedOp> {
    op: PhantomData<fn() -> Op>,
}

impl<Op: GatedOp> GatePass<Op> {
    /// The fence the operation's table row names.
    pub(crate) const fn fence(&self) -> Fence {
        Op::LIFECYCLE.fence()
    }

    /// Re-checks the fence against the state now: where a door decides,
    /// under the lock the close's census also takes.
    pub(crate) fn recheck(&self, admission: &Admission) -> Result<(), Error> {
        match self.fence().admits(admission.state()) {
            true => Ok(()),
            false => Err(Error::HomeClosed),
        }
    }

    /// Refuses when `branch`'s `protection`, read where the operation is
    /// decided, forbids the protection operation its table row owns.
    pub(crate) fn clear(
        &self,
        branch: BranchId,
        protection: BranchProtection,
    ) -> Result<(), Error> {
        Op::LIFECYCLE.protection().clear(branch, protection)
    }

    /// Refuses when the operation's table row requires the bound principal
    /// `reader` to read the source branch it names, and `reader`, decided
    /// under `policy` from `facts` read where the operation is decided,
    /// may not.
    pub(crate) fn clear_source_read(
        &self,
        facts: &dyn FactReader,
        policy: &RebacPolicy,
        reader: Audience,
    ) -> Result<(), Error> {
        Op::LIFECYCLE.source_read().clear(facts, policy, reader)
    }
}

/// Admits `Op` into a home whose lifecycle `admission` holds, or refuses
/// with [`Error::HomeClosed`] when the state no longer admits its fence.
pub(crate) fn admit<Op: GatedOp>(admission: &Admission) -> Result<GatePass<Op>, Error> {
    let pass = GatePass { op: PhantomData };
    pass.recheck(admission)?;
    Ok(pass)
}
