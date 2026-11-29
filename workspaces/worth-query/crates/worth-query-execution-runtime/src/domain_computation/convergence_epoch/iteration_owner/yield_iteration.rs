//! Yield an iteration without splitting its epoch and managed custody.

use super::iteration_association::IterationAssociation;
use super::readmission::{ReadmissionLane, YieldedConvergenceIteration};
use super::step::PausedConvergenceIteration;
use super::yield_recovery::{ConvergenceYieldRecovery, YieldRecoveryLane};
use crate::domain_computation::managed_run::{
    outcomes::WorthQueryYieldOutcome, paused_graph_execution::PausedGraphExecution,
};

pub trait YieldLane: ReadmissionLane + YieldRecoveryLane {
    type Denial: std::error::Error + 'static;

    fn yield_managed(
        paused: PausedGraphExecution<Self>,
    ) -> WorthQueryYieldOutcome<Self::Yielded, Self::Denial, Self::Recovery>;
    fn into_paused(denial: Self::Denial) -> PausedGraphExecution<Self>;
}

pub type ConvergenceYieldOutcome<Lane> = WorthQueryYieldOutcome<
    YieldedConvergenceIteration<Lane>,
    ConvergenceYieldDenied<Lane>,
    ConvergenceYieldRecovery<Lane>,
>;

impl<Lane: YieldLane> PausedConvergenceIteration<Lane> {
    pub fn yield_iteration(self) -> ConvergenceYieldOutcome<Lane> {
        let (mut context, managed) = self.association.split();
        match Lane::yield_managed(managed) {
            WorthQueryYieldOutcome::Yielded(managed) => {
                context
                    .core
                    .record_lifecycle_event(YieldedLifecycleEvent { _permit: () });
                WorthQueryYieldOutcome::Yielded(YieldedConvergenceIteration {
                    association: context.associate(managed),
                })
            }
            WorthQueryYieldOutcome::Denied(managed) => {
                WorthQueryYieldOutcome::Denied(ConvergenceYieldDenied {
                    association: context.associate(managed),
                })
            }
            WorthQueryYieldOutcome::RecoveryRequired(managed) => {
                WorthQueryYieldOutcome::RecoveryRequired(ConvergenceYieldRecovery::classify(
                    context.associate(managed),
                ))
            }
        }
    }
}

#[must_use = "convergence yield denial retains paused iteration authority"]
pub struct ConvergenceYieldDenied<Lane: YieldLane> {
    association: IterationAssociation<Lane::Denial, Lane>,
}

impl<Lane: YieldLane> ConvergenceYieldDenied<Lane> {
    #[must_use = "retry returns the exact paused convergence iteration"]
    pub fn retry(self) -> PausedConvergenceIteration<Lane> {
        PausedConvergenceIteration {
            association: self.association.map(Lane::into_paused),
        }
    }
}

pub struct YieldedLifecycleEvent {
    _permit: (),
}

impl<Lane: YieldLane + 'static> std::fmt::Display for ConvergenceYieldDenied<Lane> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Convergence yield denied.")
    }
}

impl<Lane: YieldLane + 'static> std::fmt::Debug for ConvergenceYieldDenied<Lane> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConvergenceYieldDenied")
            .finish_non_exhaustive()
    }
}

impl<Lane: YieldLane + 'static> std::error::Error for ConvergenceYieldDenied<Lane> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.association.managed)
    }
}
