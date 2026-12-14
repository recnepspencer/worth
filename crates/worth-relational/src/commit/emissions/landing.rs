//! A landed draft may have taken several commits to reach its names, so one
//! settlement of its final plans cannot repeat them. The draft's lineage is
//! followed instead, from the slots that need it to the target's frontier.
use super::import::source_name;
use super::names::{held, parents, Pool};
use super::{Error, Tx};
use crate::naming::{
    is_lineage_row, lineage_key, LineageOp, NameHolder, NameState, Naming, Record,
};
use crate::rows::{locate, RowKey, RowSpace};
use crate::schema::PlannedName;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId};
use worth_value::PersistentNameId;

/// The names each name absorbed. Its own record does not list them.
type Absorbed = BTreeMap<PersistentNameId, Vec<PersistentNameId>>;

fn record(source: &RowSpace, name: PersistentNameId) -> Result<Record, Error> {
    let row = (source.get(&lineage_key(name))?).ok_or(Error::UnknownName(name))?;
    Record::decode(row.cell())
}

/// What the changed lineage rows of a draft state.
#[derive(Default)]
pub(super) struct Drafted {
    /// What each name absorbed, by disclosure owner.
    absorbed: BTreeMap<EntityId, Absorbed>,
    live: BTreeSet<PersistentNameId>,
}

impl Drafted {
    pub(super) fn read(keys: &BTreeSet<RowKey>, source: &RowSpace) -> Result<Self, Error> {
        let mut drafted = Self::default();
        for key in keys.iter().filter(|key| is_lineage_row(key)) {
            let Some(row) = source.get(key)? else {
                continue;
            };
            let named = Record::decode(row.cell())?;
            if named.state.is_live() {
                drafted.live.insert(named.name);
            } else if let (Some(owner), LineageOp::Merge, [into]) =
                (named.owner, named.op, &*named.successors)
                && !record(source, *into)?.parents.contains(&named.name)
            {
                let absorbed = drafted.absorbed.entry(owner).or_default();
                absorbed.entry(*into).or_default().push(named.name);
            }
        }
        Ok(drafted)
    }
}

/// Whether the target left `name` where a landing may still retire it.
fn free(
    n: &mut Naming<'_>,
    name: PersistentNameId,
    departed: &BTreeSet<EntityId>,
) -> Result<bool, Error> {
    Ok(match n.read(name)? {
        Some(prior) if !n.unobserved(&prior)? => match prior.state {
            NameState::Live { holder } => holder.entities().iter().any(|id| departed.contains(id)),
            NameState::Retired { .. } => prior.successors.is_empty(),
        },
        Some(_) | None => true,
    })
}

/// Brings back a name the draft gave again after the target retired it.
fn restored(n: &mut Naming<'_>, drafted: Record) -> Result<bool, Error> {
    let Some(prior) = n.read(drafted.name)? else {
        return Ok(false);
    };
    if n.unobserved(&prior)? || prior.state.is_live() || !prior.successors.is_empty() {
        return Ok(false);
    }
    n.birth(drafted)?;
    Ok(true)
}

