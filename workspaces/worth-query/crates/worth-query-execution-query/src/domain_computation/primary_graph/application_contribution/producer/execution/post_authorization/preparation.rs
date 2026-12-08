//! Prepare a producer once and retain owner completion until canonical apply.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::CommitPlan;
use crate::domain_computation::primary_graph::product_operation::WorthQuerySelectedProductOperation;
use crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcome;
use worth_execution::WorkLedgerEvent;
use worth_query_execution_attempt::facade::ports::AdmittedOperationExecutionPort as _;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::{
    execution_for, execution_request_for,
};

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
#[allow(clippy::too_many_arguments)]
pub fn prepare_authorized<'owner, Schema, Binding>(
    phase: &'owner WorthQueryAdvancementPhase<'owner>,
    runtime: &'owner WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    shared: &'owner crate::domain_computation::primary_graph::shared_request_basis::SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'_, Schema>>,
    external_principal: &WorthQueryAuthenticatedExternalPrincipal<Schema>,
    request_scope: &WorthQueryRequestScope,
    principal: &crate::domain_computation::primary_graph::WorthQueryAuthenticatedPrincipal<
        Schema,
        <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::Principal,
        <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::PrincipalIdentity,
    >,
    original_scope: Option<
        &crate::domain_computation::primary_graph::WorthQueryApplicationEntityIdentity<
            Schema,
            MutationScope<Schema, Binding>,
        >,
    >,
    mut admission: crate::domain_computation::authorization::WorthQueryAdmittedApplicationOperation<
        Schema,
        <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::Operation,
        <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::Input,
        MutationScope<Schema, Binding>,
    >,
    required_output: RequiredOutputDemandContext,
    provider: std::sync::Arc<Binding::Provider>,
    source: SourceValue<Schema, Binding>,
    observed_source: crate::domain_computation::primary_graph::WorthQueryObservedSource<
        SourceQuery<Schema, Binding>,
    >,
    input: <Operation<Schema, Binding> as ApplicationMutationBinding<Schema>>::Input,
    matched_predecessors: Option<super::super::super::demand::MatchedRequiredPredecessors<'_>>,
    successor_of: Option<[u8; 32]>,
    commit_authority: worth_query_execution_lineage::facade::domain_computation::primary_graph::application_contribution::WorthQueryProducerCommitAuthority,
    edition: super::super::super::InstalledProducerEdition,
    producer_contacts: &mut usize,
) -> Result<super::super::prepared_plan::ProducerExecutionPlan<'owner>, ProducerExecutionStop>
where
    Schema: ApplicationSchema + 'static,
    Binding: WorthQueryApplicationProducerBinding<Schema>,
    SourceValue<Schema, Binding>:
        crate::domain_computation::primary_graph::WorthQueryApplicationProjection<
            Schema,
            SourceQuery<Schema, Binding>,
        >,
{
    let selected = shared.selected();
    require_selected_program(selected, &commit_authority)?;

    let application_identity = worth_query_execution_lineage::facade::domain_computation::execution_observation::is_installed().then(|| {
        crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::observation::WorthQueryAdvancementIdentityForTest::Producer {
        producer: Binding::IDENTITY.to_owned(),
        query: *observed_source.query_identity().as_bytes(),
        parameters: *observed_source.parameter_binding_identity().bytes(),
        root: observed_source.source_root(),
        source: observed_source.checkpoint_observation_identity(),
        }
    });
    let source_epoch = observed_source.idempotency_identity();
    let key = provider.idempotency_key(&source, &source_epoch.bytes());
    let input_execution = phase
        .checked_execution_request_for(&runtime.product_runtime)
        .map_err(|stop| {
            denial(
                WorthQueryOutputDemandDenialKind::ExecutionRequest(stop),
                Binding::IDENTITY,
            )
        })?;
    let (owned_identities, recovery_input) =
        super::super::unpublished::prepare_input::<Schema, Binding>(
            &input_execution,
            key,
            input,
            edition,
            commit_authority.clone(),
        )?;
    let identities = owned_identities.borrow();
    if let Some(adoption) =
        super::super::coupled_adoption::CoupledAdoption::select::<Schema, Binding, _, _, _>(
            phase,
            &input_execution,
            runtime,
            selected,
            &admission,
            &observed_source,
            identities.input_identity(),
            edition,
            successor_of,
        )?
    {
        let fresh = runtime
            .prepare_application_source_expectation::<Operation<Schema, Binding>, _>(
                phase,
                &admission,
                observed_source,
                identities.mutation_input(),
            )
            .map_err(|cause| input_cutoff::source_preparation_denial(Binding::IDENTITY, cause))?;
        let bound = fresh
            .consume_stable(&admission)
            .map_err(|cause| failed(Binding::IDENTITY, cause))?;
        return Ok(super::super::prepared_plan::ProducerExecutionPlan::new(
            Vec::new(),
            move |slots| {
                assert!(
                    slots.is_empty(),
                    "completed coupled output has no fresh compute work"
                );
                let _source = bound;
                adoption.publish(phase, runtime, selected, required_output, Binding::IDENTITY)
            },
        ));
    }
    let prepared_key = prepared_key(&observed_source, *identities.input_identity(), edition)?;
    let prepared_context = super::super::input_reuse::prepared_context(
        Binding::INPUT_REUSE,
        *identities.key_identity(),
        || principal.freshness().reuse_witness(),
        || {
            admission
                .operation_scope_binding()
                .decision_reuse_witness(*admission.operation_authority_identity_bytes())
        },
    );

    let contact_root = observed_source.model_root();
    let prepared_source = runtime
        .prepare_application_source_expectation::<Operation<Schema, Binding>, _>(
            phase,
            &admission,
            observed_source,
            identities.mutation_input(),
        )
        .map_err(|error| input_cutoff::source_preparation_denial(Binding::IDENTITY, error))?;

    let (mut required_output, prepared_source, prepared_key, prepared_context) =
        match input_cutoff::advance_input_cutoff::<Schema, Binding, _, _, _>(
            phase,
            runtime,
            selected,
            &admission,
            prepared_source,
            required_output,
            prepared_key,
            prepared_context,
            matched_predecessors,
            edition,
        )? {
            input_cutoff::ProducerInputProgression::StablePrepared(publish) => {
                return Ok(super::super::prepared_plan::ProducerExecutionPlan::new(
                    Vec::new(),
                    move |slots| {
                        assert!(slots.is_empty(), "stable reuse has no compute slots");
                        let published = publish(&admission)?;
                        input_execution
                            .record_work(WorkLedgerEvent::ProducerCutOff, Binding::IDENTITY);

                        if let Some(identity) = application_identity {
                            crate::domain_computation::primary_graph::application_contribution::request_execution::record_event(
                                crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::observation::WorthQueryAdvancementEventForTest {
                                    kind: crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::observation::WorthQueryAdvancementEventKindForTest::Publication,
                                    identity,
                                });
                        }
                        Ok(ProducerExecutionOutcome::Stable(published))
                    },
                ));
            }
            input_cutoff::ProducerInputProgression::FreshPrepared {
                required_output,
                source,
                key,
                context,
            } => (required_output, source, key, context),
        };
    if let Some(key) = prepared_key {
        required_output.retain_prepared_input_reuse_key(key);
    }
    if let Some(context) = prepared_context {
        required_output.retain_prepared_decision_reuse(context);
    }
    let publication_scope = admission.operation_scope_binding().clone();
    let predecessor_reads = super::super::super::observation_reads::ProducerPredecessorReadAccess::<
        Schema,
    >::prepare::<Binding>(&mut required_output, edition);
    if Binding::FRESH_EVALUATION {
        required_output.reconcile_fresh_relations(Binding::OWNERSHIP);
    }
    admission.bind_required_output_demand(required_output);
    let bound_source = prepared_source
        .consume_into(&mut admission)
        .map_err(|error| failed(Binding::IDENTITY, error))?;
    let producer_request = admission.retain_admitted_request();
    let producer_principal = admission.operation_scope_binding().principal();
    let source_query =
        crate::domain_computation::primary_graph::application_query::SourceQueryReaderAccess::ordinary(runtime, shared, external_principal, request_scope);
    let source_query = if Binding::PREDECESSOR_READS.is_some() || Binding::ORIGINAL_READS.is_some()
    {
        source_query.with_current_control(
            crate::domain_computation::primary_graph::product_operation::current_read::CurrentReadControl::new(
                shared.selected().product().read_lease_ref(), &producer_request, &producer_principal))
            .map_err(super::super::denial::request_admission_rejected)?
    } else {
        source_query
    };
    let read_admission = original_scope.map(|scope| {
        crate::domain_computation::authorization::BorrowedReadOperationAdmission::new(
            runtime,
            principal,
            scope,
            request_scope,
            admission.graph_work().identity(),
        )
    });
    let source_query =
        source_query.with_producer_reads::<Binding>(read_admission, predecessor_reads);
    let prepared = runtime.prepare_mutation_handler_plan_on_basis::<Operation<Schema, Binding>>(
        phase,
        &identities,
        principal.principal_identity(),
        Some(&source_query),
        admission,
        None,
        None,
        None,
        move |runtime, branch, request| runtime.producer_blob_staging(Binding::IDENTITY, phase, branch, request),
        || {
            *producer_contacts += 1;
            input_execution.record_work(WorkLedgerEvent::ProducerEvaluated, Binding::IDENTITY);

            super::super::contact_observation::record(
                runtime.authority_identity().as_u64(),
                contact_root,
            );
        },
        crate::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
    );
    if let Some(stop) = source_query.take_control_failure() {
        return Err(super::super::denial::request_admission_rejected(stop));
    }
    let (requests, completion, inputs) = match prepared {
        Ok(prepared) => prepared.into_parts(&runtime.outputs.output_demands)?,
        Err(report) => {
            return Ok(super::super::prepared_plan::ProducerExecutionPlan::new(
                Vec::new(),
                move |slots| {
                    assert!(
                        slots.is_empty(),
                        "a refused preparation has no compute slots"
                    );
                    let result = report
                        .into_outcome()
                        .map_err(|error| execution_failed(Binding::IDENTITY, error))?;
                    completed_handler::<_, _, DeclaredDenial<Schema, Binding>>(
                        Binding::IDENTITY,
                        result,
                        |denial| provider.domain_denial_reason(denial),
                    )
                    .map(|impossible| match impossible {})
                    .map_err(ProducerExecutionStop::ExecutionStopped)
                },
            ))
        }
    };
    Ok(super::super::prepared_plan::ProducerExecutionPlan::new(
        requests,
        move |slots| {

            let _observation = application_identity.map(crate::domain_computation::primary_graph::application_contribution::request_execution::advancement::observation::application::apply_identity);
            let identities = owned_identities.borrow();
            let (program, idempotency) = super::completion::prepare::<Schema, Binding>(
                phase, runtime, &identities, bound_source, edition, successor_of,
                || {
            let completed = completed_handler::<_, _, DeclaredDenial<Schema, Binding>>(
                Binding::IDENTITY,
                completion
                    .finish(runtime, &identities, slots, execution_for(phase, &runtime.product_runtime)
                        .map_err(|cause| denial(WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "producer completion phase"))?)
                    .into_outcome()
                    .map_err(|error| execution_failed(Binding::IDENTITY, error))?,
                |denial| provider.domain_denial_reason(denial),
            )?;
            Ok(completed.into_parts().0)
                },
            )?;
            let outcome = match &commit_authority {
                WorthQueryProducerCommitAuthority::Ordinary => runtime
                    .compare_and_commit(
                        program,
                        CommitPlan::ordinary(idempotency).in_advancement(phase),
                        crate::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
                    ),
                WorthQueryProducerCommitAuthority::ProgramOutput => runtime.compare_and_commit(
                    program,
                    CommitPlan::ordinary(idempotency)
                        .within_request(phase, &execution_request_for(phase, &runtime.product_runtime).map_err(|cause| denial(WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "producer commit phase"))?)
                        .for_output_producer(None)
                        .retain_output_observation(),
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                ),
                WorthQueryProducerCommitAuthority::SelectedProgram { identity, revision } => {
                    runtime.compare_and_commit(
                        program,
                        CommitPlan::ordinary(idempotency)
                            .within_request(phase, &execution_request_for(phase, &runtime.product_runtime).map_err(|cause| denial(WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "producer commit phase"))?)
                            .for_output_producer(Some((identity, revision)))
                            .retain_output_observation(),
                        worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                    )
                }
            };
            if let crate::domain_computation::primary_graph::WorthQueryApplicationCommitOutcome::RecoveredCommitted(receipt) = outcome {
                let execution = execution_request_for(phase, &runtime.product_runtime)
                    .map_err(|cause| denial(WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "original producer publication"))?;
                // Refresh only the same actual branch occurrence for output-owner
                // selection. The handler's original source/dependency binding stays intact.
                let current = runtime.product_runtime.owner_ref().observation_port()
                    .observe_product_branch_occurrence(selected.product().observation().lifecycle_incarnation())
                    .map_err(|_| denial(WorthQueryOutputDemandDenialKind::PublicationStale, "original producer occurrence unavailable")
                        .with_recovered_publication(receipt.clone())
                        .with_recovery_posture(crate::domain_computation::primary_graph::WorthQueryOutputDemandRecoveryPosture::Retryable))?;
                let stable = runtime.primary_provider.graph_ref().output_lineage_ref().lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .resolve_original_publication::<Operation<Schema, Binding>>(
                        &execution, &publication_scope, &current, idempotency, &receipt,
                    ).map_err(|stop| super::super::source_readmission::ready_resource_denial(Binding::IDENTITY, stop))?;
                return stable.map(ProducerExecutionOutcome::Stable).ok_or_else(||
                    denial(WorthQueryOutputDemandDenialKind::ProducerUnavailable, Binding::IDENTITY)
                        .with_recovered_publication(receipt).into());
            }
            if let WorthQueryApplicationCommitOutcome::ProductUnpublished(original) = outcome {
                return Ok(ProducerExecutionOutcome::Unpublished(
                    recovery_input.unpublished(idempotency, original),
                ));
            }
            if let WorthQueryApplicationCommitOutcome::OutputAdopted(adoption) = outcome {
                return Ok(ProducerExecutionOutcome::Stable(adoption.into_publication()));
            }
            commit_receipt(Binding::IDENTITY, outcome)
                .map(ProducerExecutionOutcome::Committed)
                .map_err(ProducerExecutionStop::ExecutionStopped)
        },
    ).with_inputs(inputs))
}

/// The domain-denial value declaration of the binding's provider.
type DeclaredDenial<Schema, Binding> = <<Binding as WorthQueryApplicationProducerBinding<
    Schema,
>>::Provider as WorthQueryApplicationProducerProvider<Schema, Binding>>::DenialValue;
