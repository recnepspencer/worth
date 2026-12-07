//! Fair turns at the instance permit gate.
//!
//! Every scheduler admission takes one permit from the instance executor's
//! gate for exactly as long as it decides its reservation. Foreground waits
//! for its turn rather than being refused; a background caller owed a turn
//! is granted it; once Store close begins the executor's shutdown, every turn
//! is refused before any effect. A permit is never held across another turn,
//! nor from a reservation into its dispatch (which takes its own permit for
//! its media call), so admissions cannot wait on one another in a cycle.
use std::num::NonZeroUsize;
use std::sync::Arc;

use crate::physical_runtime::executor::{
    AdmissibleWork, ExecutorRefusal, IoLane, IoPermit, IoPermitGateLimits, PhysicalExecutor,
};

use super::PhysicalSchedulerAdmissionOwner;

impl PhysicalSchedulerAdmissionOwner {
    /// The instance executor every physical admission and maintenance pass
    /// of this instance shares.
    pub(in crate::physical_runtime) fn executor(&self) -> &Arc<PhysicalExecutor> {
        &self.executor
    }

    /// Waits for this admission's turn in `lane`.
    pub(super) fn turn(&self, lane: IoLane) -> Result<IoPermit, ExecutorRefusal> {
        self.executor
            .gate()
            .acquire(&AdmissibleWork::shutdown_bound(lane))
    }

    /// A background producer's foreground preservation quantum, reserved
    /// under the producer's own background turn rather than a second one.
    pub(super) fn reserve_background_preservation(
        &self,
        lane: worth_store_io_scheduler::foreground_reservation::ForegroundLaneDeclaration,
        security: &worth_store_io_scheduler::IoSchedulerSecurityScopeAdmission,
    ) -> Result<
        worth_store_io_scheduler::foreground_reservation::PhysicalInstanceForegroundReservation,
        super::RecordSchedulerReservationDenial,
    > {
        let _turn = self
            .turn(IoLane::BackgroundMaintenance)
            .map_err(super::RecordSchedulerReservationDenial::Executor)?;
        super::capacity::deny_queue_headroom(self.foreground.snapshot(), lane.requested_budget())?;
        self.foreground
            .reserve(lane, &self.fsync, security)
            .map_err(super::RecordSchedulerReservationDenial::Admission)
    }
}

/// An executor whose gate admits as many concurrent admissions as the
/// profile admits commands, at most half of them background.
pub(super) fn instance_executor(
    capacity: crate::physical_runtime::PhysicalWorkCapacity,
) -> Arc<PhysicalExecutor> {
    let total = NonZeroUsize::new(capacity.commands()).unwrap_or(NonZeroUsize::MIN);
    let background = NonZeroUsize::new(total.get().div_ceil(2)).unwrap_or(NonZeroUsize::MIN);
    Arc::new(PhysicalExecutor::new(IoPermitGateLimits::new(
        total, background,
    )))
}