impl Pool {
    /// An adopted head may already have retired a split or merge input.
    /// Follow only the selected slots' lineage to the target frontier. Answers the rows it named.
    /// Never overwrite a different evolution or borrow another writer's holder.
    pub(super) fn carry(
        &mut self,
        tx: &mut Tx,
        (output, owner): (SchemaAspectId, EntityId),
    ) -> Result<BTreeSet<EntityId>, Error> {
        let mut carried = BTreeSet::new();
        let Some(source) = tx.imported.source.clone() else {
            return Ok(carried);
        };
        let absorbed = (tx.imported.drafted.absorbed.get(&owner).cloned()).unwrap_or_default();
        let (mut pending, mut seen, mut judged) = (Vec::new(), BTreeSet::new(), BTreeSet::new());
        let mut keeping = BTreeSet::new();
        for (&subject, (rows, plans)) in &self.plans {
            for (local, &id) in rows {
                let Some(plan) = plans.get(local) else {
                    // The draft named this row in a commit before its last.
                    if tx.schema.disclosed_output(id.table())
                        && held(tx, id)?.is_none()
                        && let Some(name) = source_name(&source, id)?
                        && tx.imported.drafted.live.contains(&name)
                    {
                        let drafted = record(&source, name)?;
                        if tx.with_naming(|n| restored(n, drafted))? {
                            carried.insert(id);
                        } else if tx.with_naming(|n| free(n, name, &BTreeSet::new()))? {
                            pending.push(name);
                        }
                    }
                    continue;
                };
                let keys = parents(local.0, plan);
                if keys.is_empty() {
                    continue;
                }
                let name = held(tx, id)?;
                if matches!(plan, PlannedName::MergeKeeping(..)) {
                    keeping.insert(id);
                    // The draft settled this merge before it began, so a row
                    // it dropped under an absorbed key since is not absorbed.
                    if let Some(name) = name.filter(|name| !absorbed.contains_key(name))
                        && source_name(&source, id)? == Some(name)
                        && record(&source, name)?.op == LineageOp::Merge
                        && tx.with_naming(|n| n.record(name))?.op == LineageOp::Merge
                    {
                        carried.insert(id);
                    }
                }
                if name.is_none()
                    && let Some(name) = source_name(&source, id)?
                {
                    let parents = record(&source, name)?.parents;
                    for key in &keys {
                        // A row under the same key may be another lineage, and
                        // a plan cannot name a successor that retired again,
                        // nor what its parent absorbed before.
                        let prior = self.prior(subject, key).ok();
                        let prior = prior.map_or(Ok(None), |id| held(tx, id))?;
                        match prior.filter(|n| parents.binary_search(n).is_ok()) {
                            None => pending.push(name),
                            Some(prior) if judged.insert(prior) => {
                                pending.extend(absorbed.contains_key(&prior).then_some(name));
                                for next in record(&source, prior)?.successors {
                                    let ended = !record(&source, next)?.state.is_live();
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
        let mut keepers = BTreeMap::new();
        for (&name, gone) in &absorbed {
            let NameState::Live {
                holder: NameHolder::Entity(id),
            } = record(&source, name)?.state
            else {
                continue;
            };
            let id = tx.imported.id(id);
            keepers.insert(name, id);
            if tx.schema.emitter(id.table()) != Some(output)
                || departed.contains(&id)
                || locate(&mut tx.rows, id)?.is_none()
            {
                continue;
            }
            // A later plan need not name the merge. It then lands only if the
            // target still can: a conflict may have kept a row it absorbed.
            let lands = keeping.contains(&id)
                || tx.with_naming(|n| {
                    let holder = NameHolder::Entity(id);
                    let stays =
                        (n.read(name)?).is_some_and(|p| p.state == NameState::Live { holder });
                    let stays = stays || free(n, name, &departed)?;
                    (gone.iter()).try_fold(stays, |all, &name| {
                        Ok::<_, Error>(all && free(n, name, &departed)?)
                    })
                })?;
            pending.extend(lands.then_some(name));
        }
        tx.with_naming(|n| {
            while let Some(name) = pending.pop() {
                if !seen.insert(name) {
                    continue;
                }
                pending.extend(absorbed.get(&name).into_iter().flatten());
                let mut record = record(&source, name)?;
                let NameHolder::Entity(id) = record.state.holder() else {
                    return Err(Error::Naming("invalid emitted holder"));
                };
                if record.owner != Some(owner) {
                    return Err(Error::Naming("different emitted owner"));
                }
                if let Some(prior) = n.read(name)?
                    && !n.unobserved(&prior)?
                {
                    let (live, holder) = (prior.state.is_live(), prior.state.holder());
                    if let Some(&id) = keepers.get(&name) {
                        let next = NameHolder::Entity(id);
                        if !live {
                            // The draft restored the name before it absorbed any.
                            record.state = NameState::Live { holder };
                            n.birth(record)?;
                        } else if prior.owner != record.owner
                            || (holder != next
                                && !holder.entities().iter().any(|id| departed.remove(id)))
                        {
                            return Err(Error::Naming("divergent emitted lineage"));
                        }
                        if n.placed(next)?.is_none() {
                            return Err(Error::Naming("missing emitted successor"));
                        }
                        n.keep(name, vec![holder], next)?;
                        carried.insert(id);
                        continue;
                    }
                    if prior.matches_landing(record.clone()) {
                        continue;
                    }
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
        self.part(|id| departed.contains(id));
        Ok(carried)
    }
}
