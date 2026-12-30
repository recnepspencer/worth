//! Values and leases share a lifetime. A flight can outlive either.
use super::store::{Cached, MemoStore};
use crate::Error;
use std::sync::{Arc, PoisonError};
use worth_id::CommitId;
use worth_relational::{ReadingId, ReadingKey, Standing};

use super::entry::Entry;

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MemoStore {
    fn remove(&mut self, id: ReadingId) {
        if let Some(entry) = self.entries.remove(&id) {
            self.by_use.remove(&entry.used);
            let mut meter = lock(&self.meter);
            meter.read_units -= entry.output.units();
            meter.answer_bytes -= entry.output.answer_bytes();
            if Arc::strong_count(&entry.output) > 1 {
                entry.output.outside.get_or_init(|| {
                    meter.held_outside += 1;
                    Outside(self.meter.clone())
                });
            }
            self.stats.evictions += 1;
        }
    }
    pub(super) fn prune(&mut self) {
        if !lock(&self.graph).take_invalidations() {
            return;
        }
        let expired: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(&id, e)| (!e.lease.is_live()).then_some(id))
            .collect();
        for id in expired {
            self.remove(id);
        }
    }
    pub(crate) fn peek(&self, id: ReadingId) -> Option<Arc<Cached>> {
        let entry = self.entries.get(&id)?;
        entry.lease.is_live().then(|| entry.output.clone())
    }
    pub(crate) fn candidate(&mut self, id: ReadingId) -> Option<Arc<Cached>> {
        let now = self.touch();
        let entry = self.entries.get_mut(&id)?;
        if !entry.lease.is_live() {
            return None;
        }
        self.by_use.remove(&entry.used);
        entry.used = now;
        self.by_use.insert(now, id);
        Some(entry.output.clone())
    }
    pub(crate) fn lookup(
        &mut self,
        key: ReadingKey,
        at: CommitId,
        tried: &[ReadingId],
    ) -> Result<Option<(Arc<Cached>, Standing)>, Error> {
        self.prune();
        let standing = self.graph.lock()?.standing(&key, at, tried);
        let id = match standing {
            Standing::Unknown => return Ok(None),
            Standing::Compare { id, .. } | Standing::Current(id) => id,
        };
        Ok(self.candidate(id).map(|value| (value, standing)))
    }
    /// Test the whole reading against admission, charging only the units
    /// that its recording has yet to reserve.
    fn room(&mut self, units: usize, reserved: usize, bytes: usize, slot: bool) -> bool {
        if units > self.budget.max_reading_units()
            || units > self.budget.max_resident_units()
            || bytes > self.budget.max_resident_bytes()
        {
            return false;
        }
        loop {
            let meter = lock(&self.meter);
            if (!slot || self.entries.len() + meter.staged < self.budget.max_entries().get())
                && meter.read_units <= self.budget.max_resident_units() - (units - reserved)
                && meter.answer_bytes <= self.budget.max_resident_bytes() - bytes
            {
                return true;
            }
            drop(meter);
            let oldest = self.by_use.first_key_value().map(|(&used, _)| used);
            let before_previews = oldest.into_iter().chain(self.checked.oldest()).min();
            if self.previews.evict(before_previews) || self.checked.evict(oldest) {
                continue;
            }
            let Some((_, id)) = self.by_use.pop_first() else {
                return false;
            };
            self.remove(id);
        }
    }
    /// Records released results, giving back each reservation as its value
    /// takes the room.
    pub(crate) fn record_staged(&mut self, staged: super::Staged) {
        for (key, (value, slot)) in staged {
            drop(slot);
            self.record(key, value);
        }
    }
    pub(crate) fn record(&mut self, key: ReadingKey, output: Arc<Cached>) {
        // Repeated fresh occurrences at the same pin replace the current
        // version. Older, disjoint spans still belong to their own pins.
        self.prune();
        let current = lock(&self.graph).standing(&key, output.from, &[]);
        if let Standing::Current(id) = current {
            self.remove(id);
        }
        let units = output.units();
        let bytes = output.answer_bytes();
        if !self.room(units, 0, bytes, true) {
            lock(&self.meter).not_admitted += 1;
            return;
        }
        let lease = lock(&self.graph).admit(key, output.from, &output.reads);
        let Ok(lease) = lease else {
            lock(&self.meter).not_admitted += 1;
            return;
        };
        self.prune();
        let used = self.touch();
        self.by_use.insert(used, lease.id());
        self.entries.insert(
            lease.id(),
            Entry {
                lease,
                output,
                used,
            },
        );
        let mut meter = lock(&self.meter);
        meter.admitted += 1;
        meter.read_units += units;
        meter.answer_bytes += bytes;
    }
}

/// Shared by the pending resident and durable maps. An unwind before
/// publication gives the reservation back without taking the store lock.
pub(crate) struct Reservation {
    meter: Arc<std::sync::Mutex<crate::ReadingStats>>,
    units: usize,
    bytes: usize,
}
impl Drop for Reservation {
    fn drop(&mut self) {
        let mut stats = lock(&self.meter);
        stats.staged -= 1;
        stats.read_units -= self.units;
        stats.answer_bytes -= self.bytes;
    }
}
impl MemoStore {
    /// Reserve the recorded cost before staging an answer, including one
    /// whose payload has not yet been fetched from durable storage.
    pub(crate) fn reserve(
        &mut self,
        units: usize,
        bytes: usize,
        recording: &mut Recording,
    ) -> Option<Reservation> {
        let added = units - recording.units;
        if !self.room(units, recording.units, bytes, true) {
            lock(&self.meter).not_admitted += 1;
            return None;
        }
        let mut stats = lock(&self.meter);
        stats.staged += 1;
        stats.read_units += added;
        stats.answer_bytes += bytes;
        recording.units = 0;
        Some(Reservation {
            meter: self.meter.clone(),
            units,
            bytes,
        })
    }
}

/// Installed once when a caller outlives the entry. The last caller gives
/// back the count even after a panic, without retaining a graph lease.
pub(crate) struct Outside(Arc<std::sync::Mutex<crate::ReadingStats>>);
impl Drop for Outside {
    fn drop(&mut self) {
        lock(&self.0).held_outside -= 1;
    }
}

/// While a callback runs its observations compete with staged and resident
/// readings for units, without occupying an entry until publication.
#[derive(Default)]
pub(crate) struct Recording {
    meter: Option<Arc<std::sync::Mutex<crate::ReadingStats>>>,
    units: usize,
}

impl Recording {
    pub(crate) fn resize(&mut self, memo: &std::sync::Mutex<MemoStore>, total: usize) -> bool {
        if total < self.units {
            if let Some(meter) = &self.meter {
                lock(meter).read_units -= self.units - total;
            }
            self.units = total;
        }
        let units = total - self.units;
        if units == 0 {
            return true;
        }
        let mut store = lock(memo);
        if !store.room(total, self.units, 0, false) {
            lock(&store.meter).not_admitted += 1;
            return false;
        }
        let meter = self.meter.get_or_insert_with(|| store.meter.clone());
        lock(meter).read_units += units;
        self.units += units;
        true
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let Some(meter) = &self.meter {
            lock(meter).read_units -= self.units;
        }
    }
}
