//! Per-artifact blocking read/write/sync locks.
//!
//! A read and an `fsync` change no byte another effect observes, so both
//! take an artifact's lock shared: a cold read never collides with a
//! durability barrier. In-place overwrite, truncation and reclaim take it
//! exclusively. Every acquisition blocks until granted; none polls. Waiting
//! writers hold off new readers so a writer is never starved. Locks are not
//! re-entrant.
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use super::HeldIoPermit;

const SHARDS: usize = 16;

/// The identity of one lockable physical artifact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ArtifactId(u64);

impl ArtifactId {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    fn shard(self) -> usize {
        // Fold the high bits in so sequential identities spread too.
        ((self.0 ^ (self.0 >> 32)) as usize) % SHARDS
    }
}

/// Sharded table of the artifacts currently locked. Idle entries leave the
/// table when their last guard drops.
#[derive(Clone)]
pub struct ArtifactSyncLock {
    shards: Arc<[Mutex<HashMap<ArtifactId, Arc<ArtifactGate>>>; SHARDS]>,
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
    gate: Arc<ArtifactGate>,
    exclusive: bool,
}

impl ArtifactSyncLock {
    pub fn new() -> Self {
        Self {
            shards: Arc::new(std::array::from_fn(|_| Mutex::new(HashMap::new()))),
        }
    }

    /// Locks `artifact` for a read or an `fsync`.
    pub fn lock_shared(
        &self,
        _held: &impl HeldIoPermit,
        artifact: ArtifactId,
    ) -> ArtifactLockGuard {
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

    /// Locks `artifact` for an in-place overwrite, truncation or reclaim.
    pub fn lock_exclusive(
        &self,
        _held: &impl HeldIoPermit,
        artifact: ArtifactId,
    ) -> ArtifactLockGuard {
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

    /// Artifacts with a held or awaited lock.
    pub fn tracked_artifacts(&self) -> usize {
        self.shards.iter().map(|shard| lock(shard).len()).sum()
    }

    fn gate(&self, artifact: ArtifactId) -> Arc<ArtifactGate> {
        let mut shard = lock(&self.shards[artifact.shard()]);
        Arc::clone(shard.entry(artifact).or_default())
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
            gate,
            exclusive,
        }
    }
}

impl Default for ArtifactSyncLock {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtifactLockGuard {
    pub const fn artifact(&self) -> ArtifactId {
        self.artifact
    }

    pub const fn is_exclusive(&self) -> bool {
        self.exclusive
    }
}

impl Drop for ArtifactLockGuard {
    fn drop(&mut self) {
        let mut state = lock(&self.gate.state);
        if self.exclusive {
            state.writer = false;
        } else {
            state.readers -= 1;
        }
        let idle = !state.writer && state.readers == 0 && state.writers_waiting == 0;
        drop(state);
        self.gate.changed.notify_all();
        if !idle {
            return;
        }
        // Clones are taken only under the shard mutex, so two strong owners
        // here are the table and this guard: nobody else can reach the gate.
        let mut shard = lock(&self.table.shards[self.artifact.shard()]);
        if shard
            .get(&self.artifact)
            .is_some_and(|gate| Arc::ptr_eq(gate, &self.gate) && Arc::strong_count(gate) == 2)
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
