//! Names settle once for each writer and disclosure owner, after every
//! subject has its final rows, so no subject order decides a lineage and
//! a split or merge may spread over sibling subjects. A departed row's
//! name stays on its holder until then. Local keys are unique only within
//! a subject: a parent key means the subject's own departing row first.
use super::{Emissions, Error, Local, Owned, Pending, Tx};
use crate::naming::{
    grammar_of, held_by, Discriminator, LineageOp, MergePosture, NameHolder, NameInput, NameKind,
    NameSpec, NamingBatch, OfEntity, PersistentName,
};
use crate::rows::RowKey;
use crate::schema::PlannedName;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::EntityId;
use worth_schema::SplitKey;
use worth_value::{InlineBytes, PersistentNameId};

pub(super) fn restored(tx: &mut Tx, plan: Option<&PlannedName>) -> Result<Option<EntityId>, Error> {
    match plan {
        Some(PlannedName::Birth(s, key)) => tx.retired_holder(&NameSpec::new(*s, key.as_bytes())),
        _ => Ok(None),
    }
}

fn input(name: PersistentNameId) -> NameInput<OfEntity> {
    NameInput::Existing(PersistentName::minted(name))
}

pub(super) fn held(tx: &mut Tx, id: EntityId) -> Result<Option<PersistentNameId>, Error> {
    held_by(&mut tx.rows, NameHolder::Entity(id))
}

/// Whether the row `name` in the slot `local` may settle under `plan`.
pub(super) fn continues(
    tx: &mut Tx,
    name: PersistentNameId,
    local: &Local,
    plan: &PlannedName,
) -> Result<bool, Error> {
    Ok(match plan {
        PlannedName::Retire => true,
        PlannedName::Birth(scheme, occurrence) => {
            let spec = NameSpec::new(*scheme, occurrence.as_bytes());
            name == grammar_of(OfEntity::TAG, &spec).mint()
        }
        PlannedName::Split(_, side) => {
            let record = tx.with_naming(|n| n.record(name))?;
            record.discriminator == Discriminator::Typed(side.clone())
        }
        PlannedName::Merge(keys) => {
            let record = tx.with_naming(|n| n.record(name))?;
            (record.op, record.parents.len()) == (LineageOp::Merge, keys.len())
        }
        // The keeper lists nothing it absorbed.
        PlannedName::MergeKeeping(keeper, _) => {
            *keeper == local.1 || tx.with_naming(|n| n.record(name))?.op == LineageOp::Merge
        }
    })
}

/// The rows a plan's name comes from.
pub(super) fn parents(table: u32, plan: &PlannedName) -> Vec<Local> {
    match plan {
        PlannedName::Birth(..) | PlannedName::Retire => Vec::new(),
        PlannedName::Split(key, _) => vec![(table, key.clone())],
        PlannedName::Merge(keys) => keys.iter().map(|key| (table, key.clone())).collect(),
        PlannedName::MergeKeeping(keeper, absorbed) => std::iter::once(keeper)
            .chain(absorbed)
            .map(|key| (table, key.clone()))
            .collect(),
    }
}

/// Takes the name of a departing row, or of the row a merge keeps, once.
fn consume(
    tx: &mut Tx,
    used: &mut BTreeSet<EntityId>,
    id: EntityId,
) -> Result<PersistentNameId, Error> {
    if !used.insert(id) {
        return Err(Error::Naming("a prior holder was consumed twice"));
    }
    held(tx, id)?.ok_or(Error::Naming("the prior row has no name"))
}

/// The names of the rows one merge joins, which must share a scheme.
fn joined(
    tx: &mut Tx,
    used: &mut BTreeSet<EntityId>,
    holders: Vec<EntityId>,
) -> Result<Vec<NameInput<OfEntity>>, Error> {
    let (mut names, mut scheme) = (Vec::new(), None);
    for holder in holders {
        let name = consume(tx, used, holder)?;
        let next = tx.with_naming(|n| n.record(name))?.scheme;
        if scheme.replace(next).is_some_and(|s| s != next) {
            return Err(Error::Naming("merge needs a single scheme"));
        }
        names.push(input(name));
    }
    Ok(names)
}

/// The subjects of one writer that share a disclosure owner.
#[derive(Default)]
pub(super) struct Pool {
    /// The departing row each subject held under a key.
    pub(super) departing: BTreeMap<Local, BTreeMap<EntityId, EntityId>>,
    /// Each subject's rows and their names, as its last wave left them.
    pub(super) plans: BTreeMap<EntityId, (Owned, BTreeMap<Local, PlannedName>)>,
}

impl Pending {
    pub(super) fn plan(&mut self, writer: RowKey, owner: EntityId, rows: Owned, plan: &Emissions) {
        let pool = self.pools.entry((writer.aspect(), owner)).or_default();
        (pool.plans).insert(writer.entity(), (rows, plan.names.clone()));
    }

    pub(in crate::commit) fn settle(&mut self, tx: &mut Tx) -> Result<(), Error> {
        if !self.lent.is_empty() {
            return Err(Error::Schema("emitted identity already exists"));
        }
        self.fresh.clear();
        let mut pools = std::mem::take(&mut self.pools);
        let plans = pools.values().flat_map(|pool| pool.plans.values());
        let live = plans.flat_map(|(rows, _)| rows.values().copied());
        let live: BTreeSet<_> = live.collect();
        for (&key, pool) in &mut pools {
            // A row that returned keeps its name, whatever its plan states.
            pool.part(|id| !live.contains(id));
            let carried = pool.carry(tx, key)?;
            pool.apply(tx, &carried)?;
        }
        Ok(())
    }
}

