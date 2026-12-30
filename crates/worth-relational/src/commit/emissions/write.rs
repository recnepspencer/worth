//! Bind independent slots first, tentative sibling transfers once every
//! rank has released its priors, and renewable roots after consumption.
use super::handoff::Candidate;
use super::names::{birth_name, Departing, Inputs, Lineage, Pool, Set};
use super::{
    birth, inherited, links, move_descendants, placement, previous, relocate, slots, witnessed,
    writers, DerivedDecl, DirectoryRow, EmissionSource, Emissions, Error, Owned, Pending, RootRank,
    RowKey, Tx,
};
use crate::constraints::{check_shape, sync_isolated_refs};
use crate::rows::{aspect_key, ownership, require, source_record, PRESENCE};
use crate::schema::{Occurrence, PlannedName};
use std::borrow::Cow;
use std::collections::BTreeSet;
use worth_id::{EntityId, SchemaAspectId, TableId};

#[derive(Clone, Copy)]
struct Context {
    writer: RowKey,
    owner: EntityId,
    at: DirectoryRow,
    rank: Option<RootRank>,
}

#[derive(Clone)]
pub(super) struct Delayed {
    context: Context,
    pub(super) rows: Emissions,
    pub(super) siblings: bool,
}

impl Delayed {
    pub(super) fn sibling_partition(&self) -> Option<u64> {
        self.siblings.then_some(self.context.at.cluster)
    }
}

#[derive(Clone, Copy)]
enum Pass<'a> {
    Wave,
    Siblings,
    Renewals(&'a Departing),
}

/// Writes one subject's set. An omitted row is unclaimed until any set of
/// the settlement claims it, and only then keeps its links. So neither the
/// order of a wave's subjects nor that of its waves decides what returns.
pub(in crate::commit) fn materialize(
    tx: &mut Tx,
    decl: &DerivedDecl,
    subject: EntityId,
    at: DirectoryRow,
    rows: &Emissions,
    names: &mut Pending,
) -> Result<(), Error> {
    if decl.witnessed {
        return witnessed::materialize(tx, decl, subject, rows, names);
    }
    let writer = ownership(subject, decl.output());
    let owner = match tx.schema.classes().child(subject.table()) {
        Some(class) => crate::constraints::owner_of(&mut tx.rows, subject, class.via, at)?,
        None => subject,
    };
    let rank = inherited(tx, subject, decl, at)?;
    let context = Context {
        writer,
        owner,
        at,
        rank,
    };
    let (ready, mut delayed) = context.partition(rows, &BTreeSet::new());
    let (mut set, old, tentative) = context.write(tx, names, &ready, Pass::Wave)?;
    if !tentative.is_empty() {
        delayed = context.partition(rows, &tentative).1;
    }
    if !decl.links.is_empty() {
        names
            .cohort
            .links
            .insert(writer, (owner, rows.clone(), delayed.is_some()));
    }
    for (local, child) in old {
        // A delayed birth may retain its slot. A superseded holder must
        // leave now so landing sees exactly the surviving ownership rows.
        if rows.rows.contains_key(&local)
            && tx
                .imported
                .slot(writer, &local)
                .is_none_or(|next| next == child)
        {
            set.rows.insert(local, child);
        } else {
            names.depart(tx, writer, local, child)?;
        }
    }
    set.delayed = delayed;
    (names.lent).retain(|(from, local), _| *from != writer || rows.rows.contains_key(local));
    names.plan((writer, rank.map_or(0, |r| r.rank)), owner, set);
    Ok(())
}

