//! A court can stop an admitted settlement at its acknowledged World open.
use super::*;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    #[doc(hidden)]
    pub fn prepare_settlement_world_open_for_test(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        binding: &WorthQueryProductPublicationBinding,
        scope: &WorthQueryRequestScope,
    ) -> Result<worth_runtime_world::facade::WorldPendingOpenAttempt, Denial> {
        let control = binding.request_control(scope).ok_or_else(clock_mismatch)?;
        prepare_ordinary_without_signal(binding, &control, execution).map_err(open_refusal)
    }
}
