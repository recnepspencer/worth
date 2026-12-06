//! Partition canonical writes by target and read demands by recorded writer.
use super::*;
use super::super::coupled_authored::CanonicalCoupledParticipant;
use super::super::{CanonicalCommitEnvelopeBody, TransactionCommitError, origin_request};
use worth_execution::MapKernelContext;
use worth_relational_contracts::internal_port::history::data::canonical_record_allocation::RecordAllocationOrigin;
use worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::origin_denial;
use worth_relational_storage::internal_port::runtime::state::subsystems::record_identity::allocation_source::AllocationSource;

/// Created identities follow canonical replay's allocation order. Carried
/// identities are authored even when they also occur in a member roster.
/// A deleted relation can belong to the participant's predecessor roster.
/// Revalidation writes nothing, so only writer custody can classify it.
pub fn authored_positions(
    envelope: &CanonicalCommitEnvelopeBody,
    participants: &[CanonicalCoupledParticipant],
    predecessor_relations: &BTreeSet<RelationId>,
    mut authored_revalidation: impl FnMut(u64, RecordRef) -> Result<bool, TransactionCommitError>,
    context: &mut MapKernelContext<'_, '_>,
) -> Result<Vec<u64>, TransactionCommitError> {
    let mut owned = BTreeSet::new();
    for part in participants {
        for origin in std::iter::once(&part.origin).chain(
            part.retirement
                .iter()
                .flat_map(|retirement| &retirement.publications),
        ) {
            context
                .checkpoint((origin.members.len() + origin.relations.len() + 1) as u64)
                .map_err(origin_request)?;
            owned.extend(
                origin
                    .members
                    .iter()
                    .map(|member| RecordRef::Entity(member.id)),
            );
            owned.extend(
                origin
                    .relations
                    .iter()
                    .map(|edge| RecordRef::Relation(edge.id)),
            );
        }
    }
    let mut allocations = envelope.record_allocations().iter();
    let mut authored = Vec::new();
    for (position, intent) in envelope.merged_plan.merged_intents.iter().enumerate() {
        charge(context, intent)?;
        if let Some(target) = revalidation_target(intent) {
            if authored_revalidation(position as u64, target)? {
                authored.push(position as u64);
            }
            continue;
        }
        let mut body = false;
        let mut member = false;
        let mut classify = |owned_target: bool| {
            body |= !owned_target;
            member |= owned_target;
        };
        if let Some(target) = existing_target(intent) {
            let retired_output = matches!(
                intent,
                MutationIntent::Relation(Relation::Delete(change))
                    if predecessor_relations.contains(&change.relation_id)
            );
            classify(retired_output || owned.contains(&target));
        }
        for _ in AllocationSource::of(intent) {
            let allocation = allocations.next().ok_or_else(|| {
                origin_denial(format!(
                    "settlement command {position} has no allocation among {} entries",
                    envelope.record_allocations().len()
                ))
            })?;
            classify(
                allocation.origin() != RecordAllocationOrigin::Carried
                    && owned.contains(allocation.record()),
            );
        }
        if body && member {
            return Err(origin_denial(
                "canonical settlement command mixes authored and member allocations",
            ));
        }
        if !member {
            authored.push(position as u64);
        }
    }
    // The mutation plan allocates this prefix. Publication subsequently adds
    // ownership metadata allocations, consumed by replay's ownership stage.
    Ok(authored)
}

/// Each revalidation's exact command is identified by its typed target.
pub fn revalidation_target(intent: &MutationIntent) -> Option<RecordRef> {
    match intent {
        MutationIntent::Entity(Entity::Revalidate(change)) => {
            Some(RecordRef::Entity(change.entity_id))
        }
        MutationIntent::Relation(Relation::Revalidate(change)) => {
            Some(RecordRef::Relation(change.relation_id))
        }
        _ => None,
    }
}

fn existing_target(intent: &MutationIntent) -> Option<RecordRef> {
    Some(match intent {
        MutationIntent::Entity(intent) => RecordRef::Entity(match intent {
            Entity::UpdateFields(change) => change.entity_id,
            Entity::ApplyAspectPatch(change) => change.entity_id,
            Entity::Replace(change) => change.entity_id,
            Entity::Delete(change) => change.entity_id,
            Entity::Revalidate(_) => return None,
        }),
        MutationIntent::Relation(intent) => RecordRef::Relation(match intent {
            Relation::UpdateEndpoints(change) => change.relation_id,
            Relation::ApplyAspectPatch(change) => change.relation_id,
            Relation::Delete(change) => change.relation_id,
            Relation::Revalidate(_) => return None,
        }),
        MutationIntent::Materialization(change) => change.record(),
        MutationIntent::Create(_) => return None,
    })
}
