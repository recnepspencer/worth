use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::ApplicationOutputLineageInternalPort as _;
use worth_query_execution_lineage::facade::ports::ObservedSourceInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductRuntimeInternalPort as _;
use worth_query_execution_runtime::facade::ports::RelationalSourceOwnerInternalPort as _;
mod verification_denial;
use super::super::super::RetainedOutputBinding;
use worth_query_installation::facade::ApplicationSchema;

mod fact_denial;
mod navigated;
mod source_basis;

use super::denial;
use super::WorthQueryObservedSource;
use super::WorthQueryOutputDemandDenial;
use super::WorthQueryOutputDemandDenialKind;
use super::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema + 'static,
{
    pub fn readmit_checkpoint_output<Query>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        producer: &str,
        output: &RetainedOutputBinding,
        expected_idempotency_key: [u8; 32],
        observed_source: &WorthQueryObservedSource<Query>,
        source_epoch: crate::domain_computation::primary_graph::application_query::WorthQueryObservedSourceEpoch,
        source_scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
        owner_retained_program_basis: bool,
    ) -> Result<Option<ReadmittedOutput>, WorthQueryOutputDemandDenial> {
        let checkpoint_source = source_epoch.checkpoint_identity();
        let matches_output = |readmitted: &crate::domain_computation::primary_graph::application_output_demand::WorthQueryReadmittedAcceptedOutput| {
            self.installed_producers
                .implementation_matches(producer, readmitted.checkpoint.implementation)
                && readmitted.checkpoint.producer.as_str() == producer
                && readmitted.checkpoint.source == checkpoint_source.bytes()
                && readmitted.checkpoint.idempotency_key == expected_idempotency_key
                && readmitted.correspondence.binding_type() == Some(output.binding)
                && readmitted.observation.as_ref().is_none_or(|observation| {
                    Some(observation.lifecycle_incarnation()) == observed_source.selected_product_occurrence()
                })
        };
        let recovered = self
            .outputs
            .recovered_outputs
            .matching_source_epoch(
                source_scope,
                observed_source.partition_identity(),
                checkpoint_source.bytes(),
            )
            .find(|readmitted| matches_output(readmitted));
        let raw_owned_checkpoint = recovered.is_some_and(|row| row.observation.is_none());
        let captured = if (recovered.is_none() || raw_owned_checkpoint)
            && self.installed_producers.is_source_scope_owned(producer)
            && let Some(settlement) = &output.settlement
        {
            navigated::capture(
                &self.product_runtime.owner_ref().observation_port(),
                self.primary_provider.graph_ref().output_lineage_ref(),
                observed_source,
                settlement,
                raw_owned_checkpoint,
            )?
            .filter(matches_output)
        } else {
            None
        };
        let Some(readmitted) = captured.as_ref().or(recovered) else {
            return Ok(None);
        };
        let observation = readmitted
            .observation
            .as_ref()
            .or_else(|| {
                self.product_runtime
                    .recovered_root_authority_ref()
                    .as_ref()
                    .map(|authority| authority.product_branch())
            })
            .ok_or_else(|| {
                denial(
                    WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
                    "checkpoint output has no World recovery adoption authority",
                )
            })?;
        if observed_source.selected_product_occurrence()
            != Some(observation.lifecycle_incarnation())
        {
            return Ok(None);
        }
        let Some(fact_bytes) = readmitted.checkpoint.producer_facts.as_deref() else {
            return Ok(None);
        };
        let (observed_source_facts, computation_source) =
            crate::domain_computation::primary_graph::application_checkpoint::decode_checkpoint_computation(
                fact_bytes,
                readmitted.checkpoint.producer_fact_wire_version,
                None,
                execution.allocation_policy(),
            )
            .map_err(fact_denial::decode_denial)?.into_parts();
        // The checkpoint's expected output revisions are original facts, not
        // revisions projected from the recovered root. Select the disclosed
        // source's current Product and verify both the original revisions and
        // decoded producer observations before admitting a restored row.

        let selection = observed_source.selection();
        let source_read = match &selection {
            crate::domain_computation::primary_graph::WorthQueryApplicationBasisSelectionIdentity::Product(source_read) => source_read,
            crate::domain_computation::primary_graph::WorthQueryApplicationBasisSelectionIdentity::Relational => return Ok(None),
        };
        let selected = self
            .on_branch(source_read.product_branch())
            .select_with_request(execution)
            .map_err(|cause| match cause {
                cause @ crate::basis::WorthQueryProductBranchAdmissionDenial::Stopped(_) => {
                    WorthQueryOutputDemandDenial::product_selection(cause, "")
                }
                crate::basis::WorthQueryProductBranchAdmissionDenial::Refused(_)
                | crate::basis::WorthQueryProductBranchAdmissionDenial::BridgeBasis(_)
                | crate::basis::WorthQueryProductBranchAdmissionDenial::Activation(_) => {
                    denial(WorthQueryOutputDemandDenialKind::Superseded, "")
                }
            })?;

        let selected_observation = selected.product().observation();
        // Another output may have advanced this branch's head since discovery.
        // The checkpoint dependency comparison below decides currentness at
        // that head; retained program custody admits the earlier supplied basis.
        if !source_basis::admit(
            source_read,
            selected_observation,
            owner_retained_program_basis,
        )? {
            return Ok(None);
        }
        let current_head = self
            .product_runtime
            .owner_ref()
            .observation_port()
            .while_product_branch_current(selected_observation, (), |(), _head| true);
        match current_head {
            Ok(true) => {}
            Ok(false)
            | Err(worth_runtime_world::facade::ProductBranchCurrentnessFailure::ExpectedHeadUnavailable(())) => {
                return Ok(None);
            }

            Err(worth_runtime_world::facade::ProductBranchCurrentnessFailure::AdmissionDenied { .. }) => {
                return Ok(None);
            }
        }
        let graph = self.primary_graph().ok_or_else(|| {
            denial(
                WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
                "",
            )
        })?;

        // World registry/header comparisons debit their owner-declared bounds
        // before traversal. The remaining witness ceiling covers its execution.
        let Some(witness) = crate::domain_computation::primary_graph::output_lineage::SealedNativeOutputWitness::from_checkpoint_facts(&readmitted.correspondence, graph.layout(), &observed_source_facts).map_err(restoration_resource_denial)? else {
            return Ok(None);
        };
        let (current, verified_at) = graph.with_runtime(execution, |relational| {
            let snapshot = selected
                .request_basis()
                .application_basis()
                .snapshot_handle();
            let current = witness
                .get()
                .expect("checkpoint constructor sealed its witness")
                .checkpoint_facts_current_in(
                    execution,
                    relational,
                    snapshot,
                    &observed_source_facts,
                );
            (
                current,
                relational.read_truth().positioned_snapshot(snapshot).ok(),
            )
        });
        if !current.map_err(verification_denial::from_stop)? {
            return Ok(None);
        }
        let mut lineage = self
            .primary_provider
            .graph_ref()
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // A warm capture has no row at its moved head. Publish its verified
        // correspondence at that address before giving the registry its identity.
        let settlement = if captured.is_some() {
            lineage.record_restoration(
                output.binding, self.authority_identity().as_u64(), self.installed_schema.binding_identity(),
                source_scope, observation, std::sync::Arc::clone(&readmitted.correspondence),
                crate::domain_computation::primary_graph::output_lineage::RecordedSourceIdentity::Checkpoint(checkpoint_source),
                readmitted.checkpoint.source_partition, readmitted.checkpoint.producer_dependency,
                readmitted.checkpoint.idempotency_key, computation_source.retain_facts(observed_source_facts.clone()),
                Some(std::sync::Arc::clone(&witness)), Some(readmitted.checkpoint.clone()), None,
            ).map(|record| record.identity)
        } else {
            lineage.restored_settlement_identity(
                output.binding,
                self.authority_identity().as_u64(),
                self.installed_schema.binding_identity(),
                source_scope,
                observation,
                readmitted.checkpoint.source_partition,
            )
        };
        let Some(settlement) = settlement else {
            return Ok(None);
        };
        drop(lineage);
        Ok(Some(ReadmittedOutput {
            computation_source,
            restored: crate::domain_computation::primary_graph::application_output_demand::WorthQueryRestoredAcceptedOutput {
                origin: crate::domain_computation::primary_graph::application_output_demand::RestoredOutputOrigin::Checkpoint(readmitted.checkpoint.clone()),
                correspondence: std::sync::Arc::clone(&readmitted.correspondence),
                observation: observation.clone(),
                source_scope,
                source_identity: source_epoch.checkpoint_identity(),
                observed_source_facts,
                native_output_witness: Some(witness),
            },
            settlement,
            verified_at,
            already_recorded: captured.is_some(),
        }))
    }

    pub fn record_restored_output(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source_scope: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
        readmitted: &ReadmittedOutput,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        let restored = &readmitted.restored;
        let crate::domain_computation::primary_graph::application_output_demand::RestoredOutputOrigin::Checkpoint(checkpoint) = &restored.origin;
        let output_binding = restored.correspondence.binding_type().ok_or_else(|| {
            denial(
                WorthQueryOutputDemandDenialKind::ProducerUnavailable,
                "checkpoint output has no installed output binding",
            )
        })?;
        let recorded = self
            .primary_provider
            .graph_ref()
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .record_restoration(
                output_binding,
                self.authority_identity().as_u64(),
                self.installed_schema.binding_identity(),
                source_scope,
                &restored.observation,
                std::sync::Arc::clone(&restored.correspondence),
                crate::domain_computation::primary_graph::output_lineage::RecordedSourceIdentity::Checkpoint(
                    restored.source_identity,
                ),
                checkpoint.source_partition,
                checkpoint.producer_dependency,
                checkpoint.idempotency_key,
                readmitted.computation_source.retain_facts(restored.observed_source_facts.clone()),
                restored.native_output_witness.as_ref().map(std::sync::Arc::clone),
                Some(checkpoint.clone()),
            None,
        );
        let recorded = recorded.ok_or_else(|| {
            denial(
                WorthQueryOutputDemandDenialKind::Superseded,
                "checkpoint output lineage slot",
            )
        })?;
        let result = self.establish_readmitted_marks(
            execution,
            readmitted,
            &recorded.identity,
            &recorded.facts,
        );
        if result.is_err() {
            let branch = restored
                .observation
                .basis()
                .relational_basis()
                .identity()
                .branch_id();
            self.primary_provider
                .graph_ref()
                .source_owner_ref()
                .invalidation_owner
                .retain_output_selection_visibility(branch, &recorded.identity);
        }
        result
    }

    /// A readmission of a row lineage already holds (a join of the adopted
    /// row, or a historical row) still compared it in full at `verified_at`.
    /// Its lineage row is not recorded again; only its marks are established
    /// there. Without them the next clean demand finds no row at a forked
    /// head, discloses, and readmits the same row again without end
    /// (public #353).
    pub fn mark_recorded_output(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        readmitted: &ReadmittedOutput,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        let facts = self
            .primary_provider
            .graph_ref()
            .output_lineage_ref()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .restored_facts(&readmitted.settlement)
            .ok_or_else(missing_verified_root)?;
        self.establish_readmitted_marks(execution, readmitted, &readmitted.settlement, &facts)
    }

    /// Readmission is this output's one full comparison, made at
    /// `verified_at` (absent when nothing was compared at the current head).
    /// Register at that exact head before returning a ready readmission.
    fn establish_readmitted_marks(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        readmitted: &ReadmittedOutput,
        identity: &std::sync::Arc<
            crate::domain_computation::primary_graph::output_lineage::RecordedSettlementIdentity,
        >,
        recorded_facts: &crate::domain_computation::primary_graph::output_lineage::RetainedSourceFacts,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        use crate::domain_computation::primary_graph::output_lineage::HeadCellRegistrationStop;
        let witness = readmitted
            .restored
            .native_output_witness
            .as_ref()
            .and_then(|witness| witness.get())
            .ok_or_else(missing_verified_root)?;
        let head = readmitted
            .verified_at
            .as_ref()
            .ok_or_else(missing_verified_root)?;
        let facts = recorded_facts
            .for_comparison()
            .ok_or_else(missing_verified_root)?;
        let source_owner = self.primary_provider.graph_ref().source_owner_ref();
        source_owner
            .mint_mark_cell_at_head(execution, head.branch_id())
            .map_err(|stop| match stop {
                HeadCellRegistrationStop::Admission(stop) => restoration_resource_denial(stop),
                HeadCellRegistrationStop::LookupChanged
                | HeadCellRegistrationStop::BranchIdentity(_)
                | HeadCellRegistrationStop::Native(_) => missing_verified_root(),
            })?;
        let posted = source_owner
            .invalidation_owner
            .establish_verified_root(head, identity, &facts, witness)
            .map_err(|stop| verification_denial::from_stop(stop.into()))?;
        posted.then_some(()).ok_or_else(missing_verified_root)
    }
}

fn missing_verified_root() -> WorthQueryOutputDemandDenial {
    denial(
        WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
        "checkpoint readmission publication",
    )
}

/// A restored output whose facts and output were compared in full at
/// `verified_at`, the head of its branch (absent when no marks may be
/// recorded from the comparison).
pub struct ReadmittedOutput {
    pub computation_source: crate::domain_computation::primary_graph::output_lineage::ComputationSourceEvidence,
    pub restored: crate::domain_computation::primary_graph::application_output_demand::WorthQueryRestoredAcceptedOutput,
    pub settlement: std::sync::Arc<
        crate::domain_computation::primary_graph::output_lineage::RecordedSettlementIdentity,
    >,
    pub already_recorded: bool,
    pub verified_at: Option<worth_relational::facade::runtime::PositionedRelationalSnapshot>,
}

fn restoration_resource_denial(
    stop: worth_relational::facade::mvcc::CompanionPreflightStop,
) -> WorthQueryOutputDemandDenial {
    crate::domain_computation::primary_graph::output_reuse::retained_fact_denial(
        crate::domain_computation::primary_graph::output_reuse::preflight_stop(stop),
        "selected demand projection unavailable",
    )
}
