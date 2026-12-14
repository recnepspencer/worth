//! Resolve source identities by the exact writer, subject, table and key.
//! A pick may carry just a reference. Follow its reverse ownership point
//! and resolve ancestor slots first, scanning each target writer once.
use super::landing::Drafted;
use super::{previous, Error, Owned, Tx};
use crate::constraints::preview_sees;
use crate::naming::{held_by, holder_key, is_lineage_row, NameHolder};
use crate::rows::{
    ownership, source_record, Cell, Edge, EmissionSource, NameHolderRow, OwnershipRow, RowKey,
    RowRead, RowSpace, SystemCluster, PRESENCE,
};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

#[derive(Clone, Default)]
pub struct Remap {
    pub(in crate::commit) source: Option<RowSpace>,
    pub(super) drafted: Drafted,
    pub(super) slots: BTreeMap<(RowKey, crate::schema::Local), EntityId>,
    /// What the source forked from.
    pub(super) bases: Vec<RowSpace>,
    ids: BTreeMap<EntityId, EntityId>,
    /// Back from each target row that stands for another source row.
    origins: BTreeMap<EntityId, EntityId>,
    source_keys: BTreeMap<RowKey, RowKey>,
    hidden: BTreeSet<EntityId>,
}

impl Tx {
    pub fn imported_mut(&mut self) -> &mut Remap {
        &mut self.imported
    }

    pub fn draft_and_remap(&mut self) -> (&mut crate::rows::Draft, &Remap) {
        (&mut self.rows, &self.imported)
    }

    // The source half and its deletion both look absent at the old id on
    // the target. Delete both halves and let deletion settlement judge the name.
    pub fn replay_removals(
        &mut self,
        keys: &BTreeSet<RowKey>,
        base: &RowSpace,
        source: &RowSpace,
    ) -> Result<(), Error> {
        if self.imported.ids.is_empty() {
            return Ok(());
        }
        for edge in keys.iter().filter_map(Edge::from_out_row) {
            let local = self.imported.edge(edge);
            let [key, _] = edge.keys();
            let [out, _] = local.keys();
            if local != edge
                && source.get(&key)?.is_none()
                && let Some(before) = base.get(&key)?
                && self.rows.get(&out)?.as_ref() == Some(before.cell())
            {
                local.delete(&mut self.rows)?;
            }
        }
        Ok(())
    }

    pub fn import_slots(
        &mut self,
        keys: &BTreeSet<RowKey>,
        (bases, source): (&[RowSpace], &RowSpace),
    ) -> Result<(), Error> {
        if !self.schema.derived().iter().any(|d| d.keyed()) {
            return Ok(());
        }
        self.imported.source = Some(source.clone());
        self.imported.bases = bases.to_vec();
        self.imported.drafted = Drafted::read(keys, source, &self.schema)?;
        let mut writers = BTreeMap::<RowKey, Owned>::new();
        for mut id in references(keys, source)? {
            let mut chain = Vec::new();
            while !self.imported.ids.contains_key(&id) {
                if !preview_sees(self.previewer.as_ref(), id)? {
                    self.imported.hidden.insert(id);
                    break;
                }
                let Some(output) = self.schema.emitter(id.table()) else {
                    break;
                };
                let Some((key, slot)) = source_slot(source, (id, output))? else {
                    break;
                };
                if chain.len() >= self.schema.derived().len() {
                    return Err(Error::Corrupt("cyclic emitted ownership"));
                }
                chain.push((id, key, slot.key));
                id = key.entity();
            }
            for (child, key, slot) in chain.into_iter().rev() {
                if self.imported.is_hidden(key.entity()) {
                    self.imported.hidden.insert(child);
                    continue;
                }
                let writer = ownership(self.imported.id(key.entity()), key.aspect());
                if let std::collections::btree_map::Entry::Vacant(e) = writers.entry(writer) {
                    e.insert(previous(self, writer)?);
                }
                let local = (child.table().get(), slot);
                let held = writers.get(&writer).and_then(|set| set.get(&local));
                let named = self.schema.disclosed_output(child.table());
                let name = source_name(source, child)?;
                let mapped = match (held, name) {
                    (Some(&id), _) => id,
                    (_, Some(name)) if named => self.retired_entity(name)?.unwrap_or(child),
                    _ => child,
                };
                if held.is_some()
                    && mapped != child
                    && !preview_sees(self.previewer.as_ref(), mapped)?
                {
                    self.imported.hidden.extend([child, mapped]);
                    continue;
                }
                if held.is_none() && mapped.table() == child.table() {
                    self.imported.slots.insert((writer, local), mapped);
                } else if named
                    && mapped != child
                    && name != held_by(&mut self.rows, NameHolder::Entity(mapped))?
                {
                    return Err(Error::Naming("divergent emitted names"));
                }
                self.imported.ids.insert(child, mapped);
            }
        }
        self.imported.ids.retain(|id, target| id != target);
        let ids = self.imported.ids.iter();
        self.imported.origins = ids.map(|(&id, &target)| (target, id)).collect();
        Ok(())
    }
}

