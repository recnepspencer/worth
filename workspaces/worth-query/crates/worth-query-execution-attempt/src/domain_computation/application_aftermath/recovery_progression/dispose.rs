//! Dispose transition — terminal, consumes the handle (R8.29 / R8.30).

use crate::domain_computation::managed_run::RecoveryClaimDisposition;

use super::super::recovery_handle::{
    RelinquishOnDenial, WorthQueryRecoveryHandle, WorthQueryRecoveryHandleBinding,
    WorthQueryRecoveryTransitionDenial,
};
use super::authority::{admit_funded_effect, WorthQueryRecoveryEffectAuthority};
use worth_query_execution_runtime::facade::{
    WorthQueryRecoveryHandleDenial, WorthQueryRecoveryHandleDenialKind,
};

/// Proof that dispose completed and the handle is gone.
#[derive(Debug)]
pub struct WorthQueryRecoveryDisposalReceipt {
    binding: WorthQueryRecoveryHandleBinding,
}

impl WorthQueryRecoveryDisposalReceipt {
    pub const fn binding(&self) -> &WorthQueryRecoveryHandleBinding {
        &self.binding
    }
}

/// Refusal preserves the exact live handle; a terminal denial owns no live resource.
#[derive(Debug)]
pub enum WorthQueryRecoveryDisposalDenial {
    Retained {
        denial: WorthQueryRecoveryHandleDenial,
        handle: Box<WorthQueryRecoveryHandle>,
    },
    Terminal(WorthQueryRecoveryHandleDenial),
}
impl WorthQueryRecoveryDisposalDenial {
    pub fn denial(&self) -> &WorthQueryRecoveryHandleDenial {
        match self {
            Self::Retained { denial, .. } | Self::Terminal(denial) => denial,
        }
    }
    pub fn kind(&self) -> WorthQueryRecoveryHandleDenialKind {
        self.denial().kind()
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

/// Disposes of a recovery handle, ending the custody it stands for.
///
/// `authority` must be fresh effect authority minted for this exact handle. On
/// success the handle is consumed as disposed and the receipt names its binding.
/// Refusal retains the handle while it remains live. A witnessed expiry is
/// recorded as a terminal disposition in this funded phase.
pub fn dispose_recovery_handle(
    phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<
        '_,
    >,
    handle: WorthQueryRecoveryHandle,
    authority: &WorthQueryRecoveryEffectAuthority,
) -> Result<WorthQueryRecoveryDisposalReceipt, WorthQueryRecoveryDisposalDenial> {
    admit_funded_effect(phase, handle, authority, retain_disposal_refusal)
        .and_then(|handle| handle.consume(phase, RecoveryClaimDisposition::Disposed))
        .map(|binding| WorthQueryRecoveryDisposalReceipt { binding })
        .map_err(|failed| {
            let (denial, handle) = failed.into_parts();
            match handle {
                Some(handle) => WorthQueryRecoveryDisposalDenial::Retained {
                    denial,
                    handle: Box::new(handle),
                },
                None => WorthQueryRecoveryDisposalDenial::Terminal(denial),
            }
        })
}

fn retain_disposal_refusal(
    handle: WorthQueryRecoveryHandle,
    denial: WorthQueryRecoveryHandleDenial,
) -> WorthQueryRecoveryTransitionDenial {
    if denial.kind() == WorthQueryRecoveryHandleDenialKind::AlreadyTerminal {
        WorthQueryRecoveryTransitionDenial::Terminal(denial)
    } else {
        WorthQueryRecoveryTransitionDenial::Retained {
            denial,
            handle: Box::new(handle),
        }
    }
}

/// Expire after `evaluate_expiry` proves the deadline. Records the sample via
/// the decision argument (R8.7 M3).
pub fn expire_recovery_handle(
    phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<
        '_,
    >,
    handle: WorthQueryRecoveryHandle,
    decision: &super::WorthQueryRecoveryExpiryDecision,
) -> Result<
    WorthQueryRecoveryHandleBinding,
    super::super::recovery_handle::WorthQueryRecoveryTransitionDenial,
> {
    let handle = handle.admit(|handle| {
        if decision.handle_authority() == handle.authority_identity() {
            Ok(())
        } else {
            Err(WorthQueryRecoveryHandleDenial::new(
                WorthQueryRecoveryHandleDenialKind::FreshAuthorityDenied,
            ))
        }
    })?;
    // `WorthQueryRecoveryExpiryDecision` is the expired branch of a typed
    // runtime-clock evaluation. Current evidence has a different type and
    // cannot reach this signature (R8.7 M2 / R8.31).
    handle.consume(phase, RecoveryClaimDisposition::Expired)
}
