//! Only the candidate and its observed branch and home reads enter a wave.
//! No worker owns a transaction, opens a view or takes the publication lock.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use worth_authz::Audience;
use worth_exec::Work;
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{BlobRef, Value};

use super::{prefix::PrefixReader, StagedBlobId, Tx};
use crate::indexes::{IndexProbe, IndexSet};
use crate::regions::{mixes, RowCrossing};
use crate::rows::{aspect_key, directory_key, locate, DirectoryRow, Draft, ReadSet, RowKey};
use crate::schema::Schema;
use crate::Error;

/// An immutable prefix shared by a wave. Each evaluation forks just the
/// two candidate pointers and starts with an empty read set.
#[derive(Clone)]
struct FieldSnapshot {
    rows: Draft,
    home: Draft,
    schema: Schema,
    audience: Audience,
    base: IndexSet,
    current: IndexSet,
}

/// A point reader of ordinary or speculative draft rows.
pub struct FieldReader<'a> {
    pub(super) committed: bool,
    pub(super) prefix: Option<PrefixReader<'a>>,
    pub(crate) rows: &'a mut Draft,
    pub(crate) home: &'a mut Draft,
    pub(crate) schema: &'a Schema,
    pub(crate) audience: Audience,
}

/// Evidence of one evaluation. Drop it on retry or on an unobserved suffix.
struct FieldReads {
    rows: ReadSet,
    home: ReadSet,
    panicked: bool,
    basis: ReadSet,
    probes: Vec<IndexProbe>,
}

/// Field keys whose cells changed during one successful stage.
struct FieldChanges {
    keys: Vec<RowKey>,
    indexes: Vec<RowCrossing>,
}

impl FieldReads {
    fn conflicts(&self, prior: &[FieldChanges], base: &FieldSnapshot) -> bool {
        // Home reads decide authority on the committed basis. A staged
        // record reference cannot affect what the evaluator may read.
        let asked: Vec<_> = self.probes.iter().map(IndexProbe::region).collect();
        // A changed row counts wherever either image lies in a region the
        // evaluation asked of the accepted prefix, found or empty.
        let reaches = |change: &RowCrossing| {
            asked
                .iter()
                .any(|region| region.as_ref().is_none_or(|r| change.touches(r)))
        };
        let mixed = |change| asked.iter().flatten().any(|region| mixes(change, region));
        self.panicked
            || prior.iter().any(|write| {
                write.keys.iter().any(|key| self.rows.observes(key))
                    || (write.indexes.iter())
                        .any(|change| mixed(change) || reaches(change) && base.observable(change))
            })
    }
}

impl FieldSnapshot {
    fn observable(&self, change: &RowCrossing) -> bool {
        let Some(image) = change.before.as_ref().or(change.after.as_ref()) else {
            return false;
        };
        let (aspect, id) = (image.lane.aspect(), image.row);
        // A failed disclosure must not certify speculative reuse.
        let mut visible = super::probes::visibility(
            &self.schema,
            Some(self.audience),
            self.rows.base(),
            self.home.base(),
            aspect,
        );
        visible(id).unwrap_or(true)
    }

    fn evaluate<D>(&self, run: impl FnOnce(FieldReader<'_>) -> D) -> (Option<D>, FieldReads) {
        let mut rows = self.rows.fork();
        let mut home = self.home.fork();
        let mut basis = self.rows.fork();
        let mut probes = Vec::new();
        let reader = FieldReader {
            committed: false,
            prefix: Some(PrefixReader {
                basis: Some(&mut basis),
                base: &self.base,
                current: &self.current,
                probes: &mut probes,
            }),
            rows: &mut rows,
            home: &mut home,
            schema: &self.schema,
            audience: self.audience,
        };
        // Keep the deciding reads inside the executor's unwind boundary.
        // As in ordered_batch, never reuse a speculative panic after item zero.
        let answer = catch_unwind(AssertUnwindSafe(|| run(reader))).ok();
        let panicked = answer.is_none();
        (
            answer,
            FieldReads {
                panicked,
                basis: basis.into_reads(),
                probes,
                rows: rows.into_reads(),
                home: home.into_reads(),
            },
        )
    }
}

impl FieldReader<'_> {
    pub(super) fn committed_at(&mut self, entity: EntityId) -> Result<Option<DirectoryRow>, Error> {
        let at = self.rows.get_committed(&directory_key(entity))?;
        at.map(|at| DirectoryRow::decode(&at)).transpose()
    }