fn references(keys: &BTreeSet<RowKey>, source: &RowSpace) -> Result<BTreeSet<EntityId>, Error> {
    let mut refs = BTreeSet::new();
    for key in keys {
        if key.cluster() == SystemCluster::Emissions.id() && key.aspect() != PRESENCE {
            refs.insert(key.item());
        } else if let Some(edge) = Edge::from_row_or_name(key) {
            refs.extend([edge.from, edge.to]);
        } else if (key.bundled() || is_lineage_row(key))
            && let Some(row) = source.get(key)?
        {
            for value in row.cell().iter() {
                if let Value::Entity(id) = value {
                    refs.insert(*id);
                }
            }
        }
    }
    Ok(refs)
}

/// The slot the source keeps `child` in, and what it says there.
pub(super) fn source_slot(
    source: &RowSpace,
    child: (EntityId, SchemaAspectId),
) -> Result<Option<(RowKey, OwnershipRow)>, Error> {
    slot_in(|key| source.row(key), child)
}

/// The slot of `child` among the rows `get` reads.
pub(super) fn slot_in(
    mut get: impl FnMut(&RowKey) -> Result<Option<Cell>, Error>,
    (child, output): (EntityId, SchemaAspectId),
) -> Result<Option<(RowKey, OwnershipRow)>, Error> {
    let Some(source) = get(&source_record(child))? else {
        return Ok(None);
    };
    let subject = EmissionSource::decode(&source)?.subject;
    let key = ownership(subject, output).with_item(child);
    let slot = get(&key)?.ok_or(Error::Corrupt("missing emitted owner"))?;
    Ok(Some((key, OwnershipRow::decode(&slot)?)))
}

pub(super) fn source_name(
    source: &RowSpace,
    id: EntityId,
) -> Result<Option<worth_value::PersistentNameId>, Error> {
    let key = holder_key(NameHolder::Entity(id)).ok_or(Error::Naming("missing holder key"))?;
    source
        .row(&key)?
        .map(|cell| NameHolderRow::decode(&cell).map(|row| row.name))
        .transpose()
}

impl Remap {
    /// Whether the source split or merged names away.
    pub(in crate::commit) fn consumes(&self) -> bool {
        self.drafted.pools().next().is_some()
    }

    pub fn is_hidden(&self, id: EntityId) -> bool {
        self.hidden.contains(&id)
    }

    pub fn source_absent(&self, source: &RowSpace, key: &RowKey) -> Result<bool, Error> {
        let original = self.source_keys.get(key).unwrap_or(key);
        Ok(source.get(original)?.is_none())
    }

    pub(super) fn id(&self, id: EntityId) -> EntityId {
        self.ids.get(&id).copied().unwrap_or(id)
    }

    /// The source row that `target` stands for. A row the source also has, but
    /// lands on another one, stands for none.
    pub(super) fn origin(&self, target: EntityId) -> Option<EntityId> {
        let itself = (!self.ids.contains_key(&target)).then_some(target);
        self.origins.get(&target).copied().or(itself)
    }

    pub fn edge(&self, edge: Edge) -> Edge {
        Edge {
            from: self.id(edge.from),
            to: self.id(edge.to),
            ..edge
        }
    }

    pub fn fields(&self, cell: &mut Cell) {
        if !self.ids.is_empty() {
            for value in std::sync::Arc::make_mut(cell) {
                if let Value::Entity(id) = value {
                    *id = self.id(*id);
                }
            }
        }
    }

    pub fn endpoints(
        &mut self,
        schema: &crate::Schema,
        writes: &mut Vec<(RowKey, Option<Cell>)>,
    ) -> Result<(), Error> {
        if !self.hidden.is_empty() {
            writes.retain(|(key, cell)| {
                if let Some(edge) = Edge::from_row_or_name(key) {
                    // An authored disclosure edge moves with the child's
                    // placement. Suppressing its removal leaves a spurious
                    // modify/delete conflict on a hidden owner. Producer
                    // edges have already been excluded from authored intent.
                    if cell.is_none()
                        && Edge::from_row(key).is_some()
                        && schema
                            .classes()
                            .child(edge.from.table())
                            .is_some_and(|c| c.via == edge.kind)
                    {
                        return true;
                    }
                    return !self.is_hidden(edge.from) && !self.is_hidden(edge.to);
                }
                !is_lineage_row(key)
                    || !cell
                        .iter()
                        .flat_map(|c| c.iter())
                        .any(|v| matches!(v, Value::Entity(id) if self.hidden.contains(id)))
            });
        }
        if self.ids.is_empty() {
            return Ok(());
        }
        for (key, cell) in writes {
            if let Some(edge) = Edge::from_row(key) {
                let [out, back] = self.edge(edge).keys();
                let local = if Edge::from_out_row(key).is_some() {
                    out
                } else {
                    back
                };
                if self.source_keys.insert(local, *key).is_some() {
                    return Err(Error::Schema("ambiguous merged endpoint"));
                }
                *key = local;
            } else if (key.bundled() || is_lineage_row(key))
                && let Some(cell) = cell
            {
                self.fields(cell);
            }
        }
        Ok(())
    }
}
