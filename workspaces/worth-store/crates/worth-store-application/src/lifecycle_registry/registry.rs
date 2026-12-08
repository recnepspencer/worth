use worth_store::physical_runtime::ShutdownFlushPolicy;

use super::{HomeCustodyParticipant, ALL_PARTICIPANTS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeLifecycleEvent {
    Open,
    Checkpoint,
    Fork,
    Shutdown(ShutdownFlushPolicy),
}

/// Each participant supplies one hook per event against the caller's Home context.
///
/// ```compile_fail,E0063
/// use worth_store_application::lifecycle_registry::HomeLifecycleHooks;
/// fn ok(_: &mut ()) -> Result<(), ()> { Ok(()) }
/// let _ = HomeLifecycleHooks { open: ok, checkpoint: ok, fork: ok };
/// ```
pub struct HomeLifecycleHooks<Context, Error> {
    pub open: fn(&mut Context) -> Result<(), Error>,
    pub checkpoint: fn(&mut Context) -> Result<(), Error>,
    pub fork: fn(&mut Context) -> Result<(), Error>,
    pub shutdown: fn(&mut Context, ShutdownFlushPolicy) -> Result<(), Error>,
}

impl<Context, Error> HomeLifecycleHooks<Context, Error> {
    // This context owns close custody only. Other events are owned by their
    // existing Home paths and are not dispatched through this registration.
    pub(crate) const fn for_shutdown(
        shutdown: fn(&mut Context, ShutdownFlushPolicy) -> Result<(), Error>,
    ) -> Self {
        Self {
            open: |_| Ok(()),
            checkpoint: |_| Ok(()),
            fork: |_| Ok(()),
            shutdown,
        }
    }

    fn invoke(&self, context: &mut Context, event: HomeLifecycleEvent) -> Result<(), Error> {
        match event {
            HomeLifecycleEvent::Open => (self.open)(context),
            HomeLifecycleEvent::Checkpoint => (self.checkpoint)(context),
            HomeLifecycleEvent::Fork => (self.fork)(context),
            HomeLifecycleEvent::Shutdown(policy) => (self.shutdown)(context, policy),
        }
    }
}

/// Registers each participant in exactly one required field.
///
/// ```compile_fail,E0063
/// use worth_store_application::lifecycle_registry::{HomeLifecycleHooks, HomeLifecycleRegistry};
/// fn incomplete(blobs: HomeLifecycleHooks<(), ()>) -> HomeLifecycleRegistry<(), ()> {
///     HomeLifecycleRegistry { blobs }
/// }
/// ```
///
/// ```compile_fail,E0062
/// use worth_store_application::lifecycle_registry::{HomeLifecycleHooks, HomeLifecycleRegistry};
/// fn duplicate(
///     complete: HomeLifecycleRegistry<(), ()>,
///     first: HomeLifecycleHooks<(), ()>,
///     second: HomeLifecycleHooks<(), ()>,
/// ) -> HomeLifecycleRegistry<(), ()> {
///     HomeLifecycleRegistry { blobs: first, blobs: second, ..complete }
/// }
/// ```
pub struct HomeLifecycleRegistry<Context, Error> {
    pub query_journal: HomeLifecycleHooks<Context, Error>,
    pub blobs: HomeLifecycleHooks<Context, Error>,
    pub relational: HomeLifecycleHooks<Context, Error>,
    pub global_relational: HomeLifecycleHooks<Context, Error>,
    pub signal_overlay: HomeLifecycleHooks<Context, Error>,
    pub checkpoint: HomeLifecycleHooks<Context, Error>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct HomeLifecycleFailure<Error> {
    pub participant: HomeCustodyParticipant,
    pub event: HomeLifecycleEvent,
    pub error: Error,
}

/// Every attempted shutdown in execution order, including successful hooks.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "inspect each participant's shutdown outcome"]
pub struct HomeShutdownReport<Error> {
    pub outcomes: [(HomeCustodyParticipant, Result<(), Error>); ALL_PARTICIPANTS.len()],
}

impl<Context, Error> HomeLifecycleRegistry<Context, Error> {
    /// Opens participants in dependency order, stopping at the first error.
    pub fn open(&self, context: &mut Context) -> Result<(), HomeLifecycleFailure<Error>> {
        self.dispatch_in_dependency_order(context, HomeLifecycleEvent::Open)
    }

    /// Checkpoints participants in dependency order, stopping at the first error.
    pub fn checkpoint(&self, context: &mut Context) -> Result<(), HomeLifecycleFailure<Error>> {
        self.dispatch_in_dependency_order(context, HomeLifecycleEvent::Checkpoint)
    }

    /// Forks participants in dependency order, stopping at the first error.
    pub fn fork(&self, context: &mut Context) -> Result<(), HomeLifecycleFailure<Error>> {
        self.dispatch_in_dependency_order(context, HomeLifecycleEvent::Fork)
    }

    /// Shuts down in reverse dependency order and records every hook's result.
    pub fn shutdown(
        &self,
        context: &mut Context,
        policy: ShutdownFlushPolicy,
    ) -> HomeShutdownReport<Error> {
        let event = HomeLifecycleEvent::Shutdown(policy);
        let mut shutdown_order = ALL_PARTICIPANTS;
        shutdown_order.reverse();
        let outcomes = shutdown_order.map(|participant| {
            let outcome = self.hooks(participant).invoke(context, event);
            (participant, outcome)
        });
        HomeShutdownReport { outcomes }
    }

    fn dispatch_in_dependency_order(
        &self,
        context: &mut Context,
        event: HomeLifecycleEvent,
    ) -> Result<(), HomeLifecycleFailure<Error>> {
        for participant in ALL_PARTICIPANTS {
            self.hooks(participant)
                .invoke(context, event)
                .map_err(|error| HomeLifecycleFailure {
                    participant,
                    event,
                    error,
                })?;
        }
        Ok(())
    }

    fn hooks(&self, participant: HomeCustodyParticipant) -> &HomeLifecycleHooks<Context, Error> {
        match participant {
            HomeCustodyParticipant::QueryJournal => &self.query_journal,
            HomeCustodyParticipant::Blobs => &self.blobs,
            HomeCustodyParticipant::Relational => &self.relational,
            HomeCustodyParticipant::GlobalRelational => &self.global_relational,
            HomeCustodyParticipant::SignalOverlay => &self.signal_overlay,
            HomeCustodyParticipant::Checkpoint => &self.checkpoint,
        }
    }
}
