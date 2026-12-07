//! Per-artifact blocking read/write/sync locks.
//!
//! A read and an `fsync` change no byte another effect observes, so both
//! take an artifact's lock shared: a cold read never collides with a
//! durability barrier. In-place overwrite, truncation and reclaim take it
//! exclusively. Every acquisition blocks until granted; none polls. Waiting
//! writers hold off new readers so a writer is never starved. Locks are not
//! re-entrant; an effect that names several artifacts locks them together,
//! in ascending identity order, so two such effects never wait on each other
//! in a cycle.
//!
//! The table holds each artifact's gate weakly. Whichever guard drops the
//! last strong reference, on whatever thread, removes the dead entry, so
//! overlapping releases can never strand one.
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};

use super::HeldIoPermit;

const SHARDS: usize = 16;

/// The identity of one lockable physical artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ArtifactId(u64);

impl ArtifactId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    fn shard(self) -> usize {
        // Fold the high bits in so sequential identities spread too.
        ((self.0 ^ (self.0 >> 32)) as usize) % SHARDS
    }
}

/// How an effect holds an artifact: shared for a read or an `fsync`,
/// exclusive for an overwrite, truncation or reclaim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ArtifactAccess {
    Shared,
    Exclusive,
}

/// Sharded table of the artifacts currently locked or awaited.
#[derive(Clone)]
pub struct ArtifactSyncLock {
    shards: Arc<[Mutex<HashMap<ArtifactId, Weak<ArtifactGate>>>; SHARDS]>,
}

#[derive(Default)]
struct ArtifactGate {
    state: Mutex<ArtifactState>,
    changed: Condvar,
}

#[derive(Default)]
struct ArtifactState {
    readers: usize,
    writer: bool,
    writers_waiting: usize,
}

/// A held artifact lock; dropping it releases the lock.
#[must_use = "dropping an ArtifactLockGuard releases the lock at once"]
pub struct ArtifactLockGuard {
    table: ArtifactSyncLock,
    artifact: ArtifactId,
    gate: Option<Arc<ArtifactGate>>,
    exclusive: bool,
}

impl ArtifactSyncLock {
    pub fn new() -> Self {
        Self {
            shards: Arc::new(std::array::from_fn(|_| Mutex::new(HashMap::new()))),
        }
    }

    /// Locks every artifact an effect names, in ascending identity order. An
    /// artifact named twice is locked once, exclusively if either naming is.
    pub fn lock_all(
        &self,
        held: &impl HeldIoPermit,
        artifacts: &[(ArtifactId, ArtifactAccess)],
    ) -> Vec<ArtifactLockGuard> {
        let mut ordered = artifacts.to_vec();
        ordered.sort_unstable();
        // Sorted by identity then access, so the last of each run is the
        // strongest access that artifact was named with.
        ordered.reverse();
        ordered.dedup_by_key(|(artifact, _)| *artifact);
        ordered.reverse();
        ordered
            .into_iter()
            .map(|(artifact, access)| match access {
                ArtifactAccess::Shared => self.lock_shared(held, artifact),
                ArtifactAccess::Exclusive => self.lock_exclusive(held, artifact),
            })
            .collect()
    }

    fn lock_shared(&self, _held: &impl HeldIoPermit, artifact: ArtifactId) -> ArtifactLockGuard {
        let gate = self.gate(artifact);
        let mut state = lock(&gate.state);
        while state.writer || state.writers_waiting > 0 {
            state = gate
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.readers += 1;
        drop(state);
        self.guard(artifact, gate, false)
    }

    fn lock_exclusive(&self, _held: &impl HeldIoPermit, artifact: ArtifactId) -> ArtifactLockGuard {
        let gate = self.gate(artifact);
        let mut state = lock(&gate.state);
        state.writers_waiting += 1;
        while state.writer || state.readers > 0 {
            state = gate
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.writers_waiting -= 1;
        state.writer = true;
        drop(state);
        self.guard(artifact, gate, true)
    }

    /// Artifacts the table still has an entry for.
    #[cfg(test)]
    pub(super) fn tracked_artifacts(&self) -> usize {
        self.shards.iter().map(|shard| lock(shard).len()).sum()
    }

    fn gate(&self, artifact: ArtifactId) -> Arc<ArtifactGate> {
        let mut shard = lock(&self.shards[artifact.shard()]);
        if let Some(gate) = shard.get(&artifact).and_then(Weak::upgrade) {
            return gate;
        }
        let gate = Arc::new(ArtifactGate::default());
        shard.insert(artifact, Arc::downgrade(&gate));
        gate
    }

    fn guard(
        &self,
        artifact: ArtifactId,
        gate: Arc<ArtifactGate>,
        exclusive: bool,
    ) -> ArtifactLockGuard {
        ArtifactLockGuard {
            table: self.clone(),
            artifact,
            gate: Some(gate),
            exclusive,
        }
    }
}

impl Default for ArtifactSyncLock {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ArtifactLockGuard {
    fn drop(&mut self) {
        let Some(gate) = self.gate.take() else {
            return;
        };
        let mut state = lock(&gate.state);
        if self.exclusive {
            state.writer = false;
        } else {
            state.readers -= 1;
        }
        drop(state);
        gate.changed.notify_all();
        let weak = Arc::downgrade(&gate);
        drop(gate);
        if weak.strong_count() != 0 {
            return;
        }
        // The last strong reference is gone, so no guard or waiter can reach
        // this gate again: retire its entry unless a fresh gate replaced it.
        let mut shard = lock(&self.table.shards[self.artifact.shard()]);
        if shard
            .get(&self.artifact)
            .is_some_and(|entry| entry.ptr_eq(&weak) && entry.strong_count() == 0)
        {
            shard.remove(&self.artifact);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
