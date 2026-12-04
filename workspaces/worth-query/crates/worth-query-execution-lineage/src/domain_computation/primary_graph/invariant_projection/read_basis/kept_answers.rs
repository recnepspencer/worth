//! Bounded, ephemeral answers kept against the footprint they were read with.
//!
//! A kept answer is never trusted by age: it is returned only while every
//! commit since it was read is retained and none of them moves a fact the read
//! observed. Nothing here survives the home or enters a program revision.

use super::footprint::CapturedReadFootprint;
use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use worth_relational::facade::history::CommitId;
use worth_relational::facade::publication::{CommitTouchSpan, CommitTouchSpanVerdict};
use worth_relational::facade::runtime::RelationalRuntime;

/// One answer and everything needed to prove it still holds.
pub struct KeptAnswer<V: ?Sized> {
    pub basis: Option<CommitId>,
    pub footprint: Option<Arc<CapturedReadFootprint>>,
    pub value: Arc<V>,
}

impl<V: ?Sized> KeptAnswer<V> {
    pub fn retained_bytes(&self) -> usize {
        worth_foundational::allocation_layout::arc_bytes::<Self>()
            .expect("kept answer layout")
            .saturating_add(
                self.footprint
                    .as_ref()
                    .map_or(0, |footprint| footprint.retained_bytes()),
            )
    }

    /// Whether this answer holds at `basis`: it was read there, or every
    /// commit since moved nothing it observed. Anything short of proof is no.
    pub fn holds_at(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        relational: &RelationalRuntime,
        basis: Option<CommitId>,
    ) -> bool {
        if self.basis == basis {
            return true;
        }
        let (Some(after), Some(through), Some(footprint)) = (self.basis, basis, &self.footprint)
        else {
            return false;
        };
        relational
            .publication()
            .commit_touches()
            .span_verdict(
                execution,
                CommitTouchSpan {
                    after,
                    through,
                    maximum_commits: usize::MAX,
                    requires_aggregate_touches: footprint.requires_aggregate_touches(),
                    intersects: &|touch| footprint.intersects(touch),
                },
            )
            .is_ok_and(|verdict| verdict == CommitTouchSpanVerdict::Untouched)
    }
}

struct Slot<V: ?Sized> {
    used: u64,
    bytes: usize,
    kept: Arc<KeptAnswer<V>>,
}

struct Kept<K, V: ?Sized> {
    clock: u64,
    bytes: usize,
    slots: BTreeMap<K, Slot<V>>,
    recency: BTreeMap<u64, K>,
}

impl<K: Ord + Clone, V: ?Sized> Kept<K, V> {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn touch<Q: Ord + ?Sized>(&mut self, key: &Q) -> Option<Arc<KeptAnswer<V>>>
    where
        K: Borrow<Q>,
    {
        let used = self.tick();
        let (key, slot) = self.slots.get_key_value(key)?;
        let (key, previous) = (key.clone(), slot.used);
        self.recency.remove(&previous);
        self.recency.insert(used, key.clone());
        let slot = self.slots.get_mut::<K>(&key)?;
        slot.used = used;
        Some(Arc::clone(&slot.kept))
    }

    fn insert(&mut self, key: K, kept: Arc<KeptAnswer<V>>, bytes: usize) {
        let used = self.tick();
        self.slots.insert(key.clone(), Slot { used, kept, bytes });
        self.recency.insert(used, key);
        self.bytes += bytes;
    }

    fn remove(&mut self, key: &K) {
        if let Some(slot) = self.slots.remove(key) {
            self.recency.remove(&slot.used);
            self.bytes -= slot.bytes;
        }
    }

    fn evict_least_recent(&mut self) {
        let (used, key) = self
            .recency
            .pop_first()
            .expect("memo has an entry to evict");
        let slot = self.slots.remove(&key).expect("recency names a memo slot");
        debug_assert_eq!(used, slot.used);
        self.bytes -= slot.bytes;
    }
}

/// At most `capacity` kept answers, least recently used out first. Held only
/// for point operations: no read, verdict or compute runs under this lock.
pub struct KeptAnswers<K, V: ?Sized> {
    capacity: NonZeroUsize,
    byte_limit: usize,
    kept: Mutex<Kept<K, V>>,
}

impl<K: Ord + Clone, V: ?Sized> KeptAnswers<K, V> {
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self::with_limit(capacity, usize::MAX)
    }

    pub fn bounded(capacity: NonZeroUsize, byte_limit: NonZeroUsize) -> Self {
        Self::with_limit(capacity, byte_limit.get())
    }

    fn with_limit(capacity: NonZeroUsize, byte_limit: usize) -> Self {
        Self {
            capacity,
            byte_limit,
            kept: Mutex::new(Kept {
                clock: 0,
                bytes: 0,
                slots: BTreeMap::new(),
                recency: BTreeMap::new(),
            }),
        }
    }

    /// A panicked holder leaves at worst a missing answer, never a wrong one.
    fn lock(&self) -> MutexGuard<'_, Kept<K, V>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer kept under `key`, now the most recently used.
    ///
    /// Complexity: O(log capacity) comparisons of the full key.
    pub fn probe<Q: Ord + ?Sized>(&self, key: &Q) -> Option<Arc<KeptAnswer<V>>>
    where
        K: Borrow<Q>,
    {
        self.lock().touch(key)
    }

    /// Record that `proved` still holds at `basis`, unless it was replaced.
    ///
    /// Complexity: O(log capacity) comparisons of the full key.
    pub fn advance<Q: Ord + ?Sized>(
        &self,
        key: &Q,
        proved: &Arc<KeptAnswer<V>>,
        basis: Option<CommitId>,
    ) where
        K: Borrow<Q>,
    {
        let mut kept = self.lock();
        if let Some(slot) = kept.slots.get_mut(key) {
            if Arc::ptr_eq(&slot.kept, proved) {
                slot.kept = Arc::new(KeptAnswer {
                    basis,
                    footprint: proved.footprint.clone(),
                    value: Arc::clone(&proved.value),
                });
            }
        }
    }

    /// Keep one answer in a count-bounded cache.
    pub fn insert(&self, key: K, kept: KeptAnswer<V>) {
        self.insert_charged(key, kept, NonZeroUsize::MIN);
    }

    /// Replace a key and evict oldest entries before charging its new answer.
    /// An oversized answer removes any stale entry under that key.
    pub fn insert_charged(&self, key: K, kept: KeptAnswer<V>, bytes: NonZeroUsize) {
        let bytes = bytes.get();
        let mut slots = self.lock();
        slots.remove(&key);
        if bytes == usize::MAX || bytes > self.byte_limit {
            return;
        }
        while slots.slots.len() == self.capacity.get() || bytes > self.byte_limit - slots.bytes {
            slots.evict_least_recent();
        }
        slots.insert(key, Arc::new(kept), bytes);
    }
}
