use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use worth_relational::facade::publication::PatchStreamPosition;
use worth_signal::facade::{ObservationPolicy, SignalError};

use crate::input::envelope::TruthBranchIdentity;
use crate::preview::BridgePreviewSessionLivenessObserver;
use crate::routing::BridgeInvalidationArtifact;
use crate::signal_runtime::BridgeSignalRuntimeCustody;

mod scoped;

use super::signal::{SignalListener, SignalRegistration};
use super::window::DeliveryWindow;
use super::{
    BackpressurePosture, BridgeLiveDeliveryCause, BridgeLiveResumeBasis, BridgeLiveSignalTarget,
    BridgeLiveSubscriptionConsumer, BridgeLiveSubscriptionWake, DeliveryCoalescing,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BridgeLiveSubscriptionOptions {
    pub coalescing: DeliveryCoalescing,
    pub backpressure: BackpressurePosture,
}

pub struct BridgeLiveSubscriptionRequest {
    /// One observation per committed Signal transaction for the selected nodes.
    pub signal_targets: Vec<BridgeLiveSignalTarget>,
    pub signal_policy: ObservationPolicy,
    /// Receive successfully routed Relational publications on this branch.
    pub relational_branch: Option<TruthBranchIdentity>,
    pub delivery: BridgeLiveSubscriptionOptions,
}

#[derive(Default)]
pub(crate) struct BridgeLiveSubscriptionEngine {
    registry: OnceLock<Mutex<Registry>>,
    touch_listener: OnceLock<Arc<scoped::TouchListener>>,
}

#[derive(Default)]
struct Registry {
    next_id: u64,
    registrations: BTreeMap<u64, Registration>,
    publications: BTreeMap<u64, Box<dyn FnOnce() + Send>>,
    branches: BTreeMap<TruthBranchIdentity, BTreeSet<u64>>,
    touch_branches: BTreeMap<worth_relational::facade::history::BranchId, BTreeSet<u64>>,
}

impl Drop for Registry {
    fn drop(&mut self) {
        for (_, close) in std::mem::take(&mut self.publications) {
            close();
        }
    }
}

struct Registration {
    window: Arc<DeliveryWindow<BridgeLiveDeliveryCause>>,
    _observation: Option<SignalRegistration>,
    branch: Option<TruthBranchIdentity>,
    touch: Option<scoped::TouchRegistration>,
}

/// Owns one shared subscription and its Signal registration. All consumers
/// close when this guard or the last Bridge runtime owner is dropped.
#[must_use]
pub struct BridgeLiveSubscription {
    engine: Weak<BridgeLiveSubscriptionEngine>,
    window: Weak<DeliveryWindow<BridgeLiveDeliveryCause>>,
    id: u64,
}

impl BridgeLiveSubscriptionEngine {
    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn allocate_id(&self) -> u64 {
        let mut registry = self.registry();
        let id = registry.next_id;
        registry.next_id = id
            .checked_add(1)
            .expect("live subscription identities exhausted");
        id
    }

    pub(crate) fn subscribe_publications<Event: Send + Sync + 'static>(
        self: &Arc<Self>,
        owner: u64,
        options: BridgeLiveSubscriptionOptions,
    ) -> super::BridgeLivePublicationWindow<Event> {
        let id = self.allocate_id();
        let window = Arc::new(DeliveryWindow::new((owner, id), options));
        let close = Arc::downgrade(&window);
        self.registry().publications.insert(
            id,
            Box::new(move || {
                if let Some(window) = close.upgrade() {
                    window.close();
                }
            }),
        );
        super::BridgeLivePublicationWindow::owned(window, Arc::downgrade(self), id)
    }

    pub(super) fn unsubscribe_publications(&self, id: u64) {
        self.registry().publications.remove(&id);
    }

    pub(crate) fn subscribe(
        self: &Arc<Self>,
        signal: &BridgeSignalRuntimeCustody,
        request: BridgeLiveSubscriptionRequest,
    ) -> Result<BridgeLiveSubscription, SignalError> {
        self.subscribe_inner(signal, request, None)
    }

    pub(crate) fn subscribe_preview(
        self: &Arc<Self>,
        signal: &BridgeSignalRuntimeCustody,
        request: BridgeLiveSubscriptionRequest,
        preview: BridgePreviewSessionLivenessObserver,
    ) -> Result<BridgeLiveSubscription, SignalError> {
        self.subscribe_inner(signal, request, Some(preview))
    }

    fn subscribe_inner(
        self: &Arc<Self>,
        signal: &BridgeSignalRuntimeCustody,
        request: BridgeLiveSubscriptionRequest,
        preview: Option<BridgePreviewSessionLivenessObserver>,
    ) -> Result<BridgeLiveSubscription, SignalError> {
        Self::validate(signal.key(), &request)?;
        let id = self.allocate_id();
        let window = Arc::new(
            DeliveryWindow::new((signal.key(), id), request.delivery).with_preview(preview),
        );
        let observation = Self::observe_signal(signal, &window, &request)?;
        let mut registry = self.registry();
        if let Some(branch) = &request.relational_branch {
            registry
                .branches
                .entry(branch.clone())
                .or_default()
                .insert(id);
        }
        let guard = BridgeLiveSubscription {
            engine: Arc::downgrade(self),
            window: Arc::downgrade(&window),
            id,
        };
        registry.registrations.insert(
            id,
            Registration {
                window,
                _observation: observation,
                branch: request.relational_branch,
                touch: None,
            },
        );
        Ok(guard)
    }

    fn observe_signal(
        signal: &BridgeSignalRuntimeCustody,
        window: &Arc<DeliveryWindow<BridgeLiveDeliveryCause>>,
        request: &BridgeLiveSubscriptionRequest,
    ) -> Result<Option<SignalRegistration>, SignalError> {
        if request.signal_targets.is_empty() {
            return Ok(None);
        }
        let handle = signal
            .with_runtime(|runtime| {
                let listener = SignalListener::new(
                    Arc::downgrade(window),
                    runtime.graph(),
                    request.signal_policy,
                    &request.signal_targets,
                )?;
                let nodes = request.signal_targets.iter().map(|target| target.node);
                Ok(runtime.observe_nodes(request.signal_policy, nodes, Box::new(listener)))
            })
            .map_err(|error| SignalError::invalid_input(error.to_string()))??;
        Ok(Some(SignalRegistration::new(signal.clone(), handle)))
    }

    fn validate(owner: u64, request: &BridgeLiveSubscriptionRequest) -> Result<(), SignalError> {
        if request.delivery.coalescing == DeliveryCoalescing::BoundedBatch(0)
            || (request.signal_targets.is_empty() && request.relational_branch.is_none())
            || request
                .relational_branch
                .as_ref()
                .is_some_and(|branch| branch.branch_id().is_none())
        {
            return Err(SignalError::invalid_input(
                "live subscriptions require a source and a nonzero window",
            ));
        }
        let mut nodes = BTreeSet::new();
        for target in &request.signal_targets {
            if target.owner != owner || !nodes.insert(target.node) {
                return Err(SignalError::invalid_input(
                    "live Signal targets must be unique and owned by this Bridge",
                ));
            }
        }
        Ok(())
    }

    /// Looks up only the subscriptions on the delivered branch. Each lookup
    /// costs O(log registered subscriptions), plus fanout to its consumers.
    /// Reuses the successful route's coordinates directly.
    pub(crate) fn publish_routed_patch(&self, artifact: &BridgeInvalidationArtifact) {
        let Some(registry) = self.registry.get() else {
            return;
        };
        let windows: Vec<_> = {
            let registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(streams) = registry.branches.get(artifact.source_branch()) else {
                return;
            };
            streams
                .iter()
                .map(|id| registry.registrations[id].window.clone())
                .collect()
        };
        let (Some(commit), Some(position)) = (
            artifact.source_commit().commit_id(),
            artifact.source_patch().relational_patch_position(),
        ) else {
            return;
        };
        let basis = BridgeLiveResumeBasis {
            commit,
            position: PatchStreamPosition(position),
        };
        for window in windows {
            window.publish(BridgeLiveDeliveryCause::Relational(basis), Some(basis));
        }
    }

    fn unsubscribe(&self, id: u64) {
        let registration = {
            let mut registry = self.registry();
            let Some(registration) = registry.registrations.remove(&id) else {
                return;
            };
            if let Some(branch) = &registration.branch {
                let streams = registry
                    .branches
                    .get_mut(branch)
                    .expect("registered branch");
                streams.remove(&id);
                if streams.is_empty() {
                    registry.branches.remove(branch);
                }
            }
            if let Some(touch) = &registration.touch {
                let branch = touch.branch();
                let streams = registry
                    .touch_branches
                    .get_mut(branch)
                    .expect("registered touch branch");
                streams.remove(&id);
                if streams.is_empty() {
                    registry.touch_branches.remove(branch);
                }
            }
            registration
        };
        drop(registration);
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.window.close();
    }
}

impl BridgeLiveSubscription {
    /// A new consumer starts from the subscription's current delivery frontier.
    pub fn add_consumer(
        &self,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Option<BridgeLiveSubscriptionConsumer> {
        self.window.upgrade()?.add_consumer(wake)
    }

    pub fn unsubscribe(self) {
        drop(self);
    }
}

impl Drop for BridgeLiveSubscription {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.upgrade() {
            engine.unsubscribe(self.id);
        }
    }
}
