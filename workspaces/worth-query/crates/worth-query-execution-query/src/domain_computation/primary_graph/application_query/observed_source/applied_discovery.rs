//! Authorized discovery over a complete applied query result set.
use super::*;
use crate::domain_computation::primary_graph::{
    application_query::{
        authorized_read::execute_selected_authorized_body_with_native_access,
        one_shot::map_selected_read_stop,
        output_source_observation::{SourceQueryObservationStop, SourceReadPlan},
        read_execution::{applied_source, read_plan::ReadPlan, ReadInterruption},
        ApplicationQueryNativeAccess, WorthQueryApplicationProjection,
    },
    value_decode::ValueDecodeState,
    WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_query_declaration::facade::{
    application_query::ApplicationQueryBinding, application_schema::ApplicationSchema,
};
use worth_relational::facade::runtime::{
    RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
};

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    pub fn project_applied_discovery<B, V>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        plan: SourceReadPlan<'_, S, B>,
        pin: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        native: &mut ApplicationQueryNativeAccess<'_>,
    ) -> Result<(Vec<V>, AppliedQuerySupport), SourceQueryObservationStop>
    where
        B: ApplicationQueryBinding<S>,
        V: WorthQueryApplicationProjection<S, B::Query>,
    {
        use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
        let query = plan.query.name();
        let request = plan.controls.request_scope();
        let (projected, _, _) = execute_selected_authorized_body_with_native_access(
            execution,
            self,
            &plan,
            native,
            |_, layout, admitted| {
                Ok(applied_source::read_applied_discovery::<S, B::Query, V>(
                    execution,
                    &ValueDecodeState::new(self.installed_schema.value_bindings().clone()),
                    pin,
                    layout,
                    &ReadPlan::of(admitted),
                    ReadInterruption::Query(request),
                ))
            },
        )
        .map_err(|cause| SourceQueryObservationStop::Read(map_selected_read_stop(cause, query)))?;
        let (values, selection, rows) =
            projected.map_err(|cause| cause.into_source_query_stop(query))?;
        let graph = self
            .runtime
            .primary_graph()
            .ok_or(SourceQueryObservationStop::ForeignClosure)?;
        let support = AppliedQuerySupport::from_discovery(
            execution,
            request,
            graph.layout_ref(),
            query,
            pin,
            selection,
            rows,
        )
        .map_err(SourceQueryObservationStop::SourceFacts)?;
        Ok((values, support))
    }
}
