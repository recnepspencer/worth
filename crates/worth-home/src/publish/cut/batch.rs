//! Splice privately, assign the whole WAL batch, then install under the writer.
//!
//! A clean open defers its incarnation. Every cut of that open splices it
//! first, at the next LSN, and decides on the root after it; it reaches
//! the WAL only together with the first record that needs it, in the same
//! assignment and sync. A cut that logs nothing else writes nothing.
use super::{Change, Need, Prepared};
use crate::publish::group::Submission;
use crate::Error;
use crate::{blob_gc::Reachability, close::WriterGuard, shown::Showing, Home, Writer};
use std::sync::Arc;
use worth_id::{CommitSeq, Stamp};
use worth_relational::{splice, DbRoot, LogPosition, RootDelta, Staged};
use worth_store::{AppendFailure, Error as StoreError, Store};

pub(super) enum Failure {
    Rejected(Error),
    Uncertain(Error),
}

struct Step {
    bytes: Vec<u8>,
    staged: Arc<Staged>,
    at: LogPosition,
    showing: Showing,
}

/// A device panic leaves the assigned prefix to recovery. Wake readers
/// and close even if a pending publication will never become visible.
struct Publishing<'a>(Option<&'a Home>);

impl Drop for Publishing<'_> {
    fn drop(&mut self) {
        if let Some(home) = self.0 {
            home.poisoned_by(Error::Poisoned);
        }
    }
}

pub(super) struct Batch {
    pub(super) root: Arc<DbRoot>,
    pub(super) start: u64,
    pub(super) last: u64,
    bytes: usize,
    steps: Vec<Step>,
    charges: Option<Vec<worth_store::BlobCharges>>,
    /// The spilled fields of the cut's records, stored ahead of them and
    /// held until the cut is published.
    pins: Vec<worth_store::BlobPin>,
    pub(super) maintenance: bool,
    pub(super) reply: super::provider::ReplyExpiry,
    /// Whether `steps` begins with the open's deferred incarnation.
    opening: bool,
}

impl Batch {
    pub(super) fn new(home: &Home, writer: &Writer, maintenance: bool) -> Result<Self, Error> {
        let start = home.last_lsn().get();
        let mut batch = Self {
            root: writer.root.clone(),
            start,
            last: start,
            bytes: 0,
            steps: Vec::new(),
            // Enrollment starts under the writer. A provisional hold can
            // disappear, but a cut must charge every record or none.
            charges: home.store().archive_holding().then(Vec::new),
            pins: Vec::new(),
            maintenance,
            reply: Default::default(),
            opening: false,
        };
        if writer.opening.is_some() {
            batch.open(home)?;
        }
        Ok(batch)
    }

    /// Whether this cut decides on the open's deferred incarnation.
    pub(super) fn opening(&self) -> bool {
        self.opening
    }

    /// Splice the incarnation the eager open would have published, with
    /// its maintenance clock. Gestures and bootstraps never defer.
    fn open(&mut self, home: &Home) -> Result<(), Error> {
        let delta = RootDelta::Incarnation {
            number: home.incarnation(),
            declarations: home.shared.declarations.binding,
            bootstrap: None,
        };
        let mut prepared = home.prepare_delta(
            &self.root,
            &crate::lanes::LaneSet::none(),
            (delta, None),
            Default::default(),
        )?;
        let at = self.next(home)?;
        let mut next = (*self.root).clone();
        splice(&mut next, &mut prepared.staged, at)?;
        let bytes = prepared.log.finish(home.shared.clock.maintenance_floor())?;
        self.push(home, prepared.staged, prepared.sync, (next, at), bytes)?;
        self.opening = true;
        Ok(())
    }

    fn next(&self, home: &Home) -> Result<LogPosition, Error> {
        let lsn = self.last.checked_add(1).ok_or(StoreError::Exhausted)?;
        Ok(LogPosition {
            lsn,
            stamp: Stamp::new(home.store().epoch(), CommitSeq::new(lsn)),
        })
    }

    fn records(&self) -> usize {
        self.steps.len().saturating_sub(usize::from(self.opening))
    }

    /// The deferred incarnation is one more WAL record and one more change.
    pub(super) fn full(&self, bytes: usize, changes: usize) -> bool {
        let changes = changes + usize::from(self.opening);
        self.records() > 0
            && (self.bytes + bytes > Store::MAX_BATCH_BYTES || changes > Store::MAX_BATCH_RECORDS)
    }

    pub(super) fn add(
        &mut self,
        home: &Home,
        mut prepared: Prepared,
        action: Option<&Submission>,
    ) -> Result<Option<Change>, Error> {
        let at = self.next(home)?;
        let mut next = (*self.root).clone();
        let mut effects = splice(&mut next, &mut prepared.staged, at)?;
        // The decision point. Release all revision locks before any I/O.
        let clock = home.check_publication_time(
            action,
            &self.root,
            &prepared.validity,
            self.maintenance,
            prepared.staged.touches_home(),
        )?;
        // Neither the private splice nor the provider outcome has escaped.
        // Select the expiry disposition under the same writer and finish
        // only that record with the exact sample that decided the lease.
        if self.reply.expired(clock) {
            let Some(retirement) = self.reply.retirement()? else {
                return Ok(None);
            };
            prepared = home.prepare_delta(
                &self.root,
                &crate::lanes::LaneSet::none(),
                (retirement, None),
                Default::default(),
            )?;
            next = (*self.root).clone();
            effects = splice(&mut next, &mut prepared.staged, at)?;
        } else if let Some(action) = action {
            // Decided, and its record fits a frame: only now do the
            // action's spilled fields reach the store, ahead of the record
            // naming them. A refused action leaves the store untouched.
            self.pins.extend(action.blobs.flush_overlay()?);
        }
        // Every record passes here, a home-only one built outside a seal
        // included: what the action's overlay did not just store is stored.
        let blobs = home.store().blobs();
        (self.pins).extend(worth_relational::keep_spills(blobs, &prepared.spills)?);
        let bytes = prepared.log.finish(clock)?;
        let (staged, need) = self.push(home, prepared.staged, prepared.sync, (next, at), bytes)?;
        Ok(Some(Change {
            commit: staged.commit,
            branch: staged.branch,
            at,
            effects,
            need,
        }))
    }

