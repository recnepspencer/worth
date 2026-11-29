//! Keeps convergence epoch custody with a readmission cleanup through retries.

use std::marker::PhantomData;

use super::core::WorthQueryConvergenceEpochCore;
use crate::domain_computation::managed_run::execution_lane::{Direct, ExecutionLane, Workflow};
use crate::domain_computation::managed_run::outcomes::WorthQueryCleanupOutcome;
use crate::domain_computation::{
    WorthQueryBoundConvergenceReport, WorthQueryConvergenceEpochCounters,
    WorthQueryManagedRunCleanupDisposition, WorthQueryReadmissionEvidence,
    WorthQueryRetainedConvergenceCandidateEvidence,
};

pub trait ReadmissionCleanupLane: ExecutionLane {
    type Required;
    type Pending;

    fn finish(
        required: Self::Required,
    ) -> WorthQueryCleanupOutcome<WorthQueryReadmissionEvidence, Self::Pending>;
    fn retry(
        pending: Self::Pending,
    ) -> WorthQueryCleanupOutcome<WorthQueryReadmissionEvidence, Self::Pending>;
    fn evidence(pending: &Self::Pending) -> WorthQueryReadmissionEvidence;
}

pub type ConvergenceReadmissionCleanupOutcome<Lane> = WorthQueryCleanupOutcome<
    ConvergenceReadmissionCleanupReceipt<Lane>,
    ConvergenceReadmissionCleanupPending<Lane>,
>;

#[must_use = "convergence readmission cleanup must be finished"]
pub struct ConvergenceReadmissionCleanupRequired<Lane: ReadmissionCleanupLane> {
    core: WorthQueryConvergenceEpochCore,
    managed: Lane::Required,
}

#[must_use = "pending convergence readmission cleanup must be retried"]
pub struct ConvergenceReadmissionCleanupPending<Lane: ReadmissionCleanupLane> {
    core: WorthQueryConvergenceEpochCore,
    managed: Lane::Pending,
}

pub struct ConvergenceReadmissionCleanupReceipt<Lane> {
    core: WorthQueryConvergenceEpochCore,
    disposition: WorthQueryManagedRunCleanupDisposition,
    readmission_evidence: WorthQueryReadmissionEvidence,
    lane: PhantomData<Lane>,
}

impl<Lane: ReadmissionCleanupLane> ConvergenceReadmissionCleanupRequired<Lane> {
    pub(super) fn new(core: WorthQueryConvergenceEpochCore, managed: Lane::Required) -> Self {
        Self { core, managed }
    }

    pub fn finish(mut self) -> ConvergenceReadmissionCleanupOutcome<Lane> {
        self.core
            .record_lifecycle_event(ReadmissionCleanupLifecycleEvent::attempted());
        close_or_retain(self.core, Lane::finish(self.managed))
    }
}

impl<Lane: ReadmissionCleanupLane> ConvergenceReadmissionCleanupPending<Lane> {
    pub fn retry(mut self) -> ConvergenceReadmissionCleanupOutcome<Lane> {
        self.core
            .record_lifecycle_event(ReadmissionCleanupLifecycleEvent::attempted());
        close_or_retain(self.core, Lane::retry(self.managed))
    }

    pub fn readmission_evidence(&self) -> WorthQueryReadmissionEvidence {
        Lane::evidence(&self.managed)
    }
}

impl<Lane> ConvergenceReadmissionCleanupReceipt<Lane> {
    pub const fn disposition(&self) -> WorthQueryManagedRunCleanupDisposition {
        self.disposition
    }

    pub const fn readmission_evidence(&self) -> WorthQueryReadmissionEvidence {
        self.readmission_evidence
    }
}

