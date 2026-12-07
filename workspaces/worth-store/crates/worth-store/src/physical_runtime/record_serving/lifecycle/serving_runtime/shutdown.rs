//! The serving fence and the single release of physical Store resources.
use std::convert::Infallible;
use std::sync::PoisonError;

use super::super::super::ServingShutdownOutcome;
use super::ServingPhysicalRuntime;
use crate::physical_runtime::{
    AbortedRuntime, ClosedRuntime, PhysicalStoreAbortOutcome, PhysicalStoreCloseOutcome,
    PhysicalStoreClosePlan, ShutdownFailure, ShutdownFlushPolicy, ShutdownReport,
};
use worth_store_physical_backend::OwnershipReleaseOutcome;

#[derive(Default)]
pub(super) struct ServingCloseout {
    failure: Option<ShutdownFailure>,
    closed: Option<PhysicalStoreCloseOutcome>,
}

impl ServingPhysicalRuntime {
    /// Refuses new serving work immediately across all handles to this runtime.
    pub fn begin_shutdown(&self) {
        self.fence.begin_shutdown();
    }

    /// Drains admitted work and releases this runtime's filesystem custody.
    ///
    /// The first finisher selects the policy. Later calls return its terminal
    /// result, with `already_shut_down` set on successful reports.
    pub fn finish_shutdown(
        &self,
        policy: ShutdownFlushPolicy,
    ) -> Result<ShutdownReport, ShutdownFailure> {
        self.finish_shutdown_with(policy, None::<fn(&PhysicalStoreClosePlan)>)
    }

    pub(in crate::physical_runtime) fn finish_shutdown_observing(
        &self,
        policy: ShutdownFlushPolicy,
        observe: impl FnOnce(&PhysicalStoreClosePlan),
    ) -> Result<ShutdownReport, ShutdownFailure> {
        self.finish_shutdown_with(policy, Some(observe))
    }

    fn finish_shutdown_with(
        &self,
        policy: ShutdownFlushPolicy,
        observe: Option<impl FnOnce(&PhysicalStoreClosePlan)>,
    ) -> Result<ShutdownReport, ShutdownFailure> {
        let report = self
            .fence
            .finish_shutdown(policy, |policy| {
                let (observations, terminal) = self.release_fenced_resources(policy, observe);
                *self.closeout.lock().unwrap_or_else(PoisonError::into_inner) = terminal;
                Ok::<_, Infallible>(observations)
            })
            .unwrap_or_else(|never| match never {});
        match self
            .closeout
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .failure
        {
            Some(failure) => Err(failure),
            None => Ok(report),
        }
    }

    fn release_fenced_resources(
        &self,
        policy: ShutdownFlushPolicy,
        observe: Option<impl FnOnce(&PhysicalStoreClosePlan)>,
    ) -> ((u64, u64), ServingCloseout) {
        self.stop_scrub();
        let Some(parts) = self.take_parts() else {
            // Unwinding the previous attempt released its resources. Only
            // inspection can establish the durable fate of that attempt.
            return (
                (0, 0),
                ServingCloseout {
                    failure: Some(ShutdownFailure::InspectionRequired),
                    closed: None,
                },
            );
        };
        self.discard_uncommitted_staged_journal_entries();
        match policy {
            ShutdownFlushPolicy::FlushAndClose => {
                let plan = PhysicalStoreClosePlan::new(parts);
                let retain_closeout = observe.is_some();
                if let Some(observe) = observe {
                    observe(&plan);
                }
                let outcome = plan.execute();
                let observations = final_observations(outcome.shutdown());
                let failure = classify_failure(outcome.shutdown(), outcome.requires_inspection());
                (
                    observations,
                    ServingCloseout {
                        closed: retain_closeout.then_some(outcome),
                        failure,
                    },
                )
            }
            ShutdownFlushPolicy::ImmediateFenceClose => {
                let outcome = PhysicalStoreAbortOutcome::execute(parts);
                let observations = final_observations(outcome.shutdown());
                let failure = classify_failure(outcome.shutdown(), outcome.requires_inspection());
                (
                    observations,
                    ServingCloseout {
                        closed: None,
                        failure,
                    },
                )
            }
        }
    }

    /// Transfers the clean-close recovery evidence to the Store's close task.
    pub(in crate::physical_runtime) fn take_shutdown_closeout(
        &self,
    ) -> Option<PhysicalStoreCloseOutcome> {
        self.closeout
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .closed
            .take()
    }

    pub fn close(self) -> ServingShutdownOutcome<ClosedRuntime> {
        self.close_plan().execute().into_shutdown()
    }

    pub fn close_plan(self) -> PhysicalStoreClosePlan {
        self.fence_for_owned_termination();
        PhysicalStoreClosePlan::new(
            self.take_parts()
                .expect("close plan owns the serving resources"),
        )
    }

    pub fn abort(self) -> ServingShutdownOutcome<AbortedRuntime> {
        self.abort_with_evidence().into_shutdown()
    }

    pub fn abort_with_evidence(self) -> PhysicalStoreAbortOutcome {
        self.fence_for_owned_termination();
        PhysicalStoreAbortOutcome::execute(
            self.take_parts().expect("abort owns the serving resources"),
        )
    }

    fn fence_for_owned_termination(&self) {
        self.begin_shutdown();
        self.root_protection.revoke();
        self.fence.await_admitted_operations();
        self.discard_uncommitted_staged_journal_entries();
        self.stop_scrub();
    }

    fn stop_scrub(&self) {
        let scrub = self
            .scrub
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        drop(scrub);
    }
}

fn final_observations<T>(shutdown: &ServingShutdownOutcome<T>) -> (u64, u64) {
    (shutdown.materialized_generation, shutdown.durable_wal_lsn)
}

fn classify_failure<T>(
    shutdown: &ServingShutdownOutcome<T>,
    inspection_required: bool,
) -> Option<ShutdownFailure> {
    match shutdown.media().release() {
        OwnershipReleaseOutcome::Released if inspection_required => {
            Some(ShutdownFailure::InspectionRequired)
        }
        OwnershipReleaseOutcome::Released => None,
        release => Some(ShutdownFailure::ReleaseUnconfirmed(release)),
    }
}