    fn push(
        &mut self,
        home: &Home,
        staged: Staged,
        sync: bool,
        (next, at): (DbRoot, LogPosition),
        bytes: Vec<u8>,
    ) -> Result<(Arc<Staged>, Need), Error> {
        if let Some(charges) = &mut self.charges {
            let logged = Reachability::logged(&bytes)?;
            charges.push(Reachability::suffix(&next, &logged.delta)?);
        }
        let staged = Arc::new(staged);
        let showing = Showing {
            reconcile: staged.moves_reconciliation(&self.root),
            posture: home.posture_change(at.lsn, &staged, (&self.root, &next)),
            need: if sync { Need::Covered } else { Need::Assigned },
            ordered: staged.touches_home() || staged.moves_branch_set(),
        };
        let need = showing.need;
        self.last = at.lsn;
        self.root = Arc::new(next);
        self.bytes += bytes.len();
        self.steps.push(Step {
            bytes,
            staged: staged.clone(),
            at,
            showing,
        });
        Ok((staged, need))
    }

    pub(super) fn flush(
        self,
        home: &Home,
        writer: WriterGuard<'_>,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) -> Result<(), Failure> {
        if self.records() == 0 {
            return Ok(());
        }
        self.publish(home, writer, wakes)
    }

    /// Log the deferred incarnation alone, for an operation that needs this
    /// open's identity without a record of its own.
    pub(super) fn activate(
        self,
        home: &Home,
        writer: WriterGuard<'_>,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) -> Result<(), Failure> {
        if !self.opening {
            return Ok(());
        }
        self.publish(home, writer, wakes)
    }

    fn publish(
        self,
        home: &Home,
        writer: WriterGuard<'_>,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) -> Result<(), Failure> {
        // A gesture can be cancelled during an unrelated unwind. Disarm
        // on every ordinary return, including a handled storage error.
        let mut publishing = Publishing(Some(home));
        let result = self.flush_inner(home, writer, wakes);
        publishing.0 = None;
        result
    }

    // Own the writer here so it unlocks before the guard reacquires it.
    fn flush_inner(
        mut self,
        home: &Home,
        mut writer: WriterGuard<'_>,
        wakes: &mut Vec<worth_signal::Wakes>,
    ) -> Result<(), Failure> {
        let store = home.store();
        // The encoded records move into the log: a chunked one is never copied.
        let records = self
            .steps
            .iter_mut()
            .map(|s| std::mem::take(&mut s.bytes))
            .collect();
        let appended = match store.assign_owned_with_blobs(
            records,
            self.charges.as_deref().unwrap_or_default(),
            self.maintenance,
        ) {
            Err(AppendFailure::Rejected(error)) => {
                // This batch owns no LSN. A previous device failure can
                // nevertheless have permanently disabled this Store.
                if matches!(error, StoreError::Crashed | StoreError::Poisoned) {
                    home.poison_writer(&mut writer);
                } else if self.charges.is_some() {
                    // A refused reservation can leave a full hold with no room
                    // for a future strict write. Promote the prior shown tail.
                    drop(writer);
                    home.cover_held_tail().map_err(Failure::Rejected)?;
                }
                return Err(Failure::Rejected(error.into()));
            }
            Err(AppendFailure::Uncertain(error)) => {
                home.poison_writer(&mut writer);
                return Err(Failure::Uncertain(error.into()));
            }
            Ok(pending)
                if pending.stamp() == Stamp::new(home.epoch(), CommitSeq::new(self.last)) =>
            {
                pending
            }
            Ok(_) => {
                home.poison_writer(&mut writer);
                return Err(Failure::Uncertain(Error::Corrupt(
                    "unexpected WAL position",
                )));
            }
        };
        // The incarnation holds its LSN now. No later cut repeats it.
        writer.opening = None;
        let sync = self
            .steps
            .iter()
            .any(|step| step.showing.need == Need::Covered);
        for step in &self.steps {
            if step.showing.ordered {
                writer.home_version += 1;
            }
            if let Some(log) = writer.since_checkpoint.as_mut() {
                log.push((step.staged.clone(), step.at));
            }
        }
        writer.root = self.root;
        let shown = home.show(&mut writer, wakes, |shown, roots| {
            let mut publication = None;
            for step in self.steps {
                publication = shown.admit(roots, step.staged, step.at, step.showing)?;
            }
            Ok(publication)
        });
        shown
            .inspect_err(|_| home.poison_writer(&mut writer))
            .map_err(Failure::Uncertain)?;
        drop(writer);
        if sync {
            let proof = store
                .make_durable(appended)
                .map_err(|e| Failure::Uncertain(home.poisoned_by(e.into())))?;
            home.synced_through(&proof, wakes)
                .map_err(Failure::Uncertain)?;
        }
        home.await_shown(|shown| shown.shows(self.last))
            .map_err(Failure::Uncertain)?;
        Ok(())
    }
}
