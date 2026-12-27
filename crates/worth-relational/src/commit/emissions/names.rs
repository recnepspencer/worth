//! Names settle once for each writer and disclosure owner, after every
//! subject has its final rows, so no subject order decides a lineage and
//! a split or merge may spread over sibling subjects. A departed row's
//! name stays on its holder until then. Local keys are unique only within
//! a subject: a parent key means the subject's own departing row first.
use super::landing::Landed;
use super::{Emissions, Error, Local, Owned, Pending, Settled, Tx};
use crate::naming::{
    grammar_of, held_by, Discriminator, MergePosture, NameHolder, NameInput, NameKind, NameSpec,
    NamingBatch, OfEntity, PersistentName,
};
use crate::rows::{ownership, KeptMerge, OwnershipRow, RowKey};
use crate::schema::{Occurrence, PlannedName};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{derive, Domain, EntityId, SchemaAspectId};
use worth_schema::SplitKey;
use worth_value::{InlineBytes, PersistentNameId};

impl Occurrence {
    /// Read the same lineage that the birth will settle against. In a
    /// merge that includes consumption imported by the pool's carry.
    pub(super) fn spec(
        &self,
        tx: &mut Tx,
        subject: EntityId,
        scheme: u32,
    ) -> Result<NameSpec, Error> {
        let occurrence = match self {
            Self::Authored(key) => return Ok(NameSpec::new(scheme, key.as_bytes())),
            Self::Renewable(key) => key.as_bytes(),
        };
        let owner = super::boundary::owner_of(tx, subject)?;
        let scope = crate::rows::require(&mut tx.rows, subject)?.scope;
        // Separate framed fields make ordinary occurrences disjoint. Only
        // authored data and the scope qualify the root, never allocated ids.
        let digest = derive(
            Domain::Occurrence,
            &[&scope.get().to_le_bytes(), occurrence],
        );
        let spec = |ordinal| NameSpec::from_digest(scheme, digest).discriminator(ordinal);
        let mut consumed = |ordinal| {
            tx.with_naming(|n| {
                let Some(record) = n.read(birth_name(&spec(ordinal)))? else {
                    return Ok(false);
                };
                Ok(record.owner == Some(owner)
                    && record.scopes == [scope]
                    && !record.successors.is_empty()
                    && !n.unobserved(&record)?
                    && n.is_disclosed(&record)?)
            })
        };
        // Consumption is permanent. Bracket the end of the consumed prefix,
        // then bisect, without walking the history of earlier incarnations.
        if !consumed(0)? {
            return Ok(spec(0));
        }
        let (mut lo, mut hi) = (0, 1_u64);
        while consumed(hi)? {
            lo = hi;
            hi = hi
                .checked_mul(2)
                .ok_or(Error::Naming("birth occurrences exhausted"))?;
        }
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if consumed(mid)? {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Ok(spec(hi))
    }
}

pub(super) fn restored(
    tx: &mut Tx,
    subject: EntityId,
    plan: Option<&PlannedName>,
) -> Result<Option<EntityId>, Error> {
    match plan {
        Some(PlannedName::Birth(s, key)) => {
            let spec = key.spec(tx, subject, *s)?;
            tx.retired_holder(&spec)
        }
        _ => Ok(None),
    }
}

fn input(name: PersistentNameId) -> NameInput<OfEntity> {
    NameInput::Existing(PersistentName::minted(name))
}

pub(super) fn held(tx: &mut Tx, id: EntityId) -> Result<Option<PersistentNameId>, Error> {
    held_by(&mut tx.rows, NameHolder::Entity(id))
}

pub(super) fn birth_name(spec: &NameSpec) -> PersistentNameId {
    grammar_of(OfEntity::TAG, spec).mint()
}

/// A split needs at least two sides with pairwise distinct labels.
pub(super) fn complete_split<'a>(mut sides: impl ExactSizeIterator<Item = &'a SplitKey>) -> bool {
    let mut labels = BTreeSet::new();
    sides.len() >= 2 && sides.all(|side| labels.insert((&side.context, &side.column)))
}

