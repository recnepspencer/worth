//! Consume completed capture custody without rebinding its original admission.
use super::*;
use worth_query_execution_attempt::facade::domain_computation::primary_graph::application_attempt::read_set::CompletedReadScopes;
use crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload;
use crate::domain_computation::authorization::WorthQueryAdmittedOperation;
use crate::domain_computation::authorization::WorthQueryInstalledAuthorizationRegistry;
use crate::domain_computation::primary_graph::SourceReadAuthorizationRuntimeExt;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::CompleteReadSetProjectedInternalPort as _;
use worth_query_execution_attempt::facade::ports::{
    CompleteReadSetInternalPort as _, EffectProgramInternalPort as _,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

pub trait ReadSetCapturedInputTransferExt: Sized {
    fn append_captured_inputs(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        captured: Self,
        registry: &Arc<WorthQueryInstalledAuthorizationRegistry>,
        policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial>;
}

impl<S, O, I, E> ReadSetCapturedInputTransferExt
    for WorthQueryCompleteApplicationReadSet<S, O, I, E, WorthQueryProjectedApplicationMutation>
{
    /// The producer owner separately checks its exact typed input, edition and
    /// component before any numerical contact. This owner checks read authority
    /// and native support, then retains the old completed body as Source facts.
    fn append_captured_inputs(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        captured: Self,
        registry: &Arc<WorthQueryInstalledAuthorizationRegistry>,
        policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let mismatch = || mismatch(self.admission().operation());
        validate_capture_transfer(
            self.admission().reentry_parts().0,
            captured.admission().reentry_parts().0,
            self.lease().product().observation() == captured.lease().product().observation(),
            captured.installed_read_scopes(),
            captured.computation_facts().is_none()
                && captured.computation_fact_ordinals().is_empty()
                && captured.original_read().is_none(),
        )?;
        let pin = self.lease().applied_projection().ok_or_else(mismatch)?;
        if !captured.captured_inputs_remain_equal(execution, pin)? {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::SourceChanged,
                self.admission().operation(),
            ));
        }
        let captured_parts = captured.into_parts();
        let permission = super::super::SourceReadAuthorization::consume_operation(
            execution,
            *captured_parts.admission,
            registry,
        )
        .map_err(|stop| {
            WorthQueryApplicationAttemptDenial::output_observation(
                worth_query_execution_contracts::facade::ConsumedOutputVerificationStop::from(stop),
            )
        })?;
        let (joined, routes, boundary, count) = join_capture_facts(
            self.admission().reentry_parts().0,
            self.facts(),
            captured_parts.facts,
            WorthQueryApplicationObservedFact::SourceReadAuthorization {
                observation: permission,
            },
            policy,
        )?;
        self.admission()
            .validate_current_authority()
            .map_err(WorthQueryApplicationAttemptDenial::request_authority_lost)?;
        if !self.admission_mut().insert_input_facts(boundary, count) {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ProjectionAdmissionMismatch,
                self.admission().operation(),
            ));
        }
        self.replace_facts_and_routes(joined, routes);
        self.consumed_outputs_mut()
            .extend(captured_parts.consumed_outputs);
        Ok(())
    }
}

fn mismatch(operation: &str) -> WorthQueryApplicationAttemptDenial {
    denial(
        WorthQueryApplicationAttemptDenialKind::ProjectionAdmissionMismatch,
        operation,
    )
}

fn validate_capture_transfer(
    destination: &WorthQueryAdmittedOperation,
    source: &WorthQueryAdmittedOperation,
    same_product: bool,
    scopes: &CompletedReadScopes,
    plain_capture: bool,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    destination
        .validate_current_authority()
        .map_err(WorthQueryApplicationAttemptDenial::request_authority_lost)?;
    source
        .validate_current_authority()
        .map_err(WorthQueryApplicationAttemptDenial::request_authority_lost)?;
    let contract = destination.retain_graph_contract();
    if destination.runtime_authority() != source.runtime_authority()
        || destination.binding_identity() != source.binding_identity()
        || destination.operation_authority_identity_bytes()
            != source.operation_authority_identity_bytes()
        || destination.operation_definition_identity() != source.operation_definition_identity()
        || destination.scope_entity_id() != source.scope_entity_id()
        || destination.graph_work_principal_entity_id() != source.graph_work_principal_entity_id()
        || !same_product
        || !scopes.same_contract(&contract)
        || !plain_capture
    {
        return Err(mismatch(destination.operation()));
    }
    Ok(())
}

fn join_capture_facts(
    admission: &WorthQueryAdmittedOperation,
    facts: &FactPayload,
    captured_facts: FactPayload,
    permission: WorthQueryApplicationObservedFact,
    policy: worth_execution::ExecutionAllocationPolicy<'_, '_>,
) -> Result<
    (FactPayload, super::super::CompletedFactRoutes, usize, usize),
    WorthQueryApplicationAttemptDenial,
> {
    // Existing chunks keep their original native observations. Neither keys,
    // admission IDs nor projection qualifications are rewritten for the write.
    let request = admission.publication_request();
    let mismatch = || mismatch(admission.operation());
    let permission = super::admit_completed_facts(
        1,
        [permission],
        policy,
        request,
        admission.operation(),
        || {
            admission
                .validate_current_authority()
                .map_err(WorthQueryApplicationAttemptDenial::request_authority_lost)
        },
    )?;
    let captured_facts = captured_facts
        .append_completed(
            permission,
            super::super::retained_decision_facts::StorageControl::new(policy, Some(request)),
        )
        .map_err(|cause| cause.into_attempt_denial(admission.operation()))?;
    // A normal input cutoff replaces ONLY the producer-source suffix.
    // Capture data remains part of the handler input prefix across reuse.
    let boundary = admission.completed_input_prefix().ok_or_else(mismatch)?;
    let prefix = facts.checked_slice(0..boundary).ok_or_else(mismatch)?;
    let suffix = facts
        .checked_slice(boundary..facts.len())
        .ok_or_else(mismatch)?;
    let count = captured_facts.len();
    boundary.checked_add(count).ok_or_else(mismatch)?;
    let control = super::super::retained_decision_facts::StorageControl::new(policy, Some(request));
    let joined = prefix
        .append_completed(captured_facts, control)
        .and_then(|facts| facts.append_completed(suffix, control))
        .map_err(|cause| cause.into_attempt_denial(admission.operation()))?;
    let routes = super::super::CompletedFactRoutes::from_facts(joined.clone(), control)
        .map_err(|cause| cause.into_attempt_denial(admission.operation()))?;
    Ok((joined, routes, boundary, count))
}
