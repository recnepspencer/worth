//! Splice privately, assign the WAL batch, then install under the writer.
//! A clean open defers its incarnation until the first record needs it.
use super::{Change, Need, Prepared};
use crate::{
    blob_gc::Reachability, close::WriterGuard, publish::group::Submission, shown::Showing, Error,
    Home, WorkLaneMask, Writer,
};
use std::sync::Arc;
use worth_id::{CommitSeq, Stamp};
use worth_relational::{splice, DbRoot, LogPosition, Staged};
use worth_store::{AppendFailure, BatchingPolicy, Error as StoreError};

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

/// On panic, poison the home so readers wake and close.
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
    pending_overlays: Vec<worth_store::BlobStore>,
    pending_spills: Vec<worth_relational::StoredCell>,
    write_through: bool,
    pub(super) maintenance: bool,
    pub(super) reply: super::provider::ReplyExpiry,
    /// Whether `steps` begins with the open's deferred incarnation.
    opening: bool,
    floor: i64,
    pub(super) stop: Option<worth_exec::CancellationToken>,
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
            pending_overlays: Vec::new(),
            pending_spills: Vec::new(),
            write_through: false,
            maintenance,
            reply: Default::default(),
            opening: false,
            floor: i64::MIN,
            stop: None,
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
        let delta = home
            .shared
            .declarations
            .incarnation(home.incarnation(), None);
        let mut prepared = home.prepare_delta(
            &self.root,
            &crate::lanes::LaneSet::none(),
            (delta, None),
            Default::default(),
        )?;
        let at = self.next(home)?;
        let mut next = (*self.root).clone();
        splice(&mut next, &mut prepared.staged, at)?;
        self.floor = home.shared.clock.maintenance_floor();
        let bytes = prepared.log.finish(self.floor)?;
        self.push(
            home,
            prepared.staged,
            (prepared.sync, prepared.event),
            (next, at),
            (bytes, prepared.named),
        )?;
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
    pub(super) fn full(&self, policy: BatchingPolicy, bytes: usize, changes: usize) -> bool {
        let changes = changes + usize::from(self.opening);
        self.records() > 0
            && (self.bytes.saturating_add(bytes) > policy.max_batch_bytes()
                || changes > policy.max_batch_records())
    }
    pub(super) fn add(
        &mut self,
        home: &Home,
        mut prepared: Prepared,
        action: Option<&Submission>,
    ) -> Result<Option<Change>, Error> {
        let at = self.next(home)?;
        let mut next = (*self.root).clone();
        if let (Some(event), Some(action)) = (&mut prepared.event, action) {
            event.work = action.prepared.work().cloned();
        }
        let mut effects = splice(&mut next, &mut prepared.staged, at)?;
        // The decision point. Release all revision locks before any I/O.
        let clock = home.check_publication_time(
            action,
            (&self.root, &next),
            &prepared.validity,
            &self.reply,
            self.maintenance,
            prepared.staged.touches_home(),
        )?;
        prepared.validity.check_stop()?;
        let gates = action
            .and_then(|a| a.prepared.gate_fence())
            .or(prepared.validity.gates.as_deref());
        home.check_gate_time(&self.root, &next, gates, clock)?;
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
        } else if let Some(action) = action
            && action.blobs.has_overlay_blobs()
        {
            // Decided, and its record fits a frame: collect the overlay to
            // flush in one coalesced pass off WriterGuard ahead of WAL assign.
            self.pending_overlays.push(action.blobs.clone());
        }
        if !prepared.spills.is_empty() {
            self.pending_spills.extend(prepared.spills);
        }
        self.write_through |= prepared.write_through;
        let bytes = prepared.log.finish(clock)?;
        // Capture this candidate before the next splice in a strict group.
        let head = prepared
            .staged
            .branch
            .map(|branch| {
                next.reference(branch)
                    .map(|reference| reference.token(next.home))
            })
            .transpose()?;
        let need = self.push(
            home,
            prepared.staged,
            (prepared.sync, prepared.event),
            (next, at),
            (bytes, prepared.named),
        )?;
        self.stop = prepared.validity.stop;
        self.floor = clock;
        Ok(Some(Change {
            head,
            at,
            effects,
            need,
        }))
    }
    fn push(
        &mut self,
        home: &Home,
        staged: Staged,
        (sync, event): (bool, Option<crate::TransactionEvent>),
        (next, at): (DbRoot, LogPosition),
        (bytes, named): (Vec<u8>, Option<Reachability>),
    ) -> Result<Need, Error> {
        if let Some(charges) = &mut self.charges {
            let named = named.map_or_else(
                || Reachability::direct(&Reachability::logged(&bytes)?.delta),
                Ok,
            )?;
            charges.push(named.charges(&next)?);
        }
        let staged = Arc::new(staged);
        let showing = Showing {
            event: event.map(|mut event| {
                event.lsn = at.lsn;
                event.commit = staged.commit;
                event
            }),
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
            staged,
            at,
            showing,
        });
        Ok(need)
    }
    pub(super) fn has_pending_blobs(&self) -> bool {
        !self.pending_overlays.is_empty() || !self.pending_spills.is_empty()
    }
    pub(super) fn charges_active(&self) -> bool {
        self.charges.is_some()
    }
    pub(super) fn take_pending_blobs(
        &mut self,
    ) -> (
        Vec<worth_store::BlobStore>,
        Vec<worth_relational::StoredCell>,
    ) {
        (
            std::mem::take(&mut self.pending_overlays),
            std::mem::take(&mut self.pending_spills),
        )
    }
    pub(super) fn attach_pins(&mut self, pins: Vec<worth_store::BlobPin>) {
        self.pins.extend(pins);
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
        let class = if self.maintenance {
            worth_store::AdmissionClass::Maintenance
        } else {
            worth_store::AdmissionClass::Normal
        };
        // Final admission fence. From here on only the store may decide
        // rejection, uncertainty or success. A later stop cannot retract it.
        if let Some(stop) = self.stop.as_ref().and_then(|token| token.stopped()) {
            return Err(Failure::Rejected(stop.into()));
        }
        if self.has_pending_blobs() {
            let (overlays, spills) = self.take_pending_blobs();
            let pins = flush_blobs_for_cut(home, &overlays, &spills).map_err(Failure::Rejected)?;
            self.pins.extend(pins);
        }
        let appended = match store.assign_owned_with_blobs(
            records,
            self.charges.as_deref().unwrap_or_default(),
            class,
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
                    wakes.extend(home.publish_lanes(WorkLaneMask::LOG));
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
        // The accepted WAL prefix is now binding for subsequent writers.
        // Its final record carries the greatest sample of this cut.
        home.shared.clock.cover(self.floor);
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
        } else if self.write_through {
            store
                .write_through(appended)
                .map_err(|e| Failure::Uncertain(home.poisoned_by(e.into())))?;
        }
        home.await_shown(|shown| shown.shows(self.last))
            .map_err(Failure::Uncertain)?;
        Ok(())
    }
}

/// Flushes staged overlays and unflushed spills for a `Cut` in one WAL sync.
pub(super) fn flush_blobs_for_cut(
    home: &Home,
    overlays: &[worth_store::BlobStore],
    spills: &[worth_relational::StoredCell],
) -> Result<Vec<worth_store::BlobPin>, Error> {
    let overlay_refs: Vec<_> = overlays.iter().collect();
    let extra: Vec<_> = spills
        .iter()
        .flat_map(worth_relational::StoredCell::unflushed_blobs)
        .collect();
    Ok(home.store().blobs().flush_spills(&overlay_refs, &extra)?)
}
