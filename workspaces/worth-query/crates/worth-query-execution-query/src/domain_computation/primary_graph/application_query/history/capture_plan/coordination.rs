use super::super::SubjectScope;
use super::super::WorthQueryApplicationHistoryDenial as Denial;
use super::*;
use crate::domain_computation::authorization::WorthQueryAdmittedApplicationCapabilityAccess;
use crate::domain_computation::primary_graph::application_query::admission::prepare_governed_access;
use crate::domain_computation::primary_graph::application_query::WorthQueryApplicationQueryAccessContext;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityRequest;

impl<Schema: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    /// The authored history contract must admit Public metadata; absence of a capability
    /// is not an implicit permission. SubjectRead retains its own admission and governance.
    pub fn admit_application_history_capture<'a, History>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        history: &'a WorthQueryInstalledApplicationHistoryQuery<Schema, History>,
        mut plan: SubjectPlan<'a, Schema, History>,
        limits: WorthQueryApplicationHistoryCaptureLimits,
    ) -> Result<WorthQueryAdmittedApplicationHistoryCapture<'a, Schema, History>, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
    {
        let metadata =
            self.admit_application_history_metadata(execution, history, &mut plan, None)?;
        Ok(WorthQueryAdmittedApplicationHistoryCapture {
            history,
            plan,
            metadata,
            limits,
        })
    }

    /// The typed capability admits only the independent history contract on this session.
    pub fn admit_governed_application_history_capture<'a, History, Capability, Operation, Input>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        history: &'a WorthQueryInstalledApplicationHistoryQuery<Schema, History>,
        mut plan: SubjectPlan<'a, Schema, History>,
        capability: WorthQueryAdmittedApplicationCapabilityAccess<
            Schema,
            Capability,
            Operation,
            Input,
        >,
        limits: WorthQueryApplicationHistoryCaptureLimits,
    ) -> Result<WorthQueryAdmittedApplicationHistoryCapture<'a, Schema, History>, Denial>
    where
        History: ApplicationHistoryQueryBinding<Schema>,
        Input:
            ApplicationCapabilityRequest<Schema, Capability, Scope = SubjectScope<Schema, History>>,
    {
        let access = WorthQueryApplicationQueryAccessContext::new(plan.principal, plan.scope);
        let pending = prepare_governed_access(
            self,
            plan.query,
            &access,
            capability,
            plan.controls.request_scope(),
        )
        .map_err(Denial::Query)?;
        let metadata =
            self.admit_application_history_metadata(execution, history, &mut plan, Some(pending))?;
        Ok(WorthQueryAdmittedApplicationHistoryCapture {
            history,
            plan,
            metadata,
            limits,
        })
    }
}
