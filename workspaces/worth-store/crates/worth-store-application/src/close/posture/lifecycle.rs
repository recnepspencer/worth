//! Close participants dispatch against the same retained Home custody.
use super::{ApplicationHomeCloseDenial, ApplicationHomeRecoveryCustody, NativeCloseCustody};
use crate::close::start::PhysicalCloseStart;
use crate::lifecycle_registry::{HomeLifecycleHooks, HomeLifecycleRegistry};
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::ShutdownFlushPolicy;

type Denial = ApplicationHomeCloseDenial;

struct HomeClose<'close, 'request, 'budget> {
    home: &'close mut ApplicationHomeRecoveryCustody,
    execution: &'close ExecutionRequest<'request, 'budget>,
    start: Option<PhysicalCloseStart>,
    refused: bool,
}

pub(super) fn shutdown(
    home: &mut ApplicationHomeRecoveryCustody,
    execution: &ExecutionRequest<'_, '_>,
    start: PhysicalCloseStart,
) -> Result<(), Denial> {
    let registry = HomeLifecycleRegistry {
        query_journal: HomeLifecycleHooks::for_shutdown(HomeClose::query_journal),
        blobs: HomeLifecycleHooks::for_shutdown(HomeClose::blobs),
        relational: HomeLifecycleHooks::for_shutdown(HomeClose::relational),
        global_relational: HomeLifecycleHooks::for_shutdown(HomeClose::global_relational),
        signal_overlay: HomeLifecycleHooks::for_shutdown(HomeClose::signal_overlay),
        checkpoint: HomeLifecycleHooks::for_shutdown(HomeClose::checkpoint),
    };
    let mut close = HomeClose {
        home,
        execution,
        start: Some(start),
        refused: false,
    };
    registry
        .shutdown(&mut close, ShutdownFlushPolicy::FlushAndClose)
        .outcomes
        .into_iter()
        .try_for_each(|(_, result)| result)
}

impl HomeClose<'_, '_, '_> {
    fn checkpoint(&mut self, _: ShutdownFlushPolicy) -> Result<(), Denial> {
        self.advance(|close| {
            if matches!(
                close.home.body().native,
                NativeCloseCustody::Serving(_) | NativeCloseCustody::Prepared(_)
            ) {
                close.home.settle_retained_checkpoint(close.execution)?;
            }
            Ok(())
        })
    }

    fn signal_overlay(&mut self, _: ShutdownFlushPolicy) -> Result<(), Denial> {
        self.advance(|close| {
            if let Some(slot) = &close.home.body().world_slot {
                slot.signal_slot()
                    .settle_initial(close.execution)
                    .map_err(|cause| Denial::SignalInitialSource(Box::new(cause)))?;
            }
            drop(close.home.body_mut().world_slot.take());
            Ok(())
        })
    }

    fn global_relational(&mut self, _: ShutdownFlushPolicy) -> Result<(), Denial> {
        self.advance(|close| {
            drop(close.home.body_mut().global_relational.take());
            Ok(())
        })
    }

    fn relational(&mut self, _: ShutdownFlushPolicy) -> Result<(), Denial> {
        self.advance(|close| {
            close.home.advance_bridge_close(close.execution)?;
            close.home.advance_world_owner_close(close.execution)?;
            close.home.advance_native_close(close.execution)
        })
    }

    fn blobs(&mut self, _: ShutdownFlushPolicy) -> Result<(), Denial> {
        self.advance(|close| {
            // Blob streams and the journal share one physical Store fence and
            // drain. Physical close owns both for the entire task.
            let start = close
                .start
                .take()
                .expect("one physical close hook per pass");
            close
                .home
                .start_physical_close_if_retained(close.execution, start)
        })
    }

    fn query_journal(&mut self, _: ShutdownFlushPolicy) -> Result<(), Denial> {
        self.advance(|close| {
            // The same task flushes the ordered journal before fencing. Its
            // terminal result settles the journal and releases physical custody.
            close.home.await_physical_release(close.execution)
        })
    }

    fn advance(
        &mut self,
        step: impl FnOnce(&mut Self) -> Result<(), Denial>,
    ) -> Result<(), Denial> {
        // The dispatcher visits every participant. A refusal leaves the
        // dependent steps in custody for retry.
        if self.refused {
            return Ok(());
        }
        let result = step(self);
        self.refused = result.is_err();
        result
    }
}
