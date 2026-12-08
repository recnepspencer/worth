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
    outcome: Option<CompletedShutdown>,
}

enum CompletedShutdown {
    Closed(ServingShutdownOutcome<ClosedRuntime>),
    Aborted(ServingShutdownOutcome<AbortedRuntime>),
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
        if policy == ShutdownFlushPolicy::FlushAndClose {
            self.flush_stage_for_close();
        }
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
                    outcome: None,
                },
            );
        };
        self.discard_uncommitted_staged_journal_entries();
        match policy {
            ShutdownFlushPolicy::FlushAndClose => {
                let plan = PhysicalStoreClosePlan::new(parts);
                if let Some(observe) = observe {
                    observe(&plan);
                }
                let outcome = plan.execute();
                let observations = final_observations(outcome.shutdown());
                let failure = classify_failure(outcome.shutdown(), outcome.requires_inspection());
                (
                    observations,
                    ServingCloseout {
                        outcome: Some(CompletedShutdown::Closed(outcome.into_shutdown())),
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
                        outcome: Some(CompletedShutdown::Aborted(outcome.into_shutdown())),
                        failure,
                    },
                )
            }
        }
    }

    /// Returns the clean-close recovery evidence for the Store's close task.
    pub(in crate::physical_runtime) fn observe_shutdown_closeout(
        &self,
    ) -> Option<PhysicalStoreCloseOutcome> {
        let closeout = self.closeout.lock().unwrap_or_else(PoisonError::into_inner);
        match closeout.outcome.as_ref()? {
            CompletedShutdown::Closed(shutdown) => {
                Some(PhysicalStoreCloseOutcome::from_shutdown(shutdown.clone()))
            }
            CompletedShutdown::Aborted(_) => None,
        }
    }

    pub fn close(self) -> ServingShutdownOutcome<ClosedRuntime> {
        if let Some(outcome) = self.prior_shutdown() {
            return match outcome {
                CompletedShutdown::Closed(shutdown) => {
                    shutdown.observe_prior(ShutdownFlushPolicy::FlushAndClose, |terminal| terminal)
                }
                CompletedShutdown::Aborted(shutdown) => shutdown.observe_prior(
                    ShutdownFlushPolicy::ImmediateFenceClose,
                    AbortedRuntime::observe_for_close,
                ),
            };
        }
        self.close_plan().execute().into_shutdown()
    }

    pub fn close_plan(self) -> PhysicalStoreClosePlan {
        self.flush_stage_for_close();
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
        if let Some(outcome) = self.prior_shutdown() {
            let shutdown = match outcome {
                CompletedShutdown::Closed(shutdown) => shutdown.observe_prior(
                    ShutdownFlushPolicy::FlushAndClose,
                    ClosedRuntime::observe_for_abort,
                ),
                CompletedShutdown::Aborted(shutdown) => shutdown
                    .observe_prior(ShutdownFlushPolicy::ImmediateFenceClose, |terminal| {
                        terminal
                    }),
            };
            return PhysicalStoreAbortOutcome::from_shutdown(shutdown);
        }
        self.fence_for_owned_termination();
        PhysicalStoreAbortOutcome::execute(
            self.take_parts().expect("abort owns the serving resources"),
        )
    }

    fn prior_shutdown(&self) -> Option<CompletedShutdown> {
        self.closeout
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .outcome
            .take()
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
