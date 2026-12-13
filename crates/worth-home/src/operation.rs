//! Per-key custody. The first owner id stays the wait-queue prefix for
//! every successor. The generation floor survives even when a successor
//! is itself withdrawn before its first release.
use super::ledger::{record, rewrite_with};
use std::collections::BTreeSet;
use worth_id::{Derivation, Domain, HomeId, SchemaAspectId};
use worth_relational::{cell, key_entities, LoggedWrite, RowKey, SystemCluster};
use worth_relational::{effect_key, EffectState};
use worth_relational::{DbRoot, RootDelta};
use worth_relational::{EffectDisposition, EffectRecord, Error};
use worth_value::Value;

/// The provider sees a logical operation, independent of enqueue row and
/// generation. Bind the entire key in the same writer turn as first claim.
fn operation_key(home: HomeId, row: &EffectRecord) -> RowKey {
    let key = row.intent().key(home);
    let digest = Derivation::new(Domain::Effect)
        .fixed(b"owner\0")
        .fixed(&key.home.to_bytes())
        .fixed(&key.destination.to_le_bytes())
        .fixed(&key.operation.to_le_bytes())
        .fixed(&key.payload_digest)
        .finish();
    let (entity, item) = key_entities(digest);
    RowKey::system(
        SystemCluster::EffectOperation,
        entity,
        SchemaAspectId::new(0),
    )
    .with_item(item)
}

struct Owner {
    current: u64,
    anchor: u64,
    floor: u64,
}

pub(super) fn check_owner(root: &DbRoot, key: RowKey) -> Result<(), Error> {
    let owner = Owner::load(root, key)?.ok_or(Error::Corrupt("missing effect owner"))?;
    let current = record(root, owner.current)?;
    if key.aspect().get() != 0
        || (current.dispatchable && operation_key(root.home, &current) != key)
        || record(root, owner.anchor)?.intent() != current.intent()
    {
        return Err(Error::Corrupt("effect operation owner"));
    }
    Ok(())
}

impl Owner {
    fn load(root: &DbRoot, key: RowKey) -> Result<Option<Self>, Error> {
        let Some(value) = root.home_rows.get(&key)? else {
            return Ok(None);
        };
        Ok(Some(match value.cell().as_ref() {
            [Value::UInt(id)] => Self {
                current: *id,
                anchor: *id,
                floor: 0,
            },
            [Value::UInt(id), Value::UInt(anchor), Value::UInt(floor)] => Self {
                current: *id,
                anchor: *anchor,
                floor: *floor,
            },
            _ => return Err(Error::Corrupt("effect operation owner")),
        }))
    }

    fn transfer(
        &self,
        key: RowKey,
        previous: &EffectRecord,
        successor: u64,
        writes: &mut Vec<LoggedWrite>,
    ) -> u64 {
        let floor = self.floor.max(previous.generation());
        writes.push(LoggedWrite::authored(
            key,
            Some(cell(vec![
                Value::UInt(successor),
                Value::UInt(self.anchor),
                Value::UInt(floor),
            ])),
        ));
        floor
    }
}

pub(super) fn owns_key(root: &DbRoot, row: &EffectRecord) -> Result<bool, Error> {
    Ok(Owner::load(root, operation_key(root.home, row))?
        .is_some_and(|owner| owner.current == row.id()))
}

/// Withdrawal cannot grant a fresh send budget to a parked operation.
fn can_handoff(row: &EffectRecord) -> bool {
    row.state() == EffectState::Cancelled && !row.disposition().parked()
}

/// Only seed the generation immediately before reservation. A waiting
/// successor has no attempt of its own to which a callback could refer.
pub(super) fn admit(
    root: &DbRoot,
    row: &mut EffectRecord,
    now: u64,
    writes: &mut Vec<LoggedWrite>,
) -> Result<bool, Error> {
    let key = operation_key(root.home, row);
    let Some(owner) = Owner::load(root, key)? else {
        if row.generation() != 0 {
            return Err(Error::Corrupt("missing effect operation owner"));
        }
        writes.push(LoggedWrite::authored(
            key,
            Some(cell(vec![Value::UInt(row.id())])),
        ));
        return Ok(true);
    };
    if owner.current == row.id() {
        row.claims = row.claims.max(owner.floor);
        return Ok(true);
    }
    let previous = record(root, owner.current)?;
    if previous.intent() != row.intent() {
        return Err(Error::Corrupt("effect owner key"));
    }
    if can_handoff(&previous) {
        if previous.progress.due > now {
            row.bump()?;
            row.progress.due = previous.progress.due;
            row.progress.disposition = EffectDisposition::Waiting;
            return Ok(false);
        }
        row.claims = owner.transfer(key, &previous, row.id(), writes);
        return Ok(true);
    }
    row.bump()?;
    if matches!(
        previous.state(),
        EffectState::Completed | EffectState::Failed
    ) {
        row.dispatchable = false;
    } else {
        row.progress.disposition = EffectDisposition::Waiting;
        row.progress.waiting_on = Some(owner.anchor);
    }
    Ok(false)
}

/// Wake at most one standing duplicate in the withdrawal delta. Skip any
/// waiters in the same undo group. Without a waiter the cancelled row
/// retains the closed generation and deadline for the next enqueue.
pub(super) fn release(
    root: &DbRoot,
    row: &EffectRecord,
    withdrawing: &BTreeSet<u64>,
    writes: &mut Vec<LoggedWrite>,
) -> Result<(), Error> {
    let key = operation_key(root.home, row);
    let Some(owner) = Owner::load(root, key)? else {
        return Ok(());
    };
    if owner.current != row.id() || !can_handoff(row) {
        return Ok(());
    }
    let mut successor = None;
    root.home_rows.scan_while(
        &(worth_relational::wait_key(owner.anchor, 0)
            ..=worth_relational::wait_key(owner.anchor, u64::MAX)),
        |key, _| {
            let id = key.item().slot();
            if withdrawing.contains(&id) {
                return Ok(true);
            }
            successor = Some(id);
            Ok(false)
        },
    )?;
    if let Some(id) = successor {
        let mut next = record(root, id)?;
        if next.progress.waiting_on != Some(owner.anchor) || next.intent() != row.intent() {
            return Err(Error::Corrupt("effect operation waiter"));
        }
        next.bump()?;
        next.progress.waiting_on = None;
        next.progress.due = next.progress.due.max(row.progress.due);
        owner.transfer(key, row, id, writes);
        writes.push(LoggedWrite::authored(effect_key(id), Some(next.cell())));
    }
    Ok(())
}

/// A late confirmation can contradict a fence after a handoff. Park the
/// current operation in the same publication as the disputed former row.
pub(super) fn quarantine(root: &DbRoot, row: &mut EffectRecord) -> Result<RootDelta, Error> {
    fn park(row: &mut EffectRecord) -> Result<(), Error> {
        row.bump()?;
        row.progress.waiting_on = None;
        row.progress.disposition = EffectDisposition::Contradictory;
        row.progress.reserved = 0;
        Ok(())
    }
    park(row)?;
    let mut writes = Vec::new();
    if row.generation() != 0
        && let Some(owner) = Owner::load(root, operation_key(root.home, row))?
        && owner.current != row.id()
    {
        let mut current = record(root, owner.current)?;
        park(&mut current)?;
        writes.push(LoggedWrite::authored(
            effect_key(current.id()),
            Some(current.cell()),
        ));
    }
    Ok(rewrite_with(row, writes))
}
