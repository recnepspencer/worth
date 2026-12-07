//! The instance executor door every dispatched physical effect passes.
//!
//! A dispatched command reaches media only while it holds an
//! [`AdmittedEffect`]: a permit from the instance executor's gate, in the
//! lane its queue plan declared, then a lock on every artifact its effect
//! footprint names. Each dispatch takes the door before any effect, the
//! recovery journal included, and releases it as soon as its media call
//! returns, before scheduler settlement and the certification pauses that
//! follow it. A WAL durability barrier is the commit point: once it took
//! effect its door mints a [`CommittedSettlement`], and the barrier's
//! post-commit recovery settlement runs under that settlement's priority
//! permit, which neither fairness nor shutdown can delay or refuse.
use worth_store_io_scheduler::foreground_reservation::ForegroundIoLaneKind;
use worth_store_io_scheduler::QueueWorkClass;

use super::PhysicalWorkExecutor;
use crate::physical_runtime::executor::{
    AdmissibleWork, AdmittedEffect, CommittedSettlement, ExecutorRefusal, IoLane,
};
use crate::physical_runtime::work::lower_artifact_locks;
use crate::physical_runtime::{PhysicalWorkPreEffectDenial, ResourceAdmittedPhysicalWork};

impl PhysicalWorkExecutor {
    /// Admits `work`'s effect at the instance executor. A refusal happens
    /// before any effect and drops the command undispatched.
    pub(super) fn admit_effect(
        &self,
        work: &ResourceAdmittedPhysicalWork,
    ) -> Result<AdmittedEffect, PhysicalWorkPreEffectDenial> {
        let admissible = AdmissibleWork::shutdown_bound(effect_lane(work));
        self.io
            .admit_effect(&admissible, &lower_artifact_locks(work.intent()))
            .map_err(pre_effect_denial)
    }

    /// Runs the post-commit `settle` effect of a crossed commit point under
    /// its settlement's priority permit, then completes the settlement.
    pub(super) fn settle_committed<T>(
        &self,
        settlement: CommittedSettlement,
        settle: impl FnOnce() -> T,
    ) -> T {
        let permit = self.io.gate().acquire_settlement_priority(&settlement);
        let settled = settle();
        drop(permit);
        settlement.complete();
        settled
    }
}

/// The gate lane of a dispatched command: background work keeps to the
/// background share, foreground reads and writes compete for the rest.
fn effect_lane(work: &ResourceAdmittedPhysicalWork) -> IoLane {
    match work.queue_plan().work().class() {
        QueueWorkClass::Background(_) => IoLane::BackgroundMaintenance,
        QueueWorkClass::Foreground(
            ForegroundIoLaneKind::PointRead
            | ForegroundIoLaneKind::RangeRead
            | ForegroundIoLaneKind::InteractiveRead
            | ForegroundIoLaneKind::InternalForegroundRead
            | ForegroundIoLaneKind::ArtifactMetadataRead,
        ) => IoLane::ForegroundRead,
        QueueWorkClass::Foreground(
            ForegroundIoLaneKind::CommitCriticalWalAppend
            | ForegroundIoLaneKind::CommitCriticalWalWrite
            | ForegroundIoLaneKind::RootPublication
            | ForegroundIoLaneKind::OrdinaryPageWrite,
        ) => IoLane::ForegroundCommit,
    }
}

/// Dispatched work names no caller token, deadline, budget or foreign lane,
/// so executor shutdown is the only refusal it can meet: admission stopped.
const fn pre_effect_denial(refusal: ExecutorRefusal) -> PhysicalWorkPreEffectDenial {
    match refusal {
        ExecutorRefusal::Cancelled => PhysicalWorkPreEffectDenial::ConsumerCancelled,
        ExecutorRefusal::ShuttingDown
        | ExecutorRefusal::DeadlineExpired
        | ExecutorRefusal::BudgetExhausted
        | ExecutorRefusal::LaneNotAdmitted => PhysicalWorkPreEffectDenial::AdmissionStopped,
    }
}
