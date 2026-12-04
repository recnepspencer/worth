use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_relational::facade::inspection::{
    ConnectivityInspectionBudget, SelectedConnectivityRequest,
};
use {
    crate::facade::primary_graph::{
        WorthQueryAdmittedApplicationQueryPlan, WorthQueryApplicationOneShotDenial,
        WorthQueryApplicationProjection, WorthQueryPrimaryGraphApplicationRuntime,
    },
    worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase,
};

pub use worth_query_execution_query::facade::primary_graph::application_query::one_shot::connectivity::WorthQueryConnectivityRead;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn execute_application_connectivity<Q, P, R, A, I, S>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        plan: WorthQueryAdmittedApplicationQueryPlan<'_, Schema, Q, P, R, A, I, S>,
        relation_slot: &str,
        selection: SelectedConnectivityRequest,
        budget: ConnectivityInspectionBudget,
    ) -> Result<WorthQueryConnectivityRead<Q>, WorthQueryApplicationOneShotDenial>
    where
        R: WorthQueryApplicationProjection<Schema, Q>,
    {
        self.inner
            .execute_application_connectivity(phase, plan, relation_slot, selection, budget)
    }
}