impl Set {
    /// Visit both halves of an earlier wave's complete set. The lender
    /// image only restores fields and links and has no plans of its own.
    pub(super) fn reserve_inputs(
        &self,
        tx: &mut Tx,
        subject: EntityId,
        replacing: bool,
        lineage: &mut Lineage<'_>,
        reserve: &mut impl FnMut(Inputs) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let Self {
            rows,
            image: _,
            plans,
            delayed,
        } = self;
        let (bound, pending) =
            crate::kernel::pending_plans(replacing, !plans.is_empty(), delayed.is_some());
        if bound {
            for (local, plan) in plans {
                let id = rows.get(local).copied();
                reserve(lineage.inputs(tx, (subject, local, id), plan, |_, spec| {
                    Ok(birth_name(spec))
                })?)?;
            }
        }
        if pending && let Some(waiting) = delayed {
            let context = waiting.context;
            for (local, plan) in waiting.rows.names.iter() {
                // Neither a proposed transfer nor a renewal owns a holder yet.
                reserve(lineage.unbound_inputs(
                    tx,
                    (subject, local, None),
                    plan,
                    context.owner,
                    context.at.scope,
                )?)?;
            }
        }
        Ok(())
    }
}

impl Context {
    fn partition<'a>(
        self,
        rows: &'a Emissions,
        tentative: &BTreeSet<super::Local>,
    ) -> (Cow<'a, Emissions>, Option<Box<Delayed>>) {
        let wait = |local: &_| {
            tentative.contains(local)
                || matches!(
                    rows.names.get(local),
                    Some(PlannedName::Birth((_, Occurrence::Renewable(_))))
                )
        };
        if !rows.names.keys().any(wait) {
            return (Cow::Borrowed(rows), None);
        }
        let (early, delayed) = rows.rows.partition(wait);
        let (names, plans) = rows.names.partition(wait);
        let ready = Emissions {
            rows: early,
            names,
            children: rows.children.clone(),
            links: None,
            disputes: None,
            bound: Default::default(),
        };
        let later = Emissions {
            rows: delayed,
            names: plans,
            ..Emissions::default()
        };
        (
            Cow::Owned(ready),
            Some(Box::new(Delayed {
                context: self,
                rows: later,
                siblings: !tentative.is_empty(),
            })),
        )
    }

    /// Each row image is written exactly once, with a bound name plan.
    fn write(
        self,
        tx: &mut Tx,
        names: &mut Pending,
        rows: &Emissions,
        pass: Pass<'_>,
    ) -> Result<(Set, Owned, BTreeSet<super::Local>), Error> {
        let Self {
            writer, owner, at, ..
        } = self;
        let plans = birth::bind(tx, (writer, owner), at.scope, rows)?;
        let mut set = Set {
            plans,
            ..Set::default()
        };
        let tentative = self.claim(tx, names, rows, &mut set, pass)?;
        let mut old = slots(tx, writer, &mut names.settled)?;
        for (local, fields) in rows.rows.iter() {
            if tentative.contains(local) {
                set.plans.remove(local);
                continue;
            }
            let child = self.write_row(tx, names, local, fields, old.remove(local))?;
            set.rows.insert(local.clone(), child);
        }

        Ok((set, old, tentative))
    }

    fn write_row(
        self,
        tx: &mut Tx,
        names: &mut Pending,
        local: &super::Local,
        fields: &crate::schema::Fields,
        held: Option<EntityId>,
    ) -> Result<EntityId, Error> {
        let Self {
            writer,
            owner,
            at,
            rank,
        } = self;
        let subject = writer.entity();
        let source = EmissionSource { subject, rank }.cell();
        let place = placement(tx, TableId::new(local.0), fields, (owner, at))?;
        let child = match held {
            Some(child) => {
                let before = require(&mut tx.rows, child)?;
                if before != place {
                    relocate(tx, child, before, place)?;
                }
                if before.cluster == place.cluster {
                    // The image replaces all writer fields. Outputs of
                    // downstream producers still belong to their nodes.
                    for (prior, before) in tx.rows.entity_rows(child, place)? {
                        let aspect = prior.aspect();
                        if aspect != PRESENCE
                            && !fields.contains_key(&aspect.get())
                            && !tx.schema.produces(aspect)
                            && tx.schema.address(child.table()).and_then(|k| k.digest)
                                != Some(aspect)
                            && !tx
                                .schema
                                .links(child.table())
                                .iter()
                                .any(|(_, field, _)| *field == aspect)
                        {
                            tx.note_endpoints(aspect);
                            let pair = (Some(&before), None);
                            sync_isolated_refs(&tx.schema, &mut tx.rows, child, aspect, pair)?;
                            tx.rows.delete(prior)?;
                        }
                    }
                }
                child
            }
            None => {
                let table = TableId::new(local.0);
                let child = if rank.is_some() && tx.schema.rank_field(table).is_some() {
                    tx.mint_ranked(table, subject, writer.aspect())
                } else {
                    tx.mint(table, place.scope)
                };
                tx.rows.place(child, None, place)?;
                names.hold(tx, writer, local, child)?;
                child
            }
        };
        links::disclose(tx, child, owner)?;

        if tx.schema.address(child.table()).is_some() {
            let (aspect, value) =
                crate::constraints::address_value(&tx.schema, owner, child.table(), &local.1)?;
            let projection = aspect_key(place, child, aspect);
            let image = crate::rows::cell(vec![value]);
            let prior = tx.rows.get(&projection)?;
            if prior.as_ref() != Some(&image) {
                tx.rows.put(projection, image.clone())?;
                names
                    .cohort
                    .claims
                    .insert(child, (writer, (child, place, aspect, Some(image))));
            }
        }
        let record = source_record(child);
        let prior = tx.rows.get(&record)?;
        if prior.as_ref() != Some(&source) {
            tx.rows.put(record, source.clone())?;
            if let (Some(root), Some(_)) = (rank, prior) {
                let outputs = writers(tx, child);
                move_descendants(tx, outputs, root)?;
            }
        }
        for (aspect, fields) in fields.iter() {
            let aspect = SchemaAspectId::new(*aspect);
            let key = aspect_key(place, child, aspect);
            let before = tx.rows.get(&key)?;
            if before.as_ref() != Some(fields) {
                check_shape(&tx.schema, child, aspect, fields)?;
                tx.note_endpoints(aspect);
                let pair = (before.as_ref(), Some(fields));
                sync_isolated_refs(&tx.schema, &mut tx.rows, child, aspect, pair)?;
                tx.rows.put(key, fields.clone())?;
            }
        }
        Ok(child)
    }

    /// Claim all returning holders before allocating any new identities.
    fn claim(
        self,
        tx: &mut Tx,
        names: &mut Pending,
        rows: &Emissions,
        set: &mut Set,
        pass: Pass<'_>,
    ) -> Result<BTreeSet<super::Local>, Error> {
        let mut tentative = BTreeSet::new();
        let departures = match pass {
            Pass::Wave | Pass::Siblings => None,
            Pass::Renewals(rows) => Some(rows),
        };
        let Self {
            writer, owner, at, ..
        } = self;
        let mut held = previous(tx, writer)?;
        if matches!(pass, Pass::Wave) {
            names.withdraw_restored(tx, (writer, owner), &mut held)?;
        }
        let mut sides = names.returning_sides(tx, (writer, owner), &held, set, departures)?;
        let mut claimed = BTreeSet::new();
        for (local, fields) in rows.rows.iter() {
            let imported = tx.imported.slot(writer, local);
            if let Some(&child) = held.get(local) {
                if imported.is_none_or(|next| next == child) {
                    continue;
                }
                // Release a superseded base occurrence through the ordinary
                // handoff so its links and lineage settle with every departure.
                names.depart(tx, writer, local.clone(), child)?;
            }
            let plan = set.plans.get(local);
            let returning = sides.remove(local);
            let keeper = if let Some(prior) = plan.and_then(|p| super::names::keeper_slot(local, p))
            {
                if set.plans.contains_key(&prior) || rows.rows.contains_key(&prior) {
                    return Err(Error::Naming("a merged row is still in the set"));
                }
                held.get(&prior)
                    .copied()
                    .or_else(|| names.departing_keeper(writer, owner, &prior))
            } else {
                None
            };
            let birth = birth::restored(tx, plan)?;
            let child = match birth
                .or(imported)
                .or(keeper)
                .map(Candidate::Direct)
                .or_else(|| returning.as_ref().map(|(id, _)| *id))
            {
                None if matches!(plan, Some(PlannedName::Split(..))) => None,
                None => names.left(tx, (writer, owner), local, plan, departures)?,
                child => child,
            };
            // A renewable birth can retain a departing identity under a
            // different key. The clean-source check still owns the old key.
            let table = TableId::new(local.0);
            let child = if child.is_none()
                && departures.is_some()
                && tx.schema.address(table).is_some()
                && let Some(PlannedName::Birth(spec)) = plan
            {
                tx.with_naming(|n| {
                    let Some(record) = n.read(super::names::birth_name(spec))? else {
                        return Ok(None);
                    };
                    let crate::naming::NameState::Live {
                        holder: crate::naming::NameHolder::Entity(id),
                    } = record.state
                    else {
                        return Ok(None);
                    };
                    Ok(crate::kernel::renews_holder(
                        names.unclaimed.contains_key(&id),
                        record.owner == Some(owner),
                        record.scopes == [at.scope],
                        id.table() == table,
                    )
                    .then_some(Candidate::Direct(id)))
                })?
            } else {
                child
            };
            // The live claim identifies a possible lender. Only borrow
            // if the sibling can take its identity as well as its key.
            let child = if crate::kernel::ranked_lookup(
                child.is_none(),
                self.rank.is_some(),
                tx.schema.address(table).is_some(),
            ) && let Some(lender) = crate::constraints::address_holder(
                &tx.schema,
                &mut tx.rows,
                at,
                owner,
                table,
                &local.1,
            )? {
                names.loan(tx, (writer.aspect(), owner), lender, local, plan)?
            } else {
                child
            };
            if let Some(candidate) = child {
                // Keep only the request until the pool closes, never the ID.
                let child = match candidate {
                    Candidate::NamedSibling(_)
                        if matches!(pass, Pass::Wave)
                            && self.rank.is_some()
                            && matches!(
                                plan,
                                Some(PlannedName::Split(..) | PlannedName::Merge(_))
                            ) =>
                    {
                        tentative.insert(local.clone());
                        continue;
                    }
                    Candidate::NamedSibling(id) | Candidate::Direct(id) => id,
                };
                if child.table().get() != local.0 {
                    return Err(Error::Naming("restored name changed table"));
                }
                if !claimed.insert(child) {
                    return Err(Error::Schema("emitted identity already exists"));
                }
                let place = placement(tx, child.table(), fields, (owner, at))?;
                // Borrow before adding this writer. A retired name can
                // still have a placed row with no pending claimant.
                names.claim(tx, (writer, owner), child, place)?;
                let split = returning.and_then(|(_, record)| record);
                if departures.is_none() && (split.is_some() || birth.is_some()) {
                    let pool = names.pools.entry((writer.aspect(), owner)).or_default();
                    pool.reservations.reserve(child, writer.entity(), split)?;
                    set.image.get_or_insert_with(|| Box::new(rows.clone()));
                }
                names.hold(tx, writer, local, child)?;
            }
        }
        Ok(tentative)
    }
}