impl Pool {
    /// Keeps only the departing rows that `gone` accepts.
    pub(super) fn part(&mut self, gone: impl Fn(&EntityId) -> bool) {
        self.departing.retain(|_, held| {
            held.retain(|_, id| gone(id));
            !held.is_empty()
        });
    }

    pub(super) fn prior(&self, subject: EntityId, prior: &Local) -> Result<EntityId, Error> {
        let held = (self.departing.get(prior)).ok_or(Error::Naming("missing prior key"))?;
        let only = held.values().next().filter(|_| held.len() == 1);
        (held.get(&subject).or(only).copied()).ok_or(Error::Naming("ambiguous prior key"))
    }

    /// The rows a merge into `id` joins, the one whose name stays first. A row
    /// that holds the kept name absorbs the others in place, and any other
    /// must hold none. None once the merge has settled.
    fn keeping(
        &self,
        tx: &mut Tx,
        (subject, id): (EntityId, EntityId),
        local: &Local,
        (keeper, absorbed): (&InlineBytes, &BTreeSet<InlineBytes>),
    ) -> Result<Option<Vec<EntityId>>, Error> {
        if absorbed.is_empty() || absorbed.contains(keeper) {
            return Err(Error::Naming("merge needs distinct inputs"));
        }
        let name = held(tx, id)?;
        let in_place = name.is_some() && *keeper == local.1;
        let at = |key: &InlineBytes| (local.0, key.clone());
        if let Some(name) = name {
            let others = || absorbed.iter().chain((!in_place).then_some(keeper));
            let settled = !others().any(|key| self.departing.contains_key(&at(key)))
                && tx.with_naming(|n| n.record(name))?.op == LineageOp::Merge;
            if settled {
                let (rows, _) = (self.plans.get(&subject)).ok_or(Error::Naming("missing set"))?;
                if others().any(|key| rows.contains_key(&at(key))) {
                    return Err(Error::Naming("a merged row is still in the set"));
                }
                return Ok(None);
            }
            if !in_place {
                return Err(Error::Naming("merge needs a fresh holder"));
            }
        }
        let kept = match in_place {
            true => id,
            false => self.prior(subject, &at(keeper))?,
        };
        let others = absorbed.iter().map(|key| self.prior(subject, &at(key)));
        std::iter::once(Ok(kept))
            .chain(others)
            .collect::<Result<_, _>>()
            .map(Some)
    }

    /// A `carried` row has its name: no departing row is its parent.
    fn apply(&self, tx: &mut Tx, carried: &BTreeSet<EntityId>) -> Result<(), Error> {
        // Retired names land first, so another row can continue a birth.
        let (mut retired, mut batch) = (Vec::new(), NamingBatch::<OfEntity>::new());
        let mut splits: BTreeMap<EntityId, Vec<(SplitKey, EntityId)>> = BTreeMap::new();
        let mut used = BTreeSet::new();
        for (&subject, (rows, plans)) in &self.plans {
            for (local, plan) in plans {
                let id = *(rows.get(local)).ok_or(Error::Naming("missing named slot"))?;
                let parents = parents(local.0, plan);
                let mut gone = parents.iter().filter_map(|key| self.departing.get(key));
                let departs = !carried.contains(&id) && gone.any(|h| h.contains_key(&subject));
                match (plan, held(tx, id)?) {
                    (PlannedName::Birth(scheme, occurrence), None) => {
                        batch.birth(id, NameSpec::new(*scheme, occurrence.as_bytes()));
                    }
                    (PlannedName::Birth(..), Some(_)) => {
                        let name = consume(tx, &mut used, id)?;
                        if !continues(tx, name, local, plan)? {
                            return Err(Error::Naming("a surviving key cannot change its birth"));
                        }
                    }
                    (PlannedName::Retire, _) => retired.push(id),
                    (PlannedName::Split(..), Some(name)) => {
                        if departs || !continues(tx, name, local, plan)? {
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
                        if departs || !continues(tx, name, local, plan)? {
                            return Err(Error::Naming("merge needs a fresh holder"));
                        }
                    }
                    (PlannedName::Merge(_), None) if parents.len() < 2 => {
                        return Err(Error::Naming("merge needs distinct inputs"));
                    }
                    (PlannedName::Merge(_), None) => {
                        let priors = parents.iter().map(|key| self.prior(subject, key));
                        let names = joined(tx, &mut used, priors.collect::<Result<_, _>>()?)?;
                        batch.merge(&names, MergePosture::MintNew, id);
                    }
                    (PlannedName::MergeKeeping(..), _) if carried.contains(&id) => {}
                    (PlannedName::MergeKeeping(keeper, absorbed), _) => {
                        let plan = (keeper, absorbed);
                        if let Some(holders) = self.keeping(tx, (subject, id), local, plan)? {
                            let names = joined(tx, &mut used, holders)?;
                            if let &[kept, ..] = names.as_slice() {
                                batch.merge(&names, MergePosture::KeepParent(kept), id);
                            }
                        }
                    }
                }
            }
        }
        for (prior, parts) in splits {
            let labels = parts.iter().map(|(side, _)| (&side.context, &side.column));
            if parts.len() < 2 || labels.collect::<BTreeSet<_>>().len() != parts.len() {
                return Err(Error::Naming("split requires distinct sides"));
            }
            batch.split_emitted(input(consume(tx, &mut used, prior)?), parts);
        }
        retired.extend(self.departing.values().flat_map(BTreeMap::values));
        for id in retired.into_iter().filter(|id| !used.contains(id)) {
            if let Some(name) = held(tx, id)? {
                tx.with_naming(|n| n.retire(name))?;
            }
        }
        tx.with_naming(|n| batch.apply_emitted(n))
    }
}
