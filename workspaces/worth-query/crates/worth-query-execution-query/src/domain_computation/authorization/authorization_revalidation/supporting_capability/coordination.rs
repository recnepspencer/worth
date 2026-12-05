use super::super::stale_authorization;
use super::super::WorthQueryAuthorizationRevalidationObservation;
use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;
use worth_query_installation::facade::ApplicationSchema;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn readmit_capability_commit_support(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        supporting: Option<&WorthQueryCapabilitySupportCommitBasis>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        self.readmit_capability_support(execution, supporting, runtime, snapshot)
    }

    pub fn readmit_retained_capability_support(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        supporting: Option<&WorthQueryRetainedCapabilitySupport>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        self.readmit_capability_support(execution, supporting, runtime, snapshot)
    }

    pub(super) fn readmit_capability_support<Support>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        supporting: Option<&Support>,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
        snapshot: &worth_relational::facade::snapshots::SnapshotHandle,
    ) -> Result<(), WorthQueryOperationAuthorizationDenial>
    where
        Support: CapabilitySupportRevalidation,
    {
        let Some(supporting) = supporting else {
            return Ok(());
        };
        let installed = self.installed_capability_plan(supporting.request())?;
        if supporting.capability_authority_identity()
            != installed.capability_authority_identity().as_ref()
            || !supporting
                .decision()
                .remains_current_in(execution, runtime, snapshot, self.authorization.bridge())
                .map_err(|cause| {
                    worth_query_execution_contracts::facade::relational_read_denial(
                        cause,
                        "authorization currentness",
                    )
                })?
        {
            return Err(stale_authorization());
        }
        let sample = self.sample_capability_time(installed)?;
        WorthQueryAuthorizationRevalidationObservation::from_axes(
            super::super::RevalidationObservationAxes {
                session: supporting.decision().session_identity(),
                relational: runtime,
                snapshot,
                bridge: self.authorization.bridge(),
                installed,
                request: supporting.request(),
                sample: &sample,
            },
        )
        .observe_governed_capability(
            execution,
            self,
            supporting.posture(),
            Some(supporting.grant()),
            Some(supporting.decision()),
        )
        .map(drop)
    }
}
