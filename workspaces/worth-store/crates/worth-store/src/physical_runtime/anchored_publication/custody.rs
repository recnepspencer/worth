//! A single move-only endpoint and its independently retained recovery.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use worth_proof::{LinearResource, TerminalState};

use super::*;

worth_proof::authority_marker!(PublicationAuthority);

enum Disposition {
    Published,
    Stopped,
    Abandoned,
}

impl TerminalState for Disposition {
    fn label(&self) -> &'static str {
        match self {
            Self::Published => "published",
            Self::Stopped => "stopped",
            Self::Abandoned => "abandoned",
        }
    }
}

type Resource<K> =
    LinearResource<<K as AnchoredPublicationKind>::Identity, Disposition, PublicationAuthority>;

pub(super) struct Custody<K: AnchoredPublicationKind>(Endpoint<K>);

enum Endpoint<K: AnchoredPublicationKind> {
    Held,
    Returned(Resource<K>),
    Released,
}

#[must_use]
pub(in crate::physical_runtime) struct AnchoredPublicationOp<K: AnchoredPublicationKind> {
    pub(in crate::physical_runtime) publication: Arc<Publication<K>>,
    resource: Option<Resource<K>>,
}

#[must_use]
pub(in crate::physical_runtime) struct Recovery<K: AnchoredPublicationKind> {
    pub(in crate::physical_runtime) publication: Arc<Publication<K>>,
}

#[must_use]
pub(in crate::physical_runtime) struct Stopped<K: AnchoredPublicationKind> {
    pub(in crate::physical_runtime) publication: Arc<Publication<K>>,
    endpoint: Option<StoppedEndpoint<K>>,
}

struct StoppedEndpoint<K: AnchoredPublicationKind>(Option<Resource<K>>);

pub(in crate::physical_runtime) enum Resume<K: AnchoredPublicationKind> {
    Ready(AnchoredPublicationOp<K>),
    Stopped(Stopped<K>),
    Busy,
}

impl<K: AnchoredPublicationKind> Publication<K> {
    pub(in crate::physical_runtime) fn admit(
        identity: K::Identity,
        owner: Weak<Mutex<K::Owner>>,
        plan: K::Plan,
        interruption: Option<Arc<ExecutionInterruptionView>>,
        progress: K::Progress,
    ) -> (AnchoredPublicationOp<K>, Recovery<K>) {
        let publication = Arc::new(Self {
            identity,
            owner,
            state: Mutex::new(State {
                progress,
                plan: Some(plan),
                interruption,
                preparing: false,
                stopped: false,
                live: true,
                custody: Custody(Endpoint::Held),
                recovery_alive: true,
            }),
        });
        let resource = LinearResource::mint(identity, &PublicationAuthority::witness());
        (
            AnchoredPublicationOp {
                publication: publication.clone(),
                resource: Some(resource),
            },
            Recovery { publication },
        )
    }
}

impl<K: AnchoredPublicationKind> AnchoredPublicationOp<K> {
    pub(in crate::physical_runtime) fn step(
        mut self,
        receiver: &K::Receiver<'_>,
        context: K::Context<'_>,
    ) -> Step<K> {
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.publication.advance(receiver, context)
        }));
        let cause = match result {
            Ok(Ok((_, Some(completion)))) => {
                self.publication.state().custody.0 = Endpoint::Released;
                if let Some(resource) = self.resource.take() {
                    let _receipt = resource.terminate(Disposition::Published);
                }
                return Step::Completed(completion);
            }
            Ok(Ok((Settlement::Pending, None))) => return Step::Pending(self),
            Ok(Ok((Settlement::Settled, None))) => return Step::Ready(self),
            Ok(Err(cause)) => cause,
            Err(_) => {
                self.publication.retire_failed_preparation();
                K::panicked()
            }
        };
        Step::Failed(self.stop(), cause)
    }

    pub(in crate::physical_runtime) fn stop(mut self) -> Stopped<K> {
        self.publication.stop();
        Stopped {
            publication: self.publication.clone(),
            endpoint: Some(StoppedEndpoint(self.resource.take())),
        }
    }
}

