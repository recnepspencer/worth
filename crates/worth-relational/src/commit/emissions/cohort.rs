//! Unranked complete sets stay frozen until their boundary. The claim
//! index is the only key directory, even while an attempt is private.
use super::{
    boundary::{owner_of, PoolKey},
    erase_unclaimed, links, materialize, previous, source, Boundary, Emissions, Error, Pending, Tx,
};
use crate::constraints::{address_holder, move_claims, Held, Observation};
use crate::kernel::{
    admit_references, contested_claim, report_refusal, ReferenceAdmission, RefusalReport,
};
use crate::rows::{locate, ownership, DirectoryRow, RowKey, StoredCell};
use crate::schema::{Author, Disclosers, EmittedEndpoint, Fault, ProducerFailure};
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use worth_exec::Work;
use worth_id::{EntityId, SchemaAspectId, TableId};

#[derive(Clone)]
struct Batch {
    owner: EntityId,
    at: DirectoryRow,
    output: Option<StoredCell>,
    rows: Emissions,
}

#[derive(Clone, Default)]
pub(in crate::commit) struct Cohort {
    batches: BTreeMap<RowKey, Batch>,
    /// Already materialized by rank. Keep their proposals out of the
    /// scheduler's unranked holds until the owner pool closes.
    ranked: BTreeMap<RowKey, Batch>,
    pub(super) links: BTreeMap<RowKey, (EntityId, Emissions, bool)>,
    pub(super) claims: BTreeMap<EntityId, (RowKey, Held)>,
    refusals: BTreeMap<PublicationKey, Refused>,
}

