impl crate::physical_runtime::instance::PhysicalStoreWorkRuntime {
    pub(in crate::physical_runtime) fn execute_physical_work(
        &self,
        command: crate::physical_runtime::PhysicalExecutorCommand,
    ) -> Result<
        crate::physical_runtime::PhysicalWorkExecutionOutcome,
        crate::physical_runtime::PhysicalWorkPreEffectDenial,
    > {
        let (settled, effect_activity, residency_writeback) = self.dispatch_and_settle(command)?;
        let signal = self.signal.record_settlement(&settled);
        self.record_signal_settlement(settled.intent().identity(), signal);
        drop(effect_activity);
        Ok(crate::physical_runtime::PhysicalWorkExecutionOutcome::new(
            settled,
            signal,
            residency_writeback,
        ))
    }

    /// Executes `command` and posts its Signal settlement without a worker
    /// round trip. The derived outcome is recorded when the next execution
    /// reconciles Signal derivation; the WAL commit path consumes only the
    /// settled physical evidence.
    pub(in crate::physical_runtime) fn execute_physical_work_posting_settlement(
        &self,
        command: crate::physical_runtime::PhysicalExecutorCommand,
    ) -> Result<
        crate::physical_runtime::SettledPhysicalWork,
        crate::physical_runtime::PhysicalWorkPreEffectDenial,
    > {
        let (settled, effect_activity, _residency_writeback) = self.dispatch_and_settle(command)?;
        if let Some(signal) = self.signal.post_settlement(&settled) {
            self.record_signal_settlement(settled.intent().identity(), signal);
        }
        drop(effect_activity);
        Ok(settled)
    }

    pub(in crate::physical_runtime) fn record_signal_settlement(
        &self,
        identity: crate::physical_runtime::PhysicalWorkIdentity,
        signal: crate::physical_runtime::PhysicalSignalSettlementOutcome,
    ) {
        self.submission
            .record_derived_completion_causality(identity, signal);
        if signal
            == crate::physical_runtime::PhysicalSignalSettlementOutcome::DerivedStateUnavailable
        {
            self.submission
                .record_derived_reconciliation_deferred(identity);
        }
    }

    fn dispatch_and_settle(
        &self,
        command: crate::physical_runtime::PhysicalExecutorCommand,
    ) -> Result<
        (
            crate::physical_runtime::SettledPhysicalWork,
            crate::physical_runtime::work::PhysicalEffectActivity,
            Option<crate::physical_runtime::PhysicalResidencyWritebackCompletion>,
        ),
        crate::physical_runtime::PhysicalWorkPreEffectDenial,
    > {
        self.reconcile_signal_derivation();
        if command.is_cancelled() {
            return Err(crate::physical_runtime::PhysicalWorkPreEffectDenial::ConsumerCancelled);
        }
        crate::physical_runtime::PhysicalWorkAdmission::require_current(
            &self.submission,
            command.intent(),
            &self.health,
        )?;
        let dispatch_guard = self.health.physical_dispatch_guard();
        let execution = match self.executor.dispatch(command) {
            Ok(execution) => execution,
            Err(denial) => {
                if denial
                    != crate::physical_runtime::PhysicalWorkPreEffectDenial::
                        RecoveryJournalUnavailable
                {
                    dispatch_guard.disarm();
                }
                return Err(denial);
            }
        };
        let settlement = crate::physical_runtime::PhysicalWorkSettlement::settle(execution);
        let (settled, revocation, effect_activity, residency_writeback) = settlement.into_parts();
        self.consume_settlement_revocation(&settled, revocation);
        dispatch_guard.disarm();
        self.submission.record_settled_causality(&settled);
        Ok((settled, effect_activity, residency_writeback))
    }
}
