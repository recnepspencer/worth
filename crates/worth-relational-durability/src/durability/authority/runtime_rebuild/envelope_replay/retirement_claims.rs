//! Retirement claim provenance readmitted from the canonical commit.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;

use super::naming_recovery::naming_unavailable_error;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::{
    CanonicalCommitEnvelope, CanonicalCommitEnvelopeBodyOwnerPort as _,
};
use worth_relational_contracts::internal_port as contracts;
use worth_relational_lineage::internal_port::runtime::state::subsystems::lineage::LineageSubsystem;

use contracts::durability::data::recovery_stop::RelationalRecoveryStop;
use contracts::identity::data::record_ids::RelationId;
use contracts::lineage::data::events::{LineageEventKind, LineageEventRecord, LineageSubject};
use contracts::lineage::data::naming::PersistentNameHolder;
use contracts::transactions::data::intents::mutation_intent::{
    EntityMutationIntent, MutationIntent, RelationMutationIntent,
};
use contracts::transactions::data::primitives::RecordRef;

pub(super) enum ReplayRetirementClaims<'a> {
    Recorded(&'a [u64]),
    HistoricalPrefix(usize),
}

impl<'a> ReplayRetirementClaims<'a> {
    pub(super) fn readmit(
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        lineage: &LineageSubsystem,
        envelope: &'a CanonicalCommitEnvelope,
    ) -> Result<Self, RelationalRecoveryStop> {
        if let Some(claims) = envelope.published_lineage().retirement_claim_event_ids() {
            return Ok(Self::Recorded(claims));
        }
        let events = envelope.lineage_events();
        if !events.iter().any(is_retirement) {
            return Ok(Self::HistoricalPrefix(0));
        }
        let first_default = historical_default_transition_start(execution, lineage, envelope)?;
        Ok(Self::HistoricalPrefix(first_default))
    }

    pub(super) fn contains(&self, index: usize, event: &LineageEventRecord) -> bool {
        match self {
            Self::Recorded(claims) => claims.binary_search(&event.event_id()).is_ok(),
            Self::HistoricalPrefix(end) => index < *end,
        }
    }
}

/// Older journals recorded the effect order only. The longest suffix that
/// follows default mutation order leaves exactly the claims needed to
/// reproduce that order. A claim indistinguishable from a default retirement
/// has the same canonical effect either way.
fn historical_default_transition_start(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    lineage: &LineageSubsystem,
    envelope: &CanonicalCommitEnvelope,
) -> Result<usize, RelationalRecoveryStop> {
    let mut mutation_order = BTreeMap::new();
    for (index, intent) in envelope.merged_plan.merged_intents.iter().enumerate() {
        let (record, kind) = match intent {
            MutationIntent::Entity(EntityMutationIntent::Delete(spec)) => {
                (RecordRef::Entity(spec.entity_id), LineageEventKind::Retire)
            }
            MutationIntent::Entity(EntityMutationIntent::Replace(spec)) => {
                (RecordRef::Entity(spec.entity_id), LineageEventKind::Replace)
            }
            MutationIntent::Relation(RelationMutationIntent::Delete(spec)) => (
                RecordRef::Relation(spec.relation_id),
                LineageEventKind::Retire,
            ),
            _ => continue,
        };
        mutation_order.entry(record).or_insert((kind, index));
    }

    let mut next = None;
    for (index, event) in envelope.lineage_events().iter().enumerate().rev() {
        let rank = default_transition_order(execution, lineage, envelope, event, &mutation_order)?;
        let Some(rank) = rank else {
            return Ok(index + 1);
        };
        if next.is_some_and(|next| rank >= next) {
            return Ok(index + 1);
        }
        next = Some(rank);
    }
    Ok(0)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DefaultTransitionOrder {
    Mutation(usize),
    /// Implicit cascade retirements follow all explicit mutation intents, in
    /// the commit's canonical changed-record order.
    CascadedRelation(RelationId),
}

fn default_transition_order(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    lineage: &LineageSubsystem,
    envelope: &CanonicalCommitEnvelope,
    event: &LineageEventRecord,
    mutation_order: &BTreeMap<RecordRef, (LineageEventKind, usize)>,
) -> Result<Option<DefaultTransitionOrder>, RelationalRecoveryStop> {
    let [source] = event.sources() else {
        return Ok(None);
    };
    let kind = event.kind();
    match (event.subject(), kind, event.kept_name()) {
        (LineageSubject::Entity, LineageEventKind::Retire | LineageEventKind::Replace, None) => {
            let entity = match lineage.node(*source) {
                Some(node) => node.entity_id(),
                None => {
                    let Some(node) = lineage.demand_node(execution, *source)? else {
                        return Ok(None);
                    };
                    node.node().entity_id()
                }
            };
            Ok(mutation_order
                .get(&RecordRef::Entity(entity))
                .and_then(|(expected_kind, index)| {
                    (*expected_kind == kind).then_some(DefaultTransitionOrder::Mutation(*index))
                }))
        }
        (LineageSubject::Relation, LineageEventKind::Retire, None) => {
            let holder = lineage
                .holder_and_name_for_lineage(&envelope.branch_context, *source)
                .map_err(naming_unavailable_error)?;
            let Some((PersistentNameHolder::Relation(relation), _)) = holder else {
                return Ok(None);
            };
            Ok(Some(
                match mutation_order.get(&RecordRef::Relation(relation)) {
                    Some((_, index)) => DefaultTransitionOrder::Mutation(*index),
                    None => DefaultTransitionOrder::CascadedRelation(relation),
                },
            ))
        }
        _ => Ok(None),
    }
}

fn is_retirement(event: &LineageEventRecord) -> bool {
    event.kind() == LineageEventKind::Retire
}