/// Where a refusal stands in publication order. Failures of one author that
/// different rows disclose stay apart, so that none answers for another.
type PublicationKey = (TableId, EntityId, SchemaAspectId, &'static str, Disclosers);

/// What one output refuses the attempt with, unopened until disclosed.
#[derive(Clone)]
enum Refused {
    /// A key or reference law, told of the writer that broke it.
    Law(Error),
    Producer {
        fault: Fault,
        /// Reached through another output that observes this one.
        observed_by: Option<Author>,
    },
}

impl Cohort {
    /// Returns whether the writer must also defer its rows and scalar.
    pub(in crate::commit) fn collect(
        &mut self,
        tx: &mut Tx,
        subject: EntityId,
        decl: &super::DerivedDecl,
        at: DirectoryRow,
        (output, rows): (Option<StoredCell>, Emissions),
    ) -> Result<bool, Error> {
        let owner = owner_of(tx, subject)?;
        let ranked = matches!(decl.order, super::Order::Ranked { .. });
        let sets = if ranked {
            &mut self.ranked
        } else {
            &mut self.batches
        };
        sets.insert(
            ownership(subject, decl.output()),
            Batch {
                owner,
                at,
                output,
                rows,
            },
        );
        Ok(!ranked)
    }

    pub(super) fn cancel(&mut self, writer: RowKey) {
        self.batches.remove(&writer);
        self.ranked.remove(&writer);
        self.links.remove(&writer);
    }

    pub(super) fn waiting(&self) -> impl Iterator<Item = &RowKey> {
        self.batches.keys()
    }

    pub(super) fn pending(&self, output: SchemaAspectId) -> bool {
        self.batches
            .keys()
            .chain(self.ranked.keys())
            .any(|w| w.aspect() == output)
    }

    /// Include both writers in a ranked handoff. Only inspect partitions
    /// with pending ranked work and pools that are otherwise closing.
    pub(super) fn ranked_contenders(
        &self,
        tx: &mut Tx,
        work: &Work,
        boundary: &Boundary,
        pending: &super::Writers,
        writers: &mut BTreeMap<(PoolKey, EntityId), bool>,
    ) -> Result<(), Error> {
        let mut index = 0usize;
        for (writer, batch) in &self.ranked {
            let pool = (writer.aspect(), batch.owner);
            if boundary.runs(pool)
                || tx
                    .schema
                    .producer(writer.aspect())
                    .and_then(|(_, d)| pending.first(d.group, batch.at.cluster))
                    .is_none()
            {
                continue;
            }
            writers.insert((pool, writer.entity()), true);
            for (table, key) in batch.rows.rows.keys() {
                let table = TableId::new(*table);
                if tx.schema.address(table).is_none() {
                    continue;
                }
                if index.is_multiple_of(1024) {
                    work.checkpoint()?;
                }
                index += 1;
                if let Some(holder) =
                    address_holder(&tx.schema, &mut tx.rows, batch.at, batch.owner, table, key)?
                {
                    let prior =
                        source(tx, holder)?.ok_or(Error::Corrupt("missing holder source"))?;
                    writers.insert((pool, prior.subject), true);
                }
            }
        }
        Ok(())
    }

    fn replacing(&self, writer: RowKey) -> bool {
        self.batches.contains_key(&writer) || self.ranked.contains_key(&writer)
    }

    pub(in crate::commit) fn refuse(
        &mut self,
        table: TableId,
        subject: EntityId,
        output: SchemaAspectId,
        field: &'static str,
        error: Error,
    ) {
        self.refusals
            .entry((table, subject, output, field, Disclosers::default()))
            .or_insert(Refused::Law(error));
    }

    /// Records the failure of `reader`'s output under the author that failed.
    pub(in crate::commit) fn fail(&mut self, reader: Author, failure: ProducerFailure) {
        let ProducerFailure {
            author,
            disclosers,
            fault,
        } = failure;
        let table = author.subject.table();
        let at = (table, author.subject, author.output, "", disclosers);
        let observed_by = (reader != author).then_some(reader);
        match self.refusals.entry(at) {
            Entry::Vacant(entry) => {
                entry.insert(Refused::Producer { fault, observed_by });
            }
            Entry::Occupied(mut entry) => {
                if let Refused::Producer {
                    observed_by: held, ..
                } = entry.get_mut()
                {
                    *held = held.or(observed_by);
                }
            }
        }
    }

    /// The stop that `failure` ends the attempt with. An execution stop is
    /// the request's own and is told to anyone. A storage fault is of what
    /// the author read, so a reader who does not see the author is told no
    /// more than of any hidden refusal.
    pub(in crate::commit) fn latched(
        &self,
        tx: &mut Tx,
        failure: &ProducerFailure,
    ) -> Result<Option<Error>, Error> {
        let hidden = matches!(failure.fault, Fault::Store(_))
            && !Self::sees(tx, failure.author, &failure.disclosers)?;
        Ok((!hidden).then(|| failure.fault.stop()).flatten())
    }

    /// Whether the reader of this attempt sees what `author` writes, on every
    /// row and under every policy that discloses it: the previewer, or the
    /// actor of a commit. A program's own commit has none.
    fn sees(tx: &mut Tx, author: Author, by: &Disclosers) -> Result<bool, Error> {
        let actor = tx.authority.account_principal();
        if tx.previewer.is_none() && actor.is_none() {
            return Ok(true);
        }
        // A settled row is disclosed by the authored ones behind it.
        let named: Vec<_> = by.rows.iter().copied().collect();
        let rows = match named.is_empty() {
            true => Some(vec![author.subject]),
            false => super::witnessed::authored(tx, &named)?,
        };
        let Some(rows) = rows else {
            return Ok(false);
        };
        for row in rows {
            for aspect in std::iter::once(author.output).chain(by.payload) {
                let seen = if let Some(sees) = &tx.previewer {
                    sees(row, Observation::Field(aspect, Some(&tx.rows)))?
                } else if let Some(actor) = actor {
                    let seen = crate::commit::settle::observes_output(tx, actor, row, aspect);
                    seen.unwrap_or(false)
                } else {
                    true
                };
                if !seen {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Ends the attempt with its first stop, else with the first refusal in
    /// publication order that the reader sees. Any other says only that
    /// nothing is released, whether a law or a producer refused.
    pub(in crate::commit) fn judge(
        &mut self,
        tx: &mut Tx,
        work: &Work,
        latched: Option<Error>,
    ) -> Result<(), Error> {
        let mut hidden = false;
        for ((_, subject, output, _, by), refused) in std::mem::take(&mut self.refusals) {
            let author = Author { subject, output };
            let observed = work.checkpoint().err().map(Error::Exec);
            let stopped = latched.is_some() || observed.is_some();
            let seen = !stopped && Self::sees(tx, author, &by)?;
            let observed_by = match &refused {
                Refused::Law(_) => None,
                Refused::Producer { observed_by, .. } => *observed_by,
            };
            let (reader, upstream) = match observed_by {
                Some(reader) => (reader, Some(author)),
                None => (author, None),
            };
            let visible = |of| of == author && seen;
            match report_refusal(
                latched.as_ref(),
                observed.as_ref(),
                reader,
                upstream,
                visible,
            ) {
                RefusalReport::Stopped(stop) => return Err(stop.clone()),
                RefusalReport::Decode(author) => {
                    return Err(match refused {
                        Refused::Law(error) => error,
                        Refused::Producer { fault, .. } => {
                            let declared = tx.schema.producer(author.output);
                            let (_, decl) = declared.ok_or(Error::Corrupt("missing writer"))?;
                            decl.failed(author.subject, fault)
                        }
                    })
                }
                // A previewer is told nothing of an output it does not
                // observe, unless one it does observe rests on it.
                RefusalReport::ReleaseUnavailable
                    if tx.previewer.is_some() && observed_by.is_none() => {}
                RefusalReport::ReleaseUnavailable => hidden = true,
            }
        }
        if hidden {
            return Err(Error::ReleaseUnavailable);
        }
        Ok(())
    }

    /// A dirty set replaces its opening claims in full. Evaluate the
    /// projected cardinalities before mutating the draft, so that a wait
    /// preserves the exact frozen sets and never exposes a partial holder.
    fn partition(
        &mut self,
        tx: &mut Tx,
        names: &mut Pending,
        boundary: &Boundary,
        work: &Work,
    ) -> Result<bool, Error> {
        let schema = tx.schema.clone();
        let mut arrivals = BTreeMap::new();
        let mut conflicts = BTreeSet::new();
        let mut decisions = ReferenceAdmission::Bind;
        let mut index = 0usize;
        // Ranked writers have already released their departures. A later
        // rank in the same pool can still give up an opening claim.
        let running =
            |writer: &RowKey, batch: &Batch| boundary.keeps((writer.aspect(), batch.owner));
        let deferred: BTreeSet<_> = self
            .ranked
            .iter()
            .filter(|(w, b)| running(w, b))
            .map(|(w, b)| (w.aspect(), b.owner))
            .collect();
        let closed = self.ranked.iter().filter(|(w, b)| !running(w, b));
        for (&writer, batch) in self.batches.iter().chain(closed) {
            for local in batch.rows.rows.keys() {
                let table = TableId::new(local.0);
                if schema.address(table).is_none() {
                    continue;
                }
                if index.is_multiple_of(1024) {
                    work.checkpoint()?;
                }
                index += 1;
                let other = arrivals.insert((batch.owner, table, &local.1), writer);
                let replacing = if let Some(child) = address_holder(
                    &schema,
                    &mut tx.rows,
                    batch.at,
                    batch.owner,
                    table,
                    &local.1,
                )? {
                    let subject = source(tx, child)?
                        .ok_or(Error::Corrupt("missing holder source"))?
                        .subject;
                    let prior = ownership(subject, writer.aspect());
                    Some(self.replacing(prior))
                } else {
                    None
                };
                if contested_claim(other.is_some(), replacing) {
                    conflicts.insert((writer, table));
                    if let Some(other) = other {
                        conflicts.insert((other, table));
                    }
                }
            }
        }
        // A contested address is already a refusal on the claimant. It
        // must never become a second, spurious miss on a referrer.
        let mut missing = Vec::new();
        for (&writer, batch) in &self.batches {
            let (_, decl) = schema
                .producer(writer.aspect())
                .ok_or(Error::Corrupt("missing emitter"))?;
            for &kind in &decl.links {
                let rel = schema.relation(kind)?;
                for (left, right) in links::pairs(&batch.rows, kind, rel.from(), rel.linked_field())
                {
                    for (table, end) in [(rel.from(), left), (rel.to(), right)] {
                        let EmittedEndpoint::Keyed(key) = end else {
                            continue;
                        };
                        if index.is_multiple_of(1024) {
                            work.checkpoint()?;
                        }
                        let output = schema
                            .emitter(table)
                            .ok_or(Error::Corrupt("missing reference producer"))?;
                        // A pending ranked proposal can transfer even a hit.
                        // A stable hit needs no provisional wait, but a miss
                        // must still allow the first round of name wakes.
                        let pool = (output, batch.owner);
                        let ranked = schema.ranked_stage(output).is_some();
                        let pending = names.outputs.contains(&output);
                        let held =
                            ranked && pending && (boundary.runs(pool) || deferred.contains(&pool));
                        let running =
                            pending && (boundary.runs(pool) || ranked && boundary.keeps(pool));
                        let present = if held {
                            false
                        } else if arrivals.contains_key(&(batch.owner, table, &key)) {
                            true
                        } else if let Some(child) = address_holder(
                            &schema,
                            &mut tx.rows,
                            batch.at,
                            batch.owner,
                            table,
                            &key,
                        )? {
                            let subject = source(tx, child)?
                                .ok_or(Error::Corrupt("missing holder source"))?
                                .subject;
                            let prior = ownership(subject, output);
                            !self.replacing(prior)
                        } else {
                            false
                        };
                        decisions =
                            admit_references(decisions, index, usize::from(present), running);
                        index += 1;
                        if !present && !running {
                            let (anchor, _) = schema.link_anchor(rel, decl.output)?;
                            let field = *decl
                                .reference_fields
                                .get(&kind)
                                .ok_or(Error::Corrupt("missing reference field"))?;
                            let row = decl
                                .keys
                                .iter()
                                .find(|k| k.table == anchor)
                                .map_or(field, |k| k.name);
                            missing.push((writer, anchor, row, field));
                        }
                    }
                }
            }
        }
        for (writer, table) in conflicts {
            let row = schema
                .address(table)
                .ok_or(Error::Corrupt("missing key declaration"))?
                .name;
            self.refuse(
                table,
                writer.entity(),
                writer.aspect(),
                "",
                Error::ContestedKey {
                    row,
                    subject: writer.entity(),
                },
            );
        }
        if let ReferenceAdmission::Refuse(_) = decisions {
            for (writer, table, row, field) in missing {
                let subject = writer.entity();
                self.refuse(
                    table,
                    subject,
                    writer.aspect(),
                    field,
                    Error::BrokenReference(crate::BrokenReference {
                        row,
                        field,
                        subject,
                        breach: crate::ReferenceBreach::Missing,
                    }),
                );
            }
        }
        self.judge(tx, work, None)?;
        if decisions == ReferenceAdmission::Wait {
            return Ok(false);
        }
        self.ranked.retain(|writer, batch| running(writer, batch));
        for (&writer, batch) in &self.batches {
            for (local, child) in super::slots(tx, writer, &mut names.settled)? {
                if !batch.rows.rows.contains_key(&local) {
                    names.depart(tx, writer, local, child)?;
                }
            }
        }
        Ok(true)
    }

    fn take_claims(&mut self, tx: &mut Tx) -> Result<(), Error> {
        let ready: Vec<_> = self
            .claims
            .extract_if(.., |_, (writer, _)| !self.ranked.contains_key(writer))
            .map(|(_, (_, claim))| claim)
            .collect();
        move_claims(
            &tx.schema,
            &mut tx.rows,
            (&[], &ready),
            tx.previewer.as_ref(),
        )
    }

    /// Only materialized writers have queued links. Their ready links
    /// must travel with the rows even while unrelated sets remain frozen.
    pub(in crate::commit) fn bind(&mut self, tx: &mut Tx, work: &Work) -> Result<(), Error> {
        let schema = tx.schema.clone();
        let mut diffs = Vec::new();
        let mut requests = 0usize;
        let mut admission = ReferenceAdmission::Bind;
        for (writer, (owner, rows, _)) in self.links.extract_if(.., |_, (_, _, waiting)| !*waiting)
        {
            let (_, decl) = schema
                .producer(writer.aspect())
                .ok_or(Error::Corrupt("missing writer"))?;
            let current = previous(tx, writer)?;
            let mut lookup = |tx: &mut Tx, table, key: &worth_value::InlineBytes| {
                if requests.is_multiple_of(1024) {
                    work.checkpoint()?;
                }
                requests += 1;
                let Some(at) = locate(&mut tx.rows, writer.entity())? else {
                    return Err(Error::Corrupt("unplaced writer"));
                };
                let holder = address_holder(&schema, &mut tx.rows, at, owner, table, key)?;
                admission =
                    admit_references(admission, requests, usize::from(holder.is_some()), false);
                Ok(holder)
            };
            let diff = links::resolve(tx, decl, writer.entity(), &current, &rows, &mut lookup)?;
            for &(table, field, _) in &diff.missing {
                let row = decl
                    .keys
                    .iter()
                    .find(|k| k.table == table)
                    .map_or(field, |k| k.name);
                let subject = writer.entity();
                let at = (
                    table,
                    subject,
                    writer.aspect(),
                    field,
                    Disclosers::default(),
                );
                self.refusals
                    .entry(at)
                    .or_insert(Refused::Law(Error::BrokenReference(
                        crate::BrokenReference {
                            row,
                            field,
                            subject,
                            breach: crate::ReferenceBreach::Missing,
                        },
                    )));
            }
            diffs.push(diff);
        }
        // Leave failures from a collecting wave for canonical selection
        // alongside the boundary's address and reference failures.
        if (self.batches.is_empty() && self.ranked.is_empty()) || requests != 0 {
            self.judge(tx, work, None)?;
        }
        if admission != ReferenceAdmission::Bind {
            return Err(Error::Corrupt("unresolved reference after admission"));
        }
        for diff in diffs {
            diff.apply(tx, Some(work))?;
        }
        if requests != 0 {
            work.checkpoint()?;
        }
        Ok(())
    }
}

impl Pending {
    pub(in crate::commit) fn close(
        &mut self,
        tx: &mut Tx,
        boundary: &Boundary,
        work: &Work,
    ) -> Result<(), Error> {
        let schema = tx.schema.clone();
        let mut cohort = std::mem::take(&mut self.cohort);
        // Other groups may still have unfinished suppliers. Their scalars,
        // claims and rows must remain frozen until their own boundary.
        let held: BTreeMap<_, _> = cohort
            .batches
            .extract_if(.., |w, _| !boundary.includes(w.aspect()))
            .collect();
        if !cohort.partition(tx, self, boundary, work)? {
            cohort.batches.extend(held);
            self.cohort = cohort;
            return self.settle(tx, boundary);
        }
        let mut batches: Vec<_> = std::mem::replace(&mut cohort.batches, held)
            .into_iter()
            .collect();
        batches.sort_by_key(|(w, b)| (b.at.scope, b.owner, w.aspect(), w.entity()));
        self.cohort = cohort;
        let mut outputs = Vec::with_capacity(batches.len());
        for (writer, batch) in batches {
            let (_, decl) = schema
                .producer(writer.aspect())
                .ok_or(Error::Corrupt("missing emitter"))?;
            materialize(tx, decl, writer.entity(), batch.at, &batch.rows, self)?;
            outputs.push((writer.entity(), batch.at, writer.aspect(), batch.output));
        }
        erase_unclaimed(tx, self)?;
        self.settle(tx, boundary)?;
        self.cohort.take_claims(tx)?;
        self.cohort.bind(tx, work)?;
        crate::commit::settle::publish_outputs(tx, outputs)
    }
}
