//! A demand at a retained observation older than the head.
//!
//! Commits after that observation do not apply to it. It settles on the
//! output current at its own snapshot, with no producer contact and no
//! registry row: the lineage row its observation selects is verified at
//! that snapshot, with everything the row consumed, before the demand is
//! admitted, and its first advance answers with that settlement. An
//! observation whose output is not current there stops `Superseded`:
//! nothing is produced into the past.

use crate::domain_computation::primary_graph::OutputDemandSettlementReusedExt;
use std::sync::Arc;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;

use worth_relational::facade::{runtime::ProjectionAspectScope, storage::RecordLifecycleState};

use super::*;
use crate::basis::WorthQueryProductBranchReadIdentity;
use crate::domain_computation::execution_runtime::WorthQueryOutputDemandLimits;
use crate::domain_computation::primary_graph::application_output_demand::DemandAdmissionKind;
use crate::domain_computation::primary_graph::output_lineage::RecordedSourceIdentity;
use crate::domain_computation::primary_graph::output_reuse::require_installed_output_dependencies;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationBasisSelectionIdentity, WorthQueryApplicationOutputDemandSource,
    WorthQueryApplicationReadObservation, WorthQueryOutputDemandRecoveryPosture,
    WorthQueryOutputDemandSettlement, WorthQuerySelectedProductOperation,
};
use worth_query_execution_contracts::facade::ConsumedOutputVerification;
use worth_query_execution_contracts::facade::ConsumedOutputVerificationStop;
use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding;
use worth_query_execution_lineage::facade::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    /// Admit a demand of the output as `observation` reads it. At the head
    /// this is an ordinary demand. At an older retained observation the
    /// demand settles on the output current there, or stops `Superseded`.
    pub fn admit_output_demand_at<Family>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        source_result: WorthQueryApplicationOutputDemandSource<
            FamilySourceQuery<Schema, Family>,
            FamilySourceValue<Schema, Family>,
        >,
        limits: WorthQueryOutputDemandLimits,
        observation: &WorthQueryApplicationReadObservation,
    ) -> Result<WorthQueryAdmittedOutputDemand<Schema, Family>, WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
    {
        let phase_request = match execution_request_for(phase, &self.product_runtime) {
            Ok(request) => request,
            Err(cause) => return Err(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial::new(crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind::ExecutionRequest(cause.into()), "output-demand-phase")),
        };
        let execution = &phase_request;

        let at = self
            .select_application_read_observation_with_request(execution, observation)
            .map_err(|error| match error {
                stopped @ crate::basis::WorthQueryProductBranchAdmissionDenial::Stopped(_) => {
                    WorthQueryOutputDemandDenial::product_selection(
                        stopped,
                        "retained output basis",
                    )
                }
                error @ (crate::basis::WorthQueryProductBranchAdmissionDenial::Refused(_)
                | crate::basis::WorthQueryProductBranchAdmissionDenial::BridgeBasis(_)
                | crate::basis::WorthQueryProductBranchAdmissionDenial::Activation(_)) => denial(
                    WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
                    format!("retained output basis unavailable: {error:?}"),
                ),
            })?;
        let read =
            WorthQueryProductBranchReadIdentity::from_observation(at.product().observation());
        let head = self
            .on_branch(read.product_branch())
            .select_with_request(execution)
            .map_err(|selection| {
                WorthQueryOutputDemandDenial::product_selection(
                    selection,
                    "output lifecycle basis could not be selected",
                )
            })?;
        let at_head =
            WorthQueryProductBranchReadIdentity::from_observation(head.product().observation())
                == read;
        drop(head);
        if at_head {
            drop(at);
            return self.admit_output_demand::<Family>(phase, source_result, limits);
        }
        let (_, observed_source) = source_result.into_single_source().ok_or_else(|| {
            denial(
                WorthQueryOutputDemandDenialKind::ForeignSource,
                "output source query did not return one owner-paired occurrence",
            )
        })?;
        self.admit_settled_at_observation::<Family>(execution, observed_source, limits, &at, &read)
    }

    fn admit_settled_at_observation<Family>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observed_source: WorthQueryObservedSource<FamilySourceQuery<Schema, Family>>,
        limits: WorthQueryOutputDemandLimits,
        at: &WorthQuerySelectedProductOperation<'_, Schema>,
        read: &WorthQueryProductBranchReadIdentity,
    ) -> Result<WorthQueryAdmittedOutputDemand<Schema, Family>, WorthQueryOutputDemandDenial>
    where
        Family: WorthQueryProducerOutputFamily<Schema>,
    {
        let stop = |kind| denial(kind, Family::IDENTITY);
        let retry = |kind| {
            denial(kind, Family::IDENTITY)
                .with_recovery_posture(WorthQueryOutputDemandRecoveryPosture::Retryable)
        };
        if observed_source.runtime_authority() != self.authority_identity().as_u64()
            || observed_source.schema_binding() != self.installed_schema.binding_identity()
            || !matches!(
                &observed_source.selection(),
                WorthQueryApplicationBasisSelectionIdentity::Product(source) if source == read
            )
        {
            return Err(stop(WorthQueryOutputDemandDenialKind::ForeignSource));
        }
        let installed = self
            .installed_schema
            .installed_query_binding::<Family::Source>()
            .map_err(|_| stop(WorthQueryOutputDemandDenialKind::ForeignSource))?;
        require_installed_output_dependencies(
            installed.query().output_dependencies(),
            &observed_source,
        )?;
        let limits = self.output_demand_resource_profile().constrain(limits);
        let owner = &self
            .primary_provider
            .graph_ref()
            .source_owner_ref()
            .invalidation_owner;
        // The selection and its verification share one meter, no larger than
        // the demand's declared source-currentness work.

        let observation = at.product().observation();
        let outputs = (|| {
            let graph = self.primary_provider.graph_ref();
            let mut lineage = graph
                .output_lineage_ref()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let scope =
                WorthQueryOperationScopeEntityBinding::from_entity(observed_source.source_root());
            let authority = self.authority_identity().as_u64();
            let schema = self.installed_schema.binding_identity();
            let partition = observed_source.partition_identity();
            let selection = lineage.select_output_publication(
                execution,
                graph.application_publication_ref().map(Arc::as_ref),
                graph.layout_ref(),
                at.product().relational_basis(),
                Family::IDENTITY,
                scope,
                &partition,
            )?;
            lineage.readmit_selected_owned_output(
                execution,
                authority,
                &schema,
                observation,
                &selection,
            )?;
            lineage.outputs_at_observation(
                authority,
                &schema,
                scope,
                observation,
                &self.installed_producers.family_output_bindings::<Family>(),
                partition,
                execution,
                &selection,
            )
        })()
        .map_err(|stop| {
            crate::domain_computation::primary_graph::output_reuse::retained_fact_denial(
                crate::domain_computation::primary_graph::output_reuse::preflight_stop(stop),
                "native retained output selection unavailable",
            )
        })?;
        let snapshot = at.request_basis().application_basis().snapshot_handle();
        let mut current = None;
        for output in outputs {
            let role = self
                .installed_producers
                .family_output_role::<Family>(output.binding)?;
            let source_matches =
                output
                    .stable
                    .source_identity()
                    .is_some_and(|identity| match identity {
                        RecordedSourceIdentity::Runtime(runtime) => {
                            runtime == observed_source.idempotency_identity()
                        }
                        RecordedSourceIdentity::Checkpoint(checkpoint) => {
                            checkpoint == observed_source.checkpoint_identity()
                        }
                    });
            let (Some(entity), Some(facts), Some(witness), true) = (
                output
                    .stable
                    .output_correspondence()
                    .active_entity_for_role(role),
                output.facts.as_ref(),
                output.native_output_witness.as_ref(),
                source_matches,
            ) else {
                continue;
            };
            let verified = self
                .primary_provider
                .graph_ref()
                .with_runtime(execution, |relational| {
                    let unavailable =
                        || stop(WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable);
                    let truth = relational.read_truth();
                    let live = truth
                        .project_snapshot(snapshot)
                        .ok_or_else(unavailable)?
                        .entity_record_with_projection_scope(
                            execution,
                            entity,
                            ProjectionAspectScope::empty(),
                            |record| Some(record.lifecycle()),
                        )
                        .map_err(|cause| {
                            super::super::super::selection::retained_liveness::denial(cause)
                        })?
                        == Some(RecordLifecycleState::Live);
                    let selected = truth
                        .positioned_snapshot(snapshot)
                        .map_err(|_| unavailable())?;
                    if !live {
                        return Ok(false);
                    }
                    match ConsumedOutputEvidence::verify_at_observation(
                        execution,
                        output.stable.exact_settlement(),
                        facts,
                        &std::sync::Arc::clone(&output.consumed_outputs),
                        output.verification_requirement,
                        witness,
                        owner,
                        relational,
                        snapshot,
                        &selected,
                    ) {
                        Err(ConsumedOutputVerificationStop::ManagedIndex(cause)) => Err(WorthQueryOutputDemandDenial::managed_index(cause, Family::IDENTITY)),
                        Ok(verification) => Ok(verification == ConsumedOutputVerification::Current),
                        // What it consumed was not current at this observation.
                        Err(ConsumedOutputVerificationStop::PendingUpstream) => Ok(false),
                        Err(ConsumedOutputVerificationStop::WorkExhausted) => {
                            Err(retry(WorthQueryOutputDemandDenialKind::WorkBudgetExceeded))
                        }
                        Err(ConsumedOutputVerificationStop::RetryCurrentness(_)) => {
                            Err(retry(WorthQueryOutputDemandDenialKind::PublicationStale))
                        }

                        Err(ConsumedOutputVerificationStop::Interrupted(event)) => Err(denial(
                            WorthQueryOutputDemandDenialKind::of_interruption(event.interruption()),
                            Family::IDENTITY,
                        )),
                        Err(ConsumedOutputVerificationStop::Execution(cause)) => Err(denial(
                            crate::domain_computation::primary_graph::output_reuse::read_denial(
                                cause,
                            )
                            .kind(),
                            Family::IDENTITY,
                        )),
                        Err(ConsumedOutputVerificationStop::CapacityExhausted(cause)) => Err(
                            retry(WorthQueryOutputDemandDenialKind::RetentionBudgetExceeded)
                                .with_capacity_stop(Some(cause)),
                        ),
                        Err(ConsumedOutputVerificationStop::SourceQueryAuthorization(kind)) => Err(crate::domain_computation::primary_graph::output_reuse::verification_denial(ConsumedOutputVerificationStop::SourceQueryAuthorization(kind), Family::IDENTITY)),
                        Err(ConsumedOutputVerificationStop::Unavailable) => Err(unavailable()),
                    }
                })?;
            if verified {
                current = Some(output);
                break;
            }
        }
        let output = current.ok_or_else(|| stop(WorthQueryOutputDemandDenialKind::Superseded))?;
        let (mut selected, entry) = self
            .installed_producers
            .select_exact::<Family>(output.binding)?;

        selected.retained_idempotency_key = Some(output.stable.idempotency_key_identity());
        selected.retained_output_binding = Some(output.binding.into());
        let installed_entry = Arc::clone(entry);
        let settlement = WorthQueryOutputDemandSettlement::from_stable(
            execution,
            self,
            &output.stable,
            at,
            &selected.identity,
            Family::IDENTITY,
            0, // This retained-read admission starts a new handle with no executions.
        )?;

        let observed_source = self
            .outputs
            .output_demands
            .retain_readmission_source(observed_source, limits, None)?
            .without_row();
        Ok(WorthQueryAdmittedOutputDemand {
            runtime_authority: self.authority_identity().as_u64(),
            schema_binding: self.installed_schema.binding_identity(),
            selected,
            installed_entry,
            observed_source,
            limits,

            producer_contacts_in_this_demand: 0,
            original_producing_publication: None,
            settled: false,
            admission_kind: DemandAdmissionKind::Ordinary,
            retained_program_basis: None,
            progression_provenance: Default::default(),
            required_continuations: Default::default(),
            terminal_caller_denial: None,
            unpublished_selected_checkpoint: None,
            interest: None,
            settled_at_observation: Some(settlement),
        })
    }
}
