//! The events of one counter since a base, read from the commits that wrote it.
use std::collections::BTreeSet;

use worth_foundational::facade::AspectValue;
use worth_merge_algebra::reconciler::{counter_delta, CounterEvent};
use worth_merge_algebra::SignedDelta;
use worth_relational::facade::identity::{EntityId, RelationId};
use worth_relational::facade::transactions::RecordRef;
use worth_runtime_world::facade::{EventId, RetainedCommitRange, RetainedRangeCommit};

use super::policies::{CounterType, FieldRef};
use super::records::{Fields, HistoricalRecords};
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

/// An entity can be known by two identities across creation correspondence.
#[derive(Clone, Copy)]
pub(super) enum CounterRecords {
    Entities([EntityId; 2]),
    Relation(RelationId),
}

impl CounterRecords {
    fn touched(self, touched: &TouchedRecords) -> impl Iterator<Item = (RecordRef, usize)> {
        let records = match self {
            Self::Entities([first, second]) => [
                Some(RecordRef::Entity(first)),
                (second != first).then_some(RecordRef::Entity(second)),
            ],
            Self::Relation(id) => [Some(RecordRef::Relation(id)), None],
        };
        records.into_iter().flatten().filter_map(|record| {
            let index = match &record {
                RecordRef::Entity(id) if touched.entities.contains(id) => {
                    touched.entities.range(..*id).count()
                }
                RecordRef::Relation(id) if touched.relations.contains(id) => {
                    touched.entities.len() + touched.relations.range(..*id).count()
                }
                _ => return None,
            };
            Some((record, index))
        })
    }
}

/// What the origins of one range added to the record's counter. An interior
/// spliced out by World contributes to its successor's net change.
pub(super) fn ledger(
    history: &HistoricalRecords<'_>,
    range: &RetainedCommitRange,
    touches: &CommitTouches,
    named: CounterRecords,
    field: &FieldRef,
) -> Result<CounterLedger, Denial> {
    let mut events = Vec::new();
    for commit in range.origins() {
        for (record, index) in named.touched(touches.of(commit)) {
            events.extend(event(history, commit, record, index, field)?);
        }
    }
    Ok(events)
}

fn event(
    history: &HistoricalRecords<'_>,
    commit: &RetainedRangeCommit,
    record: RecordRef,
    index: usize,
    field: &FieldRef,
) -> Result<Option<(EventId, SignedDelta)>, Denial> {
    let read = |commit| -> Result<Option<Fields>, Denial> {
        match record {
            RecordRef::Entity(id) => Ok(history.entity(commit, id)?.map(|state| state.fields)),
            RecordRef::Relation(id) => Ok(history.relation(commit, id)?.map(|state| state.fields)),
        }
    };
    let held = |fields: Option<&Fields>| count(fields.and_then(|fields| fields.get(field)));
    let Some(after) = read(commit.commit())? else {
        return Ok(None);
    };
    let before = read(commit.mainline())?;
    let weight = counter_delta(held(before.as_ref())?, held(Some(&after))?)
        .ok_or(Denial::HistoryUnavailable)?;
    if weight.is_zero() {
        return Ok(None);
    }
    let fields = before
        .iter()
        .chain([&after])
        .flat_map(Fields::keys)
        .collect();
    let op_index = op_index(&fields, index, field)?;
    Ok(Some((commit.event(op_index), weight)))
}

/// A delta's place among what its commit wrote: records in identity order, and
/// a record's fields in declaration order.
fn op_index(fields: &BTreeSet<&FieldRef>, record: usize, field: &FieldRef) -> Result<u32, Denial> {
    const FIELDS_PER_RECORD: usize = 1 << 10;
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
