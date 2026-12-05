use super::*;
use crate::domain_computation::primary_graph::application_query::authorized_read::execute_selected_authorized_body_with_native_access;
use crate::domain_computation::primary_graph::application_query::one_shot::map_selected_read_stop;
use crate::domain_computation::primary_graph::application_query::output_source_observation::SourceQueryObservationStop;
use crate::domain_computation::primary_graph::application_query::output_source_observation::SourceReadPlan;
use crate::domain_computation::primary_graph::application_query::read_execution::applied_source;
use crate::domain_computation::primary_graph::application_query::read_execution::read_plan::ReadPlan;
use crate::domain_computation::primary_graph::application_query::read_execution::ReadInterruption;
use crate::domain_computation::primary_graph::application_query::ApplicationQueryNativeAccess;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationProjection;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::value_decode::ValueDecodeState;
use worth_query_declaration::facade::application_query::ApplicationQueryBinding;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity;
use worth_relational::facade::runtime::RelationalPinnedRead;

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
        let query = plan.query.name();
        let request = plan.controls.request_scope();
        let (projected, _, _) = execute_selected_authorized_body_with_native_access(
            execution,
            self,
            &plan,
            native,
            |_, layout, admitted| {
                let projected = applied_source::read_applied_discovery::<S, B::Query, V>(
                    execution,
                    &ValueDecodeState::new(self.installed_schema.value_bindings().clone()),
                    pin,
                    layout,
                    &ReadPlan::of(admitted),
                    ReadInterruption::Query(request),
                )
                .map_err(|cause| cause.into_source_query_stop(query));
                Ok(projected.and_then(|(values, selection, rows)| {
                    let support = AppliedQuerySupport::from_discovery(
                        execution, request, layout, query, pin, selection, rows,
                    )
                    .map_err(SourceQueryObservationStop::SourceFacts)?;
                    Ok((values, support))
                }))
            },
        )
        .map_err(|cause| SourceQueryObservationStop::Read(map_selected_read_stop(cause, query)))?;
        projected
    }
}
