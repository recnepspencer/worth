//! Compensate transition — keys installed Compensation mechanism (R8.30).

use worth_query_installation::facade::InstalledCorrectionMechanism;

use crate::domain_computation::managed_run::RecoveryClaimDisposition;

use super::super::recovery_handle::{
    RelinquishOnDenial, WorthQueryRecoveryHandle, WorthQueryRecoveryHandleBinding,
};
use super::authority::{
    admit_funded_effect, relinquish_effect_refusal, WorthQueryRecoveryEffectAuthority,
};
use worth_query_execution_runtime::facade::{
    WorthQueryRecoveryHandleDenial, WorthQueryRecoveryHandleDenialKind,
};

/// Proof that compensate was admitted against the installed mechanism axis.
#[derive(Debug)]
pub struct WorthQueryRecoveryCompensateAdmission {
    binding: WorthQueryRecoveryHandleBinding,
}

impl WorthQueryRecoveryCompensateAdmission {
    pub const fn binding(&self) -> &WorthQueryRecoveryHandleBinding {
        &self.binding
    }
}

/// Admits compensation for a recovery handle and consumes the handle.
///
/// `authority` must be fresh effect authority minted for this exact handle, and
/// the operation's installed aftermath must declare a compensation mechanism.
/// The returned admission is proof to proceed; this call performs no
/// compensating change itself. Other admission refusals relinquish a live
/// claim. A witnessed expiry records a terminal claim.
pub fn compensate_recovery_handle(
    phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<
        '_,
    >,
    handle: WorthQueryRecoveryHandle,
    authority: &WorthQueryRecoveryEffectAuthority,
) -> Result<
    WorthQueryRecoveryCompensateAdmission,
    super::super::recovery_handle::WorthQueryRecoveryTransitionDenial,
> {
    let handle = admit_funded_effect(phase, handle, authority, relinquish_effect_refusal)?;
    let handle =
        handle.admit(
            |handle| match handle.binding().installed_aftermath().mechanism() {
                Some(InstalledCorrectionMechanism::Compensation(_)) => Ok(()),
                None => Err(WorthQueryRecoveryHandleDenial::new(
                    WorthQueryRecoveryHandleDenialKind::CompensationNotAdmitted,
                )),
            },
        )?;
    Ok(WorthQueryRecoveryCompensateAdmission {
        binding: handle.consume(phase, RecoveryClaimDisposition::Consumed)?,
    })
}
