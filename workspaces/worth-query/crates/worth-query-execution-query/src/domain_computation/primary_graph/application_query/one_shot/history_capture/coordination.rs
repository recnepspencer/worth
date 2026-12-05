use super::super::admit_request;
use super::super::denial;
use super::super::map_authorized_read_denial;
use super::super::refresh_governed_authorization;
use super::super::validate_one_shot_plan;
use super::super::WorthQueryApplicationOneShotDenialKind;
use super::*;
use crate::domain_computation::primary_graph::application_query::authorized_read::execute_authorized_read_with_access;
use crate::domain_computation::primary_graph::application_query::authorized_read::WorthQueryAuthorizedApplicationReadDenial;
use crate::domain_computation::primary_graph::application_query::history::prepare_capture;
use crate::domain_computation::primary_graph::application_query::history::WorthQueryAdmittedApplicationHistoryCapture;
use crate::domain_computation::primary_graph::application_query::history::WorthQueryApplicationHistoryDenial as Denial;
use crate::domain_computation::primary_graph::application_query::read_execution::persistent_names::observe_persistent_names;
use crate::domain_computation::primary_graph::application_query::read_execution::project_non_live_kernel_with_decode;
use crate::domain_computation::primary_graph::application_query::read_execution::read_bounded_root_rows;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationProjection;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::value_decode::ValueDecodeState;
use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn execute_application_history_capture<History>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        capture: WorthQueryAdmittedApplicationHistoryCapture<'_, Schema, History>,
    ) -> Result<WorthQueryApplicationHistoryCaptureResult<Schema, History>, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
        SubjectResult<Schema, History>:
            WorthQueryApplicationProjection<Schema, SubjectQuery<Schema, History>>,
    {
        let request = execution_request_for(phase, &self.product_runtime).map_err(|_| {
            Denial::Read(super::super::authorization_denial(
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial::new(
                    worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(
                        worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind::ForeignPhase,
                    ),
                    "phase-custody",
                ),
                capture.plan.query.name(),
            ))
        })?;
        self.execute_application_history_capture_with_request(&request, capture)
    }

    pub fn execute_application_history_capture_with_request<History>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        capture: WorthQueryAdmittedApplicationHistoryCapture<'_, Schema, History>,
    ) -> Result<WorthQueryApplicationHistoryCaptureResult<Schema, History>, Denial>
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
        validate_one_shot_plan(execution, self, &plan)?;
        refresh_governed_authorization(execution, self, &mut plan)
            .map_err(|cause| Denial::Read(map_authorized_read_denial(cause, plan.query.name())))?;
        let (raw, authorization_work, read_proof) = execute_authorized_read_with_access(
            execution,
            self,
            &plan,
            |runtime, layout, security, plan| {
                metadata.validate(execution, self, runtime, security, plan)?;
                let mut raw = read_bounded_root_rows(runtime, execution, layout, plan, None)
                    .map_err(WorthQueryAuthorizedApplicationReadDenial::Read)
                    .map_err(Denial::from)?;
                if SubjectResult::<Schema, History>::NAME_REQUIREMENT.reads_names() {
                    observe_persistent_names(
                        runtime,
                        execution,
                        plan,
                        &mut raw,
                        SubjectResult::<Schema, History>::NAME_REQUIREMENT.reads_groups(),
                    );
                }
                Ok::<_, Denial>(raw)
            },
        )?;
        let decode = ValueDecodeState::new(self.installed_schema().value_bindings().clone());
        let completed = super::super::outcome::complete_one_shot_with_capture(
            execution,
            self,
            &decode,
            plan,
            raw,
            // A successful completion necessarily ran the capture callback's
            // second genuine security resolution; failed captures issue no receipt.
            authorization_work.with_execution_security_product_resolution(),
            read_proof,
            |kernel, governance, request, query| {
                project_non_live_kernel_with_decode::<
                    Schema,
                    SubjectQuery<Schema, History>,
                    SubjectResult<Schema, History>,
                    _,
                >(
                    execution,
                    &decode,
                    kernel,
                    governance,
                    || admit_request(request, query),
                    |projection| {
                        denial(
                            WorthQueryApplicationOneShotDenialKind::Projection(projection.kind()),
                            query,
                            projection.subject(),
                        )
                    },
                )
            },
            |disclosed, plan| {
                // The same live graph session issues this callback's actual security root.
                // Completion still consumes the genuine proof from the ordinary bounded read.
                execute_authorized_read_with_access(
                    execution,
                    self,
                    plan,
                    |runtime, layout, security, plan| {
                        prepare_capture(
                            *execution, self, runtime, layout, security, history, plan, &metadata,
                            disclosed, limits,
                        )
                    },
                )
                .map(|(prepared, _, _)| prepared)
            },
        )?;
        let subjects = completed
            .capture
            .bind(*execution, completed.read.result_set_observation())?;
        Ok(WorthQueryApplicationHistoryCaptureResult {
            read: completed.read,
            subjects,
        })
    }
}
