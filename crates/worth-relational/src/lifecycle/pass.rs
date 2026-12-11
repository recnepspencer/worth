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
use super::transition::Transition;
use crate::Error;

mod sealed {
    /// Only this module's markers are gated operations.
    pub(crate) trait Sealed {}
}

/// A zero-sized marker naming one row of the lifecycle tables.
pub(crate) trait GatedOp: sealed::Sealed {
    const LIFECYCLE: Gated;
}

/// A marker naming one row of the commit table whose operation writes
/// rows through a transaction, and so makes a [`Transition`] that checks
/// them. Only such an operation begins a transaction: a rewind moves the
/// ref to a head its branch already held, and begins none.
pub(crate) trait CommitOp: GatedOp {
    const ROW: CommitLifecycle;
}

macro_rules! gated_ops {
    (
        commit { $($commit:ident => $row:ident;)* }
        rewind { $($rewind:ident => $moved:ident;)* }
        home { $($home:ident => $operation:ident;)* }
    ) => {
        $(
            pub(crate) struct $commit;
            impl sealed::Sealed for $commit {}
            impl GatedOp for $commit {
                const LIFECYCLE: Gated = Gated::Commit(CommitLifecycle::$row);
            }
            impl CommitOp for $commit {
                const ROW: CommitLifecycle = CommitLifecycle::$row;
            }
        )*
        $(
            pub(crate) struct $rewind;
            impl sealed::Sealed for $rewind {}
            impl GatedOp for $rewind {
                const LIFECYCLE: Gated = Gated::Commit(CommitLifecycle::$moved);
            }
        )*
        $(
            pub(crate) struct $home;
            impl sealed::Sealed for $home {}
            impl GatedOp for $home {
                const LIFECYCLE: Gated = Gated::Home(HomeOperation::$operation);
            }
        )*
    };
}

gated_ops! {
    commit {
        ActOp => Act;
        ActAsPrincipalOp => ActAsPrincipal;
        CommitExpectedOp => CommitExpected;
        MergeBranchOp => MergeBranch;
        PreviewMergeOp => PreviewMerge;
        CherryPickOp => CherryPick;
        RevertCommitOp => RevertCommit;
        ReapplyMergeOp => ReapplyMerge;
        AdoptGestureOp => AdoptGesture;
        ProgramTransitionOp => ProgramTransition;
        KeyedRunOp => KeyedRun;
        FireScheduleOp => FireSchedule;
        ReconcileBranchOp => ReconcileBranch;
    }
    rewind {
        UndoOp => Undo;
        RedoOp => Redo;
    }
    home {
        OpenOp => Open;
        HoldSessionOp => HoldSession;
        PinSnapshotOp => PinSnapshot;
        SubscribeOp => Subscribe;
        StageBlobOp => StageBlob;
        ForkOp => Fork;
        ForkHistoryLineOp => ForkHistoryLine;
        DeleteBranchOp => DeleteBranch;
        SetSharingOp => SetSharing;
        BeginGestureOp => BeginGesture;
        CancelGestureOp => CancelGesture;
        TagFrontierOp => TagFrontier;
        MemoPutOp => MemoPut;
        WriteRecordsOp => WriteRecords;
        RecordApprovalOp => RecordApproval;
        ClaimEffectOp => ClaimEffect;
        SettleEffectOp => SettleEffect;
        ReconcileEffectOp => ReconcileEffect;
        CompleteEffectOp => CompleteEffect;
        DriveEffectsOp => DriveEffects;
        RetireKeyedRunsOp => RetireKeyedRuns;
        SetEffectPostureOp => SetEffectPosture;
        EnvironmentForkOp => EnvironmentFork;
        CheckpointOp => Checkpoint;
        CloseOp => Close;
    }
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

impl<Op: CommitOp> GatePass<Op> {
    /// The transition a transaction the operation begins makes.
    pub(crate) const fn transition(&self) -> Transition {
        Op::ROW.transition()
    }
}

/// Admits `Op` into a home whose lifecycle `admission` holds, or refuses
/// with [`Error::HomeClosed`] when the state no longer admits its fence.
pub(crate) fn admit<Op: GatedOp>(admission: &Admission) -> Result<GatePass<Op>, Error> {
    let pass = GatePass { op: PhantomData };
    pass.recheck(admission)?;
    Ok(pass)
}
