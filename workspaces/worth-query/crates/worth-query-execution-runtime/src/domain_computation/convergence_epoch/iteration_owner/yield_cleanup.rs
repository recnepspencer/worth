//! Observe and close cleanup of a yielded convergence run.

use std::convert::Infallible;
use std::marker::PhantomData;

use super::super::{
    WorthQueryBoundConvergenceReport, WorthQueryConvergenceEpochCounters,
    WorthQueryRetainedConvergenceCandidateEvidence,
};
use super::core::WorthQueryConvergenceEpochCore;
use super::readmission::YieldedConvergenceIteration;
use crate::domain_computation::managed_run::execution_lane::{Direct, Workflow};
use crate::domain_computation::managed_run::outcomes::WorthQueryCleanupOutcome;
use crate::domain_computation::{
    WorthQueryDirectYieldCleanupReceipt, WorthQueryWorkflowYieldCleanupPending,
    WorthQueryWorkflowYieldCleanupReceipt,
};

pub struct NormalCleanup;
pub struct RecoveryCleanup;

pub struct ConvergenceYieldReceipt<Lane, Phase> {
    core: WorthQueryConvergenceEpochCore,
    lane: PhantomData<(Lane, Phase)>,
}

impl<Lane, Phase> ConvergenceYieldReceipt<Lane, Phase> {
    pub(super) fn new(core: WorthQueryConvergenceEpochCore) -> Self {
        Self {
            core,
            lane: PhantomData,
        }
    }

    pub fn identity(&self) -> &str {
        self.core.identity()
    }

    pub fn counters(&self) -> &WorthQueryConvergenceEpochCounters {
        self.core.counters()
    }

    pub fn incumbents(&self) -> &[WorthQueryRetainedConvergenceCandidateEvidence] {
        self.core.incumbents()
    }

    pub fn latest_report(&self) -> Option<&WorthQueryBoundConvergenceReport> {
        self.core.latest_report()
    }
}

pub type DirectConvergenceYieldCleanupOutcome =
    WorthQueryCleanupOutcome<ConvergenceYieldReceipt<Direct, NormalCleanup>, Infallible>;

pub type WorkflowConvergenceYieldCleanupOutcome = WorthQueryCleanupOutcome<
    ConvergenceYieldReceipt<Workflow, NormalCleanup>,
    WorkflowConvergenceYieldCleanupPending,
>;

#[must_use = "pending convergence yield cleanup must be retried after artifact owners close"]
pub struct WorkflowConvergenceYieldCleanupPending {
    core: WorthQueryConvergenceEpochCore,
    managed: WorthQueryWorkflowYieldCleanupPending,
}

impl WorkflowConvergenceYieldCleanupPending {
    pub fn identity(&self) -> &str {
        self.core.identity()
    }

    pub fn counters(&self) -> &WorthQueryConvergenceEpochCounters {
        self.core.counters()
    }

    pub fn incumbents(&self) -> &[WorthQueryRetainedConvergenceCandidateEvidence] {
        self.core.incumbents()
    }

    pub fn latest_report(&self) -> Option<&WorthQueryBoundConvergenceReport> {
        self.core.latest_report()
    }

    pub fn retry(mut self) -> WorkflowConvergenceYieldCleanupOutcome {
        self.core
            .record_lifecycle_event(YieldCleanupLifecycleEvent::Attempted);
        workflow_outcome(self.core, self.managed.retry())
    }
}

impl YieldedConvergenceIteration<Direct> {
    pub fn cleanup(self) -> DirectConvergenceYieldCleanupOutcome {
        let (mut context, managed) = self.association.split();
        context
            .core
            .record_lifecycle_event(YieldCleanupLifecycleEvent::Attempted);
        map_cleanup::<Direct, WorthQueryDirectYieldCleanupReceipt, _, _>(
            context.core,
            managed.cleanup(),
            |_, pending| match pending {},
        )
    }
}

impl YieldedConvergenceIteration<Workflow> {
    pub fn cleanup(self) -> WorkflowConvergenceYieldCleanupOutcome {
        let (mut context, managed) = self.association.split();
        context
            .core
            .record_lifecycle_event(YieldCleanupLifecycleEvent::Attempted);
        workflow_outcome(context.core, managed.cleanup())
    }
}

fn workflow_outcome(
    core: WorthQueryConvergenceEpochCore,
    outcome: WorthQueryCleanupOutcome<
        WorthQueryWorkflowYieldCleanupReceipt,
        WorthQueryWorkflowYieldCleanupPending,
    >,
) -> WorkflowConvergenceYieldCleanupOutcome {
    map_cleanup(core, outcome, |core, managed| {
        WorkflowConvergenceYieldCleanupPending { core, managed }
    })
}

fn map_cleanup<Lane, Receipt, Pending, Retained>(
    mut core: WorthQueryConvergenceEpochCore,
    outcome: WorthQueryCleanupOutcome<Receipt, Pending>,
    retain: impl FnOnce(WorthQueryConvergenceEpochCore, Pending) -> Retained,
) -> WorthQueryCleanupOutcome<ConvergenceYieldReceipt<Lane, NormalCleanup>, Retained> {
    match outcome {
        WorthQueryCleanupOutcome::Complete(_closed) => {
            core.record_lifecycle_event(YieldCleanupLifecycleEvent::Completed);
            WorthQueryCleanupOutcome::Complete(ConvergenceYieldReceipt::new(core))
        }
        WorthQueryCleanupOutcome::RecoveryRequired(_closed) => {
            core.record_lifecycle_event(YieldCleanupLifecycleEvent::Completed);
            WorthQueryCleanupOutcome::RecoveryRequired(ConvergenceYieldReceipt::new(core))
        }
        WorthQueryCleanupOutcome::Pending(managed) => {
            WorthQueryCleanupOutcome::Pending(retain(core, managed))
        }
    }
}

pub(super) enum YieldCleanupLifecycleEvent {
    Attempted,
    Completed,
}
