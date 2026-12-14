//! Names settle once for each writer and disclosure owner, after every
//! subject has its final rows, so no subject order decides a lineage and
//! a split or merge may spread over sibling subjects. A departed row's
//! name stays on its holder until then. Local keys are unique only within
//! a subject: a parent key means the subject's own departing row first.
use super::{source, Emissions, Error, Local, Owned, Tx};
use crate::naming::{
    grammar_of, held_by, lineage_key, Discriminator, LineageOp, MergePosture, NameHolder,
    NameInput, NameKind, NameSpec, NamingBatch, OfEntity, PersistentName, Record,
};
use crate::rows::{ownership, targets, OwnershipRow, RowKey};
use crate::schema::PlannedName;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_schema::SplitKey;
use worth_value::PersistentNameId;

pub(super) fn restored(tx: &mut Tx, plan: Option<&PlannedName>) -> Result<Option<EntityId>, Error> {
    match plan {
        Some(PlannedName::Birth(s, key)) => tx.retired_holder(&NameSpec::new(*s, key.as_bytes())),
        _ => Ok(None),
    }
}

fn input(name: PersistentNameId) -> NameInput<OfEntity> {
    NameInput::Existing(PersistentName::minted(name))
}

fn held(tx: &mut Tx, id: EntityId) -> Result<Option<PersistentNameId>, Error> {
    held_by(&mut tx.rows, NameHolder::Entity(id))
}

/// The rows a plan's name comes from.
fn parents(table: u32, plan: &PlannedName) -> Vec<Local> {
    match plan {
        PlannedName::Birth(..) | PlannedName::Retire => Vec::new(),
        PlannedName::Split(key, _) => vec![(table, key.clone())],
        PlannedName::Merge(keys) => keys.iter().map(|key| (table, key.clone())).collect(),
    }
}

/// The subjects of one writer that share a disclosure owner.
#[derive(Default)]
struct Pool {
    /// The departing row each subject held under a key.
    departing: BTreeMap<Local, BTreeMap<EntityId, EntityId>>,
    /// Each subject's rows and their names, as its last wave left them.
    plans: BTreeMap<EntityId, (Owned, BTreeMap<Local, PlannedName>)>,
}

#[derive(Default)]
pub(in crate::commit) struct Pending {
    pools: BTreeMap<(SchemaAspectId, EntityId), Pool>,
    /// Rows not named yet. One that departs again was never a prior.
    fresh: BTreeSet<EntityId>,
    /// Rows their set omitted, until the wave's other sets had a claim.
    pub(super) omitted: BTreeSet<EntityId>,
    /// Slots whose row moved on before their own set omitted them.
    pub(super) lent: BTreeSet<(RowKey, Local)>,
}

impl Pending {
    pub(super) fn plan(&mut self, writer: RowKey, owner: EntityId, rows: Owned, plan: &Emissions) {
        let pool = self.pools.entry((writer.aspect(), owner)).or_default();
        (pool.plans).insert(writer.entity(), (rows, plan.names.clone()));
    }

    /// Gives `child` the slot `local` of `writer`; its name is yet to settle.
    pub(super) fn hold(
        &mut self,
        tx: &mut Tx,
        writer: RowKey,
        local: &Local,
        child: EntityId,
    ) -> Result<(), Error> {
        self.fresh.insert(child);
        let slot = OwnershipRow(local.1.clone()).cell();
        tx.rows.put(writer.with_item(child), slot)
    }

    /// Takes a placed row from a slot that must still omit it.
    pub(super) fn borrow(
        &mut self,
        tx: &mut Tx,
        output: SchemaAspectId,
        child: EntityId,
    ) -> Result<(), Error> {
        let source = source(tx, child)?.ok_or(Error::Corrupt("missing emitted row source"))?;
        let writer = ownership(source.subject, output);
        let slot = tx.rows.get(&writer.with_item(child))?;
        let slot = slot.ok_or(Error::Corrupt("missing emitted owner"))?;
        let local = (child.table().get(), OwnershipRow::decode(&slot)?.0);
        self.lent.insert((writer, local.clone()));
        self.depart(tx, writer, local, child)
    }

    /// Whether `entity` goes with a row its set omitted.
    pub(in crate::commit) fn leaving(
        &self,
        tx: &mut Tx,
        mut entity: EntityId,
    ) -> Result<bool, Error> {
        while !self.omitted.is_empty() && !self.omitted.contains(&entity) {
            match source(tx, entity)? {
                Some(source) => entity = source.subject,
                None => return Ok(false),
            }
        }
        Ok(!self.omitted.is_empty())
    }

