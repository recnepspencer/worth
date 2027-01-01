//! Names settle once for each writer and disclosure owner, after every
//! subject has its final rows, so no subject order decides a lineage and
//! a split or merge may spread over sibling subjects. A departed row's
//! name stays on its holder until then. Local keys are unique only within
//! a subject: a parent key means the subject's own departing row first.
use super::import::Remap;
use super::landing::Landed;
use super::{Error, Local, Owned, Pending, Settled, Tx};
use crate::kernel::{consumes_input, prior_source, PlanInput, PriorSource};
use crate::naming::{
    grammar_of, held_by, held_record, Discriminator, EmittedOrigin, MergePosture, NameHolder,
    NameInput, NameKind, NameSpec, NamingBatch, OfEntity, PersistentName, Record,
};
use crate::rows::{ownership, KeptMerge, OwnershipRow, RowKey, RowSpace};
use crate::schema::PlannedName;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, SchemaAspectId, ScopeKey};
use worth_schema::SplitKey;
use worth_value::{PersistentNameId, RawBytes};

fn input(name: PersistentNameId) -> NameInput<OfEntity> {
    NameInput::Existing(PersistentName::minted(name))
}

pub(super) fn held(tx: &mut Tx, id: EntityId) -> Result<Option<PersistentNameId>, Error> {
    held_by(&mut tx.rows, NameHolder::Entity(id))
}

pub(super) fn birth_name(spec: &NameSpec) -> PersistentNameId {
    grammar_of(OfEntity::TAG, spec).mint()
}

/// A keeper-only rename moves the holder itself to the new key.
pub(super) fn keeper_slot<B>(local: &Local, plan: &PlannedName<B>) -> Option<Local> {
    let PlannedName::MergeKeeping(key, absorbed) = plan else {
        return None;
    };
    absorbed.is_empty().then(|| (local.0, key.clone()))
}

/// Resolve all plans against one pool snapshot. Index the names of
/// departures only if a birth needs to find its previous holder.
pub(super) struct Lineage<'a> {
    pool: &'a Pool,
    settled: &'a Settled,
    // Only the incoming wave's possible loans. They can be reserved
    // before release but cannot supply a parent at settlement.
    pub(super) lenders: BTreeMap<&'a Local, EntityId>,
    holders: Option<BTreeMap<PersistentNameId, (&'a Local, EntityId)>>,
}

#[derive(Default)]
pub(super) struct Inputs {
    pub(super) wait: bool,
    pub(super) priors: Vec<EntityId>,
}

impl Pool {
    pub(super) fn lineage<'a>(&'a self, settled: &'a Settled) -> Lineage<'a> {
        Lineage {
            pool: self,
            settled,
            lenders: BTreeMap::new(),
            holders: None,
        }
    }
}

