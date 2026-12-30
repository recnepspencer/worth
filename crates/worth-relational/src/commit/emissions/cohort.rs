//! Unranked complete sets stay frozen until their boundary. The claim
//! index is the only key directory, even while an attempt is private.
use super::{
    boundary::owner_of, erase_unclaimed, links, materialize, previous, source, Boundary, Emissions,
    Error, Pending, Tx,
};
use crate::constraints::{address_holder, move_claims, Held, Observation};
use crate::kernel::{admit_references, ReferenceAdmission};
use crate::rows::{locate, ownership, DirectoryRow, RowKey, StoredCell};
use crate::schema::EmittedEndpoint;
use std::collections::{BTreeMap, BTreeSet};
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
    pub(super) links: BTreeMap<RowKey, (EntityId, Emissions, bool)>,
    pub(super) claims: Vec<Held>,
    refusals: BTreeMap<(TableId, EntityId, SchemaAspectId, &'static str), Error>,
}

impl Cohort {
    pub(in crate::commit) fn collect(
        &mut self,
        tx: &mut Tx,
        subject: EntityId,
        aspect: SchemaAspectId,
        at: DirectoryRow,
        (output, rows): (Option<StoredCell>, Emissions),
    ) -> Result<(), Error> {
        let owner = owner_of(tx, subject)?;
        self.batches.insert(
            ownership(subject, aspect),
            Batch {
                owner,
                at,
                output,
                rows,
            },
        );
        Ok(())
    }

    pub(super) fn cancel(&mut self, writer: RowKey) {
        self.batches.remove(&writer);
        self.links.remove(&writer);
    }

    pub(super) fn waiting(&self) -> impl Iterator<Item = (SchemaAspectId, EntityId, u64)> + '_ {
        self.batches.keys().map(|w| (w.aspect(), w.entity(), 0))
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
            .entry((table, subject, output, field))
            .or_insert(error);
    }

    fn judge(&mut self, tx: &mut Tx) -> Result<(), Error> {
        let mut hidden = false;
        for ((_, subject, output, _), error) in std::mem::take(&mut self.refusals) {
            if let Some(sees) = &tx.previewer {
                if !sees(subject, Observation::Field(output, Some(&tx.rows)))? {
                    continue;
                }
            } else if let Some(actor) = tx.authority.account_principal()
                && !crate::commit::settle::observes_output(tx, actor, subject, output)
                    .unwrap_or(false)
            {
                hidden = true;
                continue;
            }
            return Err(error);
        }
        if hidden {
            return Err(crate::constraints::unreadable(tx.branch()));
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
        for (&writer, batch) in &self.batches {
            for local in batch.rows.rows.keys() {
                let table = TableId::new(local.0);
                if schema.address(table).is_none() {
                    continue;
                }
                if index.is_multiple_of(1024) {
                    work.checkpoint()?;
                }
                index += 1;
                if let Some(other) = arrivals.insert((batch.owner, table, &local.1), writer) {
                    conflicts.extend([(writer, table), (other, table)]);
                }
                if let Some(child) = address_holder(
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
                    if !self.batches.contains_key(&prior) {
                        conflicts.insert((writer, table));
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
                        let running = boundary.runs((output, batch.owner));
                        let present = if arrivals.contains_key(&(batch.owner, table, &key)) {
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
                            !self.batches.contains_key(&ownership(subject, output))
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
        self.judge(tx)?;
        if decisions == ReferenceAdmission::Wait {
            return Ok(false);
        }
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
        if !self.claims.is_empty() {
            move_claims(
                &tx.schema,
                &mut tx.rows,
                (&[], &self.claims),
                tx.previewer.as_ref(),
            )?;
            self.claims.clear();
        }
        Ok(())
    }

    pub(in crate::commit) fn finish_wave(&mut self, tx: &mut Tx, work: &Work) -> Result<(), Error> {
        if self.batches.is_empty() {
            self.bind(tx, work)
        } else {
            self.take_claims(tx)
        }
    }

    fn bind(&mut self, tx: &mut Tx, work: &Work) -> Result<(), Error> {
        self.take_claims(tx)?;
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
                self.refusals
                    .entry((table, subject, writer.aspect(), field))
                    .or_insert(Error::BrokenReference(crate::BrokenReference {
                        row,
                        field,
                        subject,
                        breach: crate::ReferenceBreach::Missing,
                    }));
            }
            diffs.push(diff);
        }
        self.judge(tx)?;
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
        if !cohort.partition(tx, self, boundary, work)? {
            self.cohort = cohort;
            return self.settle(tx, boundary);
        }
        let mut batches: Vec<_> = std::mem::take(&mut cohort.batches).into_iter().collect();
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
        self.cohort.bind(tx, work)?;
        crate::commit::settle::publish_outputs(tx, outputs)
    }
}
