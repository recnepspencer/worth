//! The merge laws an aspect declares, each decided by worth-merge's
//! Verus-proved `reconcile_field` over a key both sides changed
//! differently: three-way refuses two edits, counters add their deltas,
//! last-writer-wins keeps the later logical write, an additive set keeps
//! concurrent adds and one-sided removals, and prefer-richer lets a value
//! beat a clear beat absence. This module only reads the sides into the
//! part of `FieldSides` the law reads and writes the outcome back.

use std::collections::BTreeMap;

use worth_id::{Derivation, Domain};
use worth_merge::{
    reconcile_field, CounterEvent, FieldOutcome, FieldPresence, FieldSides, LwwWrite, SetEntry,
    SignedDelta, Versions,
};
use worth_value::{encode_column, Value};

use super::merge::ConflictKind;
use crate::rows::{Atom, RowKey, Scope, StoredCell, StoredValue, RESERVED_CLUSTERS};
use crate::schema::{MergeLaw, Schema};

/// A key both sides changed differently: `Ok(Some(row))` writes the row,
/// `Ok(None)` keeps the target's, `Err` is a conflict.
pub(super) type Resolution = Result<Option<Option<StoredCell>>, ConflictKind>;

/// One key's three versions: base, target and source.
pub(super) type Sides<'a> = (&'a Option<Atom>, &'a Option<Atom>, &'a Option<Atom>);

/// Set members by the digest that names them, with their bytes and value.
type Named = BTreeMap<u64, (Vec<u8>, StoredValue)>;

/// One key's decision against one base, with worth-merge's outcome for it:
/// what the bases of a criss-cross must agree on.
pub(super) type Decision = (Resolution, FieldOutcome);

/// `merge`'s decision for a key both sides changed differently, both of
/// them still holding it, with the kernel's own outcome.
pub(super) fn by_law(decl: &crate::AspectDecl, sides: Sides<'_>, overlap: i128) -> Decision {
    let merge = decl.merge();
    let mut named = Named::new();
    let field = match field_sides(decl, sides, &mut named, overlap) {
        Ok(field) => field,
        Err(kind) => return (Err(kind), FieldOutcome::BothModified),
    };
    let outcome = reconcile_field(
        match merge {
            MergeLaw::Manual | MergeLaw::ThreeWay => worth_merge::MergePolicy::FailOnConflict,
            MergeLaw::DeltaSum => worth_merge::MergePolicy::MonotonicCounter,
            MergeLaw::LastWriterWins => worth_merge::MergePolicy::LastWriterWins,
            MergeLaw::AdditiveSet => worth_merge::MergePolicy::AdditiveSet,
            MergeLaw::PreferRicher => worth_merge::MergePolicy::PreferRicher,
        },
        &field,
    );
    let resolution = match &outcome {
        FieldOutcome::Target => Ok(None),
        FieldOutcome::Source => Ok(Some(sides.2.as_ref().map(|atom| atom.cell().clone()))),
        FieldOutcome::Count(merged) => {
            let value = merged.to_i128().and_then(|value| i64::try_from(value).ok());
            let Some(value) = value else {
                return (Err(ConflictKind::CounterOutOfRange), outcome);
            };
            // When a shared increment leaves one side unchanged, compare
            // the same outcome as a base that kept that side directly.
            if count(sides.1.as_ref().map(Atom::cell)) == Some(value) {
                return (Ok(None), FieldOutcome::Target);
            }
            if count(sides.2.as_ref().map(Atom::cell)) == Some(value) {
                return (
                    Ok(Some(sides.2.as_ref().map(|atom| atom.cell().clone()))),
                    FieldOutcome::Source,
                );
            }
            Ok(Some(Some(crate::rows::cell(vec![Value::Int(value)]))))
        }
        FieldOutcome::Entries(merged) => {
            // A merged set equal to one side is that side, the outcome a
            // base on which that side is unchanged decides: so the bases of
            // a criss-cross agree on it.
            return match additive_cell(merged, &named, sides.1) {
                None => (Ok(None), FieldOutcome::Target),
                Some(written) if written.as_ref() == sides.2.as_ref().map(Atom::cell) => {
                    (Ok(Some(written)), FieldOutcome::Source)
                }
                Some(written) => (Ok(Some(written)), outcome),
            };
        }
        FieldOutcome::CounterOutOfRange => Err(ConflictKind::CounterOutOfRange),
        FieldOutcome::BothModified | FieldOutcome::HistoryUnavailable => {
            Err(ConflictKind::BothModified)
        }
    };
    (resolution, outcome)
}