impl Pending {
    /// Re-run ordinary holder selection against the complete departure set
    /// before any plan can consume a parent or choose a renewable root.
    pub(super) fn bind_siblings(
        &mut self,
        tx: &mut Tx,
        key: super::boundary::PoolKey,
    ) -> Result<(), Error> {
        let Some(pool) = self.pools.get_mut(&key) else {
            return Ok(());
        };
        let mut ready = Vec::new();
        for set in pool.plans.values_mut() {
            let Some(wait) = set.delayed.as_ref().filter(|w| w.siblings) else {
                continue;
            };
            let context = wait.context;
            let (siblings, roots) = context.partition(&wait.rows, &BTreeSet::new());
            ready.push((context, siblings.into_owned()));
            set.delayed = roots;
        }
        for (context, rows) in ready {
            let (bound, _, _) = context.write(tx, self, &rows, Pass::Siblings)?;
            let writer = context.writer;
            let set = self
                .pools
                .get_mut(&key)
                .and_then(|pool| pool.plans.get_mut(&writer.entity()))
                .ok_or(Error::Corrupt("missing sibling plan"))?;
            set.rows.extend(bound.rows);
            set.plans.extend(bound.plans);
            if bound.image.is_some() {
                set.image = bound.image;
            }
            if let Some((_, _, waiting)) = self.cohort.links.get_mut(&writer) {
                *waiting = set.delayed.is_some();
            }
        }
        Ok(())
    }
}

