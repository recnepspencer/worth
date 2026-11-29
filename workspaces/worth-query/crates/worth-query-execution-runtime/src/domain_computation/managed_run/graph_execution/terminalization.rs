use super::{
    ActiveGraphExecution, GraphExecutionLane, GraphStep, WorthQueryManagedRunTerminalKind,
};

impl<Lane: GraphExecutionLane> ActiveGraphExecution<Lane> {
    pub(in crate::domain_computation::managed_run) fn release_or_retain_queue(
        &mut self,
        occupancy: worth_runtime_bridge::facade::BridgeManagedQueueOccupancy,
    ) -> bool {
        self.running.release_or_retain_queue_occupancy(occupancy)
    }

    pub(in crate::domain_computation::managed_run) fn interrupted_terminal(
        mut self,
        kind: WorthQueryManagedRunTerminalKind,
    ) -> GraphStep<Lane> {
        self.running.provider_work_mut().interrupt_step_call();
        self.into_terminal_outcome(kind)
    }

    pub(in crate::domain_computation::managed_run) fn abandoned_terminal(
        mut self,
        kind: WorthQueryManagedRunTerminalKind,
    ) -> GraphStep<Lane> {
        self.running.provider_work_mut().abandon();
        self.into_terminal_outcome(kind)
    }

    pub(in crate::domain_computation::managed_run) fn settled_terminal(
        self,
        kind: WorthQueryManagedRunTerminalKind,
    ) -> GraphStep<Lane> {
        self.into_terminal_outcome(kind)
    }

    fn into_terminal_outcome(mut self, kind: WorthQueryManagedRunTerminalKind) -> GraphStep<Lane> {
        let output_retained_bytes = self.execution.output_retained_bytes();
        let _ = self
            .running
            .provider_work_mut()
            .release_output_bytes(output_retained_bytes);
        let release = self.execution.release_provider_execution();
        let (release_evidence, memory) = release.into_parts();
        self.running
            .provider_work_mut()
            .record_provider_execution_release(&release_evidence);
        self.running
            .provider_work_mut()
            .retain_provider_memory(memory);
        GraphStep::<Lane>::terminal(self.running.terminal(kind), kind)
    }
}
