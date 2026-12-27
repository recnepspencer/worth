//! A landed draft may have taken several commits to reach its names, so one
//! settlement of its final plans cannot repeat them. The draft's lineage is
//! followed instead, from the slots and absorptions that need it to the
//! target's frontier. It never overwrites a different evolution there.
use super::import::{slot_in, source_name, source_slot, Remap};
use super::names::Pool;
use super::{Error, Local, Settled, Tx};
use crate::naming::{
    held_by, is_lineage_row, lineage_key, LineageOp, NameHolder, NameState, Naming, Record,
};
use crate::rows::{KeptMerge, RowKey, RowSpace};
use crate::schema::{PlannedName, Schema};
mod frontier;
mod standing;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::PersistentNameId;

/// The names each name absorbed. Its own record does not list them.
type Absorbed = BTreeMap<PersistentNameId, Vec<PersistentNameId>>;

fn record(source: &RowSpace, name: PersistentNameId) -> Result<Record, Error> {
    let row = (source.get(&lineage_key(name))?).ok_or(Error::UnknownName(name))?;
    Record::decode(row.cell())
}

/// What the names of one pool led to in a draft.
#[derive(Clone, Default)]
struct Consumed {
    absorbed: Absorbed,
    /// Names that split, merged into a new name, or were born and retired.
    ended: Vec<PersistentNameId>,
}

#[derive(Clone, Default)]
pub(super) struct Drafted {
    pools: BTreeMap<(SchemaAspectId, EntityId), Consumed>,
    /// Consumed names this commit has landed. Names settle again whenever a
    /// producer read one, and landing a name again would wake it forever.
    landed: BTreeSet<PersistentNameId>,
}

impl Drafted {
    pub(super) fn read(
        keys: &BTreeSet<RowKey>,
        (target, source): (&RowSpace, &RowSpace),
        schema: &Schema,
    ) -> Result<Self, Error> {
        let mut drafted = Self::default();
        for key in keys.iter().filter(|key| is_lineage_row(key)) {
            let Some(row) = source.get(key)? else {
                continue;
            };
            let gone = Record::decode(row.cell())?;
            let (Some(owner), NameState::Retired { last_holder }) = (gone.owner, &gone.state)
            else {
                continue;
            };
            let NameHolder::Entity(id) = last_holder else {
                continue;
            };
            let Some(output) = schema.emitter(id.table()) else {
                continue;
            };
            let into = match (gone.op, &*gone.successors) {
                // A birth may come and go between two uses of one key.
                // No live successor reaches it. Carry only new roots here,
                // never retire a name the target already knows.
                (_, []) if !gone.parents.is_empty() || target.get(key)?.is_some() => continue,
                (LineageOp::Merge, &[into]) => Some(into),
                _ => None,
            };
            let consumed = drafted.pools.entry((output, owner)).or_default();
            match into {
                Some(into) if !record(source, into)?.parents.contains(&gone.name) => {
                    (consumed.absorbed.entry(into).or_default()).push(gone.name);
                }
                _ => consumed.ended.push(gone.name),
            }
        }
        Ok(drafted)
    }

    /// The pools whose names the draft consumed. A landing settles them even
    /// where it changes no row.
    pub(super) fn pools(&self) -> impl Iterator<Item = (SchemaAspectId, EntityId)> + '_ {
        self.pools.keys().copied()
    }
}

/// What one pool takes from a draft's lineage.
#[derive(Default)]
pub(super) struct Landed {
    /// Rows that have their name: no departing row is their parent.
    pub(super) rows: BTreeSet<EntityId>,
    /// Merges the draft had settled under the plan that still stands.
    pub(super) merges: BTreeMap<EntityId, KeptMerge>,
    /// Names that ended here as they did in the draft.
    ended: BTreeSet<PersistentNameId>,
}

struct Landing<'a> {
    from: &'a Remap,
    source: &'a RowSpace,
    owner: EntityId,
    absorbed: Absorbed,
    /// The row that holds each name which absorbed others.
    keepers: BTreeMap<PersistentNameId, EntityId>,
    /// Keepers the draft holds whose row does not stand here.
    fallen: BTreeSet<PersistentNameId>,
    departed: BTreeSet<EntityId>,
    pending: Vec<PersistentNameId>,
    landed: Landed,
}

impl Pool {
    /// Lands the lineage an adopted or merged head gave this pool's rows.
    pub(super) fn carry(
        &mut self,
        tx: &mut Tx,
        key: (SchemaAspectId, EntityId),
        settled: &Settled,
    ) -> Result<Landed, Error> {
        let mut from = std::mem::take(&mut tx.imported);
        let landed = match &from.source {
            Some(source) => tx.with_naming(|n| self.follow(n, (&from, source), key, settled)),
            None => Ok(Landed::default()),
        };
        if let Ok(landed) = &landed {
            from.drafted.landed.extend(&landed.ended);
        }
        tx.imported = from;
        landed
    }

