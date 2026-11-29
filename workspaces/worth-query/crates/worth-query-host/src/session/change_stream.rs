//! Session funding for installed, effect-routed Query change streams.
use worth_query_declaration::facade::{
    application_query::{
        ApplicationLiveQueryIntent, ApplicationQueryBinding, ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationLiveOutcome, WorthQueryApplicationProjection,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationLiveNextDenial, WorthQueryApplicationLiveOpenRequestDenial,
    WorthQueryApplicationLiveSubscription,
};

use super::{QueryBinding, QueryMarker, QueryRow, SessionLive, WorthQueryHostSession};

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    /// Opens a cursor on the installed query's declared effect stream.
    /// Equivalent subscriptions share a Bridge delivery window and acknowledge
    /// independently. Each call admits the current principal and request limits.
    pub fn subscribe_changes<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQueryApplicationLiveSubscription<'home, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Intent: ApplicationLiveQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
        self.live().subscribe_deltas(intent)
    }

    /// Reads one effect-routed change under this session's current authority
    /// and request budget. Progress is retained by the original cursor.
    pub fn next_change<Intent>(
        &self,
        subscription: &mut WorthQueryApplicationLiveSubscription<'_, Schema, Intent>,
    ) -> Result<
        WorthQueryApplicationLiveOutcome<QueryMarker<Schema, Intent>, QueryRow<Schema, Intent>>,
        WorthQueryApplicationLiveNextDenial,
    >
    where
        Intent: ApplicationLiveQueryIntent<Schema>,
        QueryRow<Schema, Intent>:
            WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
    {
        self.live().next_delta(subscription)
    }
}

impl<'home, Schema: ApplicationSchema, Program> SessionLive<'_, 'home, Schema, Program> {
    /// Opens a cursor on the installed query's declared effect stream.
    /// Equivalent subscriptions share a Bridge delivery window and acknowledge
    /// independently. Each call admits the current principal and request limits.
    pub fn subscribe_deltas<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQueryApplicationLiveSubscription<'home, Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Intent: ApplicationLiveQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
{
        self.session.open_live_query(intent, |query, phase, limits| {
            query.subscribe_in_advancement(phase, limits)
        })
    }

    /// Reads one effect-routed change under this session's current authority
    /// and request budget. Progress is retained by the original cursor.
    pub fn next_delta<Intent>(
        &self,
        subscription: &mut WorthQueryApplicationLiveSubscription<'_, Schema, Intent>,
    ) -> Result<
        WorthQueryApplicationLiveOutcome<QueryMarker<Schema, Intent>, QueryRow<Schema, Intent>>,
        WorthQueryApplicationLiveNextDenial,
    >
    where
        Intent: ApplicationLiveQueryIntent<Schema>,
        QueryRow<Schema, Intent>:
            WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>>,
    {
        let scope = self.session.fresh_scope();
        let principal = self.session.call_principal();
        let request = self.session.request_as(&principal, &scope);
        let lease = self.session
            .open_lease(&scope)
            .map_err(WorthQueryApplicationLiveNextDenial::ExecutionRequest)?;
        let allocation = worth_execution::ExecutionAllocationPolicy::Execution(&lease);
        self.session.home
            .graph_runtime()
            .with_funded_application_completion(&scope, allocation, |phase| {
                subscription.next_in_advancement(&phase, &request)
            })
            .map_err(WorthQueryApplicationLiveNextDenial::ExecutionRequest)?
    }
}
