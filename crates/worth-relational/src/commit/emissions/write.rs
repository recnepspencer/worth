//! Materialize independent slots first. Renewable roots and their links
//! wait until the pool has settled every plan that consumes a parent.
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
pub(super) struct Context {
    pub(super) writer: RowKey,
    owner: EntityId,
    pub(super) at: DirectoryRow,
    pub(super) rank: Option<RootRank>,
}

#[derive(Clone)]
pub(super) struct Renewals {
    pub(super) context: Context,
    pub(super) rows: Emissions,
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
    let (ready, renewals) = context.partition(rows, tx.schema.needs_rank_cuts(decl.group));
    // Only a new complete set chooses the subject's earlier claims again.
    let mut held = previous(tx, writer)?;
    names.withdraw_transfers(tx, (writer, owner), &mut held)?;
    names.withdraw_restored(tx, (writer, owner), &mut held)?;
    let (mut set, old) = context.write(tx, names, &ready, held, None)?;
    if !decl.links.is_empty() {
        names
            .cohort
            .links
            .insert(writer, (owner, rows.clone(), renewals.is_some()));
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
    set.renewals = renewals;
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
            renewals,
        } = self;
        let (bound, delayed) =
            crate::kernel::pending_plans(replacing, !plans.is_empty(), renewals.is_some());
        if bound {
            for (local, plan) in plans {
                let id = rows.get(local).copied();
                reserve(lineage.inputs(tx, (subject, local, id), plan, |_, spec| {
                    Ok(birth_name(spec))
                })?)?;
            }
        }
        if delayed && let Some(waiting) = renewals {
            let context = waiting.context;
            for (local, plan) in waiting.rows.names.iter() {
                // A standing slot is not yet the renewal's chosen holder.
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
    fn partition(
        self,
        rows: &Emissions,
        cuts: bool,
    ) -> (Cow<'_, Emissions>, Option<Box<Renewals>>) {
        let renewable = |local: &_| {
            matches!(
                rows.names.get(local),
                Some(PlannedName::Birth((_, Occurrence::Renewable(_))))
            ) || !cuts
                && matches!(
                    rows.names.get(local),
                    Some(PlannedName::Birth((_, Occurrence::Native(_))))
                )
        };
        if !rows.names.keys().any(renewable) {
            return (Cow::Borrowed(rows), None);
        }
        let (ready, rows) = rows.split_off(renewable);
        let context = self;
        (
            Cow::Owned(ready),
            Some(Box::new(Renewals { context, rows })),
        )
    }

    /// Each row image is written exactly once, with a bound name plan.
    pub(super) fn write(
        self,
        tx: &mut Tx,
        names: &mut Pending,
        rows: &Emissions,
        held: Owned,
        departures: Option<&Departing>,
    ) -> Result<(Set, Owned), Error> {
        let Self {
            writer, owner, at, ..
        } = self;
        let plans = birth::bind(tx, (writer, owner), at.scope, rows, &held)?;
        let mut set = Set {
            plans,
            ..Set::default()
        };
        self.claim(tx, names, rows, (&held, &mut set), departures)?;
        let mut old = slots(tx, writer, &mut names.settled)?;
        for (local, fields) in rows.rows.iter() {
            let child = self.write_row(tx, names, local, fields, old.remove(local))?;
            set.rows.insert(local.clone(), child);
        }

        Ok((set, old))
    }

    /// Writes `rows` on new holders beside the rest of the subject's set,
    /// which keeps every claim it has. Their slots must be free.
    pub(super) fn write_fresh(
        self,
        tx: &mut Tx,
        names: &mut Pending,
        rows: &Emissions,
        set: &mut Set,
    ) -> Result<(), Error> {
        let bound = birth::bind(
            tx,
            (self.writer, self.owner),
            self.at.scope,
            rows,
            &Owned::new(),
        )?;
        set.plans.extend(bound);
        for (local, fields) in rows.rows.iter() {
            let child = self.write_row(tx, names, local, fields, None)?;
            set.rows.insert(local.clone(), child);
        }
        Ok(())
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
                    tx.mint_ranked(table, place.scope, owner, writer)?
                } else {
                    tx.mint(table, place.scope, Some(owner))?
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
        (held, set): (&Owned, &mut Set),
        departures: Option<&Departing>,
    ) -> Result<(), Error> {
        let Self {
            writer, owner, at, ..
        } = self;
        let mut sides = names.returning_sides(tx, (writer, owner), held, set, departures)?;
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
                .map(Candidate::from)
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
                    .then_some(id.into()))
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
            if let Some(Candidate { id: child, from }) = child {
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
                if let (Some(from), Some(PlannedName::Split(..) | PlannedName::Merge(_))) =
                    (from, plan)
                {
                    let key = (writer.aspect(), owner);
                    (names.transfers).record(key, (self, rows), local, (child, from));
                }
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
            let Some(waiting) = set.renewals else {
                continue;
            };
            let Renewals { context, rows } = *waiting;
            let writer = context.writer;
            let held = previous(tx, writer)?;
            let (bound, _) = context.write(tx, names, &rows, held, Some(&self.departing))?;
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
            let linked = !decl.links.is_empty() && set.renewals.is_none();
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
