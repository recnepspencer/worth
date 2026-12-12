//! A private prefix of accepted publications. Each fence sees the last
//! successful splice. Nothing enters the writer or the checkpoint suffix
//! until the WAL has assigned the whole consecutive range.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use worth_id::{CommitSeq, Stamp};
use worth_store::{Commit, Durability, Error as StoreError, Store};
use worth_value::Timestamp;

mod quorum;
use super::{Decided, Prepared};
use crate::commit::{splice, DbRoot, LogPosition, Observations, Staged};
use crate::home::blob_gc::Reachability;
use crate::home::close::WriterGuard;
use crate::home::group::Waiting;
use crate::home::lanes::LaneSet;
use crate::home::posture::PostureWakes;
use crate::home::shown::Showing;
use crate::home::{CommitOutcome, Home, Receipt};
use crate::lifecycle::{GatePass, GatedOp};
use crate::rows::{SystemCluster, PRESENCE};
use crate::Error;

// Count each primary row once. Cluster presence mirrors a directory
// placement, just as the expiry index mirrors its lease.
fn changes(staged: &Staged) -> usize {
    let branch = staged
        .changes
        .iter()
        .filter(|row| {
            row.key.aspect() != PRESENCE || SystemCluster::of(row.key.cluster()).is_some()
        })
        .count();
    let home = staged
        .steps
        .iter()
        .filter_map(|step| {
            if let crate::commit::Step::Home {
                writes, effects, ..
            } = step
            {
                Some(
                    writes
                        .iter()
                        .filter(|w| w.key.cluster() != SystemCluster::LeaseExpiries.id())
                        .count()
                        + effects.len(),
                )
            } else {
                None
            }
        })
        .sum::<usize>();
    (branch + home).max(1)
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

pub(super) struct Cut {
    root: Arc<DbRoot>,
    last: u64,
    bytes: usize,
    steps: Vec<Step>,
    reconcile: bool,
    charges: Option<Vec<worth_store::BlobCharges>>,
    maintenance: bool,
}

impl Cut {
    pub(super) fn new(home: &Home, root: &Arc<DbRoot>, maintenance: bool) -> Self {
        Self {
            root: root.clone(),
            last: home.store().last_lsn().get(),
            bytes: 0,
            steps: Vec::new(),
            reconcile: false,
            // Enrollment starts under the writer. A provisional hold can
            // disappear, but a cut must charge every record or none.
            charges: (home.is_voter() || home.store().archive_holding()).then(Vec::new),
            maintenance,
        }
    }

    pub(super) fn accept<E>(
        &mut self,
        home: &Home,
        decided: Decided<E>,
        observations: &Observations,
        lease_deadline: Option<Timestamp>,
    ) -> Result<CommitOutcome, E> {
        let result = self.stage_receipt(home, decided, observations, lease_deadline)?;
        Ok(match result {
            Ok(receipt) => CommitOutcome::Committed(receipt),
            Err(error) => CommitOutcome::ProvenNoEffect(error),
        })
    }

    fn stage_receipt<E>(
        &mut self,
        home: &Home,
        decided: Decided<E>,
        observations: &Observations,
        lease_deadline: Option<Timestamp>,
    ) -> Result<Result<Receipt, Error>, E> {
        let result = match decided {
            Decided::Ready(prepared) => self.add(home, prepared, observations, lease_deadline),
            Decided::Nothing => home
                .check_publication_time(observations, lease_deadline)
                .map(|()| Receipt::unchanged()),
            Decided::Refused(error) => return Err(error),
            Decided::NoEffect(error) => Err(error),
        };
        Ok(result)
    }

    fn add(
        &mut self,
        home: &Home,
        mut prepared: Prepared,
        observations: &Observations,
        lease_deadline: Option<Timestamp>,
    ) -> Result<Receipt, Error> {
        // This is the last size refusal with proof of no effect. The same
        // error from media during append or receipt publication is ambiguous.
        Store::validate_record(&prepared.bytes)?;
        let lsn = self.last.checked_add(1).ok_or(StoreError::Exhausted)?;
        let at = LogPosition {
            lsn,
            stamp: Stamp::new(
                if home.is_voter() {
                    worth_id::RecoveryEpoch::new(
                        u32::try_from(home.leader()?.term()).map_err(|_| Error::HomeClosed)?,
                    )
                } else {
                    home.store().epoch()
                },
                CommitSeq::new(lsn),
            ),
        };
        let mut next = (*self.root).clone();
        let effects = splice(&mut next, &mut prepared.staged, at)?;
        // The decision point. Release all revision locks before any I/O.
        home.check_publication_time(observations, lease_deadline)?;
        if let Some(charges) = &mut self.charges {
            let logged = Reachability::logged(&prepared.bytes)?;
            charges.push(Reachability::suffix(&next, &logged.delta)?);
        }
        let staged = Arc::new(prepared.staged);
        let showing = Showing {
            posture: home.posture_change(lsn, &staged, (&self.root, &next)),
            ready: !prepared.sync,
            ordered: staged.touches_home() || staged.moves_branch_set(),
        };
        let receipt = Receipt {
            commit: staged.commit,
            branch: staged.branch,
            stamp: at.stamp,
            lsn,
            effects,
            ..Receipt::unchanged()
        };
        self.reconcile |= staged.moves_reconciliation(&self.root);
        self.last = lsn;
        self.root = Arc::new(next);
        self.bytes += prepared.bytes.len();
        self.steps.push(Step {
            bytes: prepared.bytes,
            staged,
            at,
            showing,
        });
        Ok(receipt)
    }

    pub(super) fn flush(
        self,
        home: &Home,
        writer: WriterGuard<'_>,
        wakes: &mut PostureWakes,
    ) -> Result<(), Error> {
        if self.steps.is_empty() {
            return Ok(());
        }
        // A gesture can be cancelled during an unrelated unwind. Disarm
        // on every ordinary return, including a handled storage error.
        let mut publishing = Publishing(Some(home));
        let result = self.flush_inner(home, writer, wakes);
        publishing.0 = None;
        result
    }

    // Own the writer here so it unlocks before the guard reacquires it.
    fn flush_inner(
        self,
        home: &Home,
        mut writer: WriterGuard<'_>,
        wakes: &mut PostureWakes,
    ) -> Result<(), Error> {
        if home.is_voter() {
            return Err(Error::HomeClosed);
        }
        let store = home.store();
        let records: Vec<_> = self.steps.iter().map(|s| s.bytes.as_slice()).collect();
        let appended = match store.commit_with_blobs(
            &records,
            Durability::MemoryOnly,
            self.charges.as_deref().unwrap_or_default(),
            self.maintenance,
        ) {
            Err(StoreError::ArchivePressure) => return Err(StoreError::ArchivePressure.into()),
            Ok(appended) if appended.lsn().get() == self.last => appended,
            other => {
                let failed = other
                    .err()
                    .map(Error::from)
                    .unwrap_or(Error::Corrupt("the WAL assigned an unexpected position"));
                writer.poisoned = true;
                home.shared.shown.notify_all();
                return Err(failed);
            }
        };
        let sync = self.steps.iter().any(|step| !step.showing.ready);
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
        drop(writer);
        let fail = |error| home.poisoned_by(error);
        shown.map_err(fail)?;
        if sync {
            if let Commit::Pending(pending) = appended {
                store.make_durable(pending).map_err(|e| fail(e.into()))?;
            }
            home.shared.synced.fetch_max(self.last, Ordering::AcqRel);
            home.synced_through(self.last, wakes)?;
        }
        home.await_shown(self.last)?;
        if self.reconcile {
            home.reconciliation_moved(wakes);
        }
        Ok(())
    }
}

impl Home {
    pub(in crate::home) fn publish_group<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: &LaneSet,
        group: Vec<Waiting>,
        wakes: &mut PostureWakes,
    ) {
        let mut waiting = group.into_iter();
        while !waiting.as_slice().is_empty() {
            let writer = match self.enter_writer(pass) {
                Ok(writer) => writer,
                Err(error) => {
                    for mut caller in waiting {
                        caller.outcome = Some(CommitOutcome::ProvenNoEffect(error.clone()));
                        caller.finish();
                    }
                    return;
                }
            };
            let mut cut = Cut::new(self, &writer.root, false);
            let mut count = 0;
            let mut used = 0;
            for caller in waiting.as_mut_slice() {
                let action = &mut caller.action;
                let decided = if action.fence.admits(self.lifecycle()) {
                    self.prepare(&cut.root, lanes, &mut action.decide)
                } else {
                    Decided::NoEffect(Error::HomeClosed)
                };
                // Leave an oversized action intact in a cut of its own.
                // Re-decide the boundary action after the preceding sync.
                let cost = if let Decided::Ready(prepared) = &decided {
                    let cost = changes(&prepared.staged);
                    if !cut.steps.is_empty()
                        && (cut.bytes + prepared.bytes.len() > Store::MAX_BATCH_BYTES
                            || used + cost > Store::MAX_BATCH_RECORDS)
                    {
                        break;
                    }
                    cost
                } else {
                    0
                };
                caller.outcome = Some(
                    cut.accept(self, decided, &action.observations, action.lease_deadline)
                        .unwrap_or_else(CommitOutcome::ProvenNoEffect),
                );
                if caller
                    .outcome
                    .as_ref()
                    .is_some_and(CommitOutcome::is_committed)
                {
                    used += cost;
                }
                count += 1;
            }
            let result = cut.flush(self, writer, wakes);
            // Consuming the completed prefix sends its replies now. An
            // unwind in a later cut can only fail the remaining waiters.
            for mut caller in waiting.by_ref().take(count) {
                if let Err(failed) = &result
                    && caller
                        .outcome
                        .as_ref()
                        .is_some_and(CommitOutcome::is_committed)
                {
                    caller.outcome = Some(CommitOutcome::append_failure(failed.clone()));
                }
                caller.finish();
            }
        }
    }
}
