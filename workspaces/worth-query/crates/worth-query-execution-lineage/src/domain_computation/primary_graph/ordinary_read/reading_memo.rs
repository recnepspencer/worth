//! The bounded, ephemeral answers one installed reading keeps per home.
//!
//! A kept answer is never trusted by age: it is returned only while every
//! commit since it was read is retained and none of them moves a fact the read
//! observed. Nothing here survives the home or enters a program revision.

use super::super::invariant_projection::read_basis::footprint::CapturedReadFootprint;
use super::reading_key::ReadingMemoAddress;
use std::any::Any;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use worth_relational::facade::history::CommitId;

/// Whose answer a kept reading may be shown to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryReadingDisclosure {
    /// One answer serves every principal the read operation admits.
    Admitted,
    /// Each principal keeps and sees only its own answers.
    Principal,
}

/// A reading's declared memo: how many answers it keeps, and for whom.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryReadingMemo {
    capacity: NonZeroUsize,
    disclosure: WorthQueryReadingDisclosure,
}

impl WorthQueryReadingMemo {
    /// Keeps at most `capacity` answers, least recently used out first.
    ///
    /// # Panics
    /// When `capacity` is zero; the derive rejects that while it expands.
    pub const fn capacity(capacity: usize) -> Self {
        match NonZeroUsize::new(capacity) {
            Some(capacity) => Self {
                capacity,
                disclosure: WorthQueryReadingDisclosure::Admitted,
            },
            None => panic!("a reading memo keeps at least one answer"),
        }
    }

    /// Scopes every kept answer to the principal it was disclosed to.
    pub const fn disclosed_per_principal(self) -> Self {
        Self {
            disclosure: WorthQueryReadingDisclosure::Principal,
            ..self
        }
    }

    pub const fn disclosure(self) -> WorthQueryReadingDisclosure {
        self.disclosure
    }
}

/// One answer and everything needed to prove it still holds.
pub struct KeptReading {
    pub basis: Option<CommitId>,
    pub footprint: Arc<CapturedReadFootprint>,
    pub value: Arc<dyn Any + Send + Sync>,
}

struct Slot {
    used: u64,
    kept: Arc<KeptReading>,
}

#[derive(Default)]
struct Kept {
    clock: u64,
    slots: BTreeMap<Arc<ReadingMemoAddress>, Slot>,
    recency: BTreeMap<u64, Arc<ReadingMemoAddress>>,
}

impl Kept {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn touch(&mut self, key: &ReadingMemoAddress) -> Option<Arc<KeptReading>> {
        let used = self.tick();
        let (key, slot) = self.slots.get_key_value(key)?;
        let (key, previous) = (Arc::clone(key), slot.used);
        self.recency.remove(&previous);
        self.recency.insert(used, Arc::clone(&key));
        let slot = self.slots.get_mut(&key)?;
        slot.used = used;
        Some(Arc::clone(&slot.kept))
    }

    fn insert(&mut self, key: Arc<ReadingMemoAddress>, kept: Arc<KeptReading>) {
        let used = self.tick();
        if let Some(previous) = self.slots.insert(Arc::clone(&key), Slot { used, kept }) {
            self.recency.remove(&previous.used);
        }
        self.recency.insert(used, key);
    }

    fn evict_least_recent(&mut self) {
        if let Some((_, key)) = self.recency.pop_first() {
            self.slots.remove(&key);
        }
    }
}

/// One installed reading's answers. Held only for point operations: no read,
/// verdict or compute runs under this lock.
pub struct InstalledReadingMemo {
    declaration: WorthQueryReadingMemo,
    kept: Mutex<Kept>,
}

impl InstalledReadingMemo {
    pub fn new(declaration: WorthQueryReadingMemo) -> Self {
        Self {
            declaration,
            kept: Mutex::default(),
        }
    }

    pub const fn declaration(&self) -> WorthQueryReadingMemo {
        self.declaration
    }

    /// A panicked holder leaves at worst a missing answer, never a wrong one.
    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer kept at this occurrence and for this request, now the most recently used.
    ///
    /// Complexity: O(log capacity) comparisons of the full key.
    pub(super) fn probe(&self, key: &ReadingMemoAddress) -> Option<Arc<KeptReading>> {
        self.lock().touch(key)
    }

    /// Record that `proved` still holds at `basis`, unless it was replaced.
    ///
    /// Complexity: O(log capacity) comparisons of the full key.
    pub(super) fn advance(
        &self,
        key: &ReadingMemoAddress,
        proved: &Arc<KeptReading>,
        basis: Option<CommitId>,
    ) {
        let mut kept = self.lock();
        if let Some(slot) = kept.slots.get_mut(key) {
            if Arc::ptr_eq(&slot.kept, proved) {
                slot.kept = Arc::new(KeptReading {
                    basis,
                    footprint: Arc::clone(&proved.footprint),
                    value: Arc::clone(&proved.value),
                });
            }
        }
    }

    /// Keep one answer, replacing any under the same key.
    ///
    /// Complexity: O(log capacity) comparisons of the full key.
    pub(super) fn insert(&self, key: ReadingMemoAddress, kept: KeptReading) {
        let mut slots = self.lock();
        slots.insert(Arc::new(key), Arc::new(kept));
        if slots.slots.len() > self.declaration.capacity.get() {
            slots.evict_least_recent();
        }
    }
}
