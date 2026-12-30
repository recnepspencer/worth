//! Filter retired sides by the evidence of their opening pool. Every writer in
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

/// Built once, only for splits with a possible retired match.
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

    /// Local siblings constrain the requested history. Remote siblings
    /// can distinguish tied matches, but cannot veto a unique match.
    fn select(
        &self,
        subject: EntityId,
        slot: Local,
        wanted: &SplitKey,
        mut candidates: Vec<(EntityId, Record)>,
    ) -> Result<Option<(EntityId, Record)>, Error> {
        if let Some(siblings) = self.siblings.get(&(slot, wanted.scheme)) {
            // The same side of another split is never its own sibling.
            let evidence =
                |(side, root): &(SplitKey, PersistentNameId)| (side != wanted).then_some(*root);
            let mut roots: BTreeSet<_> = siblings
                .get(&subject)
                .into_iter()
                .flatten()
                .filter_map(evidence)
                .collect();
            let tie = roots.is_empty() && candidates.len() > 1;
            if tie {
                roots.extend(siblings.values().flatten().filter_map(evidence));
            }
            if !roots.is_empty() {
                candidates
                    .retain(|(_, record)| record.parents.iter().any(|root| roots.contains(root)));
            }
            if tie && candidates.is_empty() {
                return Err(Error::Naming("ambiguous split parent"));
            }
        }
        if candidates.len() > 1 {
            return Err(Error::Naming("ambiguous split parent"));
        }
        Ok(candidates.pop())
    }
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
        let origin = SplitOrigin {
            output: writer.aspect(),
            parent: parent.clone(),
        };
        let retired = suppressed_sides(&mut tx.rows, owner, &origin, wanted)?;
        if retired.is_empty() {
            return Ok(None);
        }

        // Even an exact old match must yield to a new split of a held or
        // departing parent, including one whose writer has yet to run.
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

        let discriminator = Discriminator::Typed(wanted.clone());
        let mut candidates = Vec::new();
        for name in retired {
            let record = tx.with_naming(|n| n.disclosed(name))?;
            let [root] = record.parents.as_slice() else {
                return Err(Error::Corrupt("split side without a unique parent"));
            };
            let ancestor = tx.with_naming(|n| n.disclosed(*root))?;
            if record.owner != Some(owner)
                || record.split_origin.as_ref() != Some(&origin)
                || record.discriminator != discriminator
                || !record.successors.is_empty()
                || ancestor.owner != Some(owner)
                || ancestor.scheme != wanted.scheme
                || !ancestor.successors.contains(&name)
                || ancestor.split_grammar(discriminator.clone()).mint() != name
            {
                continue;
            }
            if let Some(id) = tx.retired_entity(name)? {
                candidates.push((id, record));
            }
        }
        let Some((id, mut record)) = opening.select(writer.entity(), slot, wanted, candidates)?
        else {
            return Ok(None);
        };
        record.state = NameState::Live {
            holder: NameHolder::Entity(id),
        };
        Ok(Some((id, record)))
    }
}
