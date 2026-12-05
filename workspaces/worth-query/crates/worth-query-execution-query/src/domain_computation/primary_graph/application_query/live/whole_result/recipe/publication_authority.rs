//! Identity lookup dependencies that can change admission of a public live read.
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_query_execution_lineage::facade::primary_graph::output_lineage::invalidation::fact_key::FactPostingKey;
use worth_relational::facade::{
    identity::{EntityId, KindId},
    indexes::DerivedIndexId,
    storage::AuthoritativeFieldComparisonKey,
};

use crate::domain_computation::{
    authorization::WorthQueryRetainedAuthorizationDecisionFacts,
    primary_graph::WorthQueryApplicationEntityIdentity,
};

pub(in super::super) struct WakeAuthorization<'a> {
    pub(super) principal: &'a WorthQueryRetainedAuthorizationDecisionFacts,
    scope_index: DerivedIndexId,
    scope_kind: KindId,
    scope_entity: EntityId,
    scope_locator: &'a AspectFieldLocator,
    scope_value: &'a AspectValue,
}

impl<'a> WakeAuthorization<'a> {
    pub(in super::super) fn from_read<Schema, Scope>(
        principal: &'a WorthQueryRetainedAuthorizationDecisionFacts,
        scope: &'a WorthQueryApplicationEntityIdentity<Schema, Scope>,
    ) -> Self {
        Self {
            principal,
            scope_index: scope.identity_index_id(),
            scope_kind: scope.entity_kind(),
            scope_entity: scope.entity_id(),
            scope_locator: scope.identity_locator(),
            scope_value: scope.identity_value(),
        }
    }

    pub(super) fn scope_key_bytes(&self) -> Option<u64> {
        u64::try_from(self.scope_locator.owned_retained_bytes())
            .ok()?
            .checked_add(
                AuthoritativeFieldComparisonKey::required_encoded_capacity_bytes(self.scope_value)?,
            )
    }

    pub(super) fn scope_keys(&self) -> [FactPostingKey; 3] {
        [
            FactPostingKey::IndexDefinition(self.scope_index),
            FactPostingKey::EntityLifecycle(self.scope_entity),
            FactPostingKey::IndexMembership {
                index: self.scope_index,
                kind: self.scope_kind,
                aspect: self.scope_locator.aspect().aspect_key().clone(),
                path: self.scope_locator.field_path().clone(),
                key: AuthoritativeFieldComparisonKey::from_aspect_value(self.scope_value),
            },
        ]
    }
}
