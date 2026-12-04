//! Readmission and reassembly change the managed phase while retaining its epoch.

use super::iteration_association::IterationAssociation;
use super::readmission_cleanup::{ConvergenceReadmissionCleanupRequired, ReadmissionCleanupLane};
use crate::domain_computation::managed_run::outcomes::{
    WorthQueryReadmissionOutcome, WorthQueryReadmissionRecoveryRequired,
    WorthQueryReadmissionYieldReassemblyOutcome,
};
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;
use crate::domain_computation::{WorthQueryExecutionRuntime, WorthQueryReadmissionEvidence};
use worth_runtime_bridge::facade::RuntimeBridge;

pub trait ReadmissionLane: ReadmissionCleanupLane {
    type Yielded;
    type Readmitted;
    type Denied: std::error::Error + 'static;
    type Reassembly;
    type TerminalRecovery;
    type Reassembled;
    type Started;

    fn readmit(
        yielded: Self::Yielded,
        phase: &WorthQueryAdvancementPhase<'_>,
        query: &WorthQueryExecutionRuntime,
        bridge: &RuntimeBridge,
    ) -> NativeReadmission<Self>
    where
        Self: Sized;
    fn into_started(
        readmitted: Self::Readmitted,
        yielded: IterationAssociation<(), Self>,
    ) -> ReadmittedConvergenceIteration<Self>
    where
        Self: Sized;

    fn denial_evidence(denial: &Self::Denied) -> WorthQueryReadmissionEvidence;
    fn denial_into_yielded(denial: Self::Denied) -> Self::Yielded;
    fn reassembly_evidence(reassembly: &Self::Reassembly) -> WorthQueryReadmissionEvidence;
    fn reassemble(
        reassembly: Self::Reassembly,
    ) -> WorthQueryReadmissionYieldReassemblyOutcome<Self::Reassembled, Self::Reassembly>;
    fn into_reassembled(
        reassembled: Self::Reassembled,
    ) -> (Self::Yielded, WorthQueryReadmissionEvidence);
    fn reassembly_cleanup(reassembly: Self::Reassembly) -> Self::Required;
    fn terminal_evidence(terminal: &Self::TerminalRecovery) -> WorthQueryReadmissionEvidence;
    fn terminal_cleanup(terminal: Self::TerminalRecovery) -> Self::Required;
}

pub type NativeReadmission<Lane> = WorthQueryReadmissionOutcome<
    <Lane as ReadmissionLane>::Readmitted,
    <Lane as ReadmissionLane>::Denied,
    WorthQueryReadmissionRecoveryRequired<
        <Lane as ReadmissionLane>::Reassembly,
        <Lane as ReadmissionLane>::TerminalRecovery,
    >,
>;

pub type ConvergenceReadmissionOutcome<Lane> = WorthQueryReadmissionOutcome<
    ReadmittedConvergenceIteration<Lane>,
    ConvergenceReadmissionDenied<Lane>,
    ConvergenceReadmissionRecoveryRequired<Lane>,
>;
pub type ConvergenceReadmissionRecoveryRequired<Lane> = WorthQueryReadmissionRecoveryRequired<
    ConvergenceReadmissionYieldReassemblyRecovery<Lane>,
    ConvergenceReadmissionTerminalRecovery<Lane>,
>;
pub type ConvergenceYieldReassemblyOutcome<Lane> = WorthQueryReadmissionYieldReassemblyOutcome<
    ConvergenceYieldReassembled<Lane>,
    ConvergenceReadmissionYieldReassemblyRecovery<Lane>,
>;

pub struct YieldedConvergenceIteration<Lane: ReadmissionLane> {
    pub(super) association: IterationAssociation<Lane::Yielded, Lane>,
}

impl<Lane: ReadmissionLane> YieldedConvergenceIteration<Lane> {
    pub fn epoch_identity(&self) -> &str {
        self.association.epoch_identity()
    }

    pub fn logical_run_identity(&self) -> &str {
        self.association.logical_run_identity()
    }

    pub fn graph_authority_identity(&self) -> &str {
        self.association.graph_authority_identity()
    }