impl<K: AnchoredPublicationKind> Recovery<K> {
    /// Journal recovery requires the endpoint back even for settlement.
    /// A record recovery may observe/settle after fencing a still-held endpoint.
    pub(in crate::physical_runtime) fn resume(&self, allow_passive_stop: bool) -> Resume<K> {
        let mut state = self.publication.state();
        let stopped = state.stopped;
        if stopped && allow_passive_stop && matches!(state.custody.0, Endpoint::Held) {
            return Resume::Stopped(Stopped {
                publication: self.publication.clone(),
                endpoint: None,
            });
        }
        if matches!(state.custody.0, Endpoint::Held)
            || (!stopped && !matches!(state.custody.0, Endpoint::Returned(_)))
        {
            return Resume::Busy;
        }
        let resource = match std::mem::replace(&mut state.custody.0, Endpoint::Held) {
            Endpoint::Returned(resource) => Some(resource),
            Endpoint::Released => None,
            Endpoint::Held => unreachable!("held endpoint cannot be resumed"),
        };
        drop(state);
        if stopped {
            Resume::Stopped(Stopped {
                publication: self.publication.clone(),
                endpoint: Some(StoppedEndpoint(resource)),
            })
        } else {
            Resume::Ready(AnchoredPublicationOp {
                publication: self.publication.clone(),
                resource,
            })
        }
    }

    pub(in crate::physical_runtime) fn stop(&self) {
        self.publication.stop();
    }
}

impl<K: AnchoredPublicationKind> Stopped<K> {
    pub(in crate::physical_runtime) fn settle(
        mut self,
        receiver: &K::Receiver<'_>,
    ) -> StoppedPoll<K> {
        match K::require_receiver(&self.publication, receiver)
            .and_then(|()| K::poll(&self.publication, receiver))
        {
            Ok(Settlement::Pending) => StoppedPoll::Pending(self),
            Ok(Settlement::Settled) => {
                K::retire(&self.publication);
                self.release();
                StoppedPoll::Settled(self)
            }
            Err(cause) => StoppedPoll::Failed(self, cause),
        }
    }

    fn release(&mut self) {
        if let Some(StoppedEndpoint(resource)) = self.endpoint.take() {
            self.publication.state().custody.0 = Endpoint::Released;
            if let Some(resource) = resource {
                let _receipt = resource.terminate(Disposition::Stopped);
            }
        }
    }
}

impl<K: AnchoredPublicationKind> Drop for AnchoredPublicationOp<K> {
    fn drop(&mut self) {
        if let Some(resource) = self.resource.take() {
            if std::thread::panicking() {
                self.publication.stop();
            }
            let abandoned = {
                let mut state = self.publication.state();
                state.custody.0 = Endpoint::Returned(resource);
                !state.recovery_alive
            };
            if abandoned {
                self.publication.stop();
            }
        }
    }
}

impl<K: AnchoredPublicationKind> Drop for Recovery<K> {
    fn drop(&mut self) {
        let abandoned = {
            let mut state = self.publication.state();
            state.recovery_alive = false;
            matches!(state.custody.0, Endpoint::Returned(_))
        };
        if abandoned {
            self.publication.stop();
        }
    }
}

impl<K: AnchoredPublicationKind> Drop for Stopped<K> {
    fn drop(&mut self) {
        self.release();
    }
}

impl<K: AnchoredPublicationKind> Drop for Publication<K> {
    fn drop(&mut self) {
        let state = self
            .state
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Endpoint::Returned(resource) =
            std::mem::replace(&mut state.custody.0, Endpoint::Released)
        {
            let _receipt = resource.terminate(Disposition::Abandoned);
        }
    }
}
