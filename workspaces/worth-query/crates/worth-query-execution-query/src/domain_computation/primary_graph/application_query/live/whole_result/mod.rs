//! Whole-result live subscriptions preserving exact negative, related-record,
//! and row invalidation evidence over the installed canonical read graph.
mod custody;
mod delivery;
mod denial;
mod lifecycle;
mod open;
pub mod outcome;
mod recipe;
mod refresh;
mod wake_selection;

pub use custody::WorthQuerySharedLiveRuntime;
pub use outcome::{
    WorthQueryApplicationWholeResultLiveOutcome, WorthQueryApplicationWholeResultLiveSnapshot,
    WorthQueryApplicationWholeResultLiveUpdate,
};

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WholeResultLiveStageForTest {
    AfterInitialAuthorityBeforePoll,
    HeadAdvanced,
    AfterPollBeforePendingConfirm,
    AfterPollBeforeOverflowConfirm,
    BeforeFootprintCapture,
    AfterFootprintCaptureBeforeDeliveryConfirm,
}

pub(super) trait WholeResultStageObserver {
    fn on_stage(&mut self, stage: WholeResultLiveStageForTest);
}

pub(super) struct NoopStageObserver;

impl WholeResultStageObserver for NoopStageObserver {
    #[inline(always)]
    fn on_stage(&mut self, _stage: WholeResultLiveStageForTest) {}
}

pub(super) struct CallbackStageObserver<'a>(&'a mut dyn FnMut(WholeResultLiveStageForTest));

impl WholeResultStageObserver for CallbackStageObserver<'_> {
    #[inline(always)]
    fn on_stage(&mut self, stage: WholeResultLiveStageForTest) {
        (self.0)(stage);
    }
}

use std::marker::PhantomData;

use worth_query_declaration::facade::application_query::ApplicationQueryParameterSet;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledApplicationQuery;

use super::controls::WorthQueryApplicationLiveControls;
use crate::domain_computation::primary_graph::{
    live_delivery::WorthQueryLiveSubscription, WorthQueryApplicationEntityIdentity,
};
use custody::{LiveBasisSlot, LiveRuntimeCustody};
use recipe::WholeResultInvalidationRecipe;

/// An open whole-result live subscription that delivers the complete freshly
/// projected query result whenever any observed negative-filter,
/// related-record, scope-path, or projected-row fact changes.
///
/// Call `next` with a fresh principal and request for each poll/delivery;
/// every call re-admits and re-authorizes against current truth before polling
/// or delivering. End the lease with `close`.
pub struct WorthQueryApplicationWholeResultLiveLease<
    'runtime,
    Schema,
    Query,
    Parameters,
    QueryResult,
    Principal,
    PrincipalIdentity,
    Scope,
> {
    // Drop order matters: the subscription, footprint, opening product and
    // initial snapshot release before the basis finalizes.
    pub(super) opening_product: Option<crate::basis::WorthQueryProductBranchLease>,
    pub(super) subscription: Option<WorthQueryLiveSubscription>,
    wake_selection: Option<std::sync::Arc<wake_selection::WholeResultWakeSelection>>,
    pub(super) footprint: Option<WholeResultInvalidationRecipe>,
    pub(super) initial: Option<WorthQueryApplicationWholeResultLiveSnapshot<Query, QueryResult>>,
    pub(super) basis: LiveBasisSlot,
    pub(super) runtime: LiveRuntimeCustody<'runtime, Schema>,
    pub(super) termination_failed: bool,
    pub(super) query:
        WorthQueryInstalledApplicationQuery<Schema, Query, Parameters, QueryResult, Scope>,
    pub(super) scope: WorthQueryApplicationEntityIdentity<Schema, Scope>,
    pub(super) parameters: ApplicationQueryParameterSet<Query>,
    pub(super) controls: WorthQueryApplicationLiveControls,
    pub(super) opening_branch: worth_runtime_world::facade::ProductBranchIdentity,
    pub(super) opening_incarnation: worth_runtime_world::facade::ProductBranchIncarnation,
    pub(super) governance: super::super::disclosure::WorthQueryApplicationQueryGovernance,
    pub(super) read_completion:
        Option<crate::domain_computation::provider_session::WorthQueryGraphReadCompletion>,
    pub(super) resume_basis: Option<worth_runtime_bridge::facade::BridgeLiveResumeBasis>,
    pub(super) _principal: PhantomData<fn() -> (Principal, PrincipalIdentity)>,
}

impl<Schema, Query, Parameters, QueryResult, Principal, PrincipalIdentity, Scope>
    WorthQueryApplicationWholeResultLiveLease<
        '_,
        Schema,
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >
{
    pub fn acknowledged_resume_basis(
        &self,
    ) -> Option<worth_runtime_bridge::facade::BridgeLiveResumeBasis> {
        self.resume_basis
    }

    pub(super) fn acknowledge(
        &mut self,
        delivery: &crate::domain_computation::primary_graph::live_delivery::WorthQueryLiveDelivery,
    ) {
        if let Some(subscription) = &self.subscription {
            subscription.acknowledge(delivery);
            self.resume_basis = subscription
                .acknowledged_resume_basis()
                .or(self.resume_basis);
            if let Some(selection) = &self.wake_selection {
                selection.acknowledge(
                    delivery
                        .batch()
                        .product()
                        .observation()
                        .reference_generation(),
                );
            }
        }
    }

    /// Borrows the initial whole-result snapshot captured when this
    /// subscription opened, if not yet taken via [`Self::take_initial`].
    pub fn initial(
        &self,
    ) -> Option<&WorthQueryApplicationWholeResultLiveSnapshot<Query, QueryResult>> {
        self.initial.as_ref()
    }

    /// Takes ownership of the initial whole-result snapshot captured at open.
    pub fn take_initial(
        &mut self,
    ) -> Option<WorthQueryApplicationWholeResultLiveSnapshot<Query, QueryResult>> {
        self.initial.take()
    }
}