    pub fn readmit_same_runtime(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        query: &WorthQueryExecutionRuntime,
        bridge: &RuntimeBridge,
    ) -> ConvergenceReadmissionOutcome<Lane> {
        let (mut context, managed) = self.association.split();
        match Lane::readmit(managed, phase, query, bridge) {
            WorthQueryReadmissionOutcome::Readmitted(readmitted) => {
                context
                    .core
                    .record_lifecycle_event(ReadmittedLifecycleEvent { _permit: () });
                WorthQueryReadmissionOutcome::Readmitted(Lane::into_started(
                    readmitted,
                    context.associate(()),
                ))
            }
            WorthQueryReadmissionOutcome::Denied(managed) => {
                WorthQueryReadmissionOutcome::Denied(ConvergenceReadmissionDenied {
                    association: context.associate(managed),
                })
            }
            WorthQueryReadmissionOutcome::RecoveryRequired(recovery) => {
                let recovery = match recovery {
                    WorthQueryReadmissionRecoveryRequired::YieldReassembly(managed) => {
                        WorthQueryReadmissionRecoveryRequired::YieldReassembly(
                            ConvergenceReadmissionYieldReassemblyRecovery {
                                association: context.associate(managed),
                            },
                        )
                    }
                    WorthQueryReadmissionRecoveryRequired::TerminalCleanup(managed) => {
                        WorthQueryReadmissionRecoveryRequired::TerminalCleanup(
                            ConvergenceReadmissionTerminalRecovery {
                                association: context.associate(managed),
                            },
                        )
                    }
                };
                WorthQueryReadmissionOutcome::RecoveryRequired(recovery)
            }
        }
    }
}

pub struct ReadmittedLifecycleEvent {
    _permit: (),
}

#[must_use = "a readmitted convergence iteration carries the started authority"]
pub struct ReadmittedConvergenceIteration<Lane: ReadmissionLane> {
    started: Lane::Started,
    evidence: WorthQueryReadmissionEvidence,
}

impl<Lane: ReadmissionLane> ReadmittedConvergenceIteration<Lane> {
    pub const fn readmission_evidence(&self) -> WorthQueryReadmissionEvidence {
        self.evidence
    }

    pub fn into_started(self) -> Lane::Started {
        self.started
    }
}

#[must_use = "convergence readmission denial retains the exact yielded authority"]
pub struct ConvergenceReadmissionDenied<Lane: ReadmissionLane> {
    association: IterationAssociation<Lane::Denied, Lane>,
}

impl<Lane: ReadmissionLane> ConvergenceReadmissionDenied<Lane> {
    pub fn readmission_evidence(&self) -> WorthQueryReadmissionEvidence {
        Lane::denial_evidence(&self.association.managed)
    }

    #[must_use = "readmission denial returns the exact yielded iteration"]
    pub fn into_yielded(self) -> YieldedConvergenceIteration<Lane> {
        YieldedConvergenceIteration {
            association: self.association.map(Lane::denial_into_yielded),
        }
    }
}

#[must_use = "yield reassembly recovery must be retried or enter cleanup"]
pub struct ConvergenceReadmissionYieldReassemblyRecovery<Lane: ReadmissionLane> {
    association: IterationAssociation<Lane::Reassembly, Lane>,
}

impl<Lane: ReadmissionLane> ConvergenceReadmissionYieldReassemblyRecovery<Lane> {
    pub fn readmission_evidence(&self) -> WorthQueryReadmissionEvidence {
        Lane::reassembly_evidence(&self.association.managed)
    }

    pub fn retry_to_yielded(self) -> ConvergenceYieldReassemblyOutcome<Lane> {
        let (context, managed) = self.association.split();
        match Lane::reassemble(managed) {
            WorthQueryReadmissionYieldReassemblyOutcome::Yielded(reassembled) => {
                let (yielded, evidence) = Lane::into_reassembled(reassembled);
                WorthQueryReadmissionYieldReassemblyOutcome::Yielded(ConvergenceYieldReassembled {
                    yielded: YieldedConvergenceIteration {
                        association: context.associate(yielded),
                    },
                    evidence,
                })
            }
            WorthQueryReadmissionYieldReassemblyOutcome::RecoveryRequired(managed) => {
                WorthQueryReadmissionYieldReassemblyOutcome::RecoveryRequired(Self {
                    association: context.associate(managed),
                })
            }
        }
    }

    pub fn into_cleanup(self) -> ConvergenceReadmissionCleanupRequired<Lane> {
        let (context, managed) = self.association.split();
        ConvergenceReadmissionCleanupRequired::new(context.core, Lane::reassembly_cleanup(managed))
    }
}

#[must_use = "terminal readmission recovery must enter cleanup"]
pub struct ConvergenceReadmissionTerminalRecovery<Lane: ReadmissionLane> {
    association: IterationAssociation<Lane::TerminalRecovery, Lane>,
}

impl<Lane: ReadmissionLane> ConvergenceReadmissionTerminalRecovery<Lane> {
    pub fn readmission_evidence(&self) -> WorthQueryReadmissionEvidence {
        Lane::terminal_evidence(&self.association.managed)
    }

