use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::JoinHandle,
};

use worth_signal::facade::RuntimeClockBasis;

use crate::physical_runtime::work::{
    physical_work_abandonment_channel, PhysicalSignalAspectBindingDigest,
    PhysicalSignalAspectBindingSet, PhysicalWorkAbandonmentInbox, PhysicalWorkAbandonmentPublisher,
};

use super::{
    graph::PhysicalSignalGraph,
    mailbox::PhysicalSignalMailbox,
    route::{PhysicalSignalRouteOwner, ROUTE_COMMAND_CAPACITY},
    settlement_post::{PhysicalSignalSettlementLane, PostedPhysicalSettlement},
    wake::PhysicalSignalWorkerWake,
    PhysicalSignalAdmissionStatus, PhysicalSignalConstructionFailure,
};

mod dispatch;

pub(super) struct PhysicalSignalGraphWorker {
    routes: Box<[PhysicalSignalRouteOwner]>,
    settlements: Arc<PhysicalSignalSettlementLane>,
    worker: Option<JoinHandle<()>>,
    shared: PhysicalSignalWorkerShared,
    abandonment: PhysicalWorkAbandonmentPublisher,
}

#[derive(Clone)]
struct PhysicalSignalWorkerShared {
    stopping: Arc<AtomicBool>,
    wake: Arc<PhysicalSignalWorkerWake>,
    clock: Arc<Mutex<RuntimeClockBasis>>,
    admission: PhysicalSignalAdmissionStatus,
    #[cfg(feature = "certification-test-authority")]
    pause_after_dequeue: Arc<Mutex<Option<super::CertificationPhysicalSignalPauseGate>>>,
    #[cfg(feature = "certification-test-authority")]
    pause_abandonment_after_dequeue:
        Arc<Mutex<Option<super::CertificationPhysicalSignalPauseGate>>>,
    #[cfg(feature = "certification-test-authority")]
    fail_next_abandonment: Arc<AtomicBool>,
}

struct PhysicalSignalWorkerBoot {
    bindings: Arc<PhysicalSignalAspectBindingSet>,
    mailboxes: Box<[Arc<PhysicalSignalMailbox>]>,
    settlements: Arc<PhysicalSignalSettlementLane>,
    shared: PhysicalSignalWorkerShared,
    abandonments: PhysicalWorkAbandonmentInbox,
    ready: mpsc::SyncSender<Result<(), PhysicalSignalConstructionFailure>>,
}

struct PhysicalSignalWorkerLivenessGuard {
    admission: PhysicalSignalAdmissionStatus,
    mailboxes: Box<[Arc<PhysicalSignalMailbox>]>,
    settlements: Arc<PhysicalSignalSettlementLane>,
    abandonments: PhysicalWorkAbandonmentInbox,
}

impl PhysicalSignalGraphWorker {
    pub(super) fn spawn(
        bindings: Arc<PhysicalSignalAspectBindingSet>,
        admission: PhysicalSignalAdmissionStatus,
    ) -> Result<Self, PhysicalSignalConstructionFailure> {
        let route_ids = bindings
            .bindings()
            .iter()
            .map(|binding| binding.digest())
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let shared = PhysicalSignalWorkerShared::new(admission);
        let mailboxes = route_mailboxes(route_ids.len(), &shared);
        let settlements = Arc::new(PhysicalSignalSettlementLane::new(
            Arc::clone(&shared.wake),
            shared.admission.clone(),
            bindings.capacity().commands(),
        ));
        let wake: Arc<dyn crate::physical_runtime::work::PhysicalWorkAbandonmentWake> =
            Arc::clone(&shared.wake) as Arc<_>;
        let (abandonment, abandonments) =
            physical_work_abandonment_channel(bindings.capacity().commands(), wake);
        let (ready_sender, ready_receiver) = mpsc::sync_channel(0);
        let worker = spawn_graph_worker(PhysicalSignalWorkerBoot {
            bindings,
            mailboxes: mailboxes.clone(),
            settlements: Arc::clone(&settlements),
            shared: shared.clone(),
            abandonments,
            ready: ready_sender,
        })?;
        let worker = await_graph_readiness(&ready_receiver, worker)?;
        Ok(Self {
            routes: bind_routes(&route_ids, &mailboxes),
            settlements,
            worker: Some(worker),
            shared,
            abandonment,
        })
    }

    /// Enqueues one settlement notification on the settlement lane; the
    /// returned receiver yields its outcome once the worker has applied it.
    pub(super) fn post_settlement(
        &self,
        envelope: worth_signal::facade::RawCompletionEnvelope,
    ) -> Option<mpsc::Receiver<crate::physical_runtime::PhysicalSignalSettlementOutcome>> {
        let (reply, outcome) = mpsc::sync_channel(1);
        self.settlements
            .enqueue(PostedPhysicalSettlement::new(envelope, reply))
            .ok()?;
        Some(outcome)
    }

