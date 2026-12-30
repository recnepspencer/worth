//! Decide fresh splits before identifying returning sides. Every writer in
//! a pool sees the same opening slots and lives, even after an earlier
//! writer has vacated a parent or reclaimed a child.
use super::{Error, Local, Owned, Pending, Tx};
use crate::naming::{
    held_record, suppressed_sides, Discriminator, NameHolder, NameSpec, NameState, Record,
    SplitOrigin,
};
use crate::rows::{ownership, sources, Draft, OwnershipRow, RowKey};
use crate::schema::PlannedName;
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use worth_id::EntityId;
use worth_schema::SplitKey;
use worth_value::PersistentNameId;

type Siblings = BTreeMap<EntityId, Vec<(SplitKey, PersistentNameId)>>;

/// Built once, only when a split reaches outside its subject's slots.
#[derive(Clone, Default)]
pub(super) struct Opening {
    slots: BTreeSet<Local>,
    /// Parent slot and scheme -> subject -> exact parent lives.
    siblings: BTreeMap<(Local, u32), Siblings>,
}

impl Opening {
    fn read(tx: &mut Tx, writer: RowKey, owner: EntityId) -> Result<Self, Error> {
        let mut rows = Draft::new(tx.rows.base().clone());
        let subjects = match tx.schema.classes().child(writer.entity().table()) {
            Some(class) => sources(&mut rows, owner, class.via)?,
            None => vec![owner],
        };
        let mut opening = Self::default();
        let output = writer.aspect();
        for subject in subjects {
            let mut children = Vec::new();
            let range = ownership(subject, output).items_range();
            rows.scan_while(&range, false, |key, cell| {
                let id = key.item();
                opening
                    .slots
                    .insert((id.table().get(), OwnershipRow::decode(cell)?.key));
                children.push(id);
                Ok(true)
            })?;
            for id in children {
                if let Some(record) = held_record(&mut rows, NameHolder::Entity(id))?
                    && let Some(origin) = record.split_origin
                    && origin.output == output
                    && record.owner == Some(owner)
                    && let Discriminator::Typed(side) = record.discriminator
                    && let [root] = record.parents.as_slice()
                {
                    let slot = (id.table().get(), origin.parent);
                    opening
                        .siblings
                        .entry((slot, record.scheme))
                        .or_default()
                        .entry(subject)
                        .or_default()
                        .push((side, *root));
                }
            }
        }
        tx.rows.adopt(rows.into_reads());
        Ok(opening)
    }

    fn parent(
        &self,
        subject: EntityId,
        slot: Local,
        wanted: &SplitKey,
    ) -> Result<Option<PersistentNameId>, Error> {
        let Some(by_subject) = self.siblings.get(&(slot, wanted.scheme)) else {
            return Ok(None);
        };
        // The requested side is never its own sibling. Equal labels can
        // be live under another incarnation of the same pool key.
        let evidence =
            |(side, root): &(SplitKey, PersistentNameId)| (side != wanted).then_some(*root);
        let local = by_subject
            .get(&subject)
            .into_iter()
            .flatten()
            .filter_map(evidence);
        if let Some(root) = unique(local)? {
            return Ok(Some(root));
        }
        unique(by_subject.values().flatten().filter_map(evidence))
    }
}

fn unique(
    mut roots: impl Iterator<Item = PersistentNameId>,
) -> Result<Option<PersistentNameId>, Error> {
    let first = roots.next();
    if roots.any(|root| Some(root) != first) {
        return Err(Error::Naming("ambiguous split parent"));
    }
    Ok(first)
}

impl Pending {
    pub(super) fn returning_side(
        &mut self,
        tx: &mut Tx,
        (writer, owner): (RowKey, EntityId),
        slots: &Owned,
        plan: Option<&PlannedName<NameSpec>>,
        table: u32,
    ) -> Result<Option<(EntityId, Record)>, Error> {
        let Some(PlannedName::Split(parent, wanted)) = plan else {
            return Ok(None);
        };
        let slot = (table, parent.clone());
        let pool = (writer.aspect(), owner);
        if slots.contains_key(&slot)
            || self
                .pools
                .get(&pool)
                .is_some_and(|p| p.departing.contains_key(&slot))
        {
            return Ok(None);
        }
        let opening = match self.split_openings.entry(pool) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(Opening::read(tx, writer, owner)?),
        };
        if opening.slots.contains(&slot) {
            return Ok(None);
        }
        let origin = SplitOrigin {
            output: writer.aspect(),
            parent: parent.clone(),
        };
        let discriminator = Discriminator::Typed(wanted.clone());
        let witness = opening.parent(writer.entity(), slot, wanted)?;
        let candidates = if let Some(root) = witness {
            let ancestor = tx.with_naming(|n| n.disclosed(root))?;
            let name = ancestor.split_grammar(discriminator.clone()).mint();
            if !ancestor.successors.contains(&name) {
                return Ok(None);
            }
            BTreeSet::from([name])
        } else {
            suppressed_sides(&mut tx.rows, owner, &origin, wanted)?
        };
        let mut returning = None;
        for name in candidates {
            let mut record = tx.with_naming(|n| n.disclosed(name))?;
            let [root] = record.parents.as_slice() else {
                return Err(Error::Corrupt("split side without a unique parent"));
            };
            let ancestor = tx.with_naming(|n| n.disclosed(*root))?;
            if witness.is_some_and(|id| id != *root)
                || record.owner != Some(owner)
                || record.split_origin.as_ref() != Some(&origin)
                || record.discriminator != discriminator
                || !record.successors.is_empty()
                || ancestor.owner != Some(owner)
                || ancestor.scheme != wanted.scheme
                || !ancestor.successors.contains(&name)
            {
                continue;
            }
            if let Some(id) = tx.retired_entity(name)? {
                if returning.is_some() {
                    return Err(Error::Naming("ambiguous split parent"));
                }
                record.state = NameState::Live {
                    holder: NameHolder::Entity(id),
                };
                returning = Some((id, record));
            }
        }
        Ok(returning)
    }
}
