//! What a reader sees that could not be decided. An undecided input of a
//! join has no box, so no pair can carry its gap: a page asks every producer
//! its rows were settled from, each about the same partition.
use std::collections::{BTreeMap, BTreeSet};

use worth_id::{EntityId, TableId};
use worth_relational::{ReadView, WatchFootprint};
use worth_value::Value;

use crate::schema::{Lowered, Settling, UndecidedReason};
use crate::Error;

#[derive(Debug, Clone, Eq, PartialEq)]
// v2-guard: plain-data
pub struct Gap {
    pub producer: &'static str,
    pub key: Vec<u8>,
    pub reason: UndecidedReason,
}

pub(super) fn corrupt() -> Error {
    worth_relational::Error::Corrupt("settled status").into()
}

/// Why `row` has no value, if its producer could not decide it.
fn undecided(view: &ReadView, by: &Settling, row: EntityId) -> Result<Option<Gap>, Error> {
    let Some(status) = view.get(row, by.status())? else {
        return Ok(None);
    };
    let cell = |at| status.field(at).and_then(|field| field.value());
    let (Some(Value::Bytes(key)), Some(Value::Text(reason))) = (cell(0), cell(1)) else {
        return Err(corrupt());
    };
    Ok(Some(Gap {
        producer: by.producer,
        key: key.as_bytes().to_vec(),
        reason: UndecidedReason::decode(reason).ok_or_else(corrupt)?,
    }))
}

/// Every visible gap that could hide a row of `table` naming `key` on one of
/// `sides`, in producer and key order.
pub(super) fn coverage(
    view: &ReadView,
    lowered: &Lowered,
    (table, sides, key): (TableId, &[usize], EntityId),
) -> Result<Vec<Gap>, Error> {
    let mut asked: Vec<_> = sides.iter().map(|&side| (table, side, key)).collect();
    let mut seen = BTreeSet::new();
    let mut gaps = BTreeMap::new();
    let mut found = |gap: Gap| gaps.insert((gap.producer, gap.key.clone()), gap);
    while let Some(next) = asked.pop() {
        let (table, side, key) = next;
        let Some(by) = lowered.settling(table).filter(|_| seen.insert(next)) else {
            continue;
        };
        let value = Value::Entity(key);
        for row in view.ordered(by.gap(side), 0, value.clone()..=value)? {
            found(undecided(view, by, row)?.ok_or_else(corrupt)?);
        }
        let mut ends = [&by.ends, &by.ends].into_iter().flatten().skip(side);
        let (Some(own), Some(other)) = (ends.next(), ends.next()) else {
            continue;
        };
        if let Some(by) = lowered.settling(own.table)
            && let Some(gap) = undecided(view, by, key)?
        {
            found(gap);
        }
        // Its partners come from the partition or key it is placed under.
        if let (Some(field), Some(side)) = (own.key, other.side)
            && let Some(cell) = view.get(key, field)?
            && let Some(Value::Entity(shared)) = cell.field(0).and_then(|field| field.value())
        {
            asked.push((other.table, side, *shared));
        }
    }
    Ok(gaps.into_values().collect())
}

/// Adds what moves the coverage of a page of `table` to `watch`.
pub(crate) fn watched(
    lowered: &Lowered,
    table: TableId,
    mut watch: WatchFootprint,
) -> WatchFootprint {
    let (mut tables, mut seen) = (vec![table], BTreeSet::new());
    while let Some(table) = tables.pop() {
        let Some(by) = lowered.settling(table).filter(|_| seen.insert(table)) else {
            continue;
        };
        watch = watch.with(table, by.status());
        for end in &by.ends {
            if let Some(key) = end.key {
                watch = watch.with(end.table, key);
            }
            tables.push(end.table);
        }
    }
    watch
}
