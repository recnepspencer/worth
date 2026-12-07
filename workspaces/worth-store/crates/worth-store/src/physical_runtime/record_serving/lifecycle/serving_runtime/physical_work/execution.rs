impl crate::physical_runtime::instance::PhysicalStoreWorkRuntime {
    pub(in crate::physical_runtime) fn execute_physical_work(
        &self,
        command: crate::physical_runtime::PhysicalExecutorCommand,
    ) -> Result<
        crate::physical_runtime::PhysicalWorkExecutionOutcome,
        crate::physical_runtime::PhysicalWorkPreEffectDenial,
    > {
        let (settled, effect_activity, residency_writeback) = self.dispatch_and_settle(command)?;
        drop(effect_activity);
        Ok(crate::physical_runtime::PhysicalWorkExecutionOutcome::new(
            settled,
            residency_writeback,
        ))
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
        self.consume_settlement_revocation(revocation);
        dispatch_guard.disarm();
        self.submission.record_settled_causality(&settled);
        Ok((settled, effect_activity, residency_writeback))
    }
}
