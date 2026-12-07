//! A runtime handle that does not keep its runtime alive.
use super::{RelationalRuntimeHandle, RuntimeOwnership};
use std::sync::{Arc, Mutex, Weak};

use crate::runtime::RelationalRuntime;

/// Reaches a runtime only while its owners still hold it, so a long-lived
/// reader never delays the owner's close or alias retirement.
#[derive(Clone)]
pub struct WeakRelationalRuntimeHandle {
    ownership: WeakOwnership,
    runtime_instance_id: u64,
    lock_observation: Weak<super::lock_observation::LockObservationSlot>,
}

#[derive(Clone)]
enum WeakOwnership {
    Immutable(Weak<RelationalRuntime>),
    Shared(Weak<Mutex<RelationalRuntime>>),
}

impl RelationalRuntimeHandle {
    /// A handle to the same runtime that does not keep it alive.
    pub fn downgrade(&self) -> WeakRelationalRuntimeHandle {
        WeakRelationalRuntimeHandle {
            ownership: match &self.ownership {
                RuntimeOwnership::Immutable(runtime) => {
                    WeakOwnership::Immutable(Arc::downgrade(runtime))
                }
                RuntimeOwnership::Shared(runtime) => WeakOwnership::Shared(Arc::downgrade(runtime)),
            },
            runtime_instance_id: self.runtime_instance_id,
            lock_observation: Arc::downgrade(&self.lock_observation),
        }
    }
}

impl WeakRelationalRuntimeHandle {
    /// The runtime, if any owner still holds it. Hold the result only for
    /// one bounded read.
    pub fn upgrade(&self) -> Option<RelationalRuntimeHandle> {
        let ownership = match &self.ownership {
            WeakOwnership::Immutable(runtime) => RuntimeOwnership::Immutable(runtime.upgrade()?),
            WeakOwnership::Shared(runtime) => RuntimeOwnership::Shared(runtime.upgrade()?),
        };
        Some(RelationalRuntimeHandle {
            ownership,
            runtime_instance_id: self.runtime_instance_id,
            lock_observation: self.lock_observation.upgrade().unwrap_or_default(),
        })
    }
}

impl std::fmt::Debug for WeakRelationalRuntimeHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WeakRelationalRuntimeHandle")
            .field("runtime_instance_id", &self.runtime_instance_id)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_weak_handle_does_not_keep_its_runtime_alive() {
        let runtime = std::sync::Arc::new(std::sync::Mutex::new(
            crate::tests::support::runtime_with_test_schema(),
        ));
        let handle = super::RelationalRuntimeHandle::shared(runtime);
        let weak = handle.downgrade();
        assert!(weak.upgrade().is_some());
        drop(handle);
        assert!(weak.upgrade().is_none());
    }
}