impl Pool {
    /// After carry and the live split and merge plans have settled, bind
    /// roots from that history. Only these new plans remain to be applied.
    pub(super) fn bind_renewals(&mut self, tx: &mut Tx, names: &mut Pending) -> Result<(), Error> {
        let mut claimed = BTreeSet::new();
        for (subject, set) in std::mem::take(&mut self.plans) {
            let Some(waiting) = set.delayed else {
                continue;
            };
            let Delayed { context, rows, .. } = *waiting;
            let writer = context.writer;
            let (bound, _, _) = context.write(tx, names, &rows, Pass::Renewals(&self.departing))?;
            if !self.departing.is_empty() {
                claimed.extend(bound.rows.values().copied());
            }
            if let Some((_, _, waiting)) = names.cohort.links.get_mut(&writer) {
                *waiting = false;
            }
            self.plans.insert(subject, bound);
        }
        self.part(|id| !claimed.contains(id));
        Ok(())
    }
}

impl Pending {
    /// A borrower can be the one that drops out. Restore the lender's
    /// exact row image before unclaimed rows or their descendants are erased.
    pub(super) fn return_loans(&mut self, tx: &mut Tx) -> Result<(), Error> {
        let loans: Vec<_> = self
            .lent
            .iter()
            .filter_map(|(key, &loan)| Some((key.clone(), loan?)))
            .filter(|(_, id)| self.unclaimed.contains_key(id))
            .collect();
        let schema = tx.schema.clone();
        for ((writer, local), child) in loans {
            if !self.unclaimed.contains_key(&child) {
                continue;
            }
            let subject = writer.entity();
            let owner = super::boundary::owner_of(tx, subject)?;
            let Some(pool) = self.pools.get(&(writer.aspect(), owner)) else {
                continue;
            };
            if !pool.reservations.contains(child) {
                continue;
            }
            let set = pool
                .plans
                .get(&subject)
                .ok_or(Error::Corrupt("missing lender plan"))?;
            let rows = set
                .image
                .clone()
                .ok_or(Error::Corrupt("missing lender image"))?;
            let fields = rows
                .rows
                .get(&local)
                .ok_or(Error::Corrupt("missing lent row"))?;
            let (_, decl) = schema
                .producer(writer.aspect())
                .ok_or(Error::Corrupt("missing emitted writer"))?;
            let linked = !decl.links.is_empty() && set.delayed.is_none();
            let at = require(&mut tx.rows, subject)?;
            let rank = inherited(tx, subject, decl, at)?;
            self.unclaimed.remove(&child);
            self.lent.remove(&(writer, local.clone()));
            self.hold(tx, writer, &local, child)?;
            Context {
                writer,
                owner,
                at,
                rank,
            }
            .write_row(tx, self, &local, fields, Some(child))?;
            if linked {
                // Restore the lender's links with the other cohort requests.
                self.cohort.links.insert(writer, (owner, *rows, false));
            }
        }
        Ok(())
    }
}
