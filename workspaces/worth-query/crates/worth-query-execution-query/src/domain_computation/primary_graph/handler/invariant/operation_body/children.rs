//! Allocate bounded custody before candidate-created handles exist; no authority is fabricated.
use worth_query_declaration::facade::application_schema::ApplicationOperationBodyProgram;
use {
    super::{ApplicationMutationBinding, ApplicationSchema, DecisionReader},
    worth_query_execution_lineage::facade::handler_outcome::HandlerExecutionDenial,
};
use {
    crate::domain_computation::primary_graph::{
        operation_body::PreparedBodyChildren, WorthQueryApplicationEffectEntity,
        WorthQueryManagedComputationResourceDenial,
    },
    worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
};
impl<S: ApplicationSchema, B: ApplicationMutationBinding<S>> DecisionReader<'_, '_, '_, S, B> {
    pub(crate) fn body_child_custody(
        &self,
        body: &ApplicationOperationBodyProgram,
    ) -> Result<Option<PreparedBodyChildren<S>>, HandlerExecutionDenial> {
        let count = body
            .creation()
            .into_iter()
            .flat_map(|c| c.creation_roots())
            .map(|c| c.children().len())
            .sum::<usize>();
        if count == 0 {
            return Ok(None);
        }
        let bytes = count
            .checked_mul(size_of::<WorthQueryApplicationEffectEntity<S, ()>>())
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| {
                HandlerExecutionDenial::new(WorthQueryAdvancementDenial::Resource(
                    WorthQueryManagedComputationResourceDenial::CapacityOverflow,
                ))
            })?;
        let memory = self.execution.reserve(bytes).map_err(|cause| {
            HandlerExecutionDenial::new(WorthQueryAdvancementDenial::Resource(cause))
        })?;
        Ok(Some(PreparedBodyChildren {
            targets: Vec::with_capacity(count),
            _memory: memory,
        }))
    }
}
