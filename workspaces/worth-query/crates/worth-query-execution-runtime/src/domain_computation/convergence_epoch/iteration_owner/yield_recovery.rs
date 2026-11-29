//! Resumes yielded-attempt recovery or retains terminal cleanup authority.

use super::completion::CompletionLane;
use super::iteration_association::{IterationAssociation, IterationContext};
use super::step::PausedConvergenceIteration;
use super::yield_cleanup::{ConvergenceYieldReceipt, RecoveryCleanup};
use crate::domain_computation::managed_run::{
    outcomes::WorthQueryCleanupOutcome, paused_graph_execution::PausedGraphExecution,
};

pub trait YieldRecoveryLane: CompletionLane {
    type Recovery;

    fn running_attempt_recoverable(recovery: &Self::Recovery) -> bool;
    fn resume(recovery: Self::Recovery) -> Result<PausedGraphExecution<Self>, Self::Recovery>;
}

#[must_use = "convergence yield recovery must be explicitly resolved"]
pub enum ConvergenceYieldRecovery<Lane: YieldRecoveryLane> {
    RunningAttempt(YieldRunningRecovery<Lane>),
    TerminalCleanup(YieldTerminalCleanup<Lane>),
}

impl<Lane: YieldRecoveryLane> ConvergenceYieldRecovery<Lane> {
    pub(super) fn classify(association: IterationAssociation<Lane::Recovery, Lane>) -> Self {
        if Lane::running_attempt_recoverable(&association.managed) {
            Self::RunningAttempt(YieldRunningRecovery { association })
        } else {
            Self::TerminalCleanup(YieldTerminalCleanup { association })
        }
    }
}

#[must_use = "running yield recovery must be resumed"]
pub struct YieldRunningRecovery<Lane: YieldRecoveryLane> {
    association: IterationAssociation<Lane::Recovery, Lane>,
}

impl<Lane: YieldRecoveryLane> YieldRunningRecovery<Lane> {
    pub fn resume(self) -> Result<PausedConvergenceIteration<Lane>, YieldTerminalCleanup<Lane>> {
        let (context, managed) = self.association.split();
        match Lane::resume(managed) {
            Ok(managed) => Ok(PausedConvergenceIteration {
                association: context.associate(managed),
            }),
            Err(managed) => Err(YieldTerminalCleanup {
                association: context.associate(managed),
            }),
        }
    }
}

#[must_use = "terminal yield recovery must release its retained resources"]
pub struct YieldTerminalCleanup<Lane: YieldRecoveryLane> {
    pub(super) association: IterationAssociation<Lane::Recovery, Lane>,
}

impl<Lane: YieldRecoveryLane> YieldTerminalCleanup<Lane> {
    pub(super) fn finish_recovery<Output>(
        self,
        cleanup: impl FnOnce(
            IterationContext<Lane>,
            Lane::Recovery,
        ) -> Result<Output, YieldRunningRecovery<Lane>>,
    ) -> Result<Output, YieldRunningRecovery<Lane>> {
        let (mut context, managed) = self.association.split();
        context
            .core
            .record_lifecycle_event(RecoveryCleanupLifecycleEvent::Attempted);
        cleanup(context, managed)
    }
}

pub(super) fn finish_direct_recovery(
    context: IterationContext<Direct>,
    managed: <Direct as YieldRecoveryLane>::Recovery,
) -> Result<ConvergenceYieldReceipt<Direct, RecoveryCleanup>, YieldRunningRecovery<Direct>> {
    match managed.cleanup_terminalized() {
        Ok(_closed) => Ok(finish_receipt(context.core)),
        Err(managed) => Err(YieldRunningRecovery {
            association: context.associate(managed),
        }),
    }
}

type WorkflowRelease = crate::domain_computation::WorthQueryWorkflowYieldRecoveryReleaseOutcome;
type WorkflowPending = crate::domain_computation::WorthQueryWorkflowYieldRecoveryReleasePending;

pub type WorkflowYieldRecoveryCleanupOutcome = WorthQueryCleanupOutcome<
    ConvergenceYieldReceipt<Workflow, RecoveryCleanup>,
    WorkflowYieldRecoveryCleanupPending,
>;

#[must_use = "pending workflow yield recovery cleanup retains retry authority"]
pub struct WorkflowYieldRecoveryCleanupPending {
    association: IterationAssociation<WorkflowPending, Workflow>,
}

impl WorkflowYieldRecoveryCleanupPending {
    pub fn identity(&self) -> &str {
        self.association.core.identity()
    }

    pub fn counters(&self) -> &super::super::WorthQueryConvergenceEpochCounters {
        self.association.core.counters()
    }

    pub fn retry(
        self,
    ) -> Result<WorkflowYieldRecoveryCleanupOutcome, YieldRunningRecovery<Workflow>> {
        let (mut context, managed) = self.association.split();
        context
            .core
            .record_lifecycle_event(RecoveryCleanupLifecycleEvent::Attempted);
        map_workflow_release(context, managed.retry())
    }
}

pub(super) fn finish_workflow_recovery(
    context: IterationContext<Workflow>,
    managed: <Workflow as YieldRecoveryLane>::Recovery,
) -> Result<WorkflowYieldRecoveryCleanupOutcome, YieldRunningRecovery<Workflow>> {
    map_workflow_release(context, managed.release_terminalized())
}

fn map_workflow_release(
    context: IterationContext<Workflow>,
    result: Result<WorkflowRelease, <Workflow as YieldRecoveryLane>::Recovery>,
) -> Result<WorkflowYieldRecoveryCleanupOutcome, YieldRunningRecovery<Workflow>> {
    Ok(match result {
        Ok(WorkflowRelease::Complete(_closed)) => {
            WorthQueryCleanupOutcome::Complete(finish_receipt(context.core))
        }
        Ok(WorkflowRelease::RecoveryRequired(_closed)) => {
            WorthQueryCleanupOutcome::RecoveryRequired(finish_receipt(context.core))
        }
        Ok(WorkflowRelease::Pending(managed)) => {
            WorthQueryCleanupOutcome::Pending(WorkflowYieldRecoveryCleanupPending {
                association: context.associate(managed),
            })
        }
        Err(managed) => {
            return Err(YieldRunningRecovery {
                association: context.associate(managed),
            })
        }
    })
}

fn finish_receipt<Lane: YieldRecoveryLane>(
    mut core: super::core::WorthQueryConvergenceEpochCore,
) -> ConvergenceYieldReceipt<Lane, RecoveryCleanup> {
    core.record_lifecycle_event(RecoveryCleanupLifecycleEvent::Completed);
    ConvergenceYieldReceipt::new(core)
}

use crate::domain_computation::managed_run::execution_lane::{Direct, Workflow};

#[derive(Clone, Copy)]
pub(super) enum RecoveryCleanupLifecycleEvent {
    Attempted,
    Completed,
}