    /// Where the opening head places `entity`, or where this draft does when
    /// that head lacks it: a merge's source, or the action itself, created it.
    pub(crate) fn placed(&mut self, entity: EntityId) -> Result<Option<DirectoryRow>, Error> {
        match self.committed_at(entity)? {
            None if !self.committed => locate(self.rows, entity),
            at => Ok(at),
        }
    }

    pub fn exists(&mut self, entity: EntityId) -> Result<bool, Error> {
        if self.committed {
            return Ok(self.committed_at(entity)?.is_some());
        }
        Ok(locate(self.rows, entity)?.is_some())
    }

    pub fn get(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Vec<Value>>, Error> {
        if self.schema.measured(aspect) {
            return Err(Error::UnknownAspect(aspect));
        }
        if self.committed {
            let at = self.committed_at(entity)?;
            let key = aspect_key(at.ok_or(Error::UnknownEntity(entity))?, entity, aspect);
            let fields = self.rows.get_committed(&key)?;
            let fields = fields.map(|c| c.materialize(self.rows.base().pages()));
            return Ok(fields.transpose()?.map(|c| c.to_vec()));
        }
        self.rows.aspect_cell(entity, aspect)
    }
}

impl Tx {
    pub fn field_reader(&mut self) -> Result<FieldReader<'_>, Error> {
        let audience = self.audience()?;
        Ok(FieldReader {
            committed: false,
            prefix: Some(PrefixReader {
                basis: None,
                base: &self.indexes,
                current: &self.indexes,
                probes: self.probes.get_mut(),
            }),
            audience,
            schema: &self.schema,
            rows: &mut self.rows,
            home: &mut self.home,
        })
    }
}

/// Only row, field and edge storage. No effects or transaction controls.
pub struct FieldWrites<'a> {
    pub(super) tx: &'a mut Tx,
}

struct Rollback<'a> {
    tx: &'a mut Tx,
    saved: Option<(Draft, Draft)>,
    unfollowed: bool,
    pending: usize,
    postures: usize,
    created: BTreeMap<(worth_id::TableId, worth_id::ScopeKey), u64>,
    edges: BTreeMap<RowKey, super::tx_graph::EdgeOrigin>,
}

impl Drop for Rollback<'_> {
    fn drop(&mut self) {
        if let Some((rows, home)) = self.saved.take() {
            self.tx.rows.end_stage();
            self.tx.rows.restore(rows);
            self.tx.home.restore(home);
            self.tx.unfollowed = self.unfollowed;
            self.tx.blobs.pending.truncate(self.pending);
            self.tx.postures.truncate(self.postures);
            self.tx.created = std::mem::take(&mut self.created);
            self.tx.edges = std::mem::take(&mut self.edges);
        }
    }
}