/// The part of the field `merge` reads, from the three sides.
fn field_sides(
    decl: &crate::AspectDecl,
    sides: Sides<'_>,
    named: &mut Named,
    overlap: i128,
) -> Result<FieldSides, ConflictKind> {
    Ok(match decl.merge() {
        MergeLaw::Manual | MergeLaw::ThreeWay => {
            let images = versions(sides, |side| side.as_ref().map(image).transpose())?;
            FieldSides {
                base: images.base,
                target: images.target,
                source: images.source,
                ..FieldSides::default()
            }
        }
        MergeLaw::DeltaSum => {
            let (minimum, maximum) = decl
                .counter_bounds()
                .ok_or(ConflictKind::CounterOutOfRange)?;
            counted(sides, minimum, maximum, overlap)?
        }
        MergeLaw::LastWriterWins => FieldSides {
            writes: versions(sides, write)?,
            ..FieldSides::default()
        },
        MergeLaw::PreferRicher => FieldSides {
            presence: versions(sides, presence)?,
            ..FieldSides::default()
        },
        MergeLaw::AdditiveSet => FieldSides {
            entries: versions(sides, |side| members(side, named))?,
            ..FieldSides::default()
        },
    })
}

/// The declared law of a key: an application aspect's; every other row
/// merges three-way.
pub(super) fn law_of(schema: &Schema, key: &RowKey) -> Option<MergeLaw> {
    aspect_of(schema, key).map(crate::AspectDecl::merge)
}
pub(super) fn aspect_of<'a>(schema: &'a Schema, key: &RowKey) -> Option<&'a crate::AspectDecl> {
    let declared = key.scope() == Scope::Branch && key.cluster() < RESERVED_CLUSTERS;
    (declared.then(|| schema.aspect(key.aspect()).ok())).flatten()
}

/// Whether the target and source agree on a key, so the merge keeps the
/// target's. Equal totals can reflect two independent increments or one
/// picked increment. Only the counter law can tell which, so equal
/// counts agree outright only where no base holds a
/// count to move from; bases that differ on it each decide, a base
/// lacking it taking equal counts as two equal creations.
pub(super) fn agree(
    law: Option<MergeLaw>,
    bases: &[Option<Atom>],
    sides: (&Option<Atom>, &Option<Atom>),
) -> bool {
    let (target, source) = sides;
    target.as_ref().map(Atom::cell) == source.as_ref().map(Atom::cell)
        && match law {
            Some(MergeLaw::DeltaSum) => target.is_none() || bases.iter().all(Option::is_none),
            Some(
                MergeLaw::Manual
                | MergeLaw::ThreeWay
                | MergeLaw::LastWriterWins
                | MergeLaw::AdditiveSet
                | MergeLaw::PreferRicher,
            )
            | None => true,
        }
}

/// Whether `side` kept `base`'s version of a key: when they are one history
/// (`lineage`), one stamp is one write and decides in O(1); otherwise, or
/// on differing stamps, the cells decide, except under last-writer-wins,
/// where a rewrite of the base's value at a newer stamp is a write of its
/// own that only the law may weigh: there only the same write (one stamp,
/// one cell) is kept.
pub(super) fn kept(
    law: Option<MergeLaw>,
    base: &Option<Atom>,
    side: &Option<Atom>,
    lineage: bool,
) -> bool {
    let by_value = law != Some(MergeLaw::LastWriterWins);
    match (base, side) {
        (Some(base), Some(side)) => {
            let stamped = base.stamp() == side.stamp();
            (lineage && stamped) || ((by_value || stamped) && base.cell() == side.cell())
        }
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
    }
}

/// Each side read by `read`, base first.
fn versions<T>(
    (base, target, source): Sides<'_>,
    mut read: impl FnMut(&Option<Atom>) -> Result<T, ConflictKind>,
) -> Result<Versions<T>, ConflictKind> {
    Ok(Versions {
        base: read(base)?,
        target: read(target)?,
        source: read(source)?,
    })
}

