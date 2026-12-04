//! Whole-result subscriptions under an explicit delivery policy.
use worth_query_declaration::facade::{
    application_program::ApplicationProgramDefinition,
    application_query::{
        ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    },
    application_schema::ApplicationSchema,
};
use worth_query_execution::facade::primary_graph::{
    ObservationPolicy, WorthQueryApplicationProjection,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationLiveOpenRequestDenial;

#[cfg(feature = "schedules")]
use super::LiveSessionAffinity;
use super::SessionLive;
use crate::session::{
    QueryBinding, QueryMarker, QueryRow, WorthQueryHostSession, WorthQueryOwnedLiveSubscription,
    WorthQueryTypedLiveSubscription,
};

/// Live reads that deliver what their [`ObservationPolicy`] selects, from
/// [`SessionLive::observe`].
pub struct SessionLiveObservation<'call, 'home, Schema: ApplicationSchema, Program> {
    pub(super) session: &'call WorthQueryHostSession<'home, Schema, Program>,
    pub(super) policy: ObservationPolicy,
}

impl<'call, 'home, Schema: ApplicationSchema, Program> SessionLive<'call, 'home, Schema, Program> {
    /// Choose which commits a subscription delivers. A plain
    /// [`Self::subscribe`] observes [`ObservationPolicy::meaningful_change`],
    /// which drops commits that leave every observed fact unchanged.
    pub fn observe(
        &self,
        policy: ObservationPolicy,
    ) -> SessionLiveObservation<'call, 'home, Schema, Program> {
        SessionLiveObservation {
            session: self.session,
            policy,
        }
    }
}

impl<'home, Schema, Program> SessionLiveObservation<'_, 'home, Schema, Program>
where
    Schema: ApplicationSchema,
{
    /// [`SessionLive::subscribe`] under this policy.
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
        self.session
            .open_whole_result(intent, self.policy)
            .map(|opened| {
                WorthQueryTypedLiveSubscription::from_opened(
                    opened,
                    #[cfg(feature = "schedules")]
                    LiveSessionAffinity::of(self.session),
                )
            })
    }
}

impl<Schema, Program> SessionLiveObservation<'_, '_, Schema, Program>
where
    Schema: ApplicationSchema + 'static,
    Program: ApplicationProgramDefinition<Schema> + 'static,
{
    /// [`WorthQueryHostSession::subscribe_owned`] under this policy.
    pub fn subscribe_owned<Intent>(
        &self,
        intent: Intent,
    ) -> Result<
        WorthQueryOwnedLiveSubscription<Schema, Intent>,
        WorthQueryApplicationLiveOpenRequestDenial,
    >
    where
        Intent: ApplicationQueryIntent<Schema>,
        <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                Schema,
                <QueryBinding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
            >,
        QueryRow<Schema, Intent>: WorthQueryApplicationProjection<Schema, QueryMarker<Schema, Intent>> + Send,
{
        self.session.open_owned(intent, self.policy, None)
    }
}