impl Tx {
    pub fn field_writes(&mut self) -> FieldWrites<'_> {
        FieldWrites { tx: self }
    }

    fn field_checkpoint(&mut self) -> Result<(Rollback<'_>, FieldSnapshot), Error> {
        self.follow_written_edges()?;
        let current = self.indexes.prefix(&self.schema, &mut self.rows)?;
        let base = FieldSnapshot {
            base: self.indexes.clone(),
            current,
            rows: self.rows.fork(),
            home: self.home.fork(),
            schema: self.schema.clone(),
            audience: self.audience()?,
        };
        let rollback = Rollback {
            saved: Some((base.rows.fork(), base.home.fork())),
            unfollowed: self.unfollowed,
            pending: self.blobs.pending.len(),
            postures: self.postures.len(),
            created: self.created.clone(),
            edges: self.edges.clone(),
            tx: self,
        };
        Ok((rollback, base))
    }

    /// Roll back exactly the state writable through FieldWrites. Reads stay
    /// with this transaction even when the enclosing action catches a refusal.
    pub fn edit_fields<T: Sync, D: Send, E>(
        &mut self,
        work: &Work,
        items: &[T],
        evaluate: impl Fn(&Work, FieldReader<'_>, &T) -> Result<D, E> + Sync,
        mut stage: impl FnMut(FieldWrites<'_>, D) -> Result<(), E>,
    ) -> Result<(), E>
    where
        E: From<Error> + From<worth_exec::Error> + Send,
    {
        let (mut rollback, base) = self.field_checkpoint()?;
        let serial = RefCell::new((rollback.tx.field_writes(), &mut stage, 0usize));
        work.speculate_ordered_waves(
            &base,
            items,
            |_, _| true,
            |child, state, item| Ok(state.evaluate(|reader| evaluate(child, reader, item))),
            |prior, reads| reads.conflicts(prior, &base),
            |state, proposal, reads| {
                let (writer, apply, index) = &mut *serial.borrow_mut();
                writer.begin_stage(state, &base, reads);
                let value =
                    proposal.ok_or(worth_exec::Error::WorkerPanicked { index: *index })??;
                *index += 1;
                apply(writer.tx.field_writes(), value)?;
                writer.finish_stage(state).map_err(E::from)
            },
        )?;
        rollback.saved = None;
        Ok(())
    }
}

impl FieldWrites<'_> {
    fn begin_stage(&mut self, state: &mut FieldSnapshot, base: &FieldSnapshot, reads: FieldReads) {
        // Release the last reference to the prior prefix before staging.
        // Only the first change copies the opening overlay.
        state.rows = base.rows.fork();
        state.home = base.home.fork();
        self.tx.probes.get_mut().extend(reads.probes);
        self.tx.rows.adopt(reads.rows);
        self.tx.rows.adopt(reads.basis);
        self.tx.home.adopt(reads.home);
        self.tx.rows.begin_stage();
    }

    fn finish_stage(&mut self, state: &mut FieldSnapshot) -> Result<FieldChanges, Error> {
        self.tx.follow_written_edges()?;
        let originals = self.tx.rows.end_stage();
        let mut indexes = Vec::new();
        state.current.advance_prefix(
            &state.schema,
            &mut self.tx.rows,
            &originals,
            Some(&mut indexes),
        )?;
        let mut changed = Vec::new();
        for (key, before) in originals {
            if self.tx.rows.peek(&key)? != before {
                changed.push(key);
            }
        }
        state.rows = self.tx.rows.fork();
        state.home = self.tx.home.fork();
        Ok(FieldChanges {
            keys: changed,
            indexes,
        })
    }

    pub fn visible(&mut self, entity: EntityId) -> Result<bool, Error> {
        self.tx.field_reader()?.visible(entity)
    }

    /// As [`FieldReader::disclosed_aspects`] answers it.
    pub fn disclosed_aspects(
        &mut self,
        entity: EntityId,
        aspects: &[SchemaAspectId],
    ) -> Result<Option<Vec<bool>>, Error> {
        self.tx.field_reader()?.disclosed_aspects(entity, aspects)
    }

    pub fn get(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Vec<Value>>, Error> {
        self.tx.get(entity, aspect)
    }

    pub fn put(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        fields: Vec<Value>,
    ) -> Result<(), Error> {
        self.tx.put(entity, aspect, fields)
    }

    pub fn remove(&mut self, entity: EntityId, aspect: SchemaAspectId) -> Result<(), Error> {
        self.tx.remove(entity, aspect)
    }

    /// Track a prospective reference before placing the row or taking any markers.
    pub fn require_record(&mut self, record: EntityId) -> Result<(), Error> {
        self.tx.require_record(record)
    }

    pub fn reference_record(&mut self, from: EntityId, record: EntityId) -> Result<(), Error> {
        self.tx.reference_record(from, record)
    }

    pub fn unreference_record(&mut self, from: EntityId, record: EntityId) -> Result<(), Error> {
        self.tx.unreference_record(from, record)
    }

    pub fn check_blob_field(
        &self,
        entity: Option<EntityId>,
        aspect: SchemaAspectId,
        blob: BlobRef,
    ) -> Result<(), Error> {
        // A row yet to be minted cannot hold a pending attachment.
        self.tx
            .check_blob_field(entity.ok_or_else(super::unavailable)?, aspect, blob)
    }

    pub fn bind_blob(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        staged: StagedBlobId,
    ) -> Result<(), Error> {
        self.tx.bind_blob(entity, aspect, staged)
    }
}
