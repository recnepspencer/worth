//! Admission and progression of one production clock observation.
use super::*;

impl<Schema, Node, Clock> WorthQueryConditionalClockObservationPort<'_, Schema, Node, Clock>
where
    Schema: ApplicationSchema,
{
    pub fn observe(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> WorthQueryConditionalClockObservationOutcome<Clock> {
        self.observe_clock(execution, false)
    }

    /// Observe one clock step and forward its granular invalidations after
    /// releasing the operation and Signal owner guards. A refresh-required
    /// batch is delivered even when it contains no exact invalidations.
    pub fn observe_deltas(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        deliver: impl FnOnce(
            crate::domain_computation::primary_graph::WorthQueryGranularInvalidationDeliveryBatch,
        ),
    ) -> WorthQueryConditionalClockObservationOutcome<Clock> {
        let mut outcome = self.observe(execution);
        if let WorthQueryConditionalClockObservationOutcome::Accepted(receipt)
        | WorthQueryConditionalClockObservationOutcome::Duplicate(receipt) = &mut outcome
        {
            let batch = receipt.take_granular_invalidation_batch();
            if !batch.is_empty() {
                deliver(batch);
            }
        }
        outcome
    }

    /// Retains exact computed writeback sources on the returned receipt.
    pub fn observe_for_writeback(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> WorthQueryConditionalClockObservationOutcome<Clock> {
        self.observe_clock(execution, true)
    }

    fn observe_clock(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        retain_writebacks: bool,
    ) -> WorthQueryConditionalClockObservationOutcome<Clock> {
        if let Err(cause) = execution.consult() {
            return WorthQueryConditionalClockObservationOutcome::Failed(
                WorthQueryConditionalClockObservationFailure {
                    kind: WorthQueryConditionalClockObservationFailureKind::ExecutionRequest(
                        crate::domain_computation::primary_graph::application_contribution::advancement_denial(cause),
                    ),
                    detail: String::new(),
                },
            );
        }
        self.runtime
            .with_execution_request_advancement(*execution, |active_phase| {
                let granular_invalidation_installation = self.runtime.granular_invalidation_installation();
                let granular_source_read_basis = self.truth.granular_source_read_basis();
                let bridge_root = (&self.runtime.inner.bridge).conditional_operations();
                let bridge = bridge_root.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut outcome = match bridge.with_view(self.truth.signal_basis(), |view| {
                    self.operation.observe_clock(execution, &active_phase, &view, self.runtime, &self.truth)
                }) {
                    Ok(outcome) => outcome,
                    Err(cause) => return WorthQueryConditionalClockObservationOutcome::Failed(WorthQueryConditionalClockObservationFailure {
                        kind: WorthQueryConditionalClockObservationFailureKind::ReconstructionDenied(super::super::installation::WorthQueryConditionalRuntimeInstallationDenialKind::BridgeConditional(Box::new(cause.kind()))), detail: cause.detail().to_owned(),
                    }),
                };
                self.settle_writeback_sources(&mut outcome, retain_writebacks);
                outcome.typed(granular_invalidation_installation, Some(granular_source_read_basis))
            })
            .unwrap_or_else(|cause| WorthQueryConditionalClockObservationOutcome::Failed(WorthQueryConditionalClockObservationFailure {
                kind: WorthQueryConditionalClockObservationFailureKind::ExecutionRequest(cause), detail: String::new(),
            }))
    }
}

impl<Schema, Node, Clock> WorthQueryConditionalClockObservationPort<'_, Schema, Node, Clock>
where
    Schema: ApplicationSchema,
    Clock: worth_query_installation::facade::WorthQueryNamedClock,
{
    /// Read the scheduled deadline under this port's exact product selection.
    /// The deadline is immediate when Signal retains a ready wake.
    pub fn next_wake(&self) -> Option<worth_execution::MonotonicDeadline> {
        use worth_query_installation::facade::WorthQueryTemporalWake;
        let wake = self.inspect_clock_wake(|view, binding| view.inspect_next_wake(binding))?;
        let clock = worth_execution::MonotonicClock::from_sampler(
            self.runtime.runtime_clock().sampler().clone(),
        );
        match Clock::WAKE {
            WorthQueryTemporalWake::WallClock => wake.on_wall_clock(&clock),
            _ => wake.on_installed_clock(&clock),
        }
    }

    /// Read the scheduled coordinate on an externally driven clock's timeline.
    /// Sampling this coordinate does not advance the clock.
    pub fn next_wake_tick(&self) -> Option<WorthQueryClockCoordinate<Clock>> {
        self.inspect_clock_wake(|view, binding| view.next_wake_tick(binding))
            .map(|tick| WorthQueryClockCoordinate::from_nanoseconds(tick.get()))
    }

    fn inspect_clock_wake<T>(
        &self,
        inspect: impl FnOnce(
            &worth_runtime_bridge::facade::BridgeConditionalExecutionView<'_>,
            &worth_runtime_bridge::facade::BridgeManagedClockBinding,
        ) -> Option<T>,
    ) -> Option<T> {
        use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
        let basis = crate::basis::WorthQueryProductBranchReadIdentity::from_observation(
            self.truth.product().observation(),
        );
        let root = (&self.runtime.inner.bridge).conditional_operations();
        let bridge = root.read().ok()?;
        let operation = self.operation.lock_operation();
        let binding = operation.selected_clock(&basis)?;
        bridge
            .with_view(self.truth.signal_basis(), |view| inspect(&view, binding))
            .ok()?
    }
}
