use std::sync::Arc;

use crate::facade::{
    BridgeLiveSubscription, BridgeLiveSubscriptionConsumer, BridgeLiveSubscriptionRequest,
    BridgeLiveSubscriptionWake, RuntimeBridge,
};
use crate::preview::{
    BridgePreviewSessionHandle, BridgePreviewSessionIdentity, BridgePreviewSessionLivenessObserver,
};

#[derive(Debug)]
pub enum BridgePreviewSubscriptionDenial {
    PreviewClosed,
    ForeignRuntime,
    ForeignBranch,
    SubscriptionClosed,
    Signal(worth_signal::facade::SignalError),
}

#[must_use]
pub struct BridgePreviewActiveSubscription {
    subscription: BridgeLiveSubscription,
    session: BridgePreviewSessionLivenessObserver,
}

impl BridgePreviewSessionHandle {
    pub fn activate_subscription(
        &self,
        runtime: &RuntimeBridge,
        request: BridgeLiveSubscriptionRequest,
    ) -> Result<BridgePreviewActiveSubscription, BridgePreviewSubscriptionDenial> {
        use BridgePreviewSubscriptionDenial as Denial;

        let session = self.liveness_observer();
        if session.admit_active_session().is_none() {
            return Err(Denial::PreviewClosed);
        }
        if self.runtime_key != runtime.signal_runtime_key {
            return Err(Denial::ForeignRuntime);
        }
        if request
            .relational_branch
            .as_ref()
            .is_some_and(|branch| branch != self.branches().relational())
        {
            return Err(Denial::ForeignBranch);
        }
        if !request.signal_targets.is_empty() {
            let signal_branch = runtime
                .signal_runtime_custody
                .with_runtime(|signal| {
                    signal
                        .observe_signal_branch_basis(signal.current_branch())
                        .map(|basis| crate::preview::BridgeSignalBranchIdentity::from_basis(&basis))
                })
                .map_err(|error| {
                    Denial::Signal(worth_signal::facade::SignalError::invalid_input(format!(
                        "preview Signal owner is unavailable: {error:?}"
                    )))
                })?
                .map_err(|error| {
                    Denial::Signal(worth_signal::facade::SignalError::invalid_input(format!(
                        "preview Signal branch could not be observed: {error:?}"
                    )))
                })?;
            if &signal_branch != self.branches().signal() {
                return Err(Denial::ForeignBranch);
            }
        }
        let subscription = runtime
            .live_subscriptions
            .subscribe_preview(&runtime.signal_runtime_custody, request, session.clone())
            .map_err(Denial::Signal)?;
        Ok(BridgePreviewActiveSubscription {
            subscription,
            session,
        })
    }
}

impl BridgePreviewActiveSubscription {
    pub fn preview_session_identity(&self) -> &BridgePreviewSessionIdentity {
        self.session.session_identity()
    }

    pub fn add_consumer(
        &self,
        wake: Option<Arc<BridgeLiveSubscriptionWake>>,
    ) -> Result<BridgeLiveSubscriptionConsumer, BridgePreviewSubscriptionDenial> {
        self.subscription.add_consumer(wake).ok_or_else(|| {
            if self.session.admit_active_session().is_none() {
                BridgePreviewSubscriptionDenial::PreviewClosed
            } else {
                BridgePreviewSubscriptionDenial::SubscriptionClosed
            }
        })
    }
}
