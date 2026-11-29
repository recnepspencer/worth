//! Canonicalize retained projection coordinates under the original work budget.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::fact::relation_field::RelationFieldRevision;
use worth_relational::facade::query::stable_read_order::stable;
use worth_relational::facade::transactions::RelationalExecutionDenialCause as Cause;

type Storage<'a, 'request, 'authority> = MaterialFootprintStorage<'a, 'request, 'authority>;

fn ordering_denial(cause: Cause) -> Denial {
    super::super::super::denial::relational_read_denial(cause, "managed footprint order")
}

pub fn normalize_source_footprint(footprint: &mut WorthQueryObservedSourceFootprint) {
    footprint.aspects.sort_by(|left, right| {
        (left.entity, &left.aspect, &left.field).cmp(&(right.entity, &right.aspect, &right.field))
    });
    footprint.aspects.dedup();
    footprint.relation_fields.sort_by(compare_relation_fields);
    footprint.relation_fields.dedup();
    footprint.entities.sort();
    footprint.entities.dedup();
    footprint.adjacencies.sort_by(|left, right| {
        (left.anchor, left.relation_kind, left.direction as u8).cmp(&(
            right.anchor,
            right.relation_kind,
            right.direction as u8,
        ))
    });
    footprint.adjacencies.dedup();
}

fn dedup<T>(
    storage: &Storage<'_, '_, '_>,
    values: &mut Vec<T>,
    mut equal: impl FnMut(&T, &T) -> Result<bool, Denial>,
) -> Result<(), Denial> {
    let mut kept = 0;
    for index in 0..values.len() {
        storage.work(1)?;
        if kept > 0 && equal(&values[kept - 1], &values[index])? {
            continue;
        }
        if kept != index {
            storage.work(1)?;
            values.swap(kept, index);
        }
        kept += 1;
    }
    values.truncate(kept);
    Ok(())
}
fn field_work(
    storage: &Storage<'_, '_, '_>,
    left: &WorthQueryObservedFieldRevision,
    right: &WorthQueryObservedFieldRevision,
) -> Result<(), Denial> {
    let bytes = [left, right]
        .iter()
        .try_fold(
            2 * size_of::<WorthQueryObservedFieldRevision>(),
            |n, field| {
                n.checked_add(field.entity_name.len())?
                    .checked_add(field.aspect.as_str().len())?
                    .checked_add(field.field.as_str().len())
            },
        )
        .ok_or_else(|| ordering_denial(Cause::WorkCounterOverflow))?;
    storage.work(bytes)
}
pub(super) fn normalize_metered(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    storage: &Storage<'_, '_, '_>,
    footprint: &mut WorthQueryObservedSourceFootprint,
) -> Result<(), Denial> {
    // Lengths are O(1); admission precedes every variable traversal below.
    let visits = footprint
        .entities
        .len()
        .checked_add(footprint.aspects.len())
        .and_then(|n| n.checked_add(footprint.adjacencies.len()))
        .and_then(|n| n.checked_add(footprint.relation_fields.len()))
        .ok_or_else(|| ordering_denial(Cause::WorkCounterOverflow))?;
    storage.work(visits)?;
    stable(
        execution,
        &mut footprint.aspects,
        |units| storage.work(units),
        ordering_denial,
        |l, r| {
            field_work(storage, l, r)?;
            Ok((l.entity, &l.aspect, &l.field).cmp(&(r.entity, &r.aspect, &r.field)))
        },
    )?;
    dedup(storage, &mut footprint.aspects, |l, r| {
        field_work(storage, l, r)?;
        Ok(l == r)
    })?;
    let admit_relation_comparison =
        |left: &RelationFieldRevision, right: &RelationFieldRevision| {
            storage.work(
                size_of_val(left)
                    .saturating_mul(2)
                    .saturating_add(left.locator.owned_allocation_capacity_bytes())
                    .saturating_add(right.locator.owned_allocation_capacity_bytes()),
            )
        };
    stable(
        execution,
        &mut footprint.relation_fields,
        |units| storage.work(units),
        ordering_denial,
        |left, right| {
            admit_relation_comparison(left, right)?;
            Ok(compare_relation_fields(left, right))
        },
    )?;
    dedup(storage, &mut footprint.relation_fields, |left, right| {
        admit_relation_comparison(left, right)?;
        Ok(left == right)
    })?;
    stable(
        execution,
        &mut footprint.entities,
        |units| storage.work(units),
        ordering_denial,
        |l, r| {
            storage.work(2 * size_of_val(l))?;
            Ok(l.cmp(r))
        },
    )?;
    dedup(storage, &mut footprint.entities, |l, r| {
        storage.work(2 * size_of_val(l))?;
        Ok(l == r)
    })?;
    stable(
        execution,
        &mut footprint.adjacencies,
        |units| storage.work(units),
        ordering_denial,
        |l, r| {
            storage.work(2 * size_of_val(l))?;
            Ok((l.anchor, l.relation_kind, l.direction as u8).cmp(&(
                r.anchor,
                r.relation_kind,
                r.direction as u8,
            )))
        },
    )?;
    dedup(storage, &mut footprint.adjacencies, |l, r| {
        let bytes = l
            .endpoints
            .len()
            .checked_add(r.endpoints.len())
            .and_then(|n| n.checked_mul(size_of::<worth_relational::facade::identity::EntityId>()))
            .and_then(|n| n.checked_add(2 * size_of_val(l)))
            .ok_or_else(|| ordering_denial(Cause::WorkCounterOverflow))?;
        storage.work(bytes)?;
        Ok(l == r)
    })
}

fn compare_relation_fields(
    left: &RelationFieldRevision,
    right: &RelationFieldRevision,
) -> std::cmp::Ordering {
    (left.kind, left.edge, &left.locator).cmp(&(right.kind, right.edge, &right.locator))
}
