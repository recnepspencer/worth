//! Prospective stable lineage addresses held by the existing occurrence lane.

pub mod fact_spans;
pub mod performed_sequence;
pub use fact_spans::StableFactSpans;
pub mod source_registration;
pub mod storage_denial;
use storage_denial::storage_denial;
pub mod executed_record;
pub mod stable_record;
pub use performed_sequence::performed_fact_sequence;
pub use source_registration::StableEqualityConsequence;

use crate::equality_type_id::EqualityTypeId as TypeId;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;

use worth_runtime_world::facade::ProductBranchObservation;

use super::RetainedInputCutoffCandidate;
use super::VerifiedInputCutoff;
use crate::domain_computation::primary_graph::request_context::operation_scope_binding::WorthQueryOperationScopeBinding;

use crate::domain_computation::primary_graph::output_lineage::prepared_slot::denial;
use crate::domain_computation::primary_graph::output_lineage::ProductCoordinate;
use crate::domain_computation::primary_graph::output_lineage::RecordedOutput;
use crate::domain_computation::primary_graph::output_lineage::RecordedSettlementIdentity;
use crate::domain_computation::primary_graph::output_lineage::SemanticSource;
use crate::domain_computation::primary_graph::output_lineage::SharedOutputLineage;
use crate::domain_computation::primary_graph::provider::WorthQueryApplicationBranchCommitCoordination;
use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenial;
use crate::domain_computation::primary_graph::WorthQueryOutputDemandDenialKind as Kind;

/// This reserves preparation custody and a prospective address, not a published
/// settlement. Borrowing the coordination proof keeps the exact occurrence
/// lane held while the registry prepares its own prerequisite vacancy.
pub struct PreparedStableLineageAddress<'lane, 'selected> {
    pub owner: SharedOutputLineage,
    pub source: SemanticSource,
    pub coordinate: ProductCoordinate,
    pub partition: [u8; 32],
    pub identity: Arc<RecordedSettlementIdentity>,
    pub record_cell: Arc<OnceLock<RecordedOutput>>,
    pub expected_record_count: usize,
    pub candidate: RetainedInputCutoffCandidate,
    pub selected: &'selected worth_relational::facade::runtime::PositionedRelationalSnapshot,
    pub input_cutoff: Option<VerifiedInputCutoff<'selected>>,
    pub _coordination: &'lane WorthQueryApplicationBranchCommitCoordination<'lane>,
}

/// A fully materialized, private alias row awaiting the exact-current cutover.
pub struct PreparedStableLineagePublication<'lane, 'selected> {
    pub address: PreparedStableLineageAddress<'lane, 'selected>,
    pub recorded: RecordedOutput,
    pub facts:
        crate::domain_computation::primary_graph::application_attempt::fact::payload::FactPayload,
    pub(super) selection_publications:
        Option<super::super::invalidation::selection_publication::SelectionPublications>,
}

impl PreparedStableLineagePublication<'_, '_> {
    pub fn identity(&self) -> &Arc<RecordedSettlementIdentity> {
        &self.address.identity
    }

    /// The settlement of the generation this alias displaces as the latest
    /// output of its partition: the verified output it restates, when that
    /// belongs to the alias's own occurrence.
    pub fn displaced_settlement(&self) -> Option<Arc<RecordedSettlementIdentity>> {
        let displaced = self.address.candidate.settlement_identity();
        (displaced.coordinate().occurrence == self.address.coordinate.occurrence)
            .then(|| Arc::clone(displaced))
    }

    pub fn consumed_outputs(
        &self,
    ) -> &[crate::domain_computation::primary_graph::output_lineage::consumed_output::ConsumedOutputEvidence]
{
        &self.recorded.consumed_outputs
    }
}

pub fn prepare_stable_address<'lane, 'selected, Binding: 'static>(
    owner: &SharedOutputLineage,
    verified: VerifiedInputCutoff<'selected>,
    scope: &WorthQueryOperationScopeBinding,
    observation: &ProductBranchObservation,
    coordination: &'lane WorthQueryApplicationBranchCommitCoordination<'lane>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<PreparedStableLineageAddress<'lane, 'selected>, WorthQueryOutputDemandDenial> {
    let mut address = prepare_address(
        owner,
        verified.candidate.clone(),
        verified.selected,
        scope,
        TypeId::of::<Binding>(),
        observation,
        coordination,
        execution,
    )?;
    address.input_cutoff = Some(verified);
    Ok(address)
}

pub fn prepare_address<'lane, 'selected>(
    owner: &SharedOutputLineage,
    candidate: RetainedInputCutoffCandidate,
    selected: &'selected worth_relational::facade::runtime::PositionedRelationalSnapshot,
    scope: &WorthQueryOperationScopeBinding,
    binding: TypeId,
    observation: &ProductBranchObservation,
    coordination: &'lane WorthQueryApplicationBranchCommitCoordination<'lane>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<PreparedStableLineageAddress<'lane, 'selected>, WorthQueryOutputDemandDenial> {
    if !coordination.admits(observation) {
        return Err(denial(Kind::PublicationStale));
    }
    let mut lineage = owner
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let source = SemanticSource {
        runtime_authority: scope.runtime_authority(),
        schema: scope.binding_identity().clone(),
        scope: scope.scope(),
        output_binding: lineage
            .binding_identity(binding)
            .expect("admitted binding is installed"),
    };
    if candidate.settlement_identity().source() != &source {
        return Err(denial(Kind::ForeignSource));
    }
    let partition = candidate
        .recorded()
        .source_partition_identity
        .expect("an owner-selected input candidate has its exact partition");
    let coordinate = ProductCoordinate {
        occurrence: observation.lifecycle_incarnation(),
        generation: observation.reference_generation().get(),
    };
    lineage.drain_cancelled_slots()?;
    // History no retained reader selects is freed before this address extends it.
    let actual = lineage
        .prior_input_cutoff_candidate_in_source(&source, observation, partition, execution)
        .map_err(|stop| {
            crate::domain_computation::primary_graph::output_reuse::retained_fact_denial(
                crate::domain_computation::primary_graph::output_reuse::preflight_stop(stop),
                "stable lineage basis unavailable",
            )
        })?;
    if !actual
        .as_ref()
        .is_some_and(|actual| same_candidate(actual, &candidate))
    {
        return Err(denial(Kind::PublicationStale));
    }

    let occurrences = lineage.by_source.get(&source);

    let history = occurrences.and_then(|rows| rows.get(&coordinate.occurrence));

    let slot = history
        .and_then(|rows| rows.get(&coordinate.generation))
        .map_or(0, Vec::len);
    let identity = RecordedSettlementIdentity::retain(&source, coordinate, slot);
    let record_cell = Arc::new(OnceLock::new());
    drop(lineage);
    Ok(PreparedStableLineageAddress {
        owner: owner.clone(),
        source,
        coordinate,
        partition,
        identity,
        record_cell,
        expected_record_count: slot,
        candidate,
        selected,
        input_cutoff: None,
        _coordination: coordination,
    })
}

fn same_candidate(
    left: &RetainedInputCutoffCandidate,
    right: &RetainedInputCutoffCandidate,
) -> bool {
    Arc::ptr_eq(&left.cell, &right.cell)
}
