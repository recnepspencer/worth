use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn execute_application_connectivity<Query, Parameters, Row, Principal, Identity, Scope>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        mut plan: WorthQueryAdmittedApplicationQueryPlan<
            '_,
            Schema,
            Query,
            Parameters,
            Row,
            Principal,
            Identity,
            Scope,
        >,
        relation_slot: &str,
        selection: SelectedConnectivityRequest,
        budget: ConnectivityInspectionBudget,
    ) -> Result<WorthQueryConnectivityRead<Query>, WorthQueryApplicationOneShotDenial>
    where
        Row: WorthQueryApplicationProjection<Schema, Query>,
    {
        let name = plan.query.name();
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|_| {
            denial(
                WorthQueryApplicationOneShotDenialKind::ForeignPlan,
                name,
                name,
            )
        })?;
        validate_one_shot_plan(&execution, self, &plan)?;
        refresh_governed_authorization(&execution, self, &mut plan)
            .map_err(|cause| map_authorized_read_denial(cause, name))?;
        let ((raw, connectivity), authorization, proof) =
            execute_authorized_read(&execution, self, &plan, |runtime, layout, plan| {
                if plan.root_window.is_some() {
                    return Err(read_execution_denial(ReadKind::ProjectionUnavailable, name));
                }
                let relation =
                    admit_relation(plan.query.read_graph(), &plan.governance, relation_slot)?;
                let mut raw = read_bounded_root_rows(runtime, &execution, layout, plan, None)?;
                if raw.raw.has_more {
                    return Err(read_execution_denial(ReadKind::ResultLimitExceeded, name));
                }
                let connectivity = inspect_projection(
                    runtime,
                    &execution,
                    &raw.raw.rows,
                    relation,
                    selection,
                    budget,
                )?;
                if Row::NAME_REQUIREMENT.reads_names() {
                    observe_persistent_names(
                        runtime,
                        &execution,
                        plan,
                        &mut raw,
                        Row::NAME_REQUIREMENT.reads_groups(),
                    );
                }
                Ok((raw, connectivity))
            })
            .map_err(|cause| map_authorized_read_denial(cause, name))?;
        let result = finalize_one_shot(&execution, self, plan, raw, authorization, proof)?;
        let (_, vertex_observations, observation, _) = result.into_whole_result_parts();
        Ok(WorthQueryConnectivityRead {
            connectivity,
            observation,
            vertex_observations,
        })
    }
}