macro_rules! epoch_cleanup_observation {
    ($phase:ident, $($bound:tt)*) => {
        impl<Lane $($bound)*> $phase<Lane> {
            pub fn epoch_identity(&self) -> &str {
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
    };
}

epoch_cleanup_observation!(ConvergenceReadmissionCleanupPending, : ReadmissionCleanupLane);
epoch_cleanup_observation!(ConvergenceReadmissionCleanupReceipt,);

impl<Lane: ReadmissionCleanupLane> ConvergenceReadmissionCleanupOutcome<Lane> {
    pub fn disposition(&self) -> WorthQueryManagedRunCleanupDisposition {
        match self {
            Self::Complete(receipt) | Self::RecoveryRequired(receipt) => receipt.disposition(),
            Self::Pending(_) => WorthQueryManagedRunCleanupDisposition::CleanupPending,
        }
    }

    pub fn counters(&self) -> &WorthQueryConvergenceEpochCounters {
        match self {
            Self::Complete(receipt) | Self::RecoveryRequired(receipt) => receipt.counters(),
            Self::Pending(pending) => pending.counters(),
        }
    }
}

fn close_or_retain<Lane: ReadmissionCleanupLane>(
    mut core: WorthQueryConvergenceEpochCore,
    outcome: WorthQueryCleanupOutcome<WorthQueryReadmissionEvidence, Lane::Pending>,
) -> ConvergenceReadmissionCleanupOutcome<Lane> {
    use WorthQueryManagedRunCleanupDisposition as Disposition;
    let (disposition, readmission_evidence) = match outcome {
        WorthQueryCleanupOutcome::Pending(managed) => {
            return WorthQueryCleanupOutcome::Pending(ConvergenceReadmissionCleanupPending {
                core,
                managed,
            });
        }
        WorthQueryCleanupOutcome::Complete(evidence) => (Disposition::CleanupComplete, evidence),
        WorthQueryCleanupOutcome::RecoveryRequired(evidence) => {
            (Disposition::RecoveryRequired, evidence)
        }
    };
    core.record_lifecycle_event(ReadmissionCleanupLifecycleEvent::completed());
    let receipt = ConvergenceReadmissionCleanupReceipt {
        core,
        disposition,
        readmission_evidence,
        lane: PhantomData,
    };
    if disposition == Disposition::CleanupComplete {
        WorthQueryCleanupOutcome::Complete(receipt)
    } else {
        WorthQueryCleanupOutcome::RecoveryRequired(receipt)
    }
}

macro_rules! managed_cleanup_lane {
    ($lane:ty, $required:ident, $pending:ident, $receipt:ident) => {
        impl ReadmissionCleanupLane for $lane {
            type Required = crate::domain_computation::$required;
            type Pending = crate::domain_computation::$pending;

            fn finish(
                required: Self::Required,
            ) -> WorthQueryCleanupOutcome<WorthQueryReadmissionEvidence, Self::Pending> {
                cleanup_evidence(required.finish(), |receipt| {
                    receipt.inspection().readmission_evidence()
                })
            }

            fn retry(
                pending: Self::Pending,
            ) -> WorthQueryCleanupOutcome<WorthQueryReadmissionEvidence, Self::Pending> {
                cleanup_evidence(pending.retry(), |receipt| {
                    receipt.inspection().readmission_evidence()
                })
            }

            fn evidence(pending: &Self::Pending) -> WorthQueryReadmissionEvidence {
                pending.inspection().readmission_evidence()
            }
        }
    };
}

managed_cleanup_lane!(
    Direct,
    WorthQueryDirectReadmissionCleanupRequired,
    WorthQueryDirectReadmissionCleanupPending,
    WorthQueryDirectReadmissionCleanupReceipt
);
managed_cleanup_lane!(
    Workflow,
    WorthQueryWorkflowReadmissionCleanupRequired,
    WorthQueryWorkflowReadmissionCleanupPending,
    WorthQueryWorkflowReadmissionCleanupReceipt
);

fn cleanup_evidence<Receipt, Pending>(
    outcome: WorthQueryCleanupOutcome<Receipt, Pending>,
    evidence: impl FnOnce(Receipt) -> WorthQueryReadmissionEvidence,
) -> WorthQueryCleanupOutcome<WorthQueryReadmissionEvidence, Pending> {
    match outcome {
        WorthQueryCleanupOutcome::Complete(receipt) => {
            WorthQueryCleanupOutcome::Complete(evidence(receipt))
        }
        WorthQueryCleanupOutcome::Pending(pending) => WorthQueryCleanupOutcome::Pending(pending),
        WorthQueryCleanupOutcome::RecoveryRequired(receipt) => {
            WorthQueryCleanupOutcome::RecoveryRequired(evidence(receipt))
        }
    }
}

pub struct ReadmissionCleanupLifecycleEvent {
    kind: ReadmissionCleanupLifecycleEventKind,
}

pub enum ReadmissionCleanupLifecycleEventKind {
    Attempted,
    Completed,
}

impl ReadmissionCleanupLifecycleEvent {
    fn attempted() -> Self {
        Self {
            kind: ReadmissionCleanupLifecycleEventKind::Attempted,
        }
    }

    fn completed() -> Self {
        Self {
            kind: ReadmissionCleanupLifecycleEventKind::Completed,
        }
    }

    pub fn into_kind(self) -> ReadmissionCleanupLifecycleEventKind {
        self.kind
    }
}