impl Lineage<'_> {
    /// Project a new request or a renewal still awaiting the final lineage.
    pub(super) fn unbound_inputs(
        &mut self,
        tx: &mut Tx,
        slot: (EntityId, &Local, Option<EntityId>),
        plan: &PlannedName,
        owner: EntityId,
        scope: ScopeKey,
    ) -> Result<Inputs, Error> {
        self.inputs(tx, slot, plan, |tx, occurrence| {
            Ok(birth_name(&super::birth::spec(
                tx, owner, scope, occurrence,
            )?))
        })
    }

    /// Reservation and provisional settlement must agree on every input.
    /// Before binding we project the birth occurrence. After binding we
    /// use the exact specification already chosen for that row.
    pub(super) fn inputs<B>(
        &mut self,
        tx: &mut Tx,
        (subject, local, id): (EntityId, &Local, Option<EntityId>),
        plan: &PlannedName<B>,
        birth: impl FnOnce(&mut Tx, &B) -> Result<PersistentNameId, Error>,
    ) -> Result<Inputs, Error> {
        let named = id.map(|id| held(tx, id)).transpose()?.flatten().is_some();
        let mut inputs = Inputs::default();
        let mut take = |role, key: &RawBytes, settled| {
            if consumes_input(role, named, settled) {
                // A missing or ambiguous key can still be resolved by
                // another writer before the final naming pass.
                let slot = (local.0, key.clone());
                if let Ok(child) = self.pool.prior(subject, &slot) {
                    inputs.priors.push(child);
                } else {
                    inputs.wait = true;
                    inputs.priors.extend(self.lenders.get(&slot).copied());
                }
            }
        };
        match plan {
            PlannedName::Birth(spec) => {
                if !named && (!self.pool.departing.is_empty() || !self.lenders.is_empty()) {
                    if self.holders.is_none() {
                        let mut holders = BTreeMap::new();
                        let departing = self.pool.departing.iter().flat_map(|(slot, rows)| {
                            rows.values().map(move |&child| (slot, child))
                        });
                        for (slot, child) in
                            departing.chain(self.lenders.iter().map(|(&slot, &id)| (slot, id)))
                        {
                            if let Some(name) = held(tx, child)? {
                                holders.insert(name, (slot, child));
                            }
                        }
                        self.holders = Some(holders);
                    }
                    let name = birth(tx, spec)?;
                    if let Some(&(slot, child)) = self.holders.as_ref().and_then(|m| m.get(&name)) {
                        // Repeating the same birth at the same empty slot
                        // lets handoff retain that holder directly.
                        let continues = id.is_none() && slot == local;
                        if consumes_input(PlanInput::Birth, named, continues) {
                            inputs.wait = true;
                            inputs.priors.push(child);
                        }
                    }
                }
            }
            PlannedName::Retire => {}
            PlannedName::Split(parent, _) => take(PlanInput::SplitParent, parent, named),
            PlannedName::Merge(keys) => {
                for key in keys {
                    take(PlanInput::MergeParent, key, named);
                }
            }
            PlannedName::MergeKeeping(keeper, absorbed) => {
                let stood = id.and_then(|id| self.settled.get(&id)).map(|s| &s.merge);
                let settled = named
                    && (*keeper != local.1 || stood.is_some_and(|s| s.states(keeper, absorbed)));
                take(PlanInput::Keeper, keeper, settled);
                for key in absorbed {
                    take(PlanInput::Absorbed, key, settled);
                }
            }
        }
        Ok(inputs)
    }
}

/// A split needs at least two sides with pairwise distinct labels.
pub(super) fn complete_split<'a>(mut sides: impl ExactSizeIterator<Item = &'a SplitKey>) -> bool {
    let mut labels = BTreeSet::new();
    sides.len() >= 2 && sides.all(|side| labels.insert((&side.context, &side.column)))
}

