//! Certified write touches and chain overlay projected from an applied member.
use super::super::custody;
use super::refusals::postponed;
use super::retained_assembly::CoupledPublicationPart;
use super::succession::guards;
use super::succession::indexes::{MemberId, MemberIndexes};
use crate::visibility::materialization::read_records::reader::pinned_read::{
    RelationalAppliedCandidateReadIdentity, RelationalPinnedRead,
};
use contracts::execution::request_stage::checkpoint;
use contracts::identity::data::record_ids::EntityId;
use contracts::publication::data::authored_retirement_refusal::CoupledProvenancePostponement as Reason;
use contracts::transactions::data::outcomes::plan_artifacts::MergedCommitPlan;
use contracts::transactions::data::outcomes::transaction_commit_error::TransactionCommitError;
use contracts::transactions::data::primitives::RecordRef;
use worth_execution::ExecutionRequest;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::coupled_availability::CoupledReadAvailability;
use std::sync::Arc;
use worth_relational_mutation::internal_port::aggregate_identity::proposal::pin_read::RetractedAggregateRead;
use worth_relational_mutation::internal_port::mvcc::validation::proposal_footprint::touches::{
    project_applied_intents, ValidatedMutationTouch,
};
use worth_relational_storage::internal_port::storage::overlay::working_state::WorkingState;

mod overlay_relations;
pub use overlay_relations::{RelationalCoupledOverlayEndpoints, RelationalCoupledOverlayRelation};

/// Native-certified touches projected from one applied coupled member.
#[derive(Clone, Debug)]
pub struct RelationalCoupledAppendTouches {
    touches: Vec<ValidatedMutationTouch>,
    records: Vec<RecordRef>,
}
impl RelationalCoupledAppendTouches {
    pub fn touches(&self) -> &[ValidatedMutationTouch] {
        &self.touches
    }
    pub fn records(&self) -> &[RecordRef] {
        &self.records
    }
}

/// The record writes removed from the live candidate and the corresponding
/// change in live adjacency. Record writes include cascaded retirements:
/// both come from applied Native effects.
#[derive(Debug)]
pub struct RelationalCoupledChainOverlay {
    pub(crate) aggregate: RetractedAggregateRead,
    pub(crate) availability: Arc<CoupledReadAvailability>,
    records: Vec<RecordRef>,
    relations: Vec<RelationalCoupledOverlayRelation>,
}
impl RelationalCoupledChainOverlay {
    pub fn covers(&self, entity: EntityId) -> bool {
        self.records
            .binary_search(&RecordRef::Entity(entity))
            .is_ok()
    }

    pub fn covers_relation(
        &self,
        relation: contracts::identity::data::record_ids::RelationId,
    ) -> bool {
        self.records
            .binary_search(&RecordRef::Relation(relation))
            .is_ok()
    }

    pub fn unavailable_entity(&self) -> Option<EntityId> {
        self.availability.unavailable()
    }

    pub fn records(&self) -> &[RecordRef] {
        &self.records
    }

    pub fn exclusive_entities(&self) -> &[EntityId] {
        self.availability.entities()
    }
    /// The chain's relations with changed live adjacency, sorted by id. Each is
    /// exclusive to the chain: a later member's write to one stops the round
    /// with `IntervenedOutput` before this overlay exists.
    pub fn relations(&self) -> &[RelationalCoupledOverlayRelation] {
        &self.relations
    }
}

/// The member's exact touches, plus `extra`: for a successor round, the
/// superseded round's exact touches and the kind touches of what retracting
/// it changed (#119 H-Q).
pub fn append_touches(
    execution: &ExecutionRequest<'_, '_>,
    state: &WorkingState,
    plan: &MergedCommitPlan,
    records: &[RecordRef],
    extra: &[ValidatedMutationTouch],
) -> Result<RelationalCoupledAppendTouches, TransactionCommitError> {
    let mut touches = project_applied_intents(execution, state, &plan.merged_intents)?;
    if !extra.is_empty() {
        touches.extend(extra.iter().cloned());
        touches.sort_unstable();
        touches.dedup();
    }
    Ok(RelationalCoupledAppendTouches {
        touches,
        records: records.to_vec(),
    })
}

/// Certify the live round's exact write set and return the candidate with
/// its effects removed. A later write to any record in the chain's history
/// refuses before the pin is issued.
pub fn pin_chain_overlay(
    execution: &ExecutionRequest<'_, '_>,
    part: &CoupledPublicationPart,
    indexes: &MemberIndexes,
    member: MemberId,
    current: impl FnOnce() -> Result<
        RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        TransactionCommitError,
    >,
    retracted: impl FnOnce() -> Result<
        (
            RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
            RetractedAggregateRead,
        ),
        TransactionCommitError,
    >,
) -> Result<RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>, TransactionCommitError> {
    let source = part
        .publication
        .producing_meaning()
        .expect("admitted producer route")
        .source_scope;
    execution
        .run_native_with_checkpoint(|context| {
            checkpoint(context, part.chain.touched.len() as u64 + 1)
                .map_err(custody::execution_stop)?;
            let count = part.records.len();
            checkpoint(
                context,
                (count as u64).saturating_mul(u64::from(usize::BITS - count.leading_zeros())),
            )
            .map_err(custody::execution_stop)
        })
        .map_err(custody::execution_stop)?
        .0?;
    if let Some(record) = guards::intervened(
        indexes,
        &part.chain.touched,
        member,
        part.chain.head_ordinal,
    ) {
        return Err(postponed(
            Reason::IntervenedOutput,
            guards::subject(record, source),
        ));
    }
    let mut records = part.records.clone();
    records.sort_unstable();
    records.dedup();
    let exclusive_entities = records
        .iter()
        .filter_map(|record| match record {
            RecordRef::Entity(entity) => Some(*entity),
            RecordRef::Relation(_) => None,
        })
        .collect();
    let (read, aggregate) = retracted()?;
    let relations = overlay_relations::overlay_relations(execution, &records, &read, &current()?)?;
    Ok(read.retain_coupled_chain(RelationalCoupledChainOverlay {
        aggregate,
        availability: Arc::new(CoupledReadAvailability::new(exclusive_entities)),
        records,
        relations,
    }))
}
