use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use worth_relational_contracts::internal_port::ThreadSafeArc;

/// One runtime subsystem's authoritative mutable state, owned behind its own
/// lock so that ordinary services borrow the runtime shared rather than
/// exclusively.
///
/// Each subsystem holds its own cell. There is deliberately no cell that spans
/// subsystems: a settlement executor writing storage never blocks preparation
/// reading history, and no cell is ever held across branch waiting, durability
/// I/O, immutable-root construction, or derived projection work.
#[derive(Debug)]
pub struct RuntimeOwnedState<T> {
    state: ThreadSafeArc<RwLock<T>>,
}

impl<T> RuntimeOwnedState<T> {
    pub fn try_read(&self) -> Option<RwLockReadGuard<'_, T>> {
        match self.state.try_read() {
            Ok(value) => Some(value),
            Err(std::sync::TryLockError::Poisoned(error)) => Some(error.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }
    pub fn try_write(&self) -> Option<RwLockWriteGuard<'_, T>> {
        match self.state.try_write() {
            Ok(value) => Some(value),
            Err(std::sync::TryLockError::Poisoned(error)) => Some(error.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        }
    }
    pub fn new(state: T) -> Self
    where
        T: Send + Sync + 'static,
    {
        Self {
            state: ThreadSafeArc::new(RwLock::new(state)),
        }
    }

    /// A second handle onto the same authoritative state, for cloneable owner
    /// bindings that outlive the borrow that produced them.
    pub fn share(&self) -> Self {
        Self {
            state: self.state.clone(),
        }
    }

    pub fn read(&self) -> RwLockReadGuard<'_, T> {
        self.state.read().expect(/* Proof: Authoritative subsystem guards are private owner operations: user callbacks, I/O and fallible preparation run outside them; guarded native updates operate on admitted phase values and do not unwind. */ "runtime subsystem lock poisoned")
    }

    pub fn write(&self) -> RwLockWriteGuard<'_, T> {
        self.state.write().expect(/* Proof: Authoritative subsystem guards are private owner operations: user callbacks, I/O and fallible preparation run outside them; guarded native updates operate on admitted phase values and do not unwind. */ "runtime subsystem lock poisoned")
    }
}

impl<T: Default + Send + Sync + 'static> Default for RuntimeOwnedState<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: Clone + Send + Sync + 'static> RuntimeOwnedState<T> {
    /// A detached deep copy for runtime forks, which must not share authority
    /// with the runtime they were taken from.
    pub fn detached(&self) -> Self {
        Self::new(self.read().clone())
    }
}
