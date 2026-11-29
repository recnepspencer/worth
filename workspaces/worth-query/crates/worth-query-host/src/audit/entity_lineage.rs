//! Governed lineage over the same typed entity subjects as record history.
use worth_query_declaration::facade::{
    application_capability::ApplicationCapabilityRequest,
    application_query::{
        ApplicationHistoryQueryBinding, ApplicationQueryBinding, ApplicationQueryIntent,
        ApplicationQueryScopeBinding, ApplicationQueryScopeResolution,
    },
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationStructuredValueBinding,
    },
};
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    graph_inspection::WorthQueryEntityLineagePurpose,
    primary_graph::WorthQueryApplicationProjection,
};
use worth_query_publication::facade::application_entry::{
    WorthQueryApplicationReadObservation, WorthQueryApplicationRequest,
    WorthQueryApplicationRequestQueryDenial,
    WorthQueryGovernedHistoryDenial, WorthQueryGovernedReadAccess,
};

pub use worth_query_execution::facade::{
    graph_inspection::{WorthQueryEntityLineage, WorthQueryEntityLineageRead},
    primary_graph::WorthQueryApplicationHistoryCaptureLimits,
};

use crate::session::{WorthQueryHostSession, WorthQuerySessionSnapshot};

type Binding<S, I> = <I as ApplicationQueryIntent<S>>::Binding;
type Marker<S, I> = <Binding<S, I> as ApplicationQueryBinding<S>>::Query;
type Scope<S, I> = <Binding<S, I> as ApplicationQueryBinding<S>>::ScopeBinding;
pub(crate) type Row<S, I> = <<Binding<S, I> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Denial = WorthQueryGovernedHistoryDenial;

/// The SubjectRead and independent history metadata grants for entity lineage.
pub struct WorthQueryEntityLineageRequest<Schema, Intent, RC, RO, RI, MC, MO, MI> {
    pub subject: Intent,
    pub read: WorthQueryGovernedReadAccess<Schema, RC, RO, RI>,
    pub metadata: WorthQueryGovernedReadAccess<Schema, MC, MO, MI>,
    pub limits: WorthQueryApplicationHistoryCaptureLimits,
}

impl<Schema, Intent, RC, RO, RI, MC, MO, MI>
    WorthQueryEntityLineageRequest<Schema, Intent, RC, RO, RI, MC, MO, MI>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema> + Clone,
    Scope<Schema, Intent>: ApplicationQueryScopeResolution<
        Schema,
        <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
    >,
    Row<Schema, Intent>: WorthQueryApplicationProjection<Schema, Marker<Schema, Intent>>,
    RO: ApplicationOperationMarkerIdentity<Schema> + 'static,
    RO::InputBinding: ApplicationStructuredValueBinding<Value = RI>,
    RI: ApplicationCapabilityRequest<
            Schema,
            RC,
            Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
        > + Clone
        + 'static,
    MO: ApplicationOperationMarkerIdentity<Schema> + 'static,
    MO::InputBinding: ApplicationStructuredValueBinding<Value = MI>,
    MI: ApplicationCapabilityRequest<
            Schema,
            MC,
            Scope = <Scope<Schema, Intent> as ApplicationQueryScopeBinding<Schema>>::Scope,
        > + Clone
        + 'static,
{
    /// Resolve disclosed entities at the session head.
    pub fn resolve<History, Program>(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
    ) -> Result<WorthQueryEntityLineageRead<Row<Schema, Intent>>, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema, SubjectRead = Intent::Binding>,
    {
        self.resolve_in::<History, _>(session, None, WorthQueryEntityLineagePurpose::Audit)
    }

    /// Resolve disclosed entities at the snapshot's pinned commit.
    pub fn resolve_at<History, Program>(
        &self,
        snapshot: &WorthQuerySessionSnapshot<'_, '_, Schema, Program>,
    ) -> Result<WorthQueryEntityLineageRead<Row<Schema, Intent>>, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema, SubjectRead = Intent::Binding>,
    {
        self.resolve_in::<History, _>(
            snapshot.session,
            Some(&snapshot.observation),
            WorthQueryEntityLineagePurpose::Audit,
        )
    }

    pub(crate) fn resolve_in<History, Program>(
        &self,
        session: &WorthQueryHostSession<'_, Schema, Program>,
        at: Option<&WorthQueryApplicationReadObservation>,
        purpose: WorthQueryEntityLineagePurpose,
    ) -> Result<WorthQueryEntityLineageRead<Row<Schema, Intent>>, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema, SubjectRead = Intent::Binding>,
    {
        let scope = session.fresh_scope();
        let principal = session.call_principal();
        let base = session.request_as(&principal, &scope);
        session
            .with_funded_advancement(&scope, |phase| {
                self.resolve_in_advancement::<History>(&phase, &base, at, purpose)
            })
            .map_err(|cause| {
                Denial::Request(WorthQueryApplicationRequestQueryDenial::ExecutionRequest(
                    cause,
                ))
            })?
    }

    pub(crate) fn resolve_in_advancement<History>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
        at: Option<&WorthQueryApplicationReadObservation>,
        purpose: WorthQueryEntityLineagePurpose,
    ) -> Result<WorthQueryEntityLineageRead<Row<Schema, Intent>>, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema, SubjectRead = Intent::Binding>,
    {
        let query = match at {
            Some(observation) => request.at(observation).query(self.subject.clone()),
            None => request.query(self.subject.clone()),
        };
        query.resolve_entity_lineage_in_advancement::<History, _, _, _, _, _, _>(
            phase,
            &self.read,
            &self.metadata,
            self.limits,
            purpose,
        )
    }
}
