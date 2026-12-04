//! Provider graph execution and its output handoffs.

use crate::domain_computation::managed_run::run::RunningRun;
use crate::domain_computation::provider_session::graph_provider::bounded_step::WorthQueryGraphProviderStepCompletion;
use crate::domain_computation::{WorthQueryGraphProviderStepReport, WorthQueryGraphReadMaterial};
use worth_runtime_bridge::facade::BridgeManagedQueueFailureKind;

use super::graph_chunk::{PendingGraphChunk, PendingGraphQueueState};
use super::graph_execution_lane::GraphExecutionLane;
use super::interruption_classification::producer_terminal_kind;
use super::managed_graph_execution::{
    WorthQueryManagedGraphExecution, WorthQueryManagedProviderStep,
};
use super::outcomes::WorthQueryGraphStepOutcome;
use super::paused_graph_execution::PausedGraphExecution;
use super::WorthQueryManagedRunTerminalKind;

pub type GraphStep<Lane> = WorthQueryGraphStepOutcome<
    ActiveGraphExecution<Lane>,
    PausedGraphExecution<Lane>,
    PendingGraphChunk<Lane>,
    <Lane as GraphExecutionLane>::Completion,
    <Lane as super::execution_lane::ExecutionLane>::Terminal,
>;

mod terminalization;

#[must_use = "active graph execution must be advanced or explicitly abandoned"]
pub struct ActiveGraphExecution<Lane: GraphExecutionLane> {
    pub(super) running: RunningRun<Lane>,
    pub(super) execution: WorthQueryManagedGraphExecution,
}

impl<Lane: GraphExecutionLane> ActiveGraphExecution<Lane> {
    pub(super) fn new(
        running: RunningRun<Lane>,
        execution: WorthQueryManagedGraphExecution,
    ) -> Self {
        Self { running, execution }
    }

    pub fn run_identity(&self) -> &str {
        self.running.identity()
    }

    pub fn logical_run_identity(&self) -> &str {
        self.running.logical_run_identity()
    }

    pub fn resource_attempt_identity(&self) -> &str {
        self.running.identity()
    }

    pub fn provider_session_identity(&self) -> &str {
        self.running.provider_session_identity()
    }

    pub fn bridge_basis_identity(&self) -> &str {
        self.running.bridge_basis().identity().as_str()
    }

    pub fn bridge_request_identity(&self) -> &str {
        self.running.bridge_basis().request().digest()
    }

    pub fn provider_call_identity(&self) -> &str {
        self.execution.provider_call_identity()
    }

    pub fn retained_capacity_reservation_count(&self) -> usize {
        self.running.retained_capacity_reservation_count()
    }

