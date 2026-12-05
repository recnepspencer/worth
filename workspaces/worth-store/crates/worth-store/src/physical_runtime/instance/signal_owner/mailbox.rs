use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex},
};

use super::{
    route::PhysicalSignalRouteCommand, wake::PhysicalSignalWorkerWake,
    PhysicalSignalAdmissionStatus,
};

/// Bounded FIFO the Signal worker drains: one per route for commands, and one
/// for posted settlement notifications.
pub(in crate::physical_runtime::instance::signal_owner) struct PhysicalSignalMailbox<
    C = PhysicalSignalRouteCommand,
> {
    commands: Mutex<VecDeque<C>>,
    space_available: Condvar,
    wake: Arc<PhysicalSignalWorkerWake>,
    admission: PhysicalSignalAdmissionStatus,
    capacity: usize,
    #[cfg(feature = "certification-test-authority")]
    enqueued: std::sync::atomic::AtomicU64,
}

impl<C> PhysicalSignalMailbox<C> {
    pub(in crate::physical_runtime::instance::signal_owner) fn new(
        wake: Arc<PhysicalSignalWorkerWake>,
        admission: PhysicalSignalAdmissionStatus,
        capacity: usize,
    ) -> Self {
        Self {
            commands: Mutex::new(VecDeque::with_capacity(capacity)),
            space_available: Condvar::new(),
            wake,
            admission,
            capacity,
            #[cfg(feature = "certification-test-authority")]
            enqueued: std::sync::atomic::AtomicU64::new(0),
        }
    }

    pub(in crate::physical_runtime::instance::signal_owner) fn enqueue(
        &self,
        command: C,
    ) -> Result<(), ()> {
        let mut commands = self
            .commands
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while commands.len() == self.capacity && self.admission.is_available() {
            commands = self
                .space_available
                .wait(commands)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        if !self.admission.is_available() {
            return Err(());
        }
        commands.push_back(command);
        drop(commands);
        #[cfg(feature = "certification-test-authority")]
        self.enqueued
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.wake.signal();
        Ok(())
    }

    pub(in crate::physical_runtime::instance::signal_owner) fn pop(&self) -> Option<C> {
        let command = self
            .commands
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front();
        if command.is_some() {
            self.space_available.notify_one();
        }
        command
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::instance::signal_owner) fn len(&self) -> usize {
        self.commands
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .len()
    }

    #[cfg(feature = "certification-test-authority")]
    pub(in crate::physical_runtime::instance::signal_owner) fn enqueued(&self) -> u64 {
        self.enqueued.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(in crate::physical_runtime::instance::signal_owner) fn clear(&self) {
        self.commands
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
        self.space_available.notify_all();
    }
}
