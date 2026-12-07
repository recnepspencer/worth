use super::{PhysicalStoreCloseObservation, PhysicalStoreCloseOutcome};
use crate::physical_runtime::{ServingPhysicalRuntime, ShutdownFlushPolicy};
use std::sync::{mpsc, Arc, OnceLock};
use std::thread::JoinHandle;

pub(super) enum PlanObserver {
    None,
    #[cfg(feature = "certification-test-authority")]
    Observe(Box<dyn FnOnce(&super::super::PhysicalStoreClosePlan) + Send>),
}

#[expect(
    clippy::disallowed_methods,
    reason = "category: physical-store-termination; purpose: finish one accepted physical Store close independently of caller waiting; source: worth_store::physical_runtime::instance::termination::task::worker::spawn_close_worker; exact lexical counts: std::thread::Builder::new=1, std::thread::Builder::spawn=1 (two gated calls, one worker); one worker per accepted close task"
)]
pub(super) fn spawn_close_worker(
    serving: Arc<ServingPhysicalRuntime>,
    sender: mpsc::Sender<PhysicalStoreCloseOutcome>,
    observation: Arc<OnceLock<PhysicalStoreCloseObservation>>,
    observer: PlanObserver,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name("worth-store-close".into())
        .spawn(move || {
            // Staged journal entries are still uncommitted. Give the existing
            // clean Home path its final opportunity to publish them.
            serving.flush_staged_journal_entries(None);
            serving.begin_shutdown();
            let mut owns_closeout = false;
            let _report =
                serving.finish_shutdown_observing(ShutdownFlushPolicy::FlushAndClose, |plan| {
                    owns_closeout = true;
                    let _installed = observation.set(plan.observation());
                    match observer {
                        PlanObserver::None => {}
                        #[cfg(feature = "certification-test-authority")]
                        PlanObserver::Observe(observe) => observe(plan),
                    }
                });
            if owns_closeout && let Some(outcome) = serving.take_shutdown_closeout() {
                let _delivery = sender.send(outcome);
            }
        })
}
