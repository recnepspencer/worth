//! Shared custody of a Bridge-owned Signal runtime and its live declarations.
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::thread::ThreadId;

use worth_signal::facade::{ObservationHandle, SignalGraph, SignalRuntime};

mod declarations;
pub(crate) use declarations::BridgeSignalState;

pub(crate) type BridgeSignalRuntime = SignalRuntime<(), (), (), (), ()>;

#[derive(Clone)]
pub(crate) struct BridgeSignalRuntimeCustody(Arc<RuntimeLifetime>);

struct RuntimeLifetime {
    key: u64,
    affinity: Option<OnceLock<ThreadId>>,
    state: Mutex<BridgeSignalState>,
    detached_observations: Mutex<Vec<ObservationHandle>>,
}

impl BridgeSignalRuntimeCustody {
    pub(crate) fn affine(key: u64) -> Self {
        Self::new(key, Some(OnceLock::new()), BridgeSignalState::default())
    }

    pub(crate) fn authorization() -> Self {
        // Policy installation has no RuntimeBridge request identity.
        Self::new(0, None, BridgeSignalState::default())
    }

    pub(crate) fn conditional(key: u64, runtime: BridgeSignalRuntime) -> Self {
        let mut state = BridgeSignalState::default();
        state.runtime = Some(Box::new(runtime));
        Self::new(key, None, state)
    }

    fn new(key: u64, affinity: Option<OnceLock<ThreadId>>, state: BridgeSignalState) -> Self {
        Self(Arc::new(RuntimeLifetime {
            key,
            affinity,
            state: Mutex::new(state),
            detached_observations: Mutex::default(),
        }))
    }

    pub(crate) fn exclusive_state(&mut self) -> Option<&mut BridgeSignalState> {
        Arc::get_mut(&mut self.0).map(|owner| {
            owner
                .state
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
        })
    }

    pub(crate) fn lock_state(&self) -> MutexGuard<'_, BridgeSignalState> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn try_lock_state(
        &self,
    ) -> std::sync::TryLockResult<MutexGuard<'_, BridgeSignalState>> {
        self.0.state.try_lock()
    }

    pub(crate) fn key(&self) -> u64 {
        self.0.key
    }

    pub(crate) fn with_runtime<T>(
        &self,
        operation: impl FnOnce(&mut BridgeSignalRuntime) -> T,
    ) -> Result<T, SignalRuntimeThreadAffinityError> {
        self.with_state(|state| operation(state.runtime()))
    }

    pub(crate) fn with_state<T>(
        &self,
        operation: impl FnOnce(&mut BridgeSignalState) -> T,
    ) -> Result<T, SignalRuntimeThreadAffinityError> {
        let current = std::thread::current().id();
        let owner = self
            .0
            .affinity
            .as_ref()
            .map(|thread| *thread.get_or_init(|| current))
            .unwrap_or(current);
        let denial = || SignalRuntimeThreadAffinityError {
            runtime_key: self.key(),
            owner,
            current,
        };
        if self.0.affinity.is_none() || owner != current {
            return Err(denial());
        }
        let state = match self.0.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(denial()),
        };
        Ok(self.0.with_locked_state(state, operation))
    }

    pub(crate) fn detach_live_observation(&self, handle: ObservationHandle) {
        let mut pending = self
            .0
            .detached_observations
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // A release may occur inside a Signal evaluator. Use its existing
        // lock to retire the registration at the end of that operation.
        let mut state = match self.0.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => {
                pending.push(handle);
                return;
            }
        };
        state.runtime().unobserve(handle);
    }

    pub(crate) fn install_on_graph<T>(&self, operation: impl FnOnce(&mut SignalGraph) -> T) -> T {
        self.0.with_locked_state(self.lock_state(), |state| {
            operation(&mut state.runtime().graph_mut())
        })
    }

    pub(crate) fn read_graph<T>(&self, read: impl FnOnce(&SignalGraph) -> T) -> T {
        self.0.with_locked_state(self.lock_state(), |state| {
            read(
                state
                    .runtime
                    .as_deref()
                    .expect("installed correspondence retains Signal")
                    .graph(),
            )
        })
    }

    #[cfg(test)]
    pub(crate) fn state_probe(&self) -> impl Fn() -> Option<(bool, usize)> + use<> {
        let lifetime = Arc::downgrade(&self.0);
        move || {
            let owner = lifetime.upgrade()?;
            let state = owner.state.lock().unwrap();
            Some((state.runtime.is_some(), state.retained_declarations()))
        }
    }
}

impl RuntimeLifetime {
    fn with_locked_state<T>(
        &self,
        state: MutexGuard<'_, BridgeSignalState>,
        operation: impl FnOnce(&mut BridgeSignalState) -> T,
    ) -> T {
        let mut state = LiveObservationCleanup {
            state: Some(state),
            detached: &self.detached_observations,
        };
        operation(state.state.as_mut().expect("locked Signal state"))
    }
}

struct LiveObservationCleanup<'a> {
    state: Option<MutexGuard<'a, BridgeSignalState>>,
    detached: &'a Mutex<Vec<ObservationHandle>>,
}

impl Drop for LiveObservationCleanup<'_> {
    fn drop(&mut self) {
        let mut pending = self.detached.lock().unwrap_or_else(PoisonError::into_inner);
        let mut state = self.state.take().expect("locked Signal state");
        if let Some(runtime) = state.runtime.as_mut() {
            for handle in pending.drain(..) {
                runtime.unobserve(handle);
            }
        }
        // Release state before the pending lock so a concurrent detacher
        // either joins this cleanup or acquires state and detaches directly.
        drop(state);
    }
}

impl fmt::Debug for BridgeSignalRuntimeCustody {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("BridgeSignalRuntimeCustody")
            .field(&self.key())
            .finish()
    }
}

impl PartialEq for BridgeSignalRuntimeCustody {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for BridgeSignalRuntimeCustody {}

pub(crate) fn fresh_signal_runtime_key() -> u64 {
    static NEXT_SIGNAL_RUNTIME_KEY: AtomicU64 = AtomicU64::new(1);
    NEXT_SIGNAL_RUNTIME_KEY.fetch_add(1, Ordering::Relaxed)
}
pub(crate) fn new_signal_runtime() -> BridgeSignalRuntime {
    SignalRuntime::builder(SignalGraph::new())
        .with_kernel_defaults()
        .build()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SignalRuntimeThreadAffinityError {
    runtime_key: u64,
    owner: ThreadId,
    current: ThreadId,
}

impl SignalRuntimeThreadAffinityError {
    pub(crate) fn runtime_key(&self) -> u64 {
        self.runtime_key
    }

    pub(crate) fn owner(&self) -> ThreadId {
        self.owner
    }

    pub(crate) fn current(&self) -> ThreadId {
        self.current
    }
}
#[cfg(test)]
#[path = "source/async_declaration/request_identity/state_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
