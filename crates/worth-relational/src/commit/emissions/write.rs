//! Materialize independent slots first. Renewable roots and their links
//! wait until the pool has settled every plan that consumes a parent.
use super::names::{Departing, Pool, Set};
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
pub(super) struct Renewals {
    context: Context,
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
    let (ready, renewals) = context.partition(rows);
    let (mut set, old) = context.write(tx, names, &ready, None)?;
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
    (names.lent).retain(|(from, local)| *from != writer || rows.rows.contains_key(local));
    names.plan((writer, rank.map_or(0, |r| r.rank)), owner, set);
    Ok(())
}

impl Context {
    fn partition(self, rows: &Emissions) -> (Cow<'_, Emissions>, Option<Box<Renewals>>) {
        let renewable = |local: &_| {
            matches!(
                rows.names.get(local),
                Some(PlannedName::Birth((_, Occurrence::Renewable(_))))
            )
        };
        if !rows.names.keys().any(renewable) {
            return (Cow::Borrowed(rows), None);
        }
        let (early, delayed) = rows.rows.partition(renewable);
        let (names, plans) = rows.names.partition(renewable);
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
            Some(Box::new(Renewals {
                context: self,
                rows: later,
            })),
        )
    }

    /// Each row image is written exactly once, with a bound name plan.
    fn write(
        self,
        tx: &mut Tx,
        names: &mut Pending,
        rows: &Emissions,
        departures: Option<&Departing>,
    ) -> Result<(Set, Owned), Error> {
        let Self {
            writer,
            owner,
            at,
            rank,
        } = self;
        let subject = writer.entity();
        let source = EmissionSource { subject, rank }.cell();
        let plans = birth::bind(tx, (writer, owner), at.scope, rows)?;
        let mut set = Set {
            plans,
            ..Set::default()
        };
        self.claim(tx, names, rows, &set, departures)?;
        let mut old = slots(tx, writer, &mut names.settled)?;
        for (local, fields) in rows.rows.iter() {
            let place = placement(tx, TableId::new(local.0), fields, (owner, at))?;
            let child = match old.remove(local) {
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
            set.rows.insert(local.clone(), child);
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
        }

        Ok((set, old))
    }

    /// Claim all returning holders before allocating any new identities.
    fn claim(
        self,
        tx: &mut Tx,
        names: &mut Pending,
        rows: &Emissions,
        set: &Set,
        departures: Option<&Departing>,
    ) -> Result<(), Error> {
        let Self {
            writer, owner, at, ..
        } = self;
        let held = previous(tx, writer)?;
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
            let child = match birth::restored(tx, plan)?.or(imported) {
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
                    .then_some(id))
                })?
            } else {
                child
            };
            // An earlier rank can arrive before its lender releases. Use
            // the live claim as a loan, still owed until the lender omits
            // the key. No second ID may be minted in the intervening wave.
            let child = if crate::kernel::ranked_loan(
                child.is_none(),
                self.rank.is_some(),
                tx.schema.address(table).is_some(),
            ) {
                crate::constraints::address_holder(
                    &tx.schema,
                    &mut tx.rows,
                    at,
                    owner,
                    table,
                    &local.1,
                )?
            } else {
                child
            };
            if let Some(child) = child {
                if child.table().get() != local.0 {
                    return Err(Error::Naming("restored name changed table"));
                }
                if !claimed.insert(child) {
                    return Err(Error::Schema("emitted identity already exists"));
                }
                let place = placement(tx, child.table(), fields, (owner, at))?;
                names.claim(tx, writer, child, place)?;
                names.hold(tx, writer, local, child)?;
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
            let (bound, _) = context.write(tx, names, &rows, Some(&self.departing))?;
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
