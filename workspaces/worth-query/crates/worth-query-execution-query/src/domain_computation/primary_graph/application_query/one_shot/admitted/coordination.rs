use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn execute_application_query_one_shot_admitted_with_native_access<
        Query,
        Parameters,
        QueryResult,
        Principal,
        PrincipalIdentity,
        Scope,
    >(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        plan: WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Query,
            Parameters,
            QueryResult,
            Principal,
            PrincipalIdentity,
            Scope,
        >,

        native: &mut super::super::super::ApplicationQueryNativeAccess<'_>,
    ) -> Result<
        super::super::outcome::CompletedOneShotRead<Query, QueryResult>,
        WorthQueryAdmittedOneShotStop,
    >
    where
        QueryResult: WorthQueryApplicationProjection<Schema, Query>,
    {
        let spent = OneShotReadWorkObservation::new();
        super::super::plan_admission::validate_one_shot_plan_with_native_access(
            execution, self, &plan, native,
        )
        .map_err(WorthQueryAdmittedOneShotStop::Execution)?;

        let (raw, authorization_work, read_proof) =
            match super::super::super::authorized_read::execute_selected_authorized_read_with_native_access(
                execution, self, &plan, &spent, native,
            ) {
                Ok(read) => read,
                Err(SelectedAuthorizedReadStop::Read(denial)) => {
                    let result = Err(map_authorized_read_denial(
                        WorthQueryAuthorizedApplicationReadDenial::Read(denial),
                        plan.query.name(),
                    ));
                    return settle_admitted_read(&spent, result);
                }
                Err(stop) => return Err(map_selected_read_stop(stop, plan.query.name())),
            };
        let result = super::super::outcome::complete_one_shot(
            execution,
            self,
            plan,
            raw,
            authorization_work,
            read_proof,
        );
        settle_admitted_read(&spent, result)
    }
}
