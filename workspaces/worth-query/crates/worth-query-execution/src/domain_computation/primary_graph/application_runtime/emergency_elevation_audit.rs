//! The Home's required audit at the shared admission boundary for elevated use.

use worth_execution::{report::Reportable, ExecutionRequest};
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation;
use worth_query_execution_contracts::facade::{
    WorthQueryOperationAuthorizationDenialKind as DenialKind,
    WorthQueryOperationAuthorizationRefusalKind as Refusal,
};
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial as Denial;

pub(crate) type EmergencyElevationAudit = Box<
    dyn Fn(
            &ExecutionRequest<'_, '_>,
            &WorthQueryExternalPrincipalIdentity,
            &str,
            Option<&str>,
        ) -> bool
        + Send
        + Sync,
>;

/// Install the audit writer before exposing the Home's Query runtime.
pub fn attach_emergency_elevation_audit<Schema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    write: impl Fn(
            &ExecutionRequest<'_, '_>,
            &WorthQueryExternalPrincipalIdentity,
            &str,
            Option<&str>,
        ) -> bool
        + Send
        + Sync
        + 'static,
) {
    application
        .emergency_elevation_audit
        .get_or_init(|| Box::new(write));
}

impl<Schema: ApplicationSchema> WorthQuerySelectedProductOperation<'_, Schema> {
    pub(crate) fn audit_emergency_elevation(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        principal: &WorthQueryExternalPrincipalIdentity,
        refusal: Option<&Denial>,
    ) -> Result<(), Denial> {
        let application = self.application();
        let Some(write) = application.emergency_elevation_audit.get() else {
            return Ok(());
        };
        let unavailable = || {
            Denial::new(
                DenialKind::Refused(Refusal::ElevationAuditUnavailable),
                "emergency elevation use",
            )
        };
        let execution = phase
            .checked_execution_request_for(application.product_runtime())
            .map_err(|_| unavailable())?;
        let branch = self.product().observation().branch_identity();
        let code = refusal.map(|denial| match denial.kind() {
            DenialKind::Refused(cause) => cause.report_code(),
            stopped => stopped.report_code(),
        });
        if write(
            &execution,
            principal,
            branch.name().as_str(),
            code.as_ref().map(|code| code.as_str()),
        ) {
            return Ok(());
        }
        Err(unavailable())
    }
}
