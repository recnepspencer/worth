//! Shared custody of a Bridge-owned Signal runtime and its live declarations.
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::thread::ThreadId;

use worth_signal::facade::{ObservationHandle, SignalGraph, SignalRuntime};

mod declarations;
pub(crate) mod idle_lanes;
pub(crate) use declarations::{
    atomic_execution_identity, BridgeSignalState, ATOMIC_EXECUTION_IDENTITY,
};
pub(crate) use idle_lanes::IdleRequestLanes;

pub(crate) type BridgeSignalRuntime = SignalRuntime<(), (), (), (), ()>;

#[derive(Clone)]
pub(crate) struct BridgeSignalRuntimeCustody(Arc<RuntimeLifetime>);

struct RuntimeLifetime {
    key: u64,
    affinity: Option<OnceLock<ThreadId>>,
    recipes: OnceLock<Arc<crate::correspondence::ScopedRecipeRegistry>>,
    state: Mutex<BridgeSignalState>,
    detached_observations: Mutex<Vec<ObservationHandle>>,
    /// A request lane's loan from its installed Bridge's idle lanes.
    lease: Option<idle_lanes::LaneLease>,
}

impl BridgeSignalRuntimeCustody {
    pub(crate) fn affine(key: u64) -> Self {
        Self::new(
            key,
            Some(OnceLock::new()),
            BridgeSignalState::default(),
            None,
        )
    }

    /// An affine request lane whose state is lent by `lanes` and returns
    /// there, when verifiably idle, once this custody's last owner drops.
    pub(crate) fn request_lane(key: u64, lanes: &Arc<IdleRequestLanes>) -> Self {
        let (state, lease) = lanes.lend();
        Self::new(key, Some(OnceLock::new()), state, Some(lease))
    }

    pub(crate) fn conditional(key: u64, runtime: BridgeSignalRuntime) -> Self {
        let mut state = BridgeSignalState::default();
        state.runtime = Some(Box::new(runtime));
        Self::new(key, None, state, None)
    }

    fn new(
        key: u64,
        affinity: Option<OnceLock<ThreadId>>,
        state: BridgeSignalState,
        lease: Option<idle_lanes::LaneLease>,
    ) -> Self {
        Self(Arc::new(RuntimeLifetime {
            key,
            affinity,
            recipes: Default::default(),
            state: Mutex::new(state),
            detached_observations: Mutex::default(),
            lease,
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
    ) -> Result<T, SignalRuntimeAccessError> {
        self.with_local_state(|state| operation(state.runtime()))
    }

    pub(crate) fn with_local_state<T>(
        &self,
        operation: impl FnOnce(&mut BridgeSignalState) -> T,
    ) -> Result<T, SignalRuntimeAccessError> {
        self.with_state(|state| {
            if self.0.affinity.is_none() {
                return Err(SignalRuntimeAccessError::Sealed);
            }
            Ok(operation(state))
        })?
    }

    pub(crate) fn observe_signal_branch(
        &self,
    ) -> Result<
        worth_signal::facade::branch::AdmittedSignalBranchBasis,
        worth_signal::facade::SignalError,
    > {
        use worth_signal::facade::SignalError;
        self.with_state(|state| {
            let runtime = state.runtime();
            runtime.observe_signal_branch_basis(runtime.current_branch())
        })
        .map_err(|error| SignalError::invalid_input(error.to_string()))?
        .map_err(|error| {
            SignalError::invalid_input(format!("Signal branch observation denied: {error:?}"))
        })
    }

    fn with_state<T>(
        &self,
        operation: impl FnOnce(&mut BridgeSignalState) -> T,
    ) -> Result<T, SignalRuntimeAccessError> {
        if let Some(affinity) = &self.0.affinity {
            let current = std::thread::current().id();
            let owner = *affinity.get_or_init(|| current);
            if owner != current {
                return Err(SignalRuntimeAccessError::WrongThread {
                    runtime_key: self.key(),
                    owner,
                    current,
                });
            }
        }
        let state = match self.try_lock_state() {
            Ok(state) => state,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(SignalRuntimeAccessError::Busy),
        };
        if self.0.affinity.is_none() && state.runtime.is_none() {
            return Err(SignalRuntimeAccessError::Stopped);
        }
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
        if let Some(runtime) = state.runtime.as_mut() {
            runtime.unobserve(handle);
        }
    }

    pub(crate) fn scoped_recipes(&self) -> &Arc<crate::correspondence::ScopedRecipeRegistry> {
        self.0.recipes.get_or_init(Default::default)
    }

    /// Leases this request lane's Signal state served before this one.
    #[cfg(test)]
    pub(crate) fn served_leases(&self) -> Option<u32> {
        self.0
            .lease
            .as_ref()
            .map(idle_lanes::LaneLease::served_leases)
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

impl Drop for RuntimeLifetime {
    /// The last owner of a request lane offers its state back to the idle
    /// lanes; `release_decision` drops anything not verifiably idle.
    fn drop(&mut self) {
        let Some(lease) = self.lease.take() else {
            return;
        };
        let poisoned = self.state.is_poisoned() || self.detached_observations.is_poisoned();
        let pending_observations = !self
            .detached_observations
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty();
        let state = std::mem::take(self.state.get_mut().unwrap_or_else(PoisonError::into_inner));
        let facts = state.idle_facts(poisoned, pending_observations);
        lease.release(state, facts);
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
pub(crate) enum SignalRuntimeAccessError {
    WrongThread {
        runtime_key: u64,
        owner: ThreadId,
        current: ThreadId,
    },
    Busy,
    Stopped,
    Sealed,
}

impl SignalRuntimeAccessError {
    pub(crate) fn is_wrong_thread(self) -> bool {
        matches!(self, Self::WrongThread { .. })
    }
}

impl fmt::Display for SignalRuntimeAccessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongThread {
                runtime_key,
                owner,
                current,
            } => write!(
                formatter,
                "Bridge Signal runtime {runtime_key} belongs to thread {owner:?}, got {current:?}"
            ),
            Self::Busy => formatter.write_str("Bridge Signal runtime is busy"),
            Self::Stopped => formatter.write_str("Bridge Signal runtime is stopped"),
            Self::Sealed => {
                formatter.write_str("Bridge local Signal operations require an unsealed runtime")
            }
        }
    }
}
#[cfg(test)]
#[path = "source/async_declaration/request_identity/state_inline_type_budget.rs"]
pub(crate) mod inline_type_budget;