    pub fn into_cleanup(self) -> ConvergenceReadmissionCleanupRequired<Lane> {
        let (context, managed) = self.association.split();
        ConvergenceReadmissionCleanupRequired::new(context.core, Lane::terminal_cleanup(managed))
    }
}

#[must_use = "reassembled convergence yield authority must be consumed"]
pub struct ConvergenceYieldReassembled<Lane: ReadmissionLane> {
    yielded: YieldedConvergenceIteration<Lane>,
    evidence: WorthQueryReadmissionEvidence,
}

impl<Lane: ReadmissionLane> ConvergenceYieldReassembled<Lane> {
    pub const fn readmission_evidence(&self) -> WorthQueryReadmissionEvidence {
        self.evidence
    }

    pub fn into_yielded(self) -> YieldedConvergenceIteration<Lane> {
        self.yielded
    }
}

macro_rules! readmission_lane {
    ($lane:ty, $yielded:ty, $readmitted:ty, $denied:ty, $reassembly:ty, $terminal:ty, $reassembled:ty, $started:ident) => {
        impl ReadmissionLane for $lane {
            type Yielded = $yielded;
            type Readmitted = $readmitted;
            type Denied = $denied;
            type Reassembly = $reassembly;
            type TerminalRecovery = $terminal;
            type Reassembled = $reassembled;
            type Started = $started;

            fn readmit(
                yielded: Self::Yielded,
                phase: &WorthQueryAdvancementPhase<'_>,
                query: &WorthQueryExecutionRuntime,
                bridge: &RuntimeBridge,
            ) -> NativeReadmission<Self> {
                yielded.readmit_same_runtime(phase, query, bridge)
            }

            fn into_started(
                readmitted: Self::Readmitted,
                yielded: IterationAssociation<(), Self>,
            ) -> ReadmittedConvergenceIteration<Self> {
                let evidence = readmitted.readmission_evidence();
                ReadmittedConvergenceIteration {
                    started: $started {
                        association: yielded.map(|()| readmitted.into_active()),
                    },
                    evidence,
                }
            }

            fn denial_evidence(denial: &Self::Denied) -> WorthQueryReadmissionEvidence {
                denial.readmission_evidence()
            }

            fn denial_into_yielded(denial: Self::Denied) -> Self::Yielded {
                denial.into_yielded()
            }

            fn reassembly_evidence(reassembly: &Self::Reassembly) -> WorthQueryReadmissionEvidence {
                reassembly.readmission_evidence()
            }

            fn reassemble(
                reassembly: Self::Reassembly,
            ) -> WorthQueryReadmissionYieldReassemblyOutcome<Self::Reassembled, Self::Reassembly>
            {
                reassembly.retry_to_yielded()
            }

            fn into_reassembled(
                reassembled: Self::Reassembled,
            ) -> (Self::Yielded, WorthQueryReadmissionEvidence) {
                let evidence = reassembled.readmission_evidence();
                (reassembled.into_yielded(), evidence)
            }

            fn reassembly_cleanup(reassembly: Self::Reassembly) -> Self::Required {
                reassembly.into_cleanup()
            }

            fn terminal_evidence(
                terminal: &Self::TerminalRecovery,
            ) -> WorthQueryReadmissionEvidence {
                terminal.readmission_evidence()
            }

            fn terminal_cleanup(terminal: Self::TerminalRecovery) -> Self::Required {
                terminal.into_cleanup()
            }
        }
    };
}

use super::direct::WorthQueryStartedDirectConvergenceIteration;
use super::workflow::WorthQueryStartedWorkflowConvergenceIteration;
use crate::domain_computation as managed;
use crate::domain_computation::managed_run::execution_lane::{Direct, Workflow};

readmission_lane!(
    Direct,
    managed::WorthQueryYieldedDirectRun,
    managed::WorthQueryReadmittedDirectGraphExecution,
    managed::WorthQueryDirectReadmissionDenied,
    managed::WorthQueryDirectReadmissionYieldReassemblyRecovery,
    managed::WorthQueryDirectReadmissionTerminalRecovery,
    managed::WorthQueryDirectReadmissionYieldReassembled,
    WorthQueryStartedDirectConvergenceIteration
);

readmission_lane!(
    Workflow,
    managed::WorthQueryYieldedWorkflowRun,
    managed::WorthQueryReadmittedWorkflowGraphExecution,
    managed::WorthQueryWorkflowReadmissionDenied,
    managed::WorthQueryWorkflowReadmissionYieldReassemblyRecovery,
    managed::WorthQueryWorkflowReadmissionTerminalRecovery,
    managed::WorthQueryWorkflowReadmissionYieldReassembled,
    WorthQueryStartedWorkflowConvergenceIteration
);

mod denial_report;
