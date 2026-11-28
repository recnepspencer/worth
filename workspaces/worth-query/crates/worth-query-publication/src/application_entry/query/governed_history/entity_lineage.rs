use super::*;
use worth_query_execution::facade::graph_inspection::{
    WorthQueryEntityLineagePurpose, WorthQueryEntityLineageRead,
};

type SubjectRow<S, I> = <<<I as ApplicationQueryIntent<S>>::Binding as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;

impl<Schema, Intent> WorthQueryApplicationQueryRequest<'_, '_, '_, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    <Intent::Binding as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<
            Schema,
            <Intent::Binding as ApplicationQueryBinding<Schema>>::PrincipalIdentity,
        >,
    SubjectRow<Schema, Intent>: WorthQueryApplicationProjection<
        Schema,
        <Intent::Binding as ApplicationQueryBinding<Schema>>::Query,
    >,
{
    pub fn resolve_entity_lineage_in_advancement<History, RC, RO, RI, MC, MO, MI>(
        self,
        phase: &AdvancementPhase<'_>,
        read: &WorthQueryGovernedReadAccess<Schema, RC, RO, RI>,
        metadata: &WorthQueryGovernedReadAccess<Schema, MC, MO, MI>,
        limits: WorthQueryApplicationHistoryCaptureLimits,
        purpose: WorthQueryEntityLineagePurpose,
    ) -> Result<
        WorthQueryEntityLineageRead<SubjectRow<Schema, Intent>>,
        WorthQueryGovernedHistoryDenial,
    >
    where
        History: ApplicationHistoryQueryBinding<Schema, SubjectRead = Intent::Binding>,
        RO: ApplicationOperationMarkerIdentity<Schema> + 'static,
        RO::InputBinding: ApplicationStructuredValueBinding<Value = RI>,
        RI: ApplicationCapabilityRequest<Schema, RC, Scope = ScopeEntity<Schema, Intent>>
            + Clone
            + 'static,
        MO: ApplicationOperationMarkerIdentity<Schema> + 'static,
        MO::InputBinding: ApplicationStructuredValueBinding<Value = MI>,
        MI: ApplicationCapabilityRequest<Schema, MC, Scope = ScopeEntity<Schema, Intent>>
            + Clone
            + 'static,
    {
        let reader = HistoryReader {
            request: WorthQueryApplicationRequest {
                application: self.application,
                principal: self.principal,
                scope: self.scope,
                branch: self.branch,
            },
        };
        let history = self.history_binding::<History>()?;
        self.with_admitted_history_capture(
            phase,
            &reader,
            &history,
            read,
            metadata,
            limits,
            |application, capture| {
                application.execute_application_entity_lineage(phase, capture, purpose)
            },
        )
    }
}