    fn follow(
        &mut self,
        n: &mut Naming<'_>,
        (from, source): (&Remap, &RowSpace),
        (output, owner): (SchemaAspectId, EntityId),
        settled: &Settled,
    ) -> Result<Landed, Error> {
        let departing = self.departing.values().flat_map(BTreeMap::values);
        let mut landing = Landing {
            from,
            source,
            owner,
            absorbed: BTreeMap::new(),
            keepers: BTreeMap::new(),
            fallen: BTreeSet::new(),
            departed: departing.copied().collect(),
            pending: Vec::new(),
            landed: Landed::default(),
        };
        if let Some(consumed) = from.drafted.pools.get(&(output, owner)) {
            for (name, gone) in &consumed.absorbed {
                landing.absorption(n, output, *name, gone)?;
            }
            for &name in &consumed.ended {
                if landing.lost(n, name)? {
                    landing.pending.push(name);
                }
            }
        }
        self.unsettled(n, &mut landing, (output, settled))?;
        landing.walk(n)?;
        self.part(|id| landing.departed.contains(id));
        Ok(landing.landed)
    }

    /// Finds the rows whose name only the draft's lineage can give.
    fn unsettled(
        &self,
        n: &mut Naming<'_>,
        landing: &mut Landing<'_>,
        (output, settled): (SchemaAspectId, &Settled),
    ) -> Result<(), Error> {
        let mut judged = BTreeSet::new();
        for (&subject, set) in &self.plans {
            let (rows, plans) = (&set.rows, &set.plans);
            for (local, &id) in rows {
                // A delayed birth has no parents to follow in the draft.
                if set
                    .renewals
                    .as_ref()
                    .is_some_and(|w| w.rows.names.contains_key(local))
                {
                    continue;
                }
                let named = n.schema.disclosed_output(id.table());
                let Some(origin) = landing.from.origin(id).filter(|_| named) else {
                    continue;
                };
                let Some(name) = source_name(landing.source, origin)? else {
                    continue;
                };
                let held = held_by(n.rows, NameHolder::Entity(id))?;
                match plans.get(local) {
                    Some(PlannedName::MergeKeeping(keeper, absorbed)) => {
                        if let Some((at, slot)) = source_slot(landing.source, (origin, output))?
                            && let Some(merge) = slot.settled.filter(|m| m.states(keeper, absorbed))
                            && settled.get(&id).is_none_or(|here| here.merge != merge)
                        {
                            let draft = (landing.from, landing.source, at);
                            set.check_inputs(local, keeper, absorbed, Some(draft))?;
                            landing.settle(name, id, merge);
                        }
                    }
                    _ if held.is_some() => {}
                    // The draft named this row in a commit before its last.
                    None => landing.pending.push(name),
                    Some(plan) => {
                        let keys = plan.parents(local.0);
                        self.inherits(n, landing, &mut judged, (subject, &keys), name)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Seeds `name` unless the rows now leaving under `keys` can parent it.
    /// A row under the same key may be another lineage, and a plan cannot
    /// name a successor that retired again, nor what its parent absorbed.
    fn inherits(
        &self,
        n: &mut Naming<'_>,
        landing: &mut Landing<'_>,
        judged: &mut BTreeSet<PersistentNameId>,
        (subject, keys): (EntityId, &[Local]),
        name: PersistentNameId,
    ) -> Result<(), Error> {
        let parents = landing.record(name)?.parents;
        for key in keys {
            let prior = match self.prior(subject, key) {
                Ok(id) => held_by(n.rows, NameHolder::Entity(id))?,
                Err(_) => None,
            };
            let Some(prior) = prior.filter(|n| parents.binary_search(n).is_ok()) else {
                landing.pending.push(name);
                continue;
            };
            if !judged.insert(prior) {
                continue;
            }
            let absorbed = landing.absorbed.get(&prior);
            let mut lost = absorbed.is_some_and(|gone| !gone.is_empty());
            for next in landing.record(prior)?.successors {
                lost |= !landing.record(next)?.state.is_live();
            }
            landing.pending.extend(lost.then_some(name));
        }
        Ok(())
    }
}

impl Landing<'_> {
    /// The draft's record of `name`, on the row its holder is here.
    fn record(&self, name: PersistentNameId) -> Result<Record, Error> {
        let mut record = record(self.source, name)?;
        record.state = match record.state {
            NameState::Live { holder } => NameState::Live {
                holder: self.local(holder),
            },
            NameState::Retired { last_holder } => NameState::Retired {
                last_holder: self.local(last_holder),
            },
        };
        Ok(record)
    }

    fn local(&self, holder: NameHolder) -> NameHolder {
        match holder {
            NameHolder::Entity(id) => NameHolder::Entity(self.from.id(id)),
            NameHolder::Relation(_) | NameHolder::Group => holder,
        }
    }

    fn leaving(&self, holder: NameHolder) -> bool {
        (holder.entities().iter()).any(|id| self.departed.contains(id))
    }

    /// The target's record of `name`, unless it must not tell of one.
    fn prior(n: &mut Naming<'_>, name: PersistentNameId) -> Result<Option<Record>, Error> {
        Ok(match n.read(name)? {
            Some(prior) if n.unobserved(&prior)? => None,
            prior => prior,
        })
    }

    /// Whether the target still holds `name` where the draft found it, as a
    /// side chosen for a conflict may. The draft's change to it is dropped.
    /// A row that left its slot and returned in another was moved instead.
    fn kept(&self, n: &mut Naming<'_>, name: PersistentNameId) -> Result<bool, Error> {
        let prior = Self::prior(n, name)?.map(|prior| prior.state);
        let Some(state @ NameState::Live { holder }) = prior else {
            return Ok(false);
        };
        if self.leaving(holder) {
            return Ok(false);
        }
        for base in &self.from.bases {
            if let Some(row) = base.get(&lineage_key(name))?
                && Record::decode(row.cell())?.state == state
                && Self::in_place(n, base, holder)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether the row of `holder` has the slot here that it has in `base`.
    fn in_place(n: &mut Naming<'_>, base: &RowSpace, holder: NameHolder) -> Result<bool, Error> {
        let NameHolder::Entity(id) = holder else {
            return Ok(true);
        };
        let Some(output) = n.schema.emitter(id.table()) else {
            return Ok(true);
        };
        let here = slot_in(|key| n.rows.get(key), (id, output))?;
        let there = source_slot(base, (id, output))?;
        let [here, there] = [here, there].map(|slot| slot.map(|(at, slot)| (at, slot.key)));
        Ok(here.is_some() && here == there)
    }

    /// Seeds `name` if any of the names in `gone`, which it absorbed in the
    /// draft, still has to land. It may have left the draft again since: what
    /// it absorbed leads to it all the same, should it return.
    fn absorption(
        &mut self,
        n: &mut Naming<'_>,
        output: SchemaAspectId,
        name: PersistentNameId,
        gone: &[PersistentNameId],
    ) -> Result<(), Error> {
        let mut edges = Vec::new();
        for &absorbed in gone {
            if !self.from.drafted.landed.contains(&absorbed) && !self.kept(n, absorbed)? {
                edges.push(absorbed);
            }
        }
        let lands = !edges.is_empty();
        self.absorbed.insert(name, edges);
        let state = self.record(name)?.state;
        let NameHolder::Entity(id) = state.holder() else {
            return Ok(());
        };
        if n.schema.emitter(id.table()) != Some(output) {
            return Ok(());
        }
        if !state.is_live() {
            if !self.lost(n, name)? {
                return Ok(());
            }
        } else if !self.leaving(state.holder()) && n.placed(state.holder())?.is_some() {
            self.keepers.insert(name, id);
        } else {
            // A side chosen for a conflict may have dropped the row, and
            // then what the target made of the name stands.
            let free = Self::prior(n, name)?.is_none_or(|prior| {
                let gone = !prior.state.is_live() || self.leaving(prior.state.holder());
                gone && prior.owner == Some(self.owner) && prior.successors.is_empty()
            });
            if !free {
                return Ok(());
            }
            self.fallen.insert(name);
        }
        self.pending.extend(lands.then_some(name));
        Ok(())
    }

    /// Whether all that the retired `name` led to has left the draft too. A
    /// live name would land what came before it, and a name a conflict kept
    /// leaves the whole lineage unlanded.
    fn lost(&self, n: &mut Naming<'_>, name: PersistentNameId) -> Result<bool, Error> {
        let (mut next, mut seen) = (vec![name], BTreeSet::from([name]));
        while let Some(name) = next.pop() {
            let record = self.record(name)?;
            if record.state.is_live() || self.kept(n, name)? {
                return Ok(false);
            }
            let born = Self::prior(n, name)?.is_none();
            let before = record.parents.into_iter().filter(|_| born);
            next.extend((record.successors.into_iter().chain(before)).filter(|&n| seen.insert(n)));
        }
        Ok(true)
    }

    /// The draft settled `merge` in the slot of `id` as its plan still says.
    fn settle(&mut self, name: PersistentNameId, id: EntityId, merge: KeptMerge) {
        let gone = self.absorbed.entry(name).or_default();
        gone.extend(merge.absorbed.values());
        self.fallen.remove(&name);
        self.keepers.insert(name, id);
        self.pending.push(name);
        self.landed.merges.insert(id, merge);
    }
}
