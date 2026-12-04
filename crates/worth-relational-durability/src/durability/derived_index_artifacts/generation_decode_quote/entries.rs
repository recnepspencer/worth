//! Pinned persistent index containers and canonical value owners before decode.
use super::*;
use contracts::identity::data::record_ids::{EntityId, RelationId};
use contracts::indexes::data::incoming_relation_aggregate::IncomingRelationAggregateState;
use contracts::storage::data::authoritative_field_comparison_key::AuthoritativeFieldComparisonKey;
use std::sync::Arc;
use worth_relational_branch::internal_port::indexes::data::*;
use worth_relational_contracts::internal_port as contracts;

pub(in super::super) fn quote(
    value: BorrowedPayload<'_>,
    request: &dyn PayloadCheckpoint,
) -> Result<u64, Refusal> {
    let mut bytes = 0;
    let mut variants = 0;
    value.fields(request, |name, value| {
        variants += 1;
        let addition = match name {
            "EntityField" => map::<AuthoritativeFieldComparisonKey, EntityId>(
                value, request, comparison, scalar,
            )?,
            "RelationField" => map::<AuthoritativeFieldComparisonKey, RelationId>(
                value, request, comparison, scalar,
            )?,
            "RelatedEntityOrdering" => {
                map::<EntityId, RelatedEntityOrderingEntry>(value, request, scalar, ordering)?
            }
            "RelationJoin" => {
                // The join index is its row map plus the leg state that maintains it.
                let mut bytes = map::<RelationJoinKey, RelationJoinEntry>(
                    value.field("entries", request)?,
                    request,
                    scalar,
                    scalar,
                )?;
                add(&mut bytes, legs(value.field("legs", request)?, request)?)?;
                bytes
            }
            "IncomingRelationFieldAggregate" => {
                let mut bytes = map::<EntityId, IncomingRelationAggregateState>(
                    value.field("totals", request)?,
                    request,
                    scalar,
                    scalar,
                )?;
                add(&mut bytes, leg(value.field("outgoing", request)?, request)?)?;
                bytes
            }
            "RelationReachability" => reachability::<RelationId, EntityId>(value, request)?,
            // The product-graph closure, plus its scalar step count.
            "AuthorizationPathMaterialization" => {
                reachability::<PathEdgeKey, PathVertex>(value.field("graph", request)?, request)?
            }
            _ => return Err(malformed()),
        };
        add(&mut bytes, addition)
    })?;
    if variants != 1 {
        return Err(malformed());
    }
    Ok(bytes)
}
fn map<K: Ord + Clone, R: Clone>(
    value: BorrowedPayload<'_>,
    request: &dyn PayloadCheckpoint,
    key_quote: fn(BorrowedPayload<'_>, &dyn PayloadCheckpoint) -> Result<u64, Refusal>,
    row_quote: fn(BorrowedPayload<'_>, &dyn PayloadCheckpoint) -> Result<u64, Refusal>,
) -> Result<u64, Refusal> {
    let mut bytes = 0;
    let count = value.pairs(request, |key, rows| {
        add(&mut bytes, shared::<K>()?)?;
        add(&mut bytes, key_quote(key, request)?)?;
        let count = rows.elements(request, |row| {
            add(&mut bytes, shared::<R>()?)?;
            add(&mut bytes, row_quote(row, request)?)
        })?;
        // im 15.1 Serde materializes Vec<Arc<R>> before its persistent vector.
        add(&mut bytes, vector::<Arc<R>>(count)?)?;
        let (_, backing) = worth_relational_indexes::internal_port::indexes::authority::maintenance::persistent_allocation::row_copy_bounds::<R>(count, true)
            .map_err(|_| malformed())?;
        add(&mut bytes, backing as u64)
    })?;
    // Its map visitor likewise retains a concrete Vec of key/row handles.
    add(&mut bytes, vector::<(Arc<K>, DerivedIndexRows<R>)>(count)?)?;
    let (path, node) = worth_relational_indexes::internal_port::indexes::authority::maintenance::persistent_allocation::persistent_map_path_bytes::<K, R>(count)
        .map_err(|_| malformed())?;
    let nodes = count
        .div_ceil(31)
        .checked_add(2)
        .and_then(|n| n.checked_add(path))
        .ok_or_else(malformed)?;
    add(
        &mut bytes,
        u64::try_from(nodes.checked_mul(node).ok_or_else(malformed)?).map_err(|_| malformed())?,
    )?;
    Ok(bytes)
}
fn legs(value: BorrowedPayload<'_>, request: &dyn PayloadCheckpoint) -> Result<u64, Refusal> {
    if value.is_none() {
        return Ok(0);
    }
    let mut bytes = shared::<JoinLegsState>()?;
    for side in ["left", "right"] {
        add(&mut bytes, leg(value.field(side, request)?, request)?)?;
    }
    Ok(bytes)
}
/// Price im Serde's intermediate Vec and node chunks for the outer map,
/// each inner map and relation set, and the inverse map.
fn leg(value: BorrowedPayload<'_>, request: &dyn PayloadCheckpoint) -> Result<u64, Refusal> {
    let mut bytes = 0;
    let outer = value
        .field("shared", request)?
        .pairs(request, |_, externals| {
            let inner = externals.pairs(request, |_, rows| {
                let relations = rows.elements(request, |_| Ok(()))?;
                add(&mut bytes, container::<RelationId, ()>(relations)?)
            })?;
            add(
                &mut bytes,
                container::<EntityId, im::OrdSet<RelationId>>(inner)?,
            )
        })?;
    add(
        &mut bytes,
        container::<EntityId, im::OrdMap<EntityId, im::OrdSet<RelationId>>>(outer)?,
    )?;
    let inverse = value
        .field("relations", request)?
        .pairs(request, |_, _| Ok(()))?;
    add(
        &mut bytes,
        container::<RelationId, (EntityId, EntityId)>(inverse)?,
    )?;
    Ok(bytes)
}
/// A reachability closure: both edge adjacency orders with their relation
/// sets, the relation coordinates, and both pair orders.
/// A closure graph over edge keys `K` and vertices `V`: both adjacency
/// orders, the key coordinates and both pair orders.
fn reachability<K, V>(
    value: BorrowedPayload<'_>,
    request: &dyn PayloadCheckpoint,
) -> Result<u64, Refusal> {
    let mut bytes = 0;
    let edges = value.field("edges", request)?;
    for order in ["outgoing", "incoming"] {
        let outer = edges.field(order, request)?.pairs(request, |_, far| {
            let inner = far.pairs(request, |_, relations| {
                let count = relations.elements(request, |_| Ok(()))?;
                add(&mut bytes, container::<K, ()>(count)?)
            })?;
            add(
                &mut bytes,
                container::<V, im::OrdSet<K>>(inner)?,
            )
        })?;
        add(
            &mut bytes,
            container::<V, im::OrdMap<V, im::OrdSet<K>>>(outer)?,
        )?;
    }
    let coordinates = edges
        .field("relations", request)?
        .pairs(request, |_, _| Ok(()))?;
    add(
        &mut bytes,
        container::<K, (V, V)>(coordinates)?,
    )?;
    for order in ["descendants", "ancestors"] {
        let outer = value.field(order, request)?.pairs(request, |_, row| {
            let inner = row.pairs(request, |_, _| Ok(()))?;
            add(&mut bytes, container::<V, u32>(inner)?)
        })?;
        add(
            &mut bytes,
            container::<V, im::OrdMap<V, u32>>(outer)?,
        )?;
    }
    Ok(bytes)
}
/// One decoded im container: Serde's intermediate Vec of its entries plus
/// 64-slot node chunks (31-entry minimum occupancy, root and split slack).
fn container<K, V>(count: usize) -> Result<u64, Refusal> {
    let node = std::mem::size_of::<(K, V)>()
        .checked_mul(64)
        .and_then(|n| n.checked_add(std::mem::size_of::<usize>() * 71))
        .ok_or_else(malformed)?;
    let nodes = count.div_ceil(31).checked_add(2).ok_or_else(malformed)?;
    let mut bytes = vector::<(K, V)>(count)?;
    add(
        &mut bytes,
        u64::try_from(nodes.checked_mul(node).ok_or_else(malformed)?).map_err(|_| malformed())?,
    )?;
    Ok(bytes)
}
fn scalar(_: BorrowedPayload<'_>, _: &dyn PayloadCheckpoint) -> Result<u64, Refusal> {
    Ok(0)
}
fn comparison(value: BorrowedPayload<'_>, request: &dyn PayloadCheckpoint) -> Result<u64, Refusal> {
    let raw = value.field("canonical_value_bytes", request)?;
    let mut octets = raw.octets(request)?;
    let count = octets.len();
    octets.skip(count)?;
    octets.finish()?;
    vector::<u8>(count)
}
fn ordering(value: BorrowedPayload<'_>, request: &dyn PayloadCheckpoint) -> Result<u64, Refusal> {
    let mut bytes = 0;
    let count = value
        .field("ordering_values", request)?
        .elements(request, |value| {
            let mut octets = value.field("value", request)?.octets(request)?;
            let count = octets.len();
            let nested =
                contracts::aspect_wire::aspect_value_canonical_codec::borrowed_allocation::framed_decoded_bytes(count, || octets.byte(), malformed)?;
            octets.finish()?;
            add(&mut bytes, nested.retained_bytes)?;
            add(&mut bytes, nested.transient_bytes)?;
            add(&mut bytes, vector::<u8>(count)?)
        })?;
    add(&mut bytes, vector::<RelatedEntityOrderingValue>(count)?)?;
    Ok(bytes)
}
