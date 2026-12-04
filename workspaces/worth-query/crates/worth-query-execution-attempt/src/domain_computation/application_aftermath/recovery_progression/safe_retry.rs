//! Safe-retry transition — consumes proof of one completed re-dispatch (R8.66).

use crate::domain_computation::managed_run::RecoveryClaimDisposition;

use super::super::external_effect::WorthQueryExternalEffectDispatch;
use super::super::recovery_handle::{WorthQueryRecoveryHandle, WorthQueryRecoveryHandleBinding};
use super::super::recovery_posture::WorthQueryDispatchOutboxDurabilityPosture;
use super::authority::WorthQueryRecoveryEffectAuthority;
use super::redispatch::WorthQueryPerformedExternalRedispatch;
use worth_query_execution_runtime::facade::{
    WorthQueryRecoveryHandleDenial, WorthQueryRecoveryHandleDenialKind,
};

/// Proof that safe-retry was admitted after a real re-dispatch and the handle
/// was consumed.
#[derive(Debug)]
pub struct WorthQueryRecoverySafeRetryAdmission {
    binding: WorthQueryRecoveryHandleBinding,
    dispatch: WorthQueryExternalEffectDispatch,
    outbox_durability: WorthQueryDispatchOutboxDurabilityPosture,
}

/// A denied retry returns the still-live handle to its custodian. A terminal
/// denial means the registry already ended the resource and cannot return it.
#[derive(Debug)]
pub enum WorthQueryRecoverySafeRetryDenial {
    Retained {
        denial: WorthQueryRecoveryHandleDenial,
        handle: Box<WorthQueryRecoveryHandle>,
    },
    Terminal(WorthQueryRecoveryHandleDenial),
}

impl WorthQueryRecoverySafeRetryDenial {
    pub const fn kind(&self) -> WorthQueryRecoveryHandleDenialKind {
        match self {
            Self::Retained { denial, .. } | Self::Terminal(denial) => denial.kind(),
        }
    }

    pub fn into_parts(
        self,
    ) -> (
        WorthQueryRecoveryHandleDenial,
        Option<WorthQueryRecoveryHandle>,
    ) {
        match self {
            Self::Retained { denial, handle } => (denial, Some(*handle)),
            Self::Terminal(denial) => (denial, None),
        }
    }
}

impl WorthQueryRecoverySafeRetryAdmission {
    pub const fn binding(&self) -> &WorthQueryRecoveryHandleBinding {
        &self.binding
    }

    pub const fn dispatch(&self) -> &WorthQueryExternalEffectDispatch {
        &self.dispatch
    }

    /// Process-local outbox lifetime, stated rather than implied (R8.71).
    pub const fn outbox_durability(&self) -> WorthQueryDispatchOutboxDurabilityPosture {
        self.outbox_durability
    }

    pub(crate) fn completes_receipt(
        &self,
        receipt: &crate::domain_computation::primary_graph::WorthQueryApplicationCommitReceipt,
    ) -> bool {
        let Ok(expected) = WorthQueryRecoveryHandleBinding::from_receipt(
            receipt,
            self.binding.expires_at_unix_ms(),
        ) else {
            return false;
        };
        self.binding == expected && self.dispatch.is_external_completion()
    }
}

/// Completes a recovery handle after one performed external re-dispatch.
///
/// `redispatch` must be evidence of a re-dispatch performed for this same
/// handle that reached external completion, and `authority` must be effect
/// authority for this handle. On success the handle is consumed as completed.
/// On denial, [`WorthQueryRecoverySafeRetryDenial::Retained`] hands the live
/// handle back; `Terminal` means the handle had already ended.
pub fn safe_retry_recovery_handle(
    phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<
        '_,
    >,
    handle: WorthQueryRecoveryHandle,
    authority: &WorthQueryRecoveryEffectAuthority,
    redispatch: WorthQueryPerformedExternalRedispatch,
) -> Result<WorthQueryRecoverySafeRetryAdmission, WorthQueryRecoverySafeRetryDenial> {
    let check = (|| {
        authority.ensure_performed_for(&handle)?;
        // A redispatch proof is issued only for a live handle with a
        // co-committed outbox. Its handle identity prevents substitution.
        if redispatch.handle_authority() != handle.authority_identity() {
            return Err(WorthQueryRecoveryHandleDenial::new(
                WorthQueryRecoveryHandleDenialKind::CorrelationMismatch,
            ));
        }
        use super::super::WorthQueryExternalDispatchPostureKind as Posture;
        match redispatch.dispatch().posture().kind() {
            Posture::Completed => {}
            Posture::ProvenNoEffect => {
                let Some(no_effect) = redispatch.dispatch().posture().proven_no_effect() else {
                    return Err(WorthQueryRecoveryHandleDenial::new(
                        WorthQueryRecoveryHandleDenialKind::UnresolvedExternalPosture,
                    ));
                };
                let cause = no_effect.cause();
                return Err(WorthQueryRecoveryHandleDenial::new(
                    WorthQueryRecoveryHandleDenialKind::ProvenNoEffect(cause),
                ));
            }
            Posture::Acknowledged | Posture::Unresolved => {
                return Err(WorthQueryRecoveryHandleDenial::new(
                    WorthQueryRecoveryHandleDenialKind::UnresolvedExternalPosture,
                ));
            }
        }
        Ok(())
    })();
    if let Err(denial) = check {
        if denial.kind() == WorthQueryRecoveryHandleDenialKind::AlreadyTerminal {
            return Err(WorthQueryRecoverySafeRetryDenial::Terminal(denial));
        }
        return Err(WorthQueryRecoverySafeRetryDenial::Retained {
            denial,
            handle: Box::new(handle),
        });
    }
    let outbox_durability = if handle.home_owner().durable().is_some() {
        WorthQueryDispatchOutboxDurabilityPosture::DurableHome
    } else {
        WorthQueryDispatchOutboxDurabilityPosture::ProcessLocal
    };
    let dispatch = redispatch.into_dispatch();
    Ok(WorthQueryRecoverySafeRetryAdmission {
        binding: handle
            .consume(phase, RecoveryClaimDisposition::Completed)
            .map_err(|failed| {
                let (denial, handle) = failed.into_parts();
                match handle {
                    Some(handle) => WorthQueryRecoverySafeRetryDenial::Retained {
                        denial,
                        handle: Box::new(handle),
                    },
                    None => WorthQueryRecoverySafeRetryDenial::Terminal(denial),
                }
            })?,
        dispatch,
        outbox_durability,
    })
}
