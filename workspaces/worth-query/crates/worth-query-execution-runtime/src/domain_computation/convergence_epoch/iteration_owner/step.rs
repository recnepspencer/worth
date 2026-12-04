//! Consumers advance or acknowledge a graph step while retaining epoch custody.

use super::completion::{admit_completion, admit_terminal, CompletionLane};
use super::iteration_association::{IterationAssociation, IterationContext};
use super::outcomes::{WorthQueryConvergenceIterationOutcome, WorthQueryConvergenceStepOutcome};
use crate::domain_computation::managed_run::{
    graph_chunk::PendingGraphChunk,
    graph_execution::{ActiveGraphExecution, GraphStep},
    paused_graph_execution::PausedGraphExecution,
};
use crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase;
use crate::domain_computation::WorthQueryGraphReadMaterial;
use worth_runtime_bridge::facade::{
    BridgeManagedExecutionCancellation, BridgeManagedExecutionCancellationReason,
    BridgeManagedExecutionInterruptionFailure,
};

type Iteration<Lane> =
    WorthQueryConvergenceIterationOutcome<super::epoch::IteratingConvergenceEpoch<Lane>, Lane>;
pub type ConvergenceStep<Lane> = WorthQueryConvergenceStepOutcome<
    StartedConvergenceIteration<Lane>,
    PausedConvergenceIteration<Lane>,
    PendingConvergenceChunk<Lane>,
    Iteration<Lane>,
>;

pub struct StartedConvergenceIteration<Lane: CompletionLane> {
    pub(super) association: IterationAssociation<ActiveGraphExecution<Lane>, Lane>,
}

impl<Lane: CompletionLane> StartedConvergenceIteration<Lane> {
    pub fn epoch_identity(&self) -> &str {
        self.association.epoch_identity()
    }

    pub fn request_cancellation(
        &self,
        reason: BridgeManagedExecutionCancellationReason,
    ) -> Result<BridgeManagedExecutionCancellation, BridgeManagedExecutionInterruptionFailure> {
        self.association.managed.request_cancellation(reason)
    }

    pub fn advance(self, phase: &WorthQueryAdvancementPhase<'_>) -> ConvergenceStep<Lane> {
        let (context, managed) = self.association.split();
        associate_step(context, managed.advance(phase))
    }

    pub fn abandon(self) -> Iteration<Lane> {
        let (context, managed) = self.association.split();
        associate_abandonment(context, managed.abandon())
    }
}

pub struct PausedConvergenceIteration<Lane: CompletionLane> {
    pub(super) association: IterationAssociation<PausedGraphExecution<Lane>, Lane>,
}

impl<Lane: CompletionLane> PausedConvergenceIteration<Lane> {
    pub fn advance(self, phase: &WorthQueryAdvancementPhase<'_>) -> ConvergenceStep<Lane> {
        let (context, managed) = self.association.split();
        associate_step(context, managed.advance(phase))
    }

    pub fn abandon(self) -> Iteration<Lane> {
        let (context, managed) = self.association.split();
        associate_abandonment(context, managed.abandon())
    }
}

pub struct PendingConvergenceChunk<Lane: CompletionLane> {
    association: IterationAssociation<PendingGraphChunk<Lane>, Lane>,
}

impl<Lane: CompletionLane> PendingConvergenceChunk<Lane> {
    pub fn chunk(&self) -> &WorthQueryGraphReadMaterial {
        self.association.managed.chunk()
    }

    pub fn queue_depth(&self) -> u64 {
        self.association.managed.queue_depth()
    }

    pub fn queue_capacity(&self) -> u64 {
        self.association.managed.queue_capacity()
    }

    pub fn acknowledge(self) -> ConvergenceStep<Lane> {
        let (context, managed) = self.association.split();
        associate_step(context, managed.acknowledge())
    }

    pub fn abandon(self) -> Iteration<Lane> {
        let (context, managed) = self.association.split();
        associate_abandonment(context, managed.abandon())
    }
}

fn associate_step<Lane: CompletionLane>(
    context: IterationContext<Lane>,
    outcome: GraphStep<Lane>,
) -> ConvergenceStep<Lane> {
    use WorthQueryConvergenceStepOutcome as Step;
    match outcome {
        GraphStep::<Lane>::ForeignAdvancementPhase(managed) => {
            Step::ForeignAdvancementPhase(StartedConvergenceIteration {
                association: context.associate(managed),
            })
        }
        GraphStep::<Lane>::Continue(managed) => Step::Continue(PausedConvergenceIteration {
            association: context.associate(managed),
        }),
        GraphStep::<Lane>::ChunkReady(managed) => Step::ChunkReady(PendingConvergenceChunk {
            association: context.associate(managed),
        }),
        GraphStep::<Lane>::Completed(managed) => {
            Step::Completed(admit_completion(context.associate(managed)))
        }
        GraphStep::<Lane>::Cancelled(managed)
        | GraphStep::<Lane>::TimedOut(managed)
        | GraphStep::<Lane>::Exhausted(managed)
        | GraphStep::<Lane>::Degraded(managed)
        | GraphStep::<Lane>::Failed(managed) => {
            Step::Terminal(admit_terminal(context.associate(managed)))
        }
    }
}

fn associate_abandonment<Lane: CompletionLane>(
    context: IterationContext<Lane>,
    outcome: GraphStep<Lane>,
) -> Iteration<Lane> {
    match associate_step(context, outcome) {
        WorthQueryConvergenceStepOutcome::Terminal(outcome) => outcome,
        _ => unreachable!("managed abandon must terminalize its exact association"),
    }
}
