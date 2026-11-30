//! The events of one counter since a base, read from the commits that wrote it.
use std::collections::BTreeSet;

use worth_foundational::facade::AspectValue;
use worth_merge_algebra::reconciler::{counter_delta, CounterEvent};
use worth_merge_algebra::SignedDelta;
use worth_relational::facade::identity::EntityId;
use worth_runtime_world::facade::{EventId, RetainedCommitRange, RetainedRangeCommit};

use super::policies::{CounterType, FieldRef};
use super::records::{EntityState, Fields, HistoricalRecords};
use super::regions::{CommitTouches, TouchedRecords};
use super::WorthQueryBranchMergeDenial as Denial;

impl CounterType {
    pub(super) fn range(self) -> (SignedDelta, SignedDelta) {
        let signed = |minimum: i64, maximum: i64| {
            (
                SignedDelta::from_i64(minimum),
                SignedDelta::from_i64(maximum),
            )
        };
        let unsigned = |maximum: u64| (SignedDelta::ZERO, SignedDelta::from_u64(maximum));
        match self {
            Self::Int8 => signed(i8::MIN.into(), i8::MAX.into()),
            Self::Int16 => signed(i16::MIN.into(), i16::MAX.into()),
            Self::Int32 => signed(i32::MIN.into(), i32::MAX.into()),
            Self::Int64 => signed(i64::MIN, i64::MAX),
            Self::UInt8 => unsigned(u8::MAX.into()),
            Self::UInt16 => unsigned(u16::MAX.into()),
            Self::UInt32 => unsigned(u32::MAX.into()),
            Self::UInt64 => unsigned(u64::MAX),
        }
    }

    /// The column's value of an exact count already checked against its range.
    pub(super) fn value(self, count: SignedDelta) -> Option<AspectValue> {
        let count = count.to_i128()?;
        Some(match self {
            Self::Int8 => AspectValue::Int8(count.try_into().ok()?),
            Self::Int16 => AspectValue::Int16(count.try_into().ok()?),
            Self::Int32 => AspectValue::Int32(count.try_into().ok()?),
            Self::Int64 => AspectValue::Int64(count.try_into().ok()?),
            Self::UInt8 => AspectValue::UInt8(count.try_into().ok()?),
            Self::UInt16 => AspectValue::UInt16(count.try_into().ok()?),
            Self::UInt32 => AspectValue::UInt32(count.try_into().ok()?),
            Self::UInt64 => AspectValue::UInt64(count.try_into().ok()?),
        })
    }
}

/// The count a column holds. A record that does not hold it counts nothing.
pub(super) fn count(value: Option<&AspectValue>) -> Result<SignedDelta, Denial> {
    Ok(match value {
        None | Some(AspectValue::Null) => SignedDelta::ZERO,
        Some(AspectValue::Int8(value)) => SignedDelta::from_i64((*value).into()),
        Some(AspectValue::Int16(value)) => SignedDelta::from_i64((*value).into()),
        Some(AspectValue::Int32(value)) => SignedDelta::from_i64((*value).into()),
        Some(AspectValue::Int64(value)) => SignedDelta::from_i64(*value),
        Some(AspectValue::UInt8(value)) => SignedDelta::from_u64((*value).into()),
        Some(AspectValue::UInt16(value)) => SignedDelta::from_u64((*value).into()),
        Some(AspectValue::UInt32(value)) => SignedDelta::from_u64((*value).into()),
        Some(AspectValue::UInt64(value)) => SignedDelta::from_u64(*value),
        Some(_) => return Err(Denial::RecordUnreadable),
    })
}

/// One counter's events, each with its origin.
pub(super) type CounterLedger = Vec<(EventId, SignedDelta)>;

/// What the commits of one range added to a counter of a record, under every
/// identity the record is `named` by.
///
/// A merge and a pick carry other commits' events and author none, so the events
/// are read from the commits they came from. A commit whose predecessors were
/// spliced out of history authored their net change, which is what their weights
/// fold to.
pub(super) fn ledger(
    history: &HistoricalRecords<'_>,
    range: &RetainedCommitRange,
    touches: &CommitTouches,
    named: &BTreeSet<EntityId>,
    field: &FieldRef,
) -> Result<CounterLedger, Denial> {
    let mut events = Vec::new();
    for commit in range.origins() {
        let touched = touches.of(commit);
        for entity in named.intersection(&touched.entities) {
            let authored = event(history, commit, touched, *entity, field)?;
            events.extend(authored);
        }
    }
    Ok(events)
}

/// What one commit added to a record's counter, where it did.
fn event(
    history: &HistoricalRecords<'_>,
    commit: &RetainedRangeCommit,
    touched: &TouchedRecords,
    entity: EntityId,
    field: &FieldRef,
) -> Result<Option<(EventId, SignedDelta)>, Denial> {
    let held = |state: Option<&EntityState>| count(state.and_then(|state| state.fields.get(field)));
    let Some(after) = history.entity(commit.commit(), entity)? else {
        return Ok(None);
    };
    let before = history.entity(commit.mainline(), entity)?;
    let weight = counter_delta(held(before.as_ref())?, held(Some(&after))?)
        .ok_or(Denial::HistoryUnavailable)?;
    if weight.is_zero() {
        return Ok(None);
    }
    let held_before = before.as_ref().map(|state| &state.fields);
    let fields: BTreeSet<_> = held_before
        .into_iter()
        .chain([&after.fields])
        .flat_map(Fields::keys)
        .collect();
    let op_index = op_index(&fields, &touched.entities, entity, field)?;
    Ok(Some((commit.event(op_index), weight)))
}

/// A delta's place among what its commit wrote: records in identity order, and
/// a record's fields in declaration order.
fn op_index(
    fields: &BTreeSet<&FieldRef>,
    entities: &BTreeSet<EntityId>,
    entity: EntityId,
    field: &FieldRef,
) -> Result<u32, Denial> {
    const FIELDS_PER_RECORD: usize = 1 << 10;
    let record = entities.range(..entity).count();
    let place = fields.iter().position(|held| *held == field);
    place
        .filter(|place| *place < FIELDS_PER_RECORD)
        .and_then(|place| record.checked_mul(FIELDS_PER_RECORD)?.checked_add(place))
        .and_then(|index| u32::try_from(index).ok())
        .ok_or(Denial::RecordUnreadable)
}

/// Rank both ledgers by event identity, so one event has one rank on both
/// sides and each side is listed once, ascending.
pub(super) fn ranked(
    target: &CounterLedger,
    source: &CounterLedger,
) -> (Vec<CounterEvent>, Vec<CounterEvent>) {
    let identities: BTreeSet<EventId> = target.iter().chain(source).map(|(id, _)| *id).collect();
    let ranks: std::collections::BTreeMap<_, _> = identities.into_iter().zip(0_u64..).collect();
    let rank = |ledger: &CounterLedger| {
        let mut events: Vec<_> = ledger
            .iter()
            .map(|(id, weight)| CounterEvent {
                event: ranks[id],
                weight: *weight,
            })
            .collect();
        events.sort_by_key(|event| event.event);
        events
    };
    (rank(target), rank(source))
}
