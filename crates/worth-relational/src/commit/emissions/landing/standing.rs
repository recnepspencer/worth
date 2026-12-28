//! What a landing leaves of a terminal writer's rows. The source may have
//! taken several commits to reach its own, which the target's head cannot
//! tell of. Each name is decided as any row is: the side that moved it
//! wins, and a name both moved leaves the writer to the target's head.
use super::{record, Error, Landing, Remap, RowKey, RowSpace, Tx};
use crate::commit::emissions::{boundary::owner_of, import::source_name, previous};
use crate::derived::Target;
use crate::naming::{lineage_key, lineage_record, Record};
use crate::schema::{Holder, Incoming, Local, Schema, Standing};
use crate::Transition;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::EntityId;
use worth_value::PersistentNameId;

impl Incoming {
    /// These terminal writers have a different departing image even when
    /// every row they track is unchanged.
    pub(in crate::commit) fn writers(landed: Option<&Self>, schema: &Schema) -> Vec<Target> {
        (landed.into_iter())
            .flat_map(|incoming| incoming.sets.keys())
            .filter_map(|key| {
                let (number, _) = schema.producer(key.aspect())?;
                Some(Target::root(number, key.entity()))
            })
            .collect()
    }
}

impl Tx {
    /// A pick or inverse replays one change against the target's rows, so
    /// only a transition that carries the source's whole history has any.
    pub(in crate::commit) fn standing_slots(&mut self) -> Result<Option<Incoming>, Error> {
        if !matches!(
            self.transition(),
            Transition::ThreeWayMerge | Transition::AdoptGesture
        ) {
            return Ok(None);
        }
        let from = std::mem::take(&mut self.imported);
        let incoming = match &from.source {
            Some(source) => from.standing(self, source),
            None => Ok(None),
        };
        self.imported = from;
        incoming
    }
}

impl Remap {
    /// The one row that took over from `row` in the source, once its
    /// lineage has landed here. Parts that stand apart have no such row.
    pub(in crate::commit::emissions) fn heir(
        &self,
        tx: &mut Tx,
        row: EntityId,
    ) -> Result<Option<EntityId>, Error> {
        let name = source_name(tx.rows.base(), row)?;
        let Some(name) = name.filter(|name| self.drafted.landed.contains(name)) else {
            return Ok(None);
        };
        let mut heirs = BTreeSet::new();
        let (mut next, mut seen) = (vec![name], BTreeSet::from([name]));
        while let Some(at) = next.pop() {
            let record = tx.with_naming(|n| n.record(at))?;
            if record.state.is_live() {
                heirs.extend(record.state.holder().entities());
            } else {
                next.extend(record.successors.into_iter().filter(|&n| seen.insert(n)));
            }
        }
        Ok(heirs.pop_first().filter(|_| heirs.is_empty()))
    }

    fn standing(&self, tx: &mut Tx, source: &RowSpace) -> Result<Option<Incoming>, Error> {
        let mut sets = BTreeMap::new();
        for (&writer, landed) in &self.slots {
            let decl = tx.schema.producer(writer.aspect());
            if decl.is_none_or(|(_, d)| d.terminal_stage().is_none()) {
                continue;
            }
            if let Some(slots) = self.slots_after(tx, source, (writer, landed))? {
                let owner = owner_of(tx, writer.entity())?;
                let owner = self.origin(owner).unwrap_or(owner);
                sets.insert(writer, Standing { owner, slots });
            }
        }
        Ok((!sets.is_empty()).then(|| Incoming {
            source: source.clone(),
            sets,
            ids: self.ids.clone(),
        }))
    }

    /// The slots `writer` has once the source's names land, or none if the
    /// target's head decides: the source brings nothing or both diverged.
    fn slots_after(
        &self,
        tx: &mut Tx,
        source: &RowSpace,
        (writer, landed): (RowKey, &BTreeMap<Local, EntityId>),
    ) -> Result<Option<BTreeMap<Local, Holder>>, Error> {
        let (mut slots, mut names) = (BTreeMap::new(), Vec::new());
        for (local, &lands) in landed {
            let Some(id) = self.origin(lands) else {
                continue;
            };
            let Some(name) = source_name(source, id)? else {
                continue;
            };
            names.push(name);
            if self.brings(tx, name)? {
                let descends = !record(source, name)?.parents.is_empty();
                slots.insert(local.clone(), Holder::Source { id, descends });
            }
        }
        if slots.is_empty() {
            return Ok(None);
        }
        let head = tx.rows.base().clone();
        for (local, id) in previous(tx, writer)? {
            let name = source_name(&head, id)?;
            names.extend(name);
            let gone = match name {
                Some(name) => consumed(source, name)?,
                None => false,
            };
            if !gone {
                slots.entry(local).or_insert(Holder::Target(id));
            }
        }
        Ok((!self.diverged(tx, source, names)?).then_some(slots))
    }

    /// Whether only the source moved the row that holds `name` there.
    fn brings(&self, tx: &mut Tx, name: PersistentNameId) -> Result<bool, Error> {
        let here = tx.with_naming(|n| Landing::prior(n, name))?;
        here.map_or(Ok(true), |here| {
            Ok(!here.state.is_live() && here.successors.is_empty() && self.unmoved(&here)?)
        })
    }

    /// Whether both histories moved one name apart. Follows `names` back to
    /// what the branches still shared: equal parts can come of unequal
    /// splits, so a name both sides know does not settle its parents.
    fn diverged(
        &self,
        tx: &mut Tx,
        mut source: &RowSpace,
        names: Vec<PersistentNameId>,
    ) -> Result<bool, Error> {
        let pools = &self.drafted.pools;
        let absorbs = |name| pools.values().any(|pool| pool.absorbed.contains_key(&name));
        let mut seen: BTreeSet<_> = names.iter().copied().collect();
        let mut next = names;
        while let Some(at) = next.pop() {
            let here = tx.with_naming(|n| Landing::prior(n, at))?;
            let there = lineage_record(&mut source, at)?;
            if let (Some(here), Some(there)) = (&here, &there)
                && !here.successors.is_empty()
                && here.successors != there.successors
                && (!there.successors.is_empty() || absorbs(at))
            {
                return Ok(true);
            }
            if !self.shared(at)? {
                let parents = [here, there].into_iter().flatten().flat_map(|r| r.parents);
                next.extend(parents.filter(|&n| seen.insert(n)));
            }
        }
        Ok(false)
    }

    /// Whether a base already had `name`, and so all that led to it.
    fn shared(&self, name: PersistentNameId) -> Result<bool, Error> {
        for base in &self.bases {
            if base.get(&lineage_key(name))?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the target left the name as some base had it.
    fn unmoved(&self, here: &Record) -> Result<bool, Error> {
        for base in &self.bases {
            if let Some(row) = base.get(&lineage_key(here.name))?
                && Record::decode(row.cell())?.state == here.state
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Whether the source split `name` or merged it away.
fn consumed(source: &RowSpace, name: PersistentNameId) -> Result<bool, Error> {
    let Some(row) = source.get(&lineage_key(name))? else {
        return Ok(false);
    };
    let record = Record::decode(row.cell())?;
    Ok(!record.state.is_live() && !record.successors.is_empty())
}
