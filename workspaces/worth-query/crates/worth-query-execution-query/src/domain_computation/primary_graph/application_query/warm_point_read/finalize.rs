//! Row projection and deferred-evidence wrapping for warm standing point reads.
use std::sync::Arc;
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::{
    application_query::ApplicationQueryBinding,
    application_schema::{ApplicationSchema, ApplicationStructuredValueBinding},
};
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryBinding;

use super::deferred::StandingPointReadDeferred;
use super::relational_read::WarmRelationalReadOutput;
use super::StandingPointReadEntry;
use crate::domain_computation::primary_graph::{
    application_query::{
        admission_preparation::validate_admission_request,
        admitted_result::WorthQueryAdmittedDisclosedApplicationResult,
        disclosure::WorthQueryApplicationQueryGovernance,
        projection::{
            WorthQueryApplicationDisclosedProjectionNode, WorthQueryApplicationProjectionNode,
            WorthQueryApplicationProjectionRow,
        },
        WorthQueryApplicationProjection,
    },
    value_decode::ValueDecodeState,
    WorthQueryApplicationReadObservation, WorthQueryPrimaryGraphApplicationRuntime,
};

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    #[allow(clippy::too_many_arguments)]
    pub(super) fn finalize_warm_point_read_result<Binding>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        binding: &WorthQueryInstalledApplicationQueryBinding<Schema, Binding>,
        external: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
        request_scope: &WorthQueryRequestScope,
        retained: Option<&WorthQueryApplicationReadObservation>,
        entry: Arc<StandingPointReadEntry>,
        output: WarmRelationalReadOutput,
    ) -> Option<
        WorthQueryAdmittedDisclosedApplicationResult<
            Binding::Query,
            <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value,
        >,
    >
    where
        Binding: ApplicationQueryBinding<Schema>,
        <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value:
            WorthQueryApplicationProjection<Schema, Binding::Query>,
    {
        let governance = WorthQueryApplicationQueryGovernance::Public;
        let projected_field_count = output.projected_fields.len();
        let node = WorthQueryApplicationProjectionNode::new(
            output.entity_id,
            None,
            true,
            output.projected_fields,
            Vec::new(),
        );
        let disclosed_node =
            WorthQueryApplicationDisclosedProjectionNode::from_public_node(&node, &governance)?;
        let decode = ValueDecodeState::new(self.installed_schema().value_bindings().clone());
        let projected_row = decode
            .run(execution, |session| {
                if request_scope.interruption().is_some() {
                    return Err(());
                }
                let row = WorthQueryApplicationProjectionRow::new(
                    disclosed_node,
                    &governance,
                    session,
                );
                let value = <Binding::ResultBinding as ApplicationStructuredValueBinding>::Value::project(&row);
                if session.stopped() {
                    return Err(());
                }
                value.map_err(|_| ())
            })
            .ok()?
            .ok()?;
        decode.check(execution).ok()?;
        if validate_admission_request(request_scope, binding.query().name()).is_err()
            || self.authentication_is_expired(external.valid_until())
        {
            return None;
        }
        let original_producer = retained.and_then(|obs| {
            use worth_query_execution_lineage::facade::ports::ReadObservationInternalPort as _;
            obs.producer_arc()
        });
        let deferred = Arc::new(StandingPointReadDeferred::new(
            entry,
            self.runtime.source_meanings().clone(),
            self.runtime.authority_identity().as_u64(),
            output.runtime_instance_id,
            output.entity_id,
            output.snapshot_id,
            output.basis_version,
            output.basis_descriptor,
            output.product_selection,
            output.lookup_generation,
            output.lookup_examined,
            output.encoded_scope,
            output.field_revisions,
            projected_field_count,
            external.valid_until(),
            request_scope.clone(),
            original_producer,
        ));
        Some(WorthQueryAdmittedDisclosedApplicationResult::from_standing_point_read(
            vec![projected_row],
            deferred,
        ))
    }
}
