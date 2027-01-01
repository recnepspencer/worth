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
        let expired = lock(&self.graph).take_invalidations();
        for id in expired {
            self.remove(id);
        }
    }
    pub fn peek(&self, id: ReadingId) -> Option<Arc<Cached>> {
        let entry = self.entries.get(&id)?;
        entry.lease.is_live().then(|| entry.output.clone())
    }
    pub fn candidate(&mut self, id: ReadingId) -> Option<Arc<Cached>> {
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
    /// Counts the answers under `keys` as used now, so that room for one is
    /// not made by giving up the next. Give them in the order they matter
    /// least. A home that never gave one up yet owes them nothing.
    pub fn hold_on(
        &mut self,
        keys: impl Iterator<Item = ReadingKey>,
        at: CommitId,
    ) -> Result<(), Error> {
        let taken = self.entries.len() + lock(&self.meter).staged;
        if self.stats.evictions == 0 && taken < self.budget.max_entries().get() {
            return Ok(());
        }
        for key in keys {
            self.lookup(key, at, &[])?;
        }
        Ok(())
    }
    pub fn lookup(
        &mut self,
        key: ReadingKey,
        at: CommitId,
        tried: &[ReadingId],
    ) -> Result<Option<(Arc<Cached>, Standing)>, Error> {
        self.prune();
        self.stats.lookup_probes += 1;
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
        // Evicting what is kept makes no room among what is still to be.
        if slot && self.is_full() {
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
    pub fn record(&mut self, key: ReadingKey, output: Arc<Cached>) {
        // Repeated fresh occurrences at the same pin replace the current
        // version. Older, disjoint spans still belong to their own pins.
        self.prune();
        let current = lock(&self.graph).standing(&key, output.from, &[]);
        if let Standing::Current(id) = current {
            // Another request may have recorded the very answer it was handed.
            if (self.entries.get(&id)).is_some_and(|held| Arc::ptr_eq(&held.output, &output)) {
                return;
            }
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
pub struct Reservation {
    meter: Arc<std::sync::Mutex<crate::memo::ReadingStats>>,
    units: usize,
    bytes: usize,
    /// Whether it holds an entry's place too.
    slot: bool,
}
impl Reservation {
    /// Gives back the entry's place of an answer that is only to be saved.
    pub fn give_up_entry(&mut self) {
        if std::mem::take(&mut self.slot) {
            lock(&self.meter).staged -= 1;
        }
    }
}
impl Drop for Reservation {
    fn drop(&mut self) {
        self.give_up_entry();
        let mut stats = lock(&self.meter);
        stats.read_units -= self.units;
        stats.answer_bytes -= self.bytes;
    }
}
impl MemoStore {
    /// Reserves the recorded cost of an answer before staging it, and with
    /// `slot` the place of an entry.
    pub fn reserve(
        &mut self,
        (units, bytes): (usize, usize),
        slot: bool,
        recording: &mut Recording,
    ) -> Option<Reservation> {
        if recording.units > units {
            lock(&self.meter).read_units -= recording.units - units;
            recording.units = units;
        }
        let added = units - recording.units;
        if !self.room(units, recording.units, bytes, slot) {
            return None;
        }
        let mut stats = lock(&self.meter);
        stats.staged += usize::from(slot);
        stats.read_units += added;
        stats.answer_bytes += bytes;
        recording.units = 0;
        recording.observed = 0;
        Some(Reservation {
            meter: self.meter.clone(),
            units,
            bytes,
            slot,
        })
    }

    /// Whether answers still to be kept hold every entry's place.
    pub fn is_full(&self) -> bool {
        let given_up_first = self.checked.held() + self.previews.held();
        let staged = lock(&self.meter).staged.saturating_sub(given_up_first);
        staged >= self.budget.max_entries().get()
    }

    pub fn not_admitted(&self) {
        lock(&self.meter).not_admitted += 1;
    }
}

/// Installed once when a caller outlives the entry. The last caller gives
/// back the count even after a panic, without retaining a graph lease.
pub struct Outside(Arc<std::sync::Mutex<crate::memo::ReadingStats>>);
impl Drop for Outside {
    fn drop(&mut self) {
        lock(&self.0).held_outside -= 1;
    }
}

/// While a callback runs its observations compete with staged and resident
/// readings for units, without occupying an entry until publication.
#[derive(Default)]
pub struct Recording {
    observed: usize,
    meter: Option<Arc<std::sync::Mutex<crate::memo::ReadingStats>>>,
    units: usize,
}

impl Recording {
    pub fn resize(&mut self, memo: &std::sync::Mutex<MemoStore>, total: usize) -> bool {
        if total <= self.units {
            // A recorder can collapse thousands of individual probes into a
            // single index dependency. Immediately release the freed budget.
            if total < self.observed {
                if let Some(meter) = &self.meter {
                    lock(meter).read_units -= self.units - total;
                }
                self.units = total;
            }
            self.observed = total;
            return true;
        }
        let mut store = lock(memo);
        if !store.room(total, self.units, 0, false) {
            lock(&store.meter).not_admitted += 1;
            return false;
        }
        let meter = self.meter.get_or_insert_with(|| store.meter.clone());
        // Reserve slack only from already free space. Rounding never evicts
        // an entry or exceeds the per-reading limit.
        let mut meter = lock(meter);
        let available = store
            .budget
            .max_resident_units()
            .saturating_sub(meter.read_units);
        let wanted = total.saturating_add(31) & !31;
        let next = wanted
            .min(store.budget.max_reading_units())
            .min(self.units + available);
        meter.read_units += next - self.units;
        self.units = next;
        self.observed = total;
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