/// Whether the row `name` in the slot `local` may settle under `plan`, when
/// `settled` is the kept merge that slot last settled.
pub(super) fn continues(
    tx: &mut Tx,
    subject: EntityId,
    name: PersistentNameId,
    local: &Local,
    plan: &PlannedName,
    settled: Option<&KeptMerge>,
) -> Result<bool, Error> {
    Ok(match plan {
        PlannedName::Retire => true,
        PlannedName::Birth(scheme, occurrence) => {
            name == birth_name(&occurrence.spec(tx, subject, *scheme)?)
        }
        PlannedName::Split(_, side) => {
            let record = tx.with_naming(|n| n.record(name))?;
            record.discriminator == Discriminator::Typed(side.clone())
        }
        PlannedName::Merge(keys) => {
            let record = tx.with_naming(|n| n.record(name))?;
            // No other name has several parents.
            keys.len() > 1 && record.parents.len() == keys.len()
        }
        PlannedName::MergeKeeping(keeper, absorbed) => {
            *keeper == local.1 || settled.is_some_and(|s| s.states(keeper, absorbed))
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
) -> Result<Vec<PersistentNameId>, Error> {
    let (mut names, mut scheme) = (Vec::new(), None);
    for holder in holders {
        let name = consume(tx, used, holder)?;
        let next = tx.with_naming(|n| n.record(name))?.scheme;
        if scheme.replace(next).is_some_and(|s| s != next) {
            return Err(Error::Naming("merge needs a single scheme"));
        }
        names.push(name);
    }
    Ok(names)
}

/// The departing row each subject held under a key.
pub(super) type Departing = BTreeMap<Local, BTreeMap<EntityId, EntityId>>;

/// The subjects of one writer that share a disclosure owner.
#[derive(Clone, Default)]
pub(super) struct Pool {
    /// The departing row each subject held under a key.
    pub(super) departing: Departing,
    /// Each subject's rows and their names, as its last wave left them.
    pub(super) plans: BTreeMap<EntityId, (Owned, BTreeMap<Local, PlannedName>)>,
    /// The rank each subject's writer runs at.
    pub(super) ranks: BTreeMap<EntityId, u64>,
}

impl Pending {
    pub(super) fn plan(
        &mut self,
        (writer, rank): (RowKey, u64),
        owner: EntityId,
        rows: Owned,
        plan: &Emissions,
    ) {
        let pool = self.pools.entry((writer.aspect(), owner)).or_default();
        (pool.plans).insert(writer.entity(), (rows, plan.names.clone()));
        pool.ranks.insert(writer.entity(), rank);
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

    /// Merges the rows one kept name joins, and answers what that settles. A
    /// row that holds the kept name absorbs the others in place, and any other
    /// must hold none. A slot whose plan is the one it settled before has
    /// nothing left to join, whatever leaves elsewhere under the same keys.
    fn keep(
        &self,
        tx: &mut Tx,
        (batch, used): (&mut NamingBatch<OfEntity>, &mut BTreeSet<EntityId>),
        (subject, id): (EntityId, EntityId),
        local: &Local,
        (keeper, absorbed): (&InlineBytes, &BTreeSet<InlineBytes>),
        settled: Option<&KeptMerge>,
    ) -> Result<KeptMerge, Error> {
        if absorbed.is_empty() || absorbed.contains(keeper) {
            return Err(Error::Naming("merge needs distinct inputs"));
        }
        let named = held(tx, id)?.is_some();
        let in_place = named && *keeper == local.1;
        let at = |key: &InlineBytes| (local.0, key.clone());
        let (rows, _) = (self.plans.get(&subject)).ok_or(Error::Naming("missing set"))?;
        let mut others = absorbed.iter().chain((!in_place).then_some(keeper));
        if let Some(settled) = settled.filter(|_| named) {
            if others.any(|key| rows.contains_key(&at(key))) {
                return Err(Error::Naming("a merged row is still in the set"));
            }
            if settled.states(keeper, absorbed) {
                return Ok(settled.clone());
            }
        }
        if named && !in_place {
            return Err(Error::Naming("merge needs a fresh holder"));
        }
        let mut holders = vec![match in_place {
            true => id,
            false => self.prior(subject, &at(keeper))?,
        }];
        for key in absorbed {
            holders.push(self.prior(subject, &at(key))?);
        }
        let names = joined(tx, used, holders)?;
        let (&kept, gone) = (names.split_first()).ok_or(Error::Naming("missing merge input"))?;
        let inputs: Vec<_> = names.iter().copied().map(input).collect();
        batch.merge(&inputs, MergePosture::KeepParent(input(kept)), id);
        Ok(KeptMerge {
            keeper: keeper.clone(),
            absorbed: absorbed.iter().cloned().zip(gone.iter().copied()).collect(),
        })
    }

    /// Settles the pool's names. With `keep`, a departing row that no
    /// lineage consumed keeps its name and is returned, still departing.
    pub(super) fn apply(
        &self,
        tx: &mut Tx,
        (output, keep): (SchemaAspectId, bool),
        landed: &Landed,
        settled: &Settled,
    ) -> Result<Departing, Error> {
        // Retired names land first, so another row can continue a birth.
        let (mut retired, mut batch) = (Vec::new(), NamingBatch::<OfEntity>::new());
        let mut splits: BTreeMap<EntityId, Vec<(SplitKey, EntityId)>> = BTreeMap::new();
        let mut used = BTreeSet::new();
        for (&subject, (rows, plans)) in &self.plans {
            for (local, &id) in rows {
                let stood = settled.get(&id).map(|stood| &stood.merge);
                let stands = match plans.get(local) {
                    Some(PlannedName::MergeKeeping(keeper, absorbed)) => {
                        let (plan, to) = ((keeper, absorbed), (&mut batch, &mut used));
                        Some(match landed.merges.get(&id) {
                            Some(merge) => merge.clone(),
                            None => self.keep(tx, to, (subject, id), local, plan, stood)?,
                        })
                    }
                    _ => None,
                };
                if stands.as_ref() != stood {
                    let (key, at) = (local.1.clone(), ownership(subject, output));
                    let slot = OwnershipRow {
                        key,
                        settled: stands,
                    };
                    tx.rows.put(at.with_item(id), slot.cell())?;
                }
                let Some(plan) = plans.get(local) else {
                    continue;
                };
                let parents = parents(local.0, plan);
                let mut gone = parents.iter().filter_map(|key| self.departing.get(key));
                let departs = !landed.rows.contains(&id) && gone.any(|h| h.contains_key(&subject));
                match (plan, held(tx, id)?) {
                    (PlannedName::Birth(scheme, occurrence), None) => {
                        batch.birth(id, occurrence.spec(tx, subject, *scheme)?);
                    }
                    (PlannedName::Birth(..), Some(_)) => {
                        let name = consume(tx, &mut used, id)?;
                        if !continues(tx, subject, name, local, plan, None)? {
                            return Err(Error::Naming("a surviving key cannot change its birth"));
                        }
                    }
                    (PlannedName::Retire, _) => retired.push(id),
                    (PlannedName::Split(..), Some(name)) => {
                        if departs || !continues(tx, subject, name, local, plan, None)? {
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
                        if departs || !continues(tx, subject, name, local, plan, None)? {
                            return Err(Error::Naming("merge needs a fresh holder"));
                        }
                    }
                    (PlannedName::Merge(_), None) if parents.len() < 2 => {
                        return Err(Error::Naming("merge needs distinct inputs"));
                    }
                    (PlannedName::Merge(_), None) => {
                        let priors = parents.iter().map(|key| self.prior(subject, key));
                        let names = joined(tx, &mut used, priors.collect::<Result<_, _>>()?)?;
                        let names: Vec<_> = names.into_iter().map(input).collect();
                        batch.merge(&names, MergePosture::MintNew, id);
                    }
                    (PlannedName::MergeKeeping(..), _) => {}
                }
            }
        }
        for (prior, parts) in splits {
            if !complete_split(parts.iter().map(|(side, _)| side)) {
                return Err(Error::Naming("split requires distinct sides"));
            }
            batch.split_emitted(input(consume(tx, &mut used, prior)?), parts);
        }
        let mut kept = Departing::new();
        for (local, holders) in &self.departing {
            for (&subject, &id) in holders.iter().filter(|(_, id)| !used.contains(id)) {
                match keep {
                    true => drop(kept.entry(local.clone()).or_default().insert(subject, id)),
                    false => retired.push(id),
                }
            }
        }
        for id in retired.into_iter().filter(|id| !used.contains(id)) {
            if let Some(name) = held(tx, id)? {
                tx.with_naming(|n| n.retire(name))?;
            }
        }
        tx.with_naming(|n| batch.apply_emitted(n))?;
        Ok(kept)
    }
}