    pub fn request_cancellation(
        &self,
        reason: worth_runtime_bridge::facade::BridgeManagedExecutionCancellationReason,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeManagedExecutionCancellation,
        worth_runtime_bridge::facade::BridgeManagedExecutionInterruptionFailure,
    > {
        self.running.bridge_basis().request_cancellation(reason)
    }

    pub fn admit_ready_timeout(
        &self,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeManagedExecutionTimeout,
        worth_runtime_bridge::facade::BridgeManagedExecutionInterruptionFailure,
    > {
        self.running.bridge_basis().admit_ready_timeout()
    }

    pub fn reject_execution(
        &self,
        reason: worth_runtime_bridge::facade::BridgeManagedExecutionRejectionReason,
    ) -> Result<
        worth_runtime_bridge::facade::BridgeManagedExecutionRejection,
        worth_runtime_bridge::facade::BridgeManagedExecutionInterruptionFailure,
    > {
        self.running.bridge_basis().reject_execution(reason)
    }

    pub fn abandon(self) -> GraphStep<Lane> {
        self.abandoned_terminal(WorthQueryManagedRunTerminalKind::Failed)
    }

    pub fn advance(
        mut self,
        execution: &crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::phase_custody::WorthQueryAdvancementPhase<'_>,
    ) -> GraphStep<Lane> {
        let request = match self.running.request_in_advancement(execution) {
            Ok(request) => request,
            Err(_) => return GraphStep::<Lane>::ForeignAdvancementPhase(self),
        };
        let before = match self.observe_safe_point() {
            Ok(observation) => observation,
            Err(_) => return self.abandoned_terminal(WorthQueryManagedRunTerminalKind::Failed),
        };
        let admission = self.execution.admit_provider_step(before);
        self.running
            .provider_work_mut()
            .record_provider_step_admission(admission.counters());
        let admitted = match admission {
            super::provider_step_admission::WorthQueryProviderStepAdmissionOutcome::Admitted(
                admitted,
            ) => admitted,
            super::provider_step_admission::WorthQueryProviderStepAdmissionOutcome::Denied(
                denied,
            ) => return self.interrupted_terminal(denied.terminal()),
        };

        self.running
            .provider_work_mut()
            .record_provider_step_attempt();
        match self.execution.advance_provider(request, admitted) {
            WorthQueryManagedProviderStep::Failed(evidence) => {
                self.admit_provider_step(evidence.into_report())
            }
            WorthQueryManagedProviderStep::Continue(evidence)
            | WorthQueryManagedProviderStep::Complete(evidence) => {
                self.admit_provider_step(evidence.into_report())
            }
        }
    }

    fn admit_provider_step(
        mut self,
        mut report: WorthQueryGraphProviderStepReport,
    ) -> GraphStep<Lane> {
        self.record_report(&mut report);
        if report.completion() == WorthQueryGraphProviderStepCompletion::Failed {
            let _ = self.release_unpublished_projection(&mut report);
            return self.abandoned_terminal(WorthQueryManagedRunTerminalKind::Failed);
        }
        if let Some(material) = report.take_projection() {
            return self.admit_pending_chunk(report, material);
        }
        match report.completion() {
            WorthQueryGraphProviderStepCompletion::Continue => self.continue_after_safe_point(),
            WorthQueryGraphProviderStepCompletion::Complete => self.finish_completion(&report),
            WorthQueryGraphProviderStepCompletion::Failed => {
                unreachable!("failed provider reports terminalize before output publication")
            }
        }
    }

    fn admit_pending_chunk(
        mut self,
        report: WorthQueryGraphProviderStepReport,
        material: WorthQueryGraphReadMaterial,
    ) -> GraphStep<Lane> {
        let width = u64::try_from(material.rows().len()).unwrap_or(u64::MAX);
        let retained_bytes = material.owned_retained_bytes();
        if !self.execution.projection_chunk_fits_ceiling() {
            drop(material);
            let _ = self.release_pending_chunk(retained_bytes);
            return self.interrupted_terminal(WorthQueryManagedRunTerminalKind::Exhausted);
        }
        let admission = match self.running.bridge_basis_mut().enqueue_managed_queue(width) {
            Ok(admission) => admission,
            Err(failure) => {
                if !self.release_pending_chunk(retained_bytes) {
                    return self.abandoned_terminal(WorthQueryManagedRunTerminalKind::Failed);
                }
                return if failure.kind() == BridgeManagedQueueFailureKind::SignalQueueMutationDenied
                {
                    self.interrupted_terminal(WorthQueryManagedRunTerminalKind::Exhausted)
                } else {
                    self.abandoned_terminal(WorthQueryManagedRunTerminalKind::Failed)
                };
            }
        };
        let (mutation, occupancy) = admission.into_parts();
        self.running
            .provider_work_mut()
            .record_queue_mutation(mutation.counters());
        let queue = PendingGraphQueueState::new(
            occupancy,
            mutation.queue_depth(),
            mutation.queue_capacity(),
        );
        GraphStep::<Lane>::ChunkReady(PendingGraphChunk::new(
            self,
            report,
            material,
            queue,
            retained_bytes,
        ))
    }

    pub(super) fn finish_completion(
        mut self,
        report: &WorthQueryGraphProviderStepReport,
    ) -> GraphStep<Lane> {
        let (receipt, output_retained_bytes, envelope_bytes) =
            match self.execution.seal_completion(report) {
                Ok(completion) => completion,
                Err(denial) => {
                    self.running
                        .provider_work_mut()
                        .record_completion_denial(denial);
                    return self.abandoned_terminal(WorthQueryManagedRunTerminalKind::Failed);
                }
            };
        if !self
            .running
            .provider_work_mut()
            .transfer_output_to_receipt(envelope_bytes, output_retained_bytes)
        {
            return self.settled_terminal(WorthQueryManagedRunTerminalKind::Failed);
        }
        self.running.provider_work_mut().complete_step_call();
        let after = match self.observe_safe_point() {
            Ok(observation) => observation,
            Err(_) => return self.settled_terminal(WorthQueryManagedRunTerminalKind::Failed),
        };
        if let Some(kind) = producer_terminal_kind(&after) {
            return self.settled_terminal(kind);
        }
        let release = self.execution.release_provider_execution();
        let recovery_required = release.evidence().recovery_required();
        let (release_evidence, memory) = release.into_parts();
        self.running
            .provider_work_mut()
            .record_provider_execution_release(&release_evidence);
        self.running
            .provider_work_mut()
            .retain_provider_memory(memory);
        if recovery_required {
            return GraphStep::<Lane>::Failed(
                self.running
                    .terminal(WorthQueryManagedRunTerminalKind::Failed),
            );
        }
        GraphStep::<Lane>::Completed(Lane::completed(self.running, receipt))
    }

    pub(super) fn continue_after_safe_point(mut self) -> GraphStep<Lane> {
        let after = match self.observe_safe_point() {
            Ok(observation) => observation,
            Err(_) => return self.abandoned_terminal(WorthQueryManagedRunTerminalKind::Failed),
        };
        match producer_terminal_kind(&after) {
            Some(kind) => self.interrupted_terminal(kind),
            None => {
                let safe_point = self.execution.yield_safe_point(after);
                GraphStep::<Lane>::Continue(PausedGraphExecution {
                    active: self,
                    safe_point,
                })
            }
        }
    }

    fn record_report(&mut self, report: &mut WorthQueryGraphProviderStepReport) {
        Lane::record_report(&mut self.running, report);
        self.execution.admit_report(report);
    }

    pub(super) fn observe_safe_point(
        &mut self,
    ) -> Result<
        super::WorthQueryManagedSafePointObservation,
        super::WorthQueryManagedSafePointFailure,
    > {
        let observation = self.running.observe_safe_point()?;
        self.running
            .provider_work_mut()
            .record_safe_point(&observation);
        Ok(observation)
    }

    pub(super) fn release_pending_chunk(&mut self, retained_bytes: usize) -> bool {
        self.execution.release_projection_chunk(retained_bytes)
            && self
                .running
                .provider_work_mut()
                .release_projection_bytes(retained_bytes)
    }

    pub(super) fn retain_pending_chunk(&mut self, material: WorthQueryGraphReadMaterial) -> bool {
        let Some((projection_bytes, additional_bytes)) =
            self.execution.retain_projection_chunk(material)
        else {
            return false;
        };
        self.running
            .provider_work_mut()
            .transfer_projection_to_output(projection_bytes, additional_bytes)
    }

    fn release_unpublished_projection(
        &mut self,
        report: &mut WorthQueryGraphProviderStepReport,
    ) -> bool {
        let Some(material) = report.take_projection() else {
            return true;
        };
        let retained_bytes = material.owned_retained_bytes();
        drop(material);
        self.release_pending_chunk(retained_bytes)
    }
}
