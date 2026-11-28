use super::{borrowed, funding::{lookup_work, Funding}, Cause, CollectionRead, QueryPlanDenial};
use worth_foundational::facade::{AspectValue, AuthoritativeRecordAspectState, LocatorAuthority};
use worth_relational_branch::internal_port::visibility::materialization::read_records::projection::query_locus_projection::authoritative_state_query_locus_value;
use worth_relational_contracts::internal_port::{
    identity::data::{EntityId, KindId},
    query::data::collection_plan::{QueryField, QueryRowPredicate},
};
use worth_relational_storage::internal_port::storage::data::RecordLifecycleState;

impl CollectionRead<'_> {
    pub(super) fn matches(
        &mut self,
        entity: EntityId,
        kind: KindId,
        predicate: &QueryRowPredicate<'_>,
        bound: &mut Option<super::expression::BoundConstants>,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<bool, QueryPlanDenial> {
        self.witness.entity(entity, kind, funding)?;
        self.with_live_entity(entity, kind, funding, |read, state, funding| {
            if let Some(expected) = predicate.identity {
                funding.work(1)?;
                if entity.partition_value() != expected.partition_id.0
                    || entity.local_slot_value() != expected.local_slot.0
                    || entity.generation_value() != expected.generation.0
                {
                    return Ok(false);
                }
            }
            for equality in &predicate.equalities {
                let value = read.field(entity, kind, state, &equality.field, funding)?;
                let matches = match (value, equality.expected) {
                    (Some(value), Some(expected)) => {
                        read.compare_values(value, expected, funding)?.is_eq()
                    }
                    (None, None) => true,
                    _ => false,
                };
                if !matches {
                    return Ok(false);
                }
            }
            match &predicate.where_filter {
                Some(filter) => read.evaluate_filter(entity, kind, state, filter, bound, funding),
                None => Ok(true),
            }
        })
    }

    pub(super) fn with_live_entity<T>(
        &mut self,
        entity: EntityId,
        kind: KindId,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
        inspect: impl FnOnce(
            &mut Self,
            Option<&AuthoritativeRecordAspectState>,
            &mut Funding<'_, '_, '_, '_, '_, '_>,
        ) -> Result<T, QueryPlanDenial>,
    ) -> Result<T, QueryPlanDenial> {
        let projection = self.projection.clone();
        funding.work(
            projection
                .exact_entity_state_read_work_bound()
                .ok_or(QueryPlanDenial::Unavailable)?,
        )?;
        projection
            .read_exact_entity_state(funding.request, entity, |metadata, state| {
                if metadata.entity_id != entity
                    || metadata.kind_id != kind
                    || metadata.lifecycle != RecordLifecycleState::Live
                {
                    if let Some(availability) = self.availability {
                        availability.mark_unavailable(entity);
                    }
                    return Err(QueryPlanDenial::Unavailable);
                }
                inspect(self, state, funding)
            })
            .map_err(borrowed)?
            .ok_or(QueryPlanDenial::Unavailable)?
    }

    pub(super) fn field<'a>(
        &mut self,
        entity: EntityId,
        kind: KindId,
        state: Option<&'a AuthoritativeRecordAspectState>,
        field: &QueryField,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<Option<&'a AspectValue>, QueryPlanDenial> {
        let value = self.field_value(kind, state, field, funding)?;
        self.witness
            .field(&self.projection, entity, kind, &field.locator, funding)?;
        Ok(value)
    }

    fn field_value<'a>(
        &mut self,
        kind: KindId,
        state: Option<&'a AuthoritativeRecordAspectState>,
        field: &QueryField,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<Option<&'a AspectValue>, QueryPlanDenial> {
        let locator = &field.locator;
        if locator.aspect().authority() != LocatorAuthority::Authoritative
            || locator.field_path().fields().len() != 1
        {
            return Err(QueryPlanDenial::Unavailable);
        }
        let key_width = locator.aspect().aspect_key().as_str().len()
            + locator.field_path().fields()[0].as_str().len();
        let roster = self.projection.entity_aspect_binding_count(kind);
        funding.work(
            lookup_work(roster)
                .checked_mul(key_width as u64 + 1)
                .ok_or(Cause::WorkCounterOverflow)?,
        )?;
        self.field_reads = self.field_reads.saturating_add(1);
        match authoritative_state_query_locus_value(state, locator) {
            Some(value) if value.value_family() == field.family => Ok(Some(value)),
            None if field.optional => Ok(None),
            _ => Err(QueryPlanDenial::Unavailable),
        }
    }
}

pub(super) fn is_empty(predicate: &QueryRowPredicate<'_>) -> bool {
    predicate.equalities.is_empty()
        && predicate.where_filter.is_none()
        && predicate.identity.is_none()
}
