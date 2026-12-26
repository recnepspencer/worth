//! What each settled row was computed from. The forward record of a settled
//! row lists its authored witnesses. One empty reverse record per witness
//! names the settled row, so a witness that moves finds what it hides.

use std::ops::RangeInclusive;

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use crate::rows::{cell, RowKey, StoredCell, SystemCluster, NO_ITEM, PRESENCE};
use crate::Error;

/// The aspect of a reverse record.
const SETTLED: SchemaAspectId = SchemaAspectId::new(1);

/// Where the witnesses of `settled` are listed.
pub fn witness_list(settled: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Witnesses, settled, PRESENCE)
}

pub(crate) fn witness_back(witness: EntityId, settled: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Witnesses, witness, SETTLED).with_item(settled)
}

/// The reverse record of every row settled from `witness`, by its item.
pub fn settled_from(witness: EntityId) -> RangeInclusive<RowKey> {
    witness_back(witness, NO_ITEM).items_range()
}

/// The records of one settled row: its list, then one per witness.
/// `witnesses` are ascending.
pub(crate) fn witness_records(
    settled: EntityId,
    witnesses: &[EntityId],
) -> impl Iterator<Item = (RowKey, StoredCell)> + '_ {
    let list = cell(witnesses.iter().copied().map(Value::Entity).collect());
    let back = witnesses.iter();
    std::iter::once((witness_list(settled), list))
        .chain(back.map(move |&witness| (witness_back(witness, settled), cell(Vec::new()))))
}

/// The witnesses a list names, ascending and at least one.
pub fn decode_witnesses(fields: &StoredCell) -> Result<Vec<EntityId>, Error> {
    let corrupt = || Error::Corrupt("settled row witnesses");
    let mut witnesses: Vec<EntityId> = Vec::new();
    for field in fields.fields()? {
        let Value::Entity(witness) = field else {
            return Err(corrupt());
        };
        if witnesses.last().is_some_and(|last| last >= witness) {
            return Err(corrupt());
        }
        witnesses.push(*witness);
    }
    match witnesses.is_empty() {
        true => Err(corrupt()),
        false => Ok(witnesses),
    }
}

/// A witness record as a backup reads it, one row at a time.
pub fn validate_witness(key: &RowKey, fields: &StoredCell) -> Result<(), Error> {
    if *key == witness_list(key.entity()) {
        decode_witnesses(fields).map(drop)
    } else if key.aspect() == SETTLED && key.item() != NO_ITEM && fields.is_empty() {
        Ok(())
    } else {
        Err(Error::Corrupt("witness record"))
    }
}
