//! Fund explicit aftermath progression without losing the original recovery owner.

use worth_execution::ExecutionAllocationPolicy;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::{WorthQueryAdvancementDenial, WorthQueryAdvancementPhase},
    primary_graph::{
        compensate_recovery_handle, dispose_recovery_handle, expire_recovery_handle,
        inspect_recovery_handle, reconcile_recovery_handle, resolve_recovery_handle,
        safe_retry_recovery_handle, WorthQueryAdmittedIdempotencyRead,
        WorthQueryApplicationIdempotencyResolution, WorthQueryPerformedExternalRedispatch,
        WorthQueryRecoveryCompensateAdmission, WorthQueryRecoveryDisposalDenial,
        WorthQueryRecoveryDisposalReceipt, WorthQueryRecoveryEffectAuthority,
        WorthQueryRecoveryExpiryDecision, WorthQueryRecoveryHandle, WorthQueryRecoveryHandleBinding,
        WorthQueryRecoveryHandleDenial, WorthQueryRecoveryInspectAuthority,
        WorthQueryRecoveryInspectionView, WorthQueryRecoveryReconcileAdmission,
        WorthQueryRecoverySafeRetryAdmission, WorthQueryRecoverySafeRetryDenial,
        WorthQueryRecoveryTransitionDenial,
    },
};

use super::WorthQueryHostSession;

pub struct SessionRecovery<'call, 'home, Schema: ApplicationSchema, Program> {
    session: &'call WorthQueryHostSession<'home, Schema, Program>,
}

impl<'home, Schema: ApplicationSchema, Program> WorthQueryHostSession<'home, Schema, Program> {
    pub fn recovery(&self) -> SessionRecovery<'_, 'home, Schema, Program> {
        SessionRecovery { session: self }
    }
}

impl<Schema: ApplicationSchema, Program> SessionRecovery<'_, '_, Schema, Program> {
    /// Inspection requires the original handle's current disclosure proof.
    pub fn inspect(
        &self,
        handle: &WorthQueryRecoveryHandle,
        authority: &WorthQueryRecoveryInspectAuthority,
    ) -> Result<WorthQueryRecoveryInspectionView, WorthQueryRecoveryHandleDenial> {
        inspect_recovery_handle(handle, authority)
    }

    /// Deliver the original custody to a funded recovery phase, or return it
    /// intact when the Session cannot open that phase. The owner's own proof
    /// continues to govern each transition on the original handle.
    pub fn advance<Owner, Output>(
        &self,
        owner: Owner,
        progress: impl for<'phase> FnOnce(RecoveryProgression<'phase>, Owner) -> Output,
    ) -> Result<Output, (Owner, WorthQueryAdvancementDenial)> {
        let scope = self.session.fresh_scope();
        let lease = match self.session.open_lease(&scope) {
            Ok(lease) => lease,
            Err(cause) => return Err((owner, cause)),
        };
        let mut owner = Some(owner);
        let advanced = self.session.home.graph_runtime().with_funded_application_completion(
            &scope,
            ExecutionAllocationPolicy::Execution(&lease),
            |phase| progress(
                RecoveryProgression { phase },
                owner.take().expect("one recovery call consumes its original owner"),
            ),
        );
        advanced.map_err(|cause| {
            (owner.expect("refused admission did not call recovery"), cause)
        })
    }
}

/// Request-scoped progression for the recovery custody supplied by the caller.
pub struct RecoveryProgression<'phase> {
    phase: WorthQueryAdvancementPhase<'phase>,
}

impl RecoveryProgression<'_> {
    pub fn resolve(
        &self,
        handle: WorthQueryRecoveryHandle,
        authority: &WorthQueryRecoveryEffectAuthority,
        read: WorthQueryAdmittedIdempotencyRead,
    ) -> Result<WorthQueryApplicationIdempotencyResolution, WorthQueryRecoveryTransitionDenial> {
        resolve_recovery_handle(&self.phase, handle, authority, read)
    }

    pub fn safe_retry(
        &self,
        handle: WorthQueryRecoveryHandle,
        authority: &WorthQueryRecoveryEffectAuthority,
        redispatch: WorthQueryPerformedExternalRedispatch,
    ) -> Result<WorthQueryRecoverySafeRetryAdmission, WorthQueryRecoverySafeRetryDenial> {
        safe_retry_recovery_handle(&self.phase, handle, authority, redispatch)
    }

    pub fn compensate(
        &self,
        handle: WorthQueryRecoveryHandle,
        authority: &WorthQueryRecoveryEffectAuthority,
    ) -> Result<WorthQueryRecoveryCompensateAdmission, WorthQueryRecoveryTransitionDenial> {
        compensate_recovery_handle(&self.phase, handle, authority)
    }

    pub fn reconcile(
        &self,
        handle: WorthQueryRecoveryHandle,
        authority: &WorthQueryRecoveryEffectAuthority,
    ) -> Result<WorthQueryRecoveryReconcileAdmission, WorthQueryRecoveryTransitionDenial> {
        reconcile_recovery_handle(&self.phase, handle, authority)
    }

    pub fn expire(
        &self,
        handle: WorthQueryRecoveryHandle,
        decision: &WorthQueryRecoveryExpiryDecision,
    ) -> Result<WorthQueryRecoveryHandleBinding, WorthQueryRecoveryTransitionDenial> {
        expire_recovery_handle(&self.phase, handle, decision)
    }

    pub fn dispose(
        &self,
        handle: WorthQueryRecoveryHandle,
        authority: &WorthQueryRecoveryEffectAuthority,
    ) -> Result<WorthQueryRecoveryDisposalReceipt, WorthQueryRecoveryDisposalDenial> {
        dispose_recovery_handle(&self.phase, handle, authority)
    }
}
