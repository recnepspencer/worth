//! Only an admitted cut can reserve, stage producer bytes or enter the WAL.
use super::cut::Cut;
use crate::home::close::WriterGuard;
use crate::home::posture::PostureWakes;
use crate::home::{CommitOutcome, Home};
use crate::Error;
use std::sync::atomic::Ordering;
use worth_store::{Commit, Durability, Error as StoreError, Store};

pub(super) struct Failure {
    pub(super) error: Error,
    attempted: bool,
}

impl Failure {
    pub(super) fn outcome(&self) -> CommitOutcome {
        if self.attempted {
            CommitOutcome::append_failure(self.error.clone())
        } else {
            CommitOutcome::ProvenNoEffect(self.error.clone())
        }
    }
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

impl Cut {
    pub(super) fn flush(
        self,
        home: &Home,
        writer: WriterGuard<'_>,
        wakes: &mut PostureWakes,
    ) -> Result<(), Failure> {
        if self.empty() && !self.maintenance || self.steps.is_empty() {
            return Ok(());
        }
        // A gesture can be cancelled during an unrelated unwind. Disarm
        // on every ordinary return, including a handled storage error.
        let mut publishing = Publishing(Some(home));
        let result = self
            .persist(home)
            .map_err(|error| Failure {
                error,
                attempted: false,
            })
            .and_then(|_pins| {
                self.flush_inner(home, writer, wakes)
                    .map_err(|error| Failure {
                        error,
                        attempted: true,
                    })
            });
        publishing.0 = None;
        result
    }

    fn persist(&self, home: &Home) -> Result<Vec<worth_store::BlobPin>, Error> {
        let store = home.store();
        if !self.maintenance
            && (self.opening || !self.produced.is_empty())
            && let Some(charges) = &self.charges
        {
            let records: Vec<_> = self.steps.iter().map(|s| s.bytes.as_slice()).collect();
            store.check_archive_batch(&records, charges)?;
        }
        if self.opening {
            store.reserve_epoch()?;
        }
        let mut pins = Vec::new();
        for (id, bytes) in &self.produced {
            let mut writer = store.blobs().writer()?;
            writer.push(bytes)?;
            let pin = writer.commit_pinned()?;
            if pin.id() != *id {
                return Err(Error::Corrupt("producer blob digest changed"));
            }
            pins.push(pin);
        }
        Ok(pins)
    }

    // Own the writer here so it unlocks before the guard reacquires it.
    fn flush_inner(
        self,
        home: &Home,
        mut writer: WriterGuard<'_>,
        wakes: &mut PostureWakes,
    ) -> Result<(), Error> {
        let store = home.store();
        let records: Vec<_> = self.steps.iter().map(|s| s.bytes.as_slice()).collect();
        let charges = self.charges.as_deref().unwrap_or_default();
        // Keep the first incarnation and action behind one full sync.
        // An oversized action still needs its own single-record batch.
        let append = || {
            let durability = if self.opening {
                Durability::StrictFullSync
            } else {
                Durability::MemoryOnly
            };
            if self.opening
                && self.bytes > Store::MAX_BATCH_BYTES
                && let [first, action] = records.as_slice()
            {
                let (prefix, rest) = charges.split_at(charges.len().min(1));
                let assigned =
                    store.commit_with_blobs(&[first], Durability::MemoryOnly, prefix, true)?;
                if assigned.lsn().get() != self.last - 1 {
                    return Err(StoreError::Poisoned);
                }
                return store.commit_with_blobs(&[action], durability, rest, self.maintenance);
            }
            store.commit_with_blobs(&records, durability, charges, self.maintenance)
        };
        let appended = match append() {
            Err(StoreError::ArchivePressure) if !self.opening => {
                return Err(StoreError::ArchivePressure.into())
            }
            // A first batch already passed the hold check. Never continue
            // past an unexpected refusal with an assigned prefix.
            Err(StoreError::ArchivePressure) => {
                writer.poisoned = true;
                home.shared.shown.notify_all();
                return Err(Error::Corrupt("archive hold changed during activation"));
            }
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
