//! Plan against the departing set before releasing any of its holders.
//! Keys are table-local. No callback can consume another subject's name.
use super::{Error, Owned, Tx};
use crate::naming::{
    grammar_of, held_by, Discriminator, LineageOp, MergePosture, NameHolder, NameInput, NameKind,
    NameSpec, NamingBatch, OfEntity, PersistentName,
};
use crate::schema::{Local, PlannedName};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::EntityId;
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

fn consume(
    tx: &mut Tx,
    old: &Owned,
    prior: &Local,
    used: &mut BTreeSet<EntityId>,
) -> Result<PersistentNameId, Error> {
    let id = *old.get(prior).ok_or(Error::Naming("missing prior key"))?;
    if !used.insert(id) {
        return Err(Error::Naming("a prior holder was consumed twice"));
    }
    held_by(&mut tx.rows, NameHolder::Entity(id))?.ok_or(Error::Naming("the prior row has no name"))
}

pub(super) fn apply(
    tx: &mut Tx,
    old: &Owned,
    current: &Owned,
    plans: &BTreeMap<Local, PlannedName>,
) -> Result<(), Error> {
    if plans.is_empty() && old.is_empty() {
        return Ok(());
    }
    let mut batch = NamingBatch::<OfEntity>::new();
    let mut splits: BTreeMap<Local, Vec<(SplitKey, EntityId)>> = BTreeMap::new();
    let mut used = BTreeSet::new();
    for (local, plan) in plans {
        let id = *current
            .get(local)
            .ok_or(Error::Naming("missing named slot"))?;
        let held = held_by(&mut tx.rows, NameHolder::Entity(id))?;
        match plan {
            PlannedName::Birth(scheme, occurrence) => {
                let spec = NameSpec::new(*scheme, occurrence.as_bytes());
                if let Some(name) = held {
                    if grammar_of(OfEntity::TAG, &spec).mint() != name {
                        return Err(Error::Naming("a surviving key cannot change its birth"));
                    }
                } else {
                    batch.birth(id, spec);
                }
            }
            PlannedName::Split(parent, side) => {
                let prior = (local.0, parent.clone());
                if let Some(name) = held {
                    let record = tx.with_naming(|n| n.record(name))?;
                    if record.discriminator != Discriminator::Typed(side.clone())
                        || old.contains_key(&prior)
                    {
                        return Err(Error::Naming("split needs fresh holders"));
                    }
                } else {
                    splits.entry(prior).or_default().push((side.clone(), id));
                }
            }
            PlannedName::Retire => {
                if let Some(name) = held {
                    batch.retire(input(name));
                }
            }
            PlannedName::Merge(keys) => {
                if let Some(name) = held {
                    let record = tx.with_naming(|n| n.record(name))?;
                    if record.op != LineageOp::Merge
                        || record.parents.len() != keys.len()
                        || keys
                            .iter()
                            .any(|key| old.contains_key(&(local.0, key.clone())))
                    {
                        return Err(Error::Naming("merge needs a fresh holder"));
                    }
                } else {
                    if keys.len() < 2 {
                        return Err(Error::Naming("merge needs distinct inputs"));
                    }
                    let mut parents = Vec::new();
                    let mut scheme = None;
                    for key in keys {
                        let name = consume(tx, old, &(local.0, key.clone()), &mut used)?;
                        let next = tx.with_naming(|n| n.record(name))?.scheme;
                        if scheme.replace(next).is_some_and(|s| s != next) {
                            return Err(Error::Naming("merge needs a single scheme"));
                        }
                        parents.push(input(name));
                    }
                    batch.merge(&parents, MergePosture::MintNew, id);
                }
            }
        }
    }
    for (prior, parts) in splits {
        let mut labels = BTreeSet::new();
        if parts.len() < 2
            || parts
                .iter()
                .any(|(label, _)| !labels.insert((&label.context, &label.column)))
        {
            return Err(Error::Naming("split requires distinct sides"));
        }
        let parent = consume(tx, old, &prior, &mut used)?;
        batch.split_emitted(input(parent), parts);
    }
    for id in old.values() {
        if !used.contains(id)
            && let Some(name) = held_by(&mut tx.rows, NameHolder::Entity(*id))?
        {
            batch.retire(input(name));
        }
    }
    tx.with_naming(|n| batch.apply_emitted(n))
}

/// An adopted head may already have retired a split or merge input.
/// Follow only the selected slots' lineage, stopping at the target frontier.
/// Never overwrite a different evolution or borrow another writer's holder.
pub(super) fn carry(
    tx: &mut Tx,
    owner: EntityId,
    old: &mut Owned,
    current: &Owned,
    plans: &BTreeMap<Local, PlannedName>,
) -> Result<(), Error> {
    use crate::naming::{lineage_key, Record};
    let Some(source) = tx.imported.source.clone() else {
        return Ok(());
    };
    let mut pending = Vec::new();
    for (local, plan) in plans {
        let missing = |key: &worth_value::InlineBytes| !old.contains_key(&(local.0, key.clone()));
        if match plan {
            PlannedName::Split(key, _) => missing(key),
            PlannedName::Merge(keys) => keys.iter().any(missing),
            PlannedName::Birth(..) | PlannedName::Retire => false,
        } && let Some(&id) = current.get(local)
            && held_by(&mut tx.rows, NameHolder::Entity(id))?.is_none()
        {
            pending.extend(super::import::source_name(&source, id)?);
        }
    }
    if pending.is_empty() {
        return Ok(());
    }
    let mut departed: BTreeSet<_> = old.values().copied().collect();
    let kept: BTreeSet<_> = current.values().copied().collect();
    let mut seen = BTreeSet::new();
    tx.with_naming(|n| {
        while let Some(name) = pending.pop() {
            if !seen.insert(name) {
                continue;
            }
            let row = source
                .get(&lineage_key(name))?
                .ok_or(Error::UnknownName(name))?;
            let mut record = Record::decode(row.cell())?;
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
                if prior.owner != record.owner
                    || prior.state.holder() != record.state.holder()
                    || !prior.successors.is_empty()
                    || record.state.is_live()
                    || (prior.state.is_live() && !departed.remove(&id))
                {
                    return Err(Error::Naming("divergent emitted lineage"));
                }
                if prior.state.is_live() {
                    n.orphan(prior.state.holder())?;
                }
            } else {
                pending.extend(&record.parents);
            }
            pending.extend(&record.successors);
            if record.state.is_live() {
                if !kept.contains(&id) {
                    return Err(Error::Naming("missing emitted successor"));
                }
                n.birth(record)?;
            } else {
                record.retired = n.clock;
                n.write(&record)?;
            }
        }
        old.retain(|_, id| departed.contains(id));
        Ok(())
    })
}
