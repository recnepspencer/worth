use super::*;
use crate::domain_computation::primary_graph::application_query::authorized_read::execute_authorized_read_with_access;
use crate::domain_computation::primary_graph::application_query::history::SubjectQuery;
use crate::domain_computation::primary_graph::application_query::history::SubjectResult;
use crate::domain_computation::primary_graph::application_query::history::WorthQueryAdmittedApplicationHistoryCapture;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_query::ApplicationHistoryQueryBinding;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn execute_application_entity_lineage<History>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        capture: WorthQueryAdmittedApplicationHistoryCapture<'_, Schema, History>,
        purpose: WorthQueryEntityLineagePurpose,
    ) -> Result<WorthQueryEntityLineageRead<SubjectResult<Schema, History>>, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
        SubjectResult<Schema, History>:
            WorthQueryApplicationProjection<Schema, SubjectQuery<Schema, History>>,
    {
        let WorthQueryAdmittedApplicationHistoryCapture {
            history,
            mut plan,
            metadata,
            limits,
        } = capture;
        let name = plan.query.name();
        let execution = execution_request_for(phase, &self.product_runtime).map_err(|_| {
            denial(
                WorthQueryApplicationOneShotDenialKind::ForeignPlan,
                name,
                name,
            )
        })?;
        validate_one_shot_plan(&execution, self, &plan)?;
        refresh_governed_authorization(&execution, self, &mut plan).map_err(Denial::from)?;
        let ((raw, lineages), authorization, proof) = execute_authorized_read_with_access(
            &execution,
            self,
            &plan,
            |runtime, layout, security, plan| {
                metadata.validate(&execution, self, runtime, security, plan)?;
                if plan.root_window.is_some() {
                    return Err(Denial::SubjectMismatch);
                }
                admit_entity_resolution(
                    history.target(),
                    plan.query.read_graph(),
                    &plan.governance,
                    purpose,
                )?;
                let mut raw = read_bounded_root_rows(runtime, &execution, layout, plan, None)
                    .map_err(WorthQueryAuthorizedApplicationReadDenial::Read)?;
                if raw.raw.has_more {
                    return Err(Denial::CaptureLimitExceeded);
                }
                let lineages = resolve(
                    runtime,
                    &execution,
                    &plan.basis.relational_observation(),
                    &raw.raw.rows,
                    name,
                    limits,
                )?;
                if SubjectResult::<Schema, History>::NAME_REQUIREMENT.reads_names() {
                    observe_persistent_names(
                        runtime,
                        &execution,
                        plan,
                        &mut raw,
                        SubjectResult::<Schema, History>::NAME_REQUIREMENT.reads_groups(),
                    );
                }
                Ok((raw, lineages))
            },
        )?;
        let rows =
            finalize_one_shot(&execution, self, plan, raw, authorization, proof)?.into_rows();
        if rows.len() != lineages.len() {
            return Err(Denial::SubjectMismatch);
        }
        Ok(WorthQueryEntityLineageRead {
            subjects: lineages.into_iter().zip(rows).collect(),
        })
    }
}
