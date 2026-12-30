//! A subject restores a split from one parent life or none. Other
//! subjects can hold a replacement parent, but their children provide
//! no evidence about which history this subject meant.
use super::names::{Departing, Set};
use super::{Error, Local, Owned, Pending, Tx};
use crate::kernel::{missing_side, resolve_split, SplitCandidate, SplitResolution, SplitSide};
use crate::naming::{
    held_record, suppressed_sides, Discriminator, NameHolder, NameState, Record, SplitOrigin,
};
use crate::rows::{ownership, sources, Draft, OwnershipRow, RowKey};
use crate::schema::PlannedName;
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use worth_id::EntityId;
use worth_schema::SplitKey;
use worth_value::PersistentNameId;

// An unclaimed live row needs no revival.
type Returns = BTreeMap<Local, (EntityId, Option<Record>)>;

/// The same opening slots for every writer, even after a parent departs.
fn opening_slots(tx: &mut Tx, writer: RowKey, owner: EntityId) -> Result<BTreeSet<Local>, Error> {
    let mut rows = Draft::new(tx.rows.base().clone());
    let subjects = match tx.schema.classes().child(writer.entity().table()) {
        Some(class) => sources(&mut rows, owner, class.via)?,
        None => vec![owner],
    };
    let mut slots = BTreeSet::new();
    for subject in subjects {
        let range = ownership(subject, writer.aspect()).items_range();
        rows.scan_while(&range, false, |key, cell| {
            slots.insert((key.item().table().get(), OwnershipRow::decode(cell)?.key));
            Ok(true)
        })?;
    }
    tx.rows.adopt(rows.into_reads());
    Ok(slots)
}

#[derive(Default)]
struct History {
    sides: Vec<SplitSide>,
    // Intern names without truncating them. A repeated name has the same rank.
    children: BTreeMap<PersistentNameId, (usize, Local, EntityId, Record)>,
}

#[derive(Default)]
struct Split {
    requested: usize,
    parent_blocked: bool,
    parents: BTreeMap<PersistentNameId, History>,
    held: Vec<Option<[u8; 32]>>,
    departing: Vec<Option<[u8; 32]>>,
}

impl Split {
    fn candidate(
        &mut self,
        tx: &mut Tx,
        owner: EntityId,
        origin: &SplitOrigin,
        local: &Local,
        side: &SplitKey,
        name: PersistentNameId,
    ) -> Result<(), Error> {
        let mut record = tx.with_naming(|n| n.disclosed(name))?;
        let [root] = record.parents.as_slice() else {
            return Err(Error::Corrupt("split side without a unique parent"));
        };
        let ancestor = tx.with_naming(|n| n.disclosed(*root))?;
        if record.owner == Some(owner)
            && record.split_origin.as_ref() == Some(origin)
            && record.discriminator == Discriminator::Typed(side.clone())
            && ancestor.owner == Some(owner)
            && ancestor.scheme == side.scheme
            && ancestor.successors.contains(&name)
            && ancestor.split_grammar(record.discriminator.clone()).mint() == name
        {
            let history = self.parents.entry(*root).or_default();
            let retired = tx.retired_entity(name)?;
            let consumed = !record.successors.is_empty();
            let rank = history.children.len();
            let child = if let Some(id) = retired {
                record.state = NameState::Live {
                    holder: NameHolder::Entity(id),
                };
                history
                    .children
                    .entry(name)
                    .or_insert_with(|| (rank, local.clone(), id, record))
                    .0
            } else {
                rank
            };
            history.sides.push(SplitSide {
                request: self.requested - 1,
                child,
                retired: retired.is_some(),
                consumed,
            });
        }
        Ok(())
    }