    pub(super) fn abandonment_publisher(&self) -> PhysicalWorkAbandonmentPublisher {
        self.abandonment.clone()
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn pause_after_dequeue_for_certification(
        &self,
    ) -> super::CertificationPhysicalSignalPauseGate {
        let gate = super::CertificationPhysicalSignalPauseGate::new();
        *self
            .shared
            .pause_after_dequeue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(gate.worker_handle());
        gate
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn pause_abandonment_after_dequeue_for_certification(
        &self,
    ) -> super::CertificationPhysicalSignalPauseGate {
        let gate = super::CertificationPhysicalSignalPauseGate::new();
        *self
            .shared
            .pause_abandonment_after_dequeue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(gate.worker_handle());
        gate
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn fail_next_abandonment_for_certification(&self) {
        self.shared
            .fail_next_abandonment
            .store(true, Ordering::Release);
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn route_depth_for_certification(
        &self,
        route: PhysicalSignalAspectBindingDigest,
    ) -> Option<usize> {
        self.route(route).map(|owner| owner.mailbox.len())
    }

    #[cfg(feature = "certification-test-authority")]
    pub(super) fn route_commands_for_certification(&self) -> u64 {
        self.routes
            .iter()
            .map(|owner| owner.mailbox.enqueued())
            .sum()
    }

    pub(super) fn len(&self) -> usize {
        self.routes.len()
    }

    pub(super) fn route(
        &self,
        route: PhysicalSignalAspectBindingDigest,
    ) -> Option<&PhysicalSignalRouteOwner> {
        self.routes.iter().find(|owner| owner.route == route)
    }

    pub(super) fn clock_basis(&self) -> Option<RuntimeClockBasis> {
        self.shared.admission.is_available().then(|| {
            *self
                .shared
                .clock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        })
    }

    pub(super) fn stop(&mut self) {
        self.shared.admission.revoke();
        self.shared.stopping.store(true, Ordering::Release);
        self.shared.wake.signal();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for PhysicalSignalGraphWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

impl PhysicalSignalWorkerShared {
    fn new(admission: PhysicalSignalAdmissionStatus) -> Self {
        Self {
            stopping: Arc::new(AtomicBool::new(false)),
            wake: Arc::new(PhysicalSignalWorkerWake::new()),
            clock: Arc::new(Mutex::new(RuntimeClockBasis::default())),
            admission,
            #[cfg(feature = "certification-test-authority")]
            pause_after_dequeue: Arc::new(Mutex::new(None)),
            #[cfg(feature = "certification-test-authority")]
            pause_abandonment_after_dequeue: Arc::new(Mutex::new(None)),
            #[cfg(feature = "certification-test-authority")]
            fail_next_abandonment: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Drop for PhysicalSignalWorkerLivenessGuard {
    fn drop(&mut self) {
        self.admission.revoke();
        for mailbox in &self.mailboxes {
            mailbox.clear();
        }
        self.settlements.clear();
    }
}

fn route_mailboxes(
    route_count: usize,
    shared: &PhysicalSignalWorkerShared,
) -> Box<[Arc<PhysicalSignalMailbox>]> {
    (0..route_count)
        .map(|_| {
            Arc::new(PhysicalSignalMailbox::new(
                Arc::clone(&shared.wake),
                shared.admission.clone(),
                ROUTE_COMMAND_CAPACITY,
            ))
        })
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

fn bind_routes(
    routes: &[PhysicalSignalAspectBindingDigest],
    mailboxes: &[Arc<PhysicalSignalMailbox>],
) -> Box<[PhysicalSignalRouteOwner]> {
    routes
        .iter()
        .copied()
        .zip(mailboxes.iter())
        .map(|(route, mailbox)| PhysicalSignalRouteOwner {
            route,
            mailbox: Arc::clone(mailbox),
        })
        .collect::<Vec<_>>()
        .into_boxed_slice()
}

/// Signal mutations grow onto a fresh 8 MiB segment whenever less than 4 MiB
/// of thread stack remains; the default 2 MiB stack paid that on every delta.
const PHYSICAL_SIGNAL_WORKER_STACK_BYTES: usize = 16 * 1024 * 1024;

#[expect(
    clippy::disallowed_methods,
    reason = "owner-thread thread-builder=1: Store owns one Signal graph owner thread for serialized graph mutation."
)]
fn spawn_graph_worker(
    boot: PhysicalSignalWorkerBoot,
) -> Result<JoinHandle<()>, PhysicalSignalConstructionFailure> {
    std::thread::Builder::new()
        .name("worth-store-physical-signal-graph".to_owned())
        .stack_size(PHYSICAL_SIGNAL_WORKER_STACK_BYTES)
        .spawn(move || run_graph_worker_boot(boot))
        .map_err(|_| PhysicalSignalConstructionFailure::WorkerSpawnRejected)
}

fn run_graph_worker_boot(boot: PhysicalSignalWorkerBoot) {
    let liveness = PhysicalSignalWorkerLivenessGuard {
        admission: boot.shared.admission.clone(),
        mailboxes: boot.mailboxes,
        settlements: boot.settlements,
        abandonments: boot.abandonments,
    };
    let result = PhysicalSignalGraph::build(boot.bindings);
    let Ok(mut graph) = result else {
        let _ = boot.ready.send(result.map(|_| ()));
        return;
    };
    *boot
        .shared
        .clock
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = graph.clock_basis();
    if boot.ready.send(Ok(())).is_err() {
        return;
    }
    dispatch::run_graph_worker(&mut graph, &liveness, &boot.shared);
}

fn await_graph_readiness(
    ready: &mpsc::Receiver<Result<(), PhysicalSignalConstructionFailure>>,
    worker: JoinHandle<()>,
) -> Result<JoinHandle<()>, PhysicalSignalConstructionFailure> {
    match ready.recv() {
        Ok(Ok(())) => Ok(worker),
        Ok(Err(failure)) => {
            let _ = worker.join();
            Err(failure)
        }
        Err(_) => {
            let _ = worker.join();
            Err(PhysicalSignalConstructionFailure::WorkerReadinessLost)
        }
    }
}