    /// Frees the slot of `child` and keeps the row as a prior. Reads the
    /// owner from the child, as its subject may be gone already.
    pub(super) fn depart(
        &mut self,
        tx: &mut Tx,
        writer: RowKey,
        local: Local,
        child: EntityId,
    ) -> Result<(), Error> {
        let subject = writer.entity();
        let owner = match tx.schema.classes().child(child.table()) {
            Some(class) => targets(&mut tx.rows, child, class.via)?.first().copied(),
            None => None,
        };
        let key = (writer.aspect(), owner.unwrap_or(subject));
        let pool = self.pools.entry(key).or_default();
        pool.plans.remove(&subject);
        if !self.fresh.remove(&child) {
            (pool.departing.entry(local).or_default()).insert(subject, child);
        }
        tx.rows.delete(writer.with_item(child))
    }

    pub(in crate::commit) fn settle(&mut self, tx: &mut Tx) -> Result<(), Error> {
        if !self.lent.is_empty() {
            return Err(Error::Schema("emitted identity already exists"));
        }
        self.fresh.clear();
        for ((_, owner), mut pool) in std::mem::take(&mut self.pools) {
            let carried = pool.carry(tx, owner)?;
            pool.apply(tx, &carried)?;
        }
        Ok(())
    }
}

impl Pool {
    fn prior(&self, subject: EntityId, prior: &Local) -> Result<EntityId, Error> {
        let held = (self.departing.get(prior)).ok_or(Error::Naming("missing prior key"))?;
        let only = held.values().next().filter(|_| held.len() == 1);
        (held.get(&subject).or(only).copied()).ok_or(Error::Naming("ambiguous prior key"))
    }

    /// A `carried` row has its name: no departing row is its parent.
    fn apply(&self, tx: &mut Tx, carried: &BTreeSet<EntityId>) -> Result<(), Error> {
        // Retired names land first, so another row can continue a birth.
        let (mut retired, mut batch) = (Vec::new(), NamingBatch::<OfEntity>::new());
        let mut splits: BTreeMap<EntityId, Vec<(SplitKey, EntityId)>> = BTreeMap::new();
        let mut used = BTreeSet::new();
        let mut consume = |tx: &mut Tx, id| {
            if !used.insert(id) {
                return Err(Error::Naming("a prior holder was consumed twice"));
            }
            held(tx, id)?.ok_or(Error::Naming("the prior row has no name"))
        };
        for (&subject, (rows, plans)) in &self.plans {
            for (local, plan) in plans {
                let id = *(rows.get(local)).ok_or(Error::Naming("missing named slot"))?;
                let parents = parents(local.0, plan);
                let mut gone = parents.iter().filter_map(|key| self.departing.get(key));
                let departs = !carried.contains(&id) && gone.any(|h| h.contains_key(&subject));
                match (plan, held(tx, id)?) {
                    (PlannedName::Birth(scheme, occurrence), name) => {
                        let spec = NameSpec::new(*scheme, occurrence.as_bytes());
                        if name.is_none() {
                            batch.birth(id, spec);
                        } else if consume(tx, id)? != grammar_of(OfEntity::TAG, &spec).mint() {
                            return Err(Error::Naming("a surviving key cannot change its birth"));
                        }
                    }
                    (PlannedName::Retire, _) => retired.push(id),
                    (PlannedName::Split(_, side), Some(name)) => {
                        let record = tx.with_naming(|n| n.record(name))?;
                        if departs || record.discriminator != Discriminator::Typed(side.clone()) {
                            return Err(Error::Naming("split needs fresh holders"));
                        }
                    }
                    (PlannedName::Split(_, side), None) => {
                        for key in &parents {
                            let parts = splits.entry(self.prior(subject, key)?).or_default();
                            parts.push((side.clone(), id));
                        }
                    }
                    (PlannedName::Merge(_), Some(name)) => {
                        let record = tx.with_naming(|n| n.record(name))?;
                        let shape = (record.op, record.parents.len());
                        if departs || shape != (LineageOp::Merge, parents.len()) {
                            return Err(Error::Naming("merge needs a fresh holder"));
                        }
                    }
                    (PlannedName::Merge(_), None) if parents.len() < 2 => {
                        return Err(Error::Naming("merge needs distinct inputs"));
                    }
                    (PlannedName::Merge(_), None) => {
                        let (mut names, mut scheme) = (Vec::new(), None);
                        for key in &parents {
                            let name = consume(tx, self.prior(subject, key)?)?;
                            let next = tx.with_naming(|n| n.record(name))?.scheme;
                            if scheme.replace(next).is_some_and(|s| s != next) {
                                return Err(Error::Naming("merge needs a single scheme"));
                            }
                            names.push(input(name));
                        }
                        batch.merge(&names, MergePosture::MintNew, id);
                    }
                }
            }
        }
        for (prior, parts) in splits {
            let labels = parts.iter().map(|(side, _)| (&side.context, &side.column));
            if parts.len() < 2 || labels.collect::<BTreeSet<_>>().len() != parts.len() {
                return Err(Error::Naming("split requires distinct sides"));
            }
            batch.split_emitted(input(consume(tx, prior)?), parts);
        }
        retired.extend(self.departing.values().flat_map(BTreeMap::values));
        for id in retired.into_iter().filter(|id| !used.contains(id)) {
            if let Some(name) = held(tx, id)? {
                tx.with_naming(|n| n.retire(name))?;
            }
        }
        tx.with_naming(|n| batch.apply_emitted(n))
    }

