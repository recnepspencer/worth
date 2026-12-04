//! Product advancement lends the phase only to the World owner it admitted.
use super::WorthQueryProductRuntime;
use crate::advancement_phase::{
    request_for_owner, ActiveAdvancement, WorthQueryAdvancementPhase,
    WorthQueryForeignAdvancementPhase,
};
use crate::domain_computation::primary_graph::application_contribution::request_execution::{
    advancement_denial, QueryRequestExecution,
};
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;

impl<'scope> WorthQueryAdvancementPhase<'scope> {
    /// Lends the admitted request and preserves the shared advancement refusal.
    pub fn checked_execution_request_for(
        &self,
        runtime: &WorthQueryProductRuntime,
    ) -> Result<
        ExecutionRequest<'scope, 'scope>,
        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    > {
        execution_request_for(self, runtime).map_err(Into::into)
    }

    /// Checks the receiving runtime and this phase's current interruption state.
    pub fn check_live_for(
        &self,
        runtime: &WorthQueryProductRuntime,
    ) -> Result<(), worth_query_execution_contracts::facade::WorthQueryAdvancementDenial> {
        self.checked_execution_request_for(runtime)?
            .check_live()
            .map_err(|stop| advancement_denial(worth_execution::WorkCeilingDenial::Stopped(stop)))
    }
}

/// Borrows execution only after the receiving installed runtime accepts custody.
pub fn execution_request_for<'scope>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    runtime: &WorthQueryProductRuntime,
) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryForeignAdvancementPhase> {
    request_for_owner(phase, runtime.fields().owner.owner_identity())
}

pub fn with_request_scope<'scope, R>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    runtime: &WorthQueryProductRuntime,
    scope: &WorthQueryRequestScope,
    body: impl for<'request> FnOnce(WorthQueryAdvancementPhase<'request>) -> R,
) -> Result<R, WorthQueryAdvancementDenial> {
    let parent = execution_for(phase, runtime)?;
    let execution = parent.descendant(Some(scope));
    execution
        .execution_request()
        .map_err(WorthQueryAdvancementDenial::Resource)?
        .consult()
        .map_err(advancement_denial)?;
    let active = ActiveAdvancement {
        execution: &execution,
        admitted_at: phase.active.admitted_at,
    };
    Ok(body(WorthQueryAdvancementPhase {
        active: &active,
        source: phase.source,
        owner: phase.owner,
    }))
}

pub fn execution_for<'phase, 'scope>(
    phase: &'phase WorthQueryAdvancementPhase<'scope>,
    runtime: &WorthQueryProductRuntime,
) -> Result<&'phase QueryRequestExecution<'scope>, WorthQueryForeignAdvancementPhase> {
    request_for_owner(phase, runtime.fields().owner.owner_identity())?;
    Ok(phase.active.execution)
}
