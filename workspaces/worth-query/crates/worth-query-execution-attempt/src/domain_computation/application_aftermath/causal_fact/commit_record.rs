//! Encode the pending causality fact for the original worker transaction.
use super::WorthQueryPendingAftermathCausality;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationCommitOutcomeIdentity;
use crate::domain_computation::primary_graph::provider::aftermath_causality::{
    lineage_fields, source_fields,
};
use std::collections::BTreeMap;
use worth_foundational::facade::{AspectValue, InternedString};
use worth_query_execution_layout::facade::schema_layout::WorthQueryAftermathCausalityLayout;
use worth_relational::facade::transactions::{
    AspectFieldPatch, CreateIntent, EntitySpec, MutationIntent,
};

pub(in crate::domain_computation::application_aftermath) fn create_intent(
    layout: &WorthQueryAftermathCausalityLayout,
    pending: &WorthQueryPendingAftermathCausality,
    outcome_identity: WorthQueryApplicationCommitOutcomeIdentity,
    mutation_partition: worth_relational::facade::identity::PartitionId,
) -> MutationIntent {
    let key = pending.key();
    let mut fields = BTreeMap::from([
        (
            layout.key_locator.clone(),
            AspectValue::String(InternedString::from(key.clone())),
        ),
        (
            layout.role_locator.clone(),
            AspectValue::UInt64(pending.role().code()),
        ),
        (
            layout.parent_branch_locator.clone(),
            AspectValue::String(InternedString::from(pending.parent().branch_id.0.clone())),
        ),
        (
            layout.parent_commit_locator.clone(),
            AspectValue::UInt64(pending.parent().commit_id.0),
        ),
        (
            layout.outcome_identity_locator.clone(),
            AspectValue::UInt64(outcome_identity.get()),
        ),
    ]);
    source_fields::append(layout, pending, &mut fields);
    lineage_fields::append(layout, pending, &mut fields);
    MutationIntent::Create(CreateIntent::Entity(EntitySpec {
        partition_id: mutation_partition,
        kind_id: layout.entity_kind,
        client_key: worth_relational::facade::symbols::ClientKey::raw(format!(
            "worth-query-aftermath-causality:{key}"
        )),
        fields: AspectFieldPatch::from(fields),
    }))
}
