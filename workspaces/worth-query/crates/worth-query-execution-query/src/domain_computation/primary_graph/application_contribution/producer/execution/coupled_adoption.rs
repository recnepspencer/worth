//! Readmit an actual coupled completion through ordinary publication progression.
use super::*;
use crate::domain_computation::primary_graph::{
    application_query::WorthQueryObservedSource, output_lineage::RetainedInputCutoffCandidate,
    WorthQueryAdmittedApplicationOperation, WorthQueryApplicationCommitReceipt,
    WorthQueryApplicationIdempotencyResolution as Resolution, WorthQueryApplicationUncommitted,
    WorthQuerySelectedProductOperation,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::CommittedProductPublicationInternalPort as _;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
pub struct CoupledAdoption {
    candidate: RetainedInputCutoffCandidate,
    receipt: WorthQueryApplicationCommitReceipt,
    posture: CompletionPosture,
}
enum CompletionPosture {
    Current,
    OwnEffectContinuation,
}
impl CoupledAdoption {
    pub fn select<Schema, Binding, Op, Input, Scope>(
        phase: &WorthQueryAdvancementPhase<'_>,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        operation: &WorthQueryAdmittedApplicationOperation<Schema, Op, Input, Scope>,
        source: &WorthQueryObservedSource<SourceQuery<Schema, Binding>>,
        input: &[u8; 32],
        edition: super::super::InstalledProducerEdition,
        successor_of: Option<[u8; 32]>,
    ) -> Result<Option<Self>, ProducerExecutionStop>
    where
        Schema: ApplicationSchema + 'static,
        Binding: WorthQueryApplicationProducerBinding<Schema>,
        Input: Clone + Send + Sync + 'static,
    {
        // Completion comes from this actual performed coupled writer, not
        // source ownership. Independent routes carry the same sealed receipt.
        let handle = &runtime.runtime.primary_provider.graph_ref();
        let candidate = handle
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .prior_input_cutoff_candidate::<Operation<Schema, Binding>>(
                operation.operation_scope_binding(),
                selected.product().observation(),
                *source.parameter_binding_identity().bytes(),
                execution,
            )
            .map_err(|cause| source_readmission::ready_resource_denial(Binding::IDENTITY, cause))?;
        let Some(candidate) = candidate else {
            return Ok(None);
        };
        // Only a born-stale completion requires a genuine own-effect
        // successor. Healthy completions retain master's current readmission,
        // including a required-wave verification's successor request.
        if successor_of.is_some() && candidate.requires_own_effect_continuation() {
            return Ok(None);
        }
        let Some(receipt) = candidate
            .completed_coupled_receipt(execution, source)
            .map_err(|cause| {
                source_readmission::ready_resource_denial(
                    Binding::IDENTITY,
                    worth_relational::facade::mvcc::CompanionPreflightStop::Execution(cause),
                )
            })?
        else {
            return Ok(None);
        };
        let binding = receipt.idempotency_binding();
        if binding.intent_identity() != input
            || binding.producing_implementation()
                != Some(
                    worth_relational::facade::mvcc::RequiredOutputProducingImplementation::new(
                        edition.build_identity(),
                        edition.digest(),
                    ),
                )
        {
            return Ok(None);
        }
        if candidate.requires_own_effect_continuation()
            && receipt
                .committed_product_publication()
                .is_selected_at(selected.product().observation())
        {
            // D1704: this is the actual performing completion, not idempotency
            // replay. Its existing source/settlement custody drives delivery;
            // absence of a witness must never turn into Current or Stable.
            return Ok(Some(Self {
                candidate,
                receipt,
                posture: CompletionPosture::OwnEffectContinuation,
            }));
        }
        // Only the Current route may read the witness. Missing witness custody
        // cannot answer currentness; the ordinary owner must run the producer.
        if candidate.retains_facts_without_witness() {
            return Ok(None);
        }
        match selected.require_current_output_receipts(phase, [&receipt]) {
            Ok(()) => {}
            Err(denial) if denial.kind() == WorthQueryOutputDemandDenialKind::Superseded => {
                return Ok(None)
            }
            Err(denial) => return Err(denial.into()),
        }
        let resolution = runtime
            .resolve_admitted_application_idempotency_with_request(execution, operation, binding)
            .map_err(|stop| {
                denial(
                    WorthQueryOutputDemandDenialKind::PublicationReceipt(stop.kind()),
                    Binding::IDENTITY,
                )
            })?
            .into_resolution();
        let original = match resolution {
            Resolution::RecoveredCommitted(original) => original,
            Resolution::ReleasedOriginal(_) => return Err(denial(
                WorthQueryOutputDemandDenialKind::PublicationReceipt(
                    worth_query_execution_runtime::facade::WorthQueryApplicationIdempotencyResolutionDenialKind::OriginalEffectReleased,
                ), Binding::IDENTITY,
            ).into()),
            Resolution::ProductUnpublished(unpublished) => return Err(denial(
                WorthQueryOutputDemandDenialKind::ProducerUnavailable, Binding::IDENTITY,
            ).with_uncommitted(WorthQueryApplicationUncommitted::ProductUnpublished(unpublished)).into()),
            Resolution::ProductPreparationPending(pending) => return Err(denial(
                WorthQueryOutputDemandDenialKind::ProducerUnavailable, Binding::IDENTITY,
            ).with_uncommitted(WorthQueryApplicationUncommitted::ProductPreparationPending(pending)).into()),
            Resolution::Unseen | Resolution::IntentDrift => return Err(denial(
                WorthQueryOutputDemandDenialKind::ForeignSource, Binding::IDENTITY,
            ).into()),
        };
        let stable = handle
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .resolve_original_publication::<Operation<Schema, Binding>>(
                execution,
                operation.operation_scope_binding(),
                selected.product().observation(),
                binding,
                &original,
            )
            .map_err(|cause| source_readmission::ready_resource_denial(Binding::IDENTITY, cause))?
            .ok_or_else(|| {
                denial(
                    WorthQueryOutputDemandDenialKind::ProducerUnavailable,
                    Binding::IDENTITY,
                )
                .with_recovered_publication(original.clone())
            })?;
        if !std::sync::Arc::ptr_eq(stable.exact_settlement(), candidate.settlement_identity()) {
            return Err(denial(
                WorthQueryOutputDemandDenialKind::PublicationStale,
                Binding::IDENTITY,
            )
            .with_recovered_publication(original)
            .into());
        }
        Ok(Some(Self {
            candidate,
            receipt,
            posture: CompletionPosture::Current,
        }))
    }
    pub fn publish<Schema: ApplicationSchema>(
        self,
        phase: &WorthQueryAdvancementPhase<'_>,
        runtime: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
        required: RequiredOutputDemandContext,
        producer: &'static str,
    ) -> Result<ProducerExecutionOutcome, ProducerExecutionStop> {
        let lane = runtime
            .runtime
            .primary_provider
            .application_branch_commit_lane(selected.product().observation());
        let _coordination = lane.enter();
        let current = runtime
            .on_branch(selected.product().product_branch())
            .select(phase)
            .map_err(|cause| failed(producer, cause))?;
        if current.product().observation() != selected.product().observation() {
            return Err(
                denial(WorthQueryOutputDemandDenialKind::PublicationStale, producer).into(),
            );
        }
        match &self.posture {
            CompletionPosture::Current => {
                current.require_current_output_receipts(phase, [&self.receipt])?
            }
            CompletionPosture::OwnEffectContinuation => {
                // No Current authority is issued. The normal committed Ready
                // path must observe this receipt's own-effect supersession.
                if !self
                    .receipt
                    .committed_product_publication()
                    .is_selected_at(current.product().observation())
                {
                    return Err(denial(
                        WorthQueryOutputDemandDenialKind::PublicationStale,
                        producer,
                    )
                    .into());
                }
            }
        }
        let owner = &runtime
            .runtime
            .primary_provider
            .graph_ref()
            .source_owner_ref()
            .invalidation_owner;
        let mut claims = required
            .prepare_prerequisites(self.candidate.performed_consumed_outputs().iter(), owner)?;
        let execution =
            execution_request_for(phase, &runtime.runtime.product_runtime).map_err(|cause| {
                denial(
                    WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()),
                    producer,
                )
            })?;
        claims.record_durable_prerequisites(
            &execution,
            runtime
                .runtime
                .primary_provider
                .graph_ref()
                .output_lineage_ref(),
            current.product().observation(),
            |commit, branch| runtime.readmit_output_observation(&execution, commit, branch),
        )?;
        claims.reserve_identity(self.candidate.settlement_identity())?;
        claims
            .publish(std::sync::Arc::clone(self.candidate.settlement_identity()))
            .retire(None, owner);
        // Either posture delivers the performing writer's own Live receipt
        // through the ordinary Published protocol: a reused committed output
        // keeps its original receipt, readiness and producer explanation.
        Ok(ProducerExecutionOutcome::LiveCompletion(self.receipt))
    }
}
