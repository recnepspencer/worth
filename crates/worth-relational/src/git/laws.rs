//! The merge laws an aspect declares, each run through its Verus-proved
//! worth-merge kernel over a key both sides changed differently: counters
//! add their deltas, last-writer-wins keeps the later logical write, an
//! additive set keeps concurrent adds and one-sided removals, and
//! prefer-richer lets a value beat a clear beat absence.

use std::collections::BTreeMap;

use worth_id::Domain;
use worth_merge::{
    reconcile_additive_set, reconcile_counter, reconcile_lww, reconcile_prefer_richer,
    CounterEvent, FieldPresence, LwwWrite, RicherOutcome, SetEntry, SignedDelta, Winner,
};
use worth_value::{encode_column, Value};

use super::merge::ConflictKind;
use crate::rows::{cell, Atom, Cell};
use crate::schema::AspectMerge;

/// A key both sides changed differently: `Ok(Some(row))` writes the row,
/// `Ok(None)` keeps the target's, `Err` is a conflict.
pub(super) type Resolution = Result<Option<Option<Cell>>, ConflictKind>;

/// One key's three versions: base, target and source.
pub(super) type Sides<'a> = (&'a Option<Atom>, &'a Option<Atom>, &'a Option<Atom>);

/// `merge`'s decision for a key both sides changed differently, both of
/// them still holding it.
pub(super) fn by_law(merge: AspectMerge, sides: Sides<'_>) -> Resolution {
    match merge {
        AspectMerge::ThreeWay => Err(ConflictKind::BothModified),
        AspectMerge::Counter { minimum, maximum } => counter(sides, minimum, maximum),
        AspectMerge::LastWriterWins => lww(sides),
        AspectMerge::AdditiveSet => additive_set(sides),
        AspectMerge::PreferRicher => prefer_richer(sides),
    }
}

fn won(winner: Winner, source: &Option<Atom>) -> Resolution {
    Ok(match winner {
        Winner::Target => None,
        Winner::Source => Some(source.as_ref().map(|atom| atom.cell().clone())),
    })
}

/// A cell's canonical bytes; `None` only for a cell no codec admits.
fn bytes(cell: &[Value]) -> Option<Vec<u8>> {
    encode_column(&cell.to_vec())
        .ok()
        .map(|bytes| bytes.into_vec())
}

pub(crate) fn count(cell: Option<&Cell>) -> Option<i64> {
    match cell.map(|cell| &**cell) {
        Some([Value::Int(count)]) => Some(*count),
        _ => None,
    }
}

/// Both sides' deltas since the base, added by the verified counter rule.
fn counter(sides: Sides<'_>, minimum: i64, maximum: i64) -> Resolution {
    let read = |side: &Option<Atom>| count(side.as_ref().map(Atom::cell));
    let (Some(base), Some(target), Some(source)) = (read(sides.0), read(sides.1), read(sides.2))
    else {
        return Err(ConflictKind::ModifyDelete);
    };
    // Both deltas are exact in i128: two i64 values never differ by more.
    let event = |event, side: i64| CounterEvent {
        event,
        weight: SignedDelta::from_i128(i128::from(side) - i128::from(base)),
    };
    let merged = reconcile_counter(
        SignedDelta::from_i64(base),
        &vec![event(1, target)],
        &vec![event(2, source)],
        SignedDelta::from_i64(minimum),
        SignedDelta::from_i64(maximum),
    )
    .map_err(|_| ConflictKind::CounterOutOfRange)?;
    let merged = merged
        .to_i128()
        .and_then(|value| i64::try_from(value).ok())
        .ok_or(ConflictKind::CounterOutOfRange)?;
    Ok(Some(Some(cell(vec![Value::Int(merged)]))))
}

/// The later logical write: the higher stamp (the Lamport merge clock
/// keeps a merged write newer than both its parents'), then the greater
/// canonical bytes. An absent base is the oldest write of all.
fn lww(sides: Sides<'_>) -> Resolution {
    let write = |side: &Option<Atom>| -> Result<LwwWrite, ConflictKind> {
        Ok(match side {
            None => LwwWrite {
                stamp: 0,
                rank: 0,
                value: Vec::new(),
            },
            Some(atom) => LwwWrite {
                stamp: atom.stamp().seq().get(),
                rank: 0,
                value: bytes(atom.cell()).ok_or(ConflictKind::BothModified)?,
            },
        })
    };
    let (base, target, source) = (write(sides.0)?, write(sides.1)?, write(sides.2)?);
    won(reconcile_lww(&base, &target, &source), sides.2)
}

fn presence(side: &Option<Atom>) -> Result<FieldPresence, ConflictKind> {
    Ok(match side {
        None => FieldPresence::Absent,
        Some(atom) if atom.cell().is_empty() => FieldPresence::Clear,
        Some(atom) => FieldPresence::Present(bytes(atom.cell()).ok_or(ConflictKind::BothModified)?),
    })
}

fn prefer_richer(sides: Sides<'_>) -> Resolution {
    let (base, target, source) = (presence(sides.0)?, presence(sides.1)?, presence(sides.2)?);
    match reconcile_prefer_richer(&base, &target, &source) {
        RicherOutcome::Merged(winner) => won(winner, sides.2),
        RicherOutcome::Conflict => Err(ConflictKind::BothModified),
    }
}

/// An additive set's members, each named by a digest of its canonical
/// bytes. Two different members under one digest refuse the merge rather
/// than merge one into the other.
fn members(
    side: &Option<Atom>,
    named: &mut BTreeMap<u64, (Vec<u8>, Value)>,
) -> Result<Vec<SetEntry>, ConflictKind> {
    let Some(atom) = side else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::with_capacity(atom.cell().len());
    for value in atom.cell().iter() {
        let encoded = bytes(std::slice::from_ref(value)).ok_or(ConflictKind::BothModified)?;
        let digest = worth_id::derive(Domain::Unique, &[b"worth.relational.set", &encoded]);
        let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = digest;
        let member = u64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7]);
        match named.get(&member) {
            Some((held, _)) if *held != encoded => return Err(ConflictKind::BothModified),
            Some(_) => {}
            None => {
                named.insert(member, (encoded, value.clone()));
            }
        }
        entries.push(SetEntry { member, tag: 0 });
    }
    entries.sort_by_key(|entry| entry.member);
    entries.dedup();
    Ok(entries)
}

/// `(T ∩ S) ∪ (T \ B) ∪ (S \ B)` over the sides' members, written in
/// ascending canonical byte order, the order every writer stores.
fn additive_set(sides: Sides<'_>) -> Resolution {
    let mut named = BTreeMap::new();
    let base = members(sides.0, &mut named)?;
    let target = members(sides.1, &mut named)?;
    let source = members(sides.2, &mut named)?;
    let merged =
        reconcile_additive_set(&base, &target, &source).ok_or(ConflictKind::BothModified)?;
    let mut kept: Vec<&(Vec<u8>, Value)> = (merged.iter())
        .filter_map(|entry| named.get(&entry.member))
        .collect();
    kept.sort_by(|left, right| left.0.cmp(&right.0));
    let merged = cell(kept.into_iter().map(|(_, value)| value.clone()).collect());
    Ok(match sides.1.as_ref().map(Atom::cell) == Some(&merged) {
        true => None,
        false => Some(Some(merged)),
    })
}