    fn resolve(mut self, returning: &mut Returns) -> Result<(), Error> {
        let rows = self
            .parents
            .iter_mut()
            .map(|(parent, history)| SplitCandidate {
                parent: parent.to_bytes(),
                sides: std::mem::take(&mut history.sides),
            })
            .collect();
        match resolve_split(
            &rows,
            self.requested,
            self.parent_blocked,
            &self.held,
            &self.departing,
        ) {
            SplitResolution::NoMatch => Ok(()),
            SplitResolution::Ambiguous => Err(Error::Naming("ambiguous split parent")),
            SplitResolution::Resolved(parent) => {
                let history = self
                    .parents
                    .remove(&PersistentNameId::from_bytes(parent))
                    .ok_or(Error::Corrupt("missing split history"))?;
                for (_, local, id, record) in history.children.into_values() {
                    returning.insert(local, (id, Some(record)));
                }
                Ok(())
            }
        }
    }
}

impl Pending {
    /// Resolve the entire plan before any claim can revive a side.
    pub(super) fn returning_sides(
        &mut self,
        tx: &mut Tx,
        (writer, owner): (RowKey, EntityId),
        held: &Owned,
        set: &Set,
        departures: Option<&Departing>,
    ) -> Result<Returns, Error> {
        let pool = (writer.aspect(), owner);
        let mut returning = Returns::new();
        let mut splits = BTreeMap::new();
        let departures = departures.or_else(|| self.pools.get(&pool).map(|p| &p.departing));
        for (local, plan) in &set.plans {
            let PlannedName::Split(parent, side) = plan else {
                continue;
            };
            let present = held.contains_key(local);
            let imported = tx.imported.slot(writer, local).is_some();
            let left = if present || imported {
                None
            } else {
                self.left(tx, (writer, owner), local, Some(plan), departures)?
            };
            if !missing_side(present, left.is_some(), imported) {
                if let Some(id) = left {
                    returning.insert(local.clone(), (id, None));
                }
                continue;
            }
            let slot = (local.0, parent.clone());
            let split = splits
                .entry((slot.clone(), side.scheme))
                .or_insert_with(Split::default);
            split.requested += 1;
            let origin = SplitOrigin {
                output: writer.aspect(),
                parent: parent.clone(),
            };
            let retired = suppressed_sides(&mut tx.rows, owner, &origin, side)?;
            if retired.is_empty() {
                continue;
            }
            split.parent_blocked = held.contains_key(&slot)
                || departures.is_some_and(|rows| rows.contains_key(&slot))
                || match self.split_openings.entry(pool) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => entry.insert(opening_slots(tx, writer, owner)?),
                }
                .contains(&slot);
            // Never disclose old records behind a replacement.
            if !split.parent_blocked {
                for name in retired {
                    split.candidate(tx, owner, &origin, local, side, name)?;
                }
            }
        }

        if splits.values().any(|split| !split.parents.is_empty()) {
            // A slot absent for one wave still constrains its own subject.
            let departing = departures
                .into_iter()
                .flat_map(|rows| rows.values())
                .filter_map(|rows| self.unclaimed_slot(rows, writer.entity()));
            siblings(
                tx,
                (writer, owner),
                &mut splits,
                held.values().copied(),
                departing,
            )?;
        }
        for split in splits.into_values() {
            split.resolve(&mut returning)?;
        }
        Ok(returning)
    }
}

/// Only live rows of this writer can constrain its historical candidates.
/// A malformed sibling cannot identify a parent and excludes every history.
fn siblings(
    tx: &mut Tx,
    (writer, owner): (RowKey, EntityId),
    splits: &mut BTreeMap<(Local, u32), Split>,
    held: impl Iterator<Item = EntityId>,
    departing: impl Iterator<Item = EntityId>,
) -> Result<(), Error> {
    for (id, left) in held
        .map(|id| (id, false))
        .chain(departing.map(|id| (id, true)))
    {
        if let Some(record) = held_record(&mut tx.rows, NameHolder::Entity(id))?
            && let Some(origin) = record.split_origin
            && origin.output == writer.aspect()
            && record.owner == Some(owner)
            && let Some(split) = splits.get_mut(&((id.table().get(), origin.parent), record.scheme))
        {
            let local = if left {
                &mut split.departing
            } else {
                &mut split.held
            };
            local.push(match record.parents.as_slice() {
                [parent] => Some(parent.to_bytes()),
                _ => None,
            });
        }
    }
    Ok(())
}
