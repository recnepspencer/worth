//! Opening a whole-result live subscription: resolved live limits and the
//! funded open shared by borrowed and owned typed subscriptions.
use std::sync::Arc;
use worth_query_declaration::facade::{
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase;
use worth_query_execution::facade::primary_graph::{
    BackpressurePosture, BridgeLiveSubscriptionOptions, BridgeLiveSubscriptionWake,
    DeliveryCoalescing, ObservationPolicy, WorthQueryApplicationProjection,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationLiveLimits, WorthQueryApplicationLiveOpenRequestDenial,
    WorthQueryApplicationQueryRequest, WorthQueryApplicationWholeResultLiveSubscription,
};

use super::{
    QueryBinding, QueryMarker, QueryRow, SessionLive, WorthQueryHostSession,
    WorthQueryTypedLiveSubscription,
};

impl<'home, Schema, Program> WorthQueryHostSession<'home, Schema, Program>
where
    Schema: ApplicationSchema,
{
    /// Sets the Bridge delivery policy for future subscriptions.
    pub fn with_live_delivery(
        mut self,
        coalescing: DeliveryCoalescing,
        backpressure: BackpressurePosture,
    ) -> Self {
        self.settings.live_delivery = Some(BridgeLiveSubscriptionOptions {
            coalescing,
            backpressure,
        });
        self
    }

    pub fn with_live_wake(mut self, wake: Arc<BridgeLiveSubscriptionWake>) -> Self {
        self.settings.live_wake = Some(wake);
        self
    }

    pub(super) fn resolved_live_limits<Intent>(&self) -> WorthQueryApplicationLiveLimits
    where
        Intent: ApplicationQueryIntent<Schema>,
    {
        let maximum_results = match self.settings.live_maximum_results {
            Some(explicit) => explicit,
            None => {
                let installed_max = self
                    .home
                    .graph_runtime()
                    .installed_schema()
                    .installed_query_binding::<QueryBinding<Schema, Intent>>()
                    .map(|binding| {
                        self.home
                            .graph_runtime()
                            .resolve_application_query_limits(binding.limits())
                            .maximum_results()
                            .get()
                    })
                    .unwrap_or(super::DEFAULT_LIVE_MAXIMUM_RESULTS);
                match self.settings.query_result_limit {
                    Some(narrowed) => narrowed.get().min(installed_max),
                    None => installed_max,
                }
            }
        };
        let mut limits = WorthQueryApplicationLiveLimits::bounded(
            self.settings.live_buffer_capacity,
            maximum_results,
        );
        if let Some(options) = self.settings.live_delivery {
            limits = limits.with_delivery(options.coalescing, options.backpressure);
        }
        if let Some(wake) = &self.settings.live_wake {
            limits = limits.with_wake(wake.clone());
        }
        limits
    }

    /// Opens the untyped whole-result subscription behind [`Self::subscribe`].
    pub(super) fn open_whole_result<Intent>(
        &self,
        intent: Intent,
        observation: ObservationPolicy,
    ) -> Result<
        WorthQueryApplicationWholeResultLiveSubscription<'home, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
        self.open_live_query(intent, |query, phase, limits| {
            query.subscribe_whole_result_in_advancement(phase, limits.with_observation(observation))
        })
    }

    pub(super) fn open_live_query<Intent, Output>(
        &self,
        intent: Intent,
        open: impl FnOnce(
            WorthQueryApplicationQueryRequest<'home, '_, '_, Schema, Intent>,
            &WorthQueryAdvancementPhase<'_>,
            WorthQueryApplicationLiveLimits,
        ) -> Result<Output, WorthQueryApplicationLiveOpenRequestDenial>,
    ) -> Result<Output, WorthQueryApplicationLiveOpenRequestDenial>
    where
        Intent: ApplicationQueryIntent<Schema>,
    {
        let scope = self.fresh_scope();
        let principal = self.call_principal();
        let request = self.request_as(&principal, &scope);
        let query_req = self.limit_query(request.query(intent));
        let limits = self.resolved_live_limits::<Intent>();
        self.with_funded_advancement(&scope, |phase| open(query_req, &phase, limits))
            .map_err(WorthQueryApplicationLiveOpenRequestDenial::ExecutionRequest)?
    }
}

impl<'home, Schema, Program> WorthQueryHostSession<'home, Schema, Program>
where
    Schema: ApplicationSchema,
{
    /// Opens a typed whole-result live subscription for a query declared with
    /// `#[worth_query(..., live = whole_result)]`.
    pub fn subscribe<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQueryTypedLiveSubscription<'home, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
        self.live().subscribe(intent)
    }
}

impl<'home, Schema: ApplicationSchema, Program> SessionLive<'_, 'home, Schema, Program> {
    /// Opens a typed whole-result live subscription for a query declared with
    /// `#[worth_query(..., live = whole_result)]`.
    pub fn subscribe<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQueryTypedLiveSubscription<'home, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
        self.observe(ObservationPolicy::default()).subscribe(intent)
    }
}