/// Whether the row `name` in the slot `local` may settle under `plan`, when
/// `settled` is the kept merge that slot last settled.
pub(super) fn continues(
    record: &Record,
    (output, owner): (SchemaAspectId, EntityId),
    local: &Local,
    plan: &PlannedName<NameSpec>,
    settled: Option<&KeptMerge>,
) -> bool {
    let restates = || record.owner == Some(owner) && record.verifies(OfEntity::TAG, record.name);
    match plan {
        PlannedName::Retire => true,
        PlannedName::Birth(spec) => record.name == birth_name(spec),
        PlannedName::Split(parent, side) => {
            restates()
                && record.split_origin().is_some_and(|origin| {
                    crate::kernel::exact_origin(
                        output.get(),
                        origin.output.get(),
                        record.discriminator == Discriminator::Typed(side.clone()),
                        1,
                        record.parents.len(),
                        usize::from(*parent == origin.parent),
                    )
                })
        }
        PlannedName::Merge(keys) => {
            let Some(EmittedOrigin::Merge(origin)) = &record.origin else {
                return false;
            };
            if !restates() || keys.len() < 2 || !origin.parents.keys().eq(&record.parents) {
                return false;
            }
            let prior: BTreeSet<_> = origin.parents.values().collect();
            let common = keys.iter().filter(|key| prior.contains(key)).count();
            crate::kernel::exact_origin(
                output.get(),
                origin.output.get(),
                true,
                keys.len(),
                origin.parents.len(),
                common,
            )
        }
        PlannedName::MergeKeeping(keeper, absorbed) => {
            *keeper == local.1 || settled.is_some_and(|s| s.states(keeper, absorbed))
        }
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

/// A writer's final rows and the roots awaiting the pool's landed lineage.
#[derive(Clone, Default)]
pub(super) struct Set {
    pub(super) rows: Owned,
    /// A lender can recover its emitted fields and links if the borrower drops out.
    pub(super) image: Option<Box<super::Emissions>>,
    pub(super) plans: BTreeMap<Local, PlannedName<NameSpec>>,
    pub(super) renewals: Option<Box<super::write::Renewals>>,
}

impl Set {
    /// A delayed birth occupies its slot before it has a holder.
    fn has_slot(&self, local: &Local) -> bool {
        self.rows.contains_key(local)
            || self
                .renewals
                .as_ref()
                .is_some_and(|w| w.rows.rows.contains_key(local))
    }

    /// A draft may have absorbed a sibling's equal key while leaving its
    /// own row in place. Only that same slot may accompany the landed plan.
    pub(super) fn check_inputs(
        &self,
        local: &Local,
        keeper: &RawBytes,
        absorbed: &BTreeSet<RawBytes>,
        draft: Option<(&Remap, &RowSpace, RowKey)>,
    ) -> Result<(), Error> {
        for key in absorbed
            .iter()
            .chain((keeper != &local.1).then_some(keeper))
        {
            let slot = (local.0, key.clone());
            if !self.has_slot(&slot) {
                continue;
            }
            if let Some((from, source, at)) = draft {
                let writer = ownership(from.id(at.entity()), at.aspect());
                let child = from
                    .slot(writer, &slot)
                    .or_else(|| self.rows.get(&slot).copied());
                if let Some(origin) = child.and_then(|id| from.origin(id))
                    && let Some(row) = source.get(&at.with_item(origin))?
                    && OwnershipRow::decode(row.cell())?.key == *key
                {
                    continue;
                }
            }
            return Err(Error::Naming("a merged row is still in the set"));
        }
        Ok(())
    }
}

/// The subjects of one writer that share a disclosure owner.
#[derive(Clone, Default)]
pub(super) struct Pool {
    pub(super) reservations: super::reservations::Reservations,
    /// The departing row each subject held under a key.
    pub(super) departing: Departing,
    /// Withdrawn rows that no plan may take a name or an identity from,
    /// each with a subject that withdrew it. A name can still restore one,
    /// so its authored links wait for the pool as any departure's do.
    pub(super) tentative: BTreeSet<(EntityId, EntityId)>,
    /// Each subject's rows and their names, as its last wave left them.
    pub(super) plans: BTreeMap<EntityId, Set>,
    /// The rank each subject's writer runs at.
    pub(super) ranks: BTreeMap<EntityId, u64>,
}

impl Pending {
    pub(super) fn plan(&mut self, (writer, rank): (RowKey, u64), owner: EntityId, set: Set) {
        self.outputs.insert(writer.aspect());
        let pool = self.pools.entry((writer.aspect(), owner)).or_default();
        pool.plans.insert(writer.entity(), set);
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
        let own = held.get(&subject);
        match prior_source(own.is_some(), held.len()) {
            PriorSource::Own => own,
            PriorSource::Sole => held.values().next(),
            PriorSource::Ambiguous => None,
        }
        .copied()
        .ok_or(Error::Naming("ambiguous prior key"))
    }

    /// Merges the rows one kept name joins, and answers what that settles. A
    /// row that holds the kept name absorbs the others in place, and any other
    /// must hold none. A slot whose plan is the one it settled before has
    /// nothing left to join, whatever leaves elsewhere under the same keys.
    fn keep(
        &self,
        tx: &mut Tx,
        (batch, used): (&mut NamingBatch<OfEntity>, &mut BTreeSet<EntityId>),
        (subject, id, output): (EntityId, EntityId, SchemaAspectId),
        local: &Local,
        (keeper, absorbed): (&RawBytes, &BTreeSet<RawBytes>),
        settled: Option<&KeptMerge>,
    ) -> Result<KeptMerge, Error> {
        if (absorbed.is_empty() && keeper == &local.1) || absorbed.contains(keeper) {
            return Err(Error::Naming("merge needs distinct inputs"));
        }
        let named = held(tx, id)?.is_some();
        let in_place = named && *keeper == local.1;
        let at = |key: &RawBytes| (local.0, key.clone());
        let set = self
            .plans
            .get(&subject)
            .ok_or(Error::Naming("missing set"))?;
        if let Some(settled) = settled.filter(|_| named) {
            set.check_inputs(local, keeper, absorbed, None)?;
            if settled.states(keeper, absorbed) {
                return Ok(settled.clone());
            }
        }
        // A reclaimed life has already left the departing pool. Prove the
        // transfer against this exact writer's committed slot instead.
        let moved = named
            && !in_place
            && absorbed.is_empty()
            && tx
                .rows
                .get_committed(&ownership(subject, output).with_item(id))?
                .as_ref()
                .map(OwnershipRow::decode)
                .transpose()?
                .is_some_and(|slot| slot.key == *keeper);
        if named && !in_place && !moved {
            return Err(Error::Naming("merge needs a fresh holder"));
        }
        let mut holders = vec![match in_place || moved {
            true => id,
            false => self.prior(subject, &at(keeper))?,
        }];
        for key in absorbed {
            holders.push(self.prior(subject, &at(key))?);
        }
        let names = joined(tx, used, holders)?;
        let (&kept, gone) = (names.split_first()).ok_or(Error::Naming("missing merge input"))?;
        if gone.is_empty() {
            if !moved {
                batch.preserve(input(kept), id);
            }
        } else {
            let inputs: Vec<_> = names.iter().copied().map(input).collect();
            batch.merge(&inputs, MergePosture::KeepParent(input(kept)), id);
        }
        Ok(KeptMerge {
            keeper: keeper.clone(),
            absorbed: absorbed.iter().cloned().zip(gone.iter().copied()).collect(),
        })
    }

    /// Apply one set of ready plans. Remove consumed departures, leaving
    /// the rest available for a returning row until the pool is finished.
    pub(super) fn apply(
        &mut self,
        tx: &mut Tx,
        (output, owner, keep): (SchemaAspectId, EntityId, bool),
        landed: &Landed,
        settled: &Settled,
    ) -> Result<(), Error> {
        for (&subject, set) in &self.plans {
            for &child in set.rows.values() {
                self.reservations.settle(tx, child, subject)?;
            }
        }
        let mut transfers = BTreeSet::new();
        let (mut retired, mut batch) = (Vec::new(), NamingBatch::<OfEntity>::new());
        let mut splits: BTreeMap<(EntityId, RawBytes), Vec<(SplitKey, EntityId)>> = BTreeMap::new();
        let mut used = BTreeSet::new();
        for (&subject, set) in &self.plans {
            let (rows, plans) = (&set.rows, &set.plans);
            for (local, &id) in rows {
                let stood = settled.get(&id).map(|stood| &stood.merge);
                let stands = match plans.get(local) {
                    Some(PlannedName::MergeKeeping(keeper, absorbed)) => {
                        let (plan, to) = ((keeper, absorbed), (&mut batch, &mut used));
                        Some(match landed.merges.get(&id) {
                            Some(merge) => merge.clone(),
                            None => self.keep(tx, to, (subject, id, output), local, plan, stood)?,
                        })
                    }
                    _ => None,
                };
                if stands.as_ref() != stood {
                    let at = ownership(subject, output).with_item(id);
                    let cell = tx
                        .rows
                        .get(&at)?
                        .ok_or(Error::Corrupt("missing named slot"))?;
                    let mut slot = OwnershipRow::decode(&cell)?;
                    slot.settled = stands;
                    tx.rows.put(at, slot.cell())?;
                }
                let Some(plan) = plans.get(local) else {
                    continue;
                };
                let parents = plan.parents(local.0);
                // A later rank can supply a parent after the initial loan.
                // Only the original slot can ignore a sibling's departure.
                let departs = |tx: &mut Tx| -> Result<bool, Error> {
                    if landed.rows.contains(&id) {
                        return Ok(false);
                    }
                    let mut gone = parents.iter().filter_map(|key| self.departing.get(key));
                    if gone.clone().any(|rows| rows.contains_key(&subject)) {
                        return Ok(true);
                    }
                    Ok(gone.next().is_some()
                        && tx.schema.address(id.table()).is_some()
                        && tx
                            .rows
                            .get_committed(&ownership(subject, output).with_item(id))?
                            .is_none())
                };
                match (plan, held_record(&mut tx.rows, NameHolder::Entity(id))?) {
                    (PlannedName::Birth(spec), None) => {
                        if !keep && !self.departing.is_empty() {
                            transfers.insert(birth_name(spec));
                        }
                        batch.birth(id, spec.clone());
                    }
                    (PlannedName::Birth(..), Some(record)) => {
                        consume(tx, &mut used, id)?;
                        if !continues(&record, (output, owner), local, plan, None) {
                            return Err(Error::Naming("a surviving key cannot change its birth"));
                        }
                    }
                    (PlannedName::Retire, _) => retired.push(id),
                    (PlannedName::Split(..), Some(record)) => {
                        if departs(tx)? || !continues(&record, (output, owner), local, plan, None) {
                            return Err(Error::Naming("split needs fresh holders"));
                        }
                    }
                    (PlannedName::Split(_, side), None) => {
                        for key in &parents {
                            let parts = splits
                                .entry((self.prior(subject, key)?, key.1.clone()))
                                .or_default();
                            parts.push((side.clone(), id));
                        }
                    }
                    (PlannedName::Merge(_), Some(record)) => {
                        if departs(tx)? || !continues(&record, (output, owner), local, plan, None) {
                            return Err(Error::Naming("merge needs a fresh holder"));
                        }
                    }
                    (PlannedName::Merge(_), None) if parents.len() < 2 => {
                        return Err(Error::Naming("merge needs distinct inputs"));
                    }
                    (PlannedName::Merge(keys), None) => {
                        let priors = parents.iter().map(|key| self.prior(subject, key));
                        let names = joined(tx, &mut used, priors.collect::<Result<_, _>>()?)?;
                        let origin = crate::naming::MergeOrigin {
                            output,
                            parents: names.into_iter().zip(keys.iter().cloned()).collect(),
                        };
                        batch.merge_emitted(origin, id);
                    }
                    (PlannedName::MergeKeeping(..), _) => {}
                }
            }
        }
        for ((prior, parent), parts) in splits {
            if !complete_split(parts.iter().map(|(side, _)| side)) {
                return Err(Error::Naming("split requires distinct sides"));
            }
            batch.split_emitted(
                input(consume(tx, &mut used, prior)?),
                crate::naming::SplitOrigin { output, parent },
                parts,
            );
        }
        self.part(|id| !used.contains(id));
        // An explicit handoff needs its old holder released before the
        // same name can be born on another row in this batch.
        if !transfers.is_empty() {
            for &id in self.departing.values().flat_map(BTreeMap::values) {
                if held(tx, id)?.is_some_and(|name| transfers.contains(&name)) {
                    retired.push(id);
                }
            }
        }
        for id in retired.into_iter().filter(|id| !used.contains(id)) {
            retire(tx, id)?;
        }
        tx.with_naming(|n| batch.apply_emitted(n))
    }

    /// Only the final boundary can retire a name no plan reclaimed.
    pub(super) fn finish(self, tx: &mut Tx, keep: bool) -> Result<Departing, Error> {
        if keep {
            return Ok(self.departing);
        }
        for id in self.departing.into_values().flat_map(BTreeMap::into_values) {
            retire(tx, id)?;
        }
        Ok(Departing::new())
    }
}

fn retire(tx: &mut Tx, id: EntityId) -> Result<(), Error> {
    if let Some(name) = held(tx, id)? {
        tx.with_naming(|n| n.retire(name))?;
    }
    Ok(())
}