    /// An adopted head may already have retired a split or merge input.
    /// Follow only the selected slots' lineage to the target frontier. Answers the rows it named.
    /// Never overwrite a different evolution or borrow another writer's holder.
    fn carry(&mut self, tx: &mut Tx, owner: EntityId) -> Result<BTreeSet<EntityId>, Error> {
        let mut carried = BTreeSet::new();
        let Some(source) = tx.imported.source.clone() else {
            return Ok(carried);
        };
        let record = |name: PersistentNameId| -> Result<Record, Error> {
            let row = (source.get(&lineage_key(name))?).ok_or(Error::UnknownName(name))?;
            Record::decode(row.cell())
        };
        let (mut pending, mut seen, mut judged) = (Vec::new(), BTreeSet::new(), BTreeSet::new());
        for (&subject, (rows, plans)) in &self.plans {
            for (local, plan) in plans {
                let keys = parents(local.0, plan);
                if let Some(&id) = rows.get(local).filter(|_| !keys.is_empty())
                    && held(tx, id)?.is_none()
                    && let Some(name) = super::import::source_name(&source, id)?
                {
                    let parents = record(name)?.parents;
                    for key in &keys {
                        // A row under the same key may be another lineage, and
                        // a plan cannot name a successor that retired again.
                        let prior = self.prior(subject, key).ok();
                        let prior = prior.map_or(Ok(None), |id| held(tx, id))?;
                        match prior.filter(|n| parents.binary_search(n).is_ok()) {
                            None => pending.push(name),
                            Some(prior) if judged.insert(prior) => {
                                for next in record(prior)?.successors {
                                    let ended = !record(next)?.state.is_live();
                                    pending.extend(ended.then_some(name));
                                }
                            }
                            Some(_) => {}
                        }
                    }
                }
            }
        }
        let departing = self.departing.values().flat_map(BTreeMap::values);
        let mut departed: BTreeSet<_> = departing.copied().collect();
        tx.with_naming(|n| {
            while let Some(name) = pending.pop() {
                if !seen.insert(name) {
                    continue;
                }
                let mut record = record(name)?;
                let NameHolder::Entity(id) = record.state.holder() else {
                    return Err(Error::Naming("invalid emitted holder"));
                };
                if record.owner != Some(owner) {
                    return Err(Error::Naming("different emitted owner"));
                }
                if let Some(prior) = n.read(name)?
                    && !n.unobserved(&prior)?
                {
                    if prior.matches_landing(record.clone()) {
                        continue;
                    }
                    let (live, holder) = (prior.state.is_live(), prior.state.holder());
                    if prior.owner != record.owner
                        || !prior.successors.is_empty()
                        || record.state.is_live()
                        || (live && !holder.entities().iter().any(|id| departed.remove(id)))
                    {
                        return Err(Error::Naming("divergent emitted lineage"));
                    }
                    if live {
                        n.orphan(holder)?;
                        // The row is gone, so keep where the target last placed it.
                        record.scopes = prior.scopes;
                    }
                } else {
                    pending.extend(&record.parents);
                }
                pending.extend(&record.successors);
                if record.state.is_live() {
                    if n.placed(record.state.holder())?.is_none() {
                        return Err(Error::Naming("missing emitted successor"));
                    }
                    n.birth(record)?;
                    carried.insert(id);
                } else {
                    record.retired = n.clock;
                    n.write(&record)?;
                }
            }
            Ok(())
        })?;
        self.departing.retain(|_, held| {
            held.retain(|_, id| departed.contains(id));
            !held.is_empty()
        });
        Ok(carried)
    }
}
