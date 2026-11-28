//! Bind typed signed source selections to Relational's installed indexes.
use super::WorthQueryPrimaryGraphLayout;
use std::collections::BTreeMap;
use worth_foundational::facade::AspectFieldLocator;
use worth_relational::facade::{
    identity::KindId,
    indexes::{
        DerivedIndexDefinition, DerivedIndexId, DerivedIndexKind, IncomingRelationAggregateOp,
    },
};

pub(super) type IncomingSumIndexes = BTreeMap<KindId, BTreeMap<AspectFieldLocator, DerivedIndexId>>;

impl WorthQueryPrimaryGraphLayout {
    pub fn register_incoming_sum_indexes<E>(
        &mut self,
        mut register: impl FnMut(DerivedIndexDefinition) -> Result<Option<DerivedIndexId>, E>,
    ) -> Result<(), E> {
        let mut incoming_sums = IncomingSumIndexes::new();
        for (name, relation) in &self.relation_kinds {
            for ((entity, aspect, field), layout) in &self.fields {
                if relation.from != layout.entity_kind || !layout.signed_aggregate {
                    continue;
                }
                let index = register(DerivedIndexDefinition {
                    index_id: DerivedIndexId(0),
                    name: format!("application-incoming-sum.{name}.{entity}.{aspect}.{field}"),
                    kind: DerivedIndexKind::IncomingRelationFieldAggregate {
                        relation_kind: relation.kind,
                        target_kind: relation.to,
                        source_field: layout.locator.clone(),
                        op: IncomingRelationAggregateOp::SumI64,
                    },
                    branch_scoped: true,
                    unique_entity_kind: None,
                })?;
                if let Some(index) = index {
                    incoming_sums
                        .entry(relation.kind)
                        .or_default()
                        .insert(layout.locator.clone(), index);
                }
            }
        }
        self.incoming_sums = incoming_sums;
        Ok(())
    }

    pub fn incoming_sum_index(
        &self,
        relation: KindId,
        field: &AspectFieldLocator,
    ) -> Option<DerivedIndexId> {
        self.incoming_sums.get(&relation)?.get(field).copied()
    }

    pub fn incoming_sum_index_ids(&self) -> impl Iterator<Item = DerivedIndexId> + '_ {
        self.incoming_sums
            .values()
            .flat_map(|fields| fields.values().copied())
    }
}
