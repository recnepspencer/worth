//! A subject restores a split from one parent life or none. Other
//! subjects can hold a replacement parent, but their children provide
//! no evidence about which history this subject meant.
use super::names::Set;
use super::{Error, Local, Owned, Pending, Tx};
use crate::naming::{
    held_record, suppressed_sides, Discriminator, NameHolder, NameState, Record, SplitOrigin,
};
use crate::rows::{ownership, sources, Draft, OwnershipRow, RowKey};
use crate::schema::PlannedName;
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use worth_id::EntityId;
use worth_schema::SplitKey;
use worth_value::PersistentNameId;

type Returns = BTreeMap<Local, (EntityId, Record)>;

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

/// A parent is in the intersection exactly when it supplies a recorded
/// life for every missing slot of this split.
#[derive(Default)]
struct Split {
    requested: usize,
    parents: BTreeMap<PersistentNameId, Returns>,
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
            && record.successors.is_empty()
            && ancestor.owner == Some(owner)
            && ancestor.scheme == side.scheme
            && ancestor.successors.contains(&name)
            && ancestor.split_grammar(record.discriminator.clone()).mint() == name
            && let Some(id) = tx.retired_entity(name)?
        {
            record.state = NameState::Live {
                holder: NameHolder::Entity(id),
            };
            self.parents
                .entry(*root)
                .or_default()
                .insert(local.clone(), (id, record));
        }
        Ok(())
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
    ) -> Result<Returns, Error> {
        let pool = (writer.aspect(), owner);
        let mut splits = BTreeMap::new();
        for (local, plan) in &set.plans {
            let PlannedName::Split(parent, side) = plan else {
                continue;
            };
            if held.contains_key(local) || tx.imported.slot(writer, local).is_some() {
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
            if retired.is_empty()
                || held.contains_key(&slot)
                || self
                    .pools
                    .get(&pool)
                    .is_some_and(|p| p.departing.contains_key(&slot))
            {
                continue;
            }
            let opening = match self.split_openings.entry(pool) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(opening_slots(tx, writer, owner)?),
            };
            if !opening.contains(&slot) {
                for name in retired {
                    split.candidate(tx, owner, &origin, local, side, name)?;
                }
            }
        }

        splits.retain(|_, split| {
            split
                .parents
                .retain(|_, sides| sides.len() == split.requested);
            !split.parents.is_empty()
        });
        if splits.is_empty() {
            return Ok(Returns::new());
        }
        // Intersect with each local sibling's singleton parent set.
        for &id in held.values() {
            if let Some(record) = held_record(&mut tx.rows, NameHolder::Entity(id))?
                && let Some(origin) = record.split_origin
                && origin.output == writer.aspect()
                && record.owner == Some(owner)
                && let Some(split) =
                    splits.get_mut(&((id.table().get(), origin.parent), record.scheme))
            {
                split.parents.retain(|root, _| record.parents == [*root]);
            }
        }
        let mut returning = Returns::new();
        for split in splits.into_values() {
            if split.parents.len() > 1 {
                return Err(Error::Naming("ambiguous split parent"));
            }
            returning.extend(split.parents.into_values().flatten());
        }
        Ok(returning)
    }
}
