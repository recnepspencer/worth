//! Only the candidate and its observed branch and home reads enter a wave.
//! No worker owns a transaction, opens a view or takes the publication lock.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use worth_authz::Audience;
use worth_exec::Work;
use worth_id::{EntityId, SchemaAspectId};
use worth_value::{BlobRef, Value};

use super::{StagedBlobId, Tx};
use crate::constraints::Facts;
use crate::rows::{aspect_key, locate, require, Cell, Committed, Draft, ReadSet, RowKey};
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
}

/// A point reader of ordinary or speculative draft rows.
pub struct FieldReader<'a> {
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
}

/// Field keys whose cells changed during one successful stage.
struct FieldChanges(Vec<RowKey>);

impl FieldReads {
    fn conflicts(&self, prior: &[FieldChanges]) -> bool {
        // Home reads decide authority on the committed basis. A staged
        // record reference cannot affect what the evaluator may read.
        self.panicked
            || prior
                .iter()
                .any(|write| write.0.iter().any(|key| self.rows.observes(key)))
    }
}

impl FieldSnapshot {
    fn evaluate<D>(&self, run: impl FnOnce(FieldReader<'_>) -> D) -> (Option<D>, FieldReads) {
        let mut rows = self.rows.fork();
        let mut home = self.home.fork();
        let reader = FieldReader {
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
                rows: rows.into_reads(),
                home: home.into_reads(),
            },
        )
    }
}

impl FieldReader<'_> {
    pub fn exists(&mut self, entity: EntityId) -> Result<bool, Error> {
        Ok(locate(self.rows, entity)?.is_some())
    }

    pub fn get(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Vec<Value>>, Error> {
        self.rows.aspect_cell(entity, aspect)
    }
}

impl Tx {
    pub fn field_reader(&mut self) -> Result<FieldReader<'_>, Error> {
        Ok(FieldReader {
            audience: self.audience()?,
            schema: &self.schema,
            rows: &mut self.rows,
            home: &mut self.home,
        })
    }

    pub(crate) fn read_facts<R>(
        rows: &mut Draft,
        home: &mut Draft,
        decide: impl FnOnce(&Facts<'_, Committed<'_>, Committed<'_>>) -> R,
    ) -> Result<R, Error> {
        let (home_rows, branch_rows) =
            (Committed(RefCell::new(home)), Committed(RefCell::new(rows)));
        let facts = Facts::new(&home_rows, &branch_rows);
        let decided = decide(&facts);
        let loaded = facts.settle();
        loaded.map(|()| decided)
    }
}

/// The subset of Tx touched by typed field storage. No access to pins,
/// schedules, effects, transaction controls or entity creation.
pub struct FieldWrites<'a> {
    tx: &'a mut Tx,
    before: Option<&'a mut BTreeMap<RowKey, Option<Cell>>>,
}

struct Rollback<'a> {
    tx: &'a mut Tx,
    saved: Option<(Draft, Draft, bool, usize)>,
}

impl Drop for Rollback<'_> {
    fn drop(&mut self) {
        if let Some((rows, home, unfollowed, pending)) = self.saved.take() {
            self.tx.rows.restore(rows);
            self.tx.home.restore(home);
            self.tx.unfollowed = unfollowed;
            self.tx.blobs.pending.truncate(pending);
        }
    }
}

impl Tx {
    pub fn field_writes(&mut self) -> FieldWrites<'_> {
        FieldWrites {
            tx: self,
            before: None,
        }
    }

    fn field_checkpoint(&mut self) -> Result<(Rollback<'_>, FieldSnapshot), Error> {
        let base = FieldSnapshot {
            rows: self.rows.fork(),
            home: self.home.fork(),
            schema: self.schema.clone(),
            audience: self.audience()?,
        };
        let rollback = Rollback {
            saved: Some((
                base.rows.fork(),
                base.home.fork(),
                self.unfollowed,
                self.blobs.pending.len(),
            )),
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
        // Workers have no handle to this borrow. A domain refusal is data
        // until its dependencies have been validated against prior stages.
        let serial = RefCell::new((rollback.tx.field_writes(), &mut stage, 0usize));
        work.speculate_ordered_waves(
            &base,
            items,
            |_, _| true,
            |child, state, item| Ok(state.evaluate(|reader| evaluate(child, reader, item))),
            |prior, reads| reads.conflicts(prior),
            |state, proposal, reads| {
                let (writer, apply, index) = &mut *serial.borrow_mut();
                // Release the last reference to the prior prefix before
                // staging. Only the first change copies the opening overlay.
                state.clone_from(&base);
                writer.apply(state, reads, |tx| {
                    let value =
                        proposal.ok_or(worth_exec::Error::WorkerPanicked { index: *index })??;
                    *index += 1;
                    apply(tx, value)
                })
            },
        )?;
        rollback.saved = None;
        Ok(())
    }
}

impl FieldWrites<'_> {
    /// Called only in serial order, after validation.
    fn apply<E: From<Error>>(
        &mut self,
        state: &mut FieldSnapshot,
        reads: FieldReads,
        stage: impl FnOnce(FieldWrites<'_>) -> Result<(), E>,
    ) -> Result<FieldChanges, E> {
        self.tx.rows.adopt(reads.rows);
        self.tx.home.adopt(reads.home);
        let mut originals = BTreeMap::new();
        stage(FieldWrites {
            tx: self.tx,
            before: Some(&mut originals),
        })?;
        let mut changed = Vec::new();
        for (key, before) in originals {
            if self.tx.rows.peek(&key)? != before {
                changed.push(key);
            }
        }
        state.rows = self.tx.rows.fork();
        state.home = self.tx.home.fork();
        Ok(FieldChanges(changed))
    }

    pub fn visible(&mut self, entity: EntityId) -> Result<bool, Error> {
        self.tx.field_reader()?.visible(entity)
    }

    pub fn get(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
    ) -> Result<Option<Vec<Value>>, Error> {
        self.tx.get(entity, aspect)
    }

    fn note(&mut self, entity: EntityId, aspect: SchemaAspectId) -> Result<(), Error> {
        if let Some(before) = &mut self.before {
            let key = aspect_key(require(&mut self.tx.rows, entity)?, entity, aspect);
            before.entry(key).or_insert(self.tx.rows.peek(&key)?);
        }
        Ok(())
    }

    pub fn put(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        fields: Vec<Value>,
    ) -> Result<(), Error> {
        self.note(entity, aspect)?;
        self.tx.put(entity, aspect, fields)
    }

    pub fn remove(&mut self, entity: EntityId, aspect: SchemaAspectId) -> Result<(), Error> {
        self.note(entity, aspect)?;
        self.tx.remove(entity, aspect)
    }

    pub fn reference_record(&mut self, from: EntityId, record: EntityId) -> Result<(), Error> {
        self.tx.reference_record(from, record)
    }

    pub fn unreference_record(&mut self, from: EntityId, record: EntityId) -> Result<(), Error> {
        self.tx.unreference_record(from, record)
    }

    pub fn check_blob_field(
        &self,
        entity: EntityId,
        aspect: SchemaAspectId,
        blob: BlobRef,
    ) -> Result<(), Error> {
        self.tx.check_blob_field(entity, aspect, blob)
    }

    pub fn bind_blob(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        staged: StagedBlobId,
    ) -> Result<(), Error> {
        self.note(entity, aspect)?;
        self.tx.bind_blob(entity, aspect, staged)
    }
}