/// A cell's canonical bytes; a cell no codec admits cannot be merged. A
/// spilled field's bytes are its reference, the same on every branch and
/// replica whether or not its blob is in memory, so no law here reads one.
fn image(atom: &Atom) -> Result<Vec<u8>, ConflictKind> {
    let bytes = encode_column(atom.cell()).map_err(|_| ConflictKind::BothModified)?;
    Ok(bytes.into_vec())
}

pub(super) fn count(cell: Option<&StoredCell>) -> Option<i64> {
    match cell.and_then(StoredCell::inline) {
        Some([Value::Int(count)]) => Some(*count),
        _ => None,
    }
}

/// The shared origins form one event on both sides. Each side's residual
/// is an independent event, including any edits that offset a pick.
fn counted(
    sides: Sides<'_>,
    minimum: i64,
    maximum: i64,
    overlap: i128,
) -> Result<FieldSides, ConflictKind> {
    let read = |side: &Option<Atom>| count(side.as_ref().map(Atom::cell));
    let (Some(target), Some(source)) = (read(sides.1), read(sides.2)) else {
        return Err(ConflictKind::ModifyDelete);
    };
    // Both sides created the counter apart, at counts that differ: no
    // common origin says which events the other side's count repeats.
    let Some(base) = read(sides.0) else {
        return Err(ConflictKind::BothModified);
    };
    let events = |event, side: i64| {
        let mut events = Vec::with_capacity(1 + usize::from(overlap != 0));
        if overlap != 0 {
            events.push(CounterEvent {
                event: 0,
                weight: SignedDelta::from_i128(overlap),
            });
        }
        events.push(CounterEvent {
            event,
            weight: SignedDelta::from_i128(i128::from(side) - i128::from(base) - overlap),
        });
        events
    };
    Ok(FieldSides {
        base_count: SignedDelta::from_i64(base),
        target_events: events(1, target),
        source_events: events(2, source),
        minimum: SignedDelta::from_i64(minimum),
        maximum: SignedDelta::from_i64(maximum),
        ..FieldSides::default()
    })
}

/// The logical write a side holds: its stamp (the Lamport merge clock
/// keeps a merged write newer than both its parents'), then its canonical
/// bytes. An absent side is the oldest write of all.
fn write(side: &Option<Atom>) -> Result<LwwWrite, ConflictKind> {
    Ok(match side {
        None => LwwWrite {
            stamp: 0,
            rank: 0,
            value: Vec::new(),
        },
        Some(atom) => LwwWrite {
            stamp: atom.stamp().seq().get(),
            rank: 0,
            value: image(atom)?,
        },
    })
}

fn presence(side: &Option<Atom>) -> Result<FieldPresence, ConflictKind> {
    Ok(match side {
        None => FieldPresence::Absent,
        Some(atom) if atom.cell().is_empty() => FieldPresence::Clear,
        Some(atom) => FieldPresence::Present(image(atom)?),
    })
}

/// An additive set's members, each named by a digest of its canonical
/// bytes. Two different members under one digest refuse the merge rather
/// than merge one into the other.
fn members(side: &Option<Atom>, named: &mut Named) -> Result<Vec<SetEntry>, ConflictKind> {
    let Some(atom) = side else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::with_capacity(atom.cell().len());
    for value in atom.cell().slots() {
        let encoded = value.image().map_err(|_| ConflictKind::BothModified)?;
        let member = Derivation::new(Domain::SetMember).framed(&encoded).word();
        match named.get(&member) {
            Some((held, _)) if *held != encoded => return Err(ConflictKind::BothModified),
            Some(_) => {}
            None => {
                named.insert(member, (encoded, value));
            }
        }
        entries.push(SetEntry { member, tag: 0 });
    }
    entries.sort_by_key(|entry| entry.member);
    entries.dedup();
    Ok(entries)
}

/// The merged entries' members, in the one set order every writer stores
/// ([`StoredCell::set_of`]); the target's own cell is kept.
fn additive_cell(
    merged: &[SetEntry],
    named: &Named,
    target: &Option<Atom>,
) -> Option<Option<StoredCell>> {
    let kept = (merged.iter()).filter_map(|entry| named.get(&entry.member));
    let merged = StoredCell::set_of(kept.cloned().collect());
    match target.as_ref().map(Atom::cell) == Some(&merged) {
        true => None,
        false => Some(Some(merged)),
    }
}
