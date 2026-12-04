//! Resolve via admitted idempotency read — inherited G5 taxonomy (R8.32).
//!
//! The resolution value is privately minted by the admitted graph read. Callers
//! cannot construct a taxonomy answer and feed it to resolve. The read also
//! carries the idempotency binding it was read for, so a foreign read cannot
//! answer for a different handle.

use crate::domain_computation::application_aftermath::WorthQueryExternalDispatchPostureKind;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationIdempotencyBinding, WorthQueryApplicationIdempotencyResolution,
};

use super::super::recovery_handle::{RelinquishOnDenial, WorthQueryRecoveryHandle};
use super::authority::{
    admit_funded_effect, relinquish_effect_refusal, WorthQueryRecoveryEffectAuthority,
};
use crate::domain_computation::managed_run::RecoveryClaimDisposition;
use worth_query_execution_runtime::facade::{
    WorthQueryRecoveryHandleDenial, WorthQueryRecoveryHandleDenialKind,
};

/// Proof that an admitted graph idempotency read produced this resolution for
/// a specific binding.
///
/// Constructed only by
/// [`resolve_admitted_application_idempotency`](crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime::resolve_admitted_application_idempotency).
/// Not `Clone`: a one-shot read result must not be replayable indefinitely.
#[derive(Debug)]
pub struct WorthQueryAdmittedIdempotencyRead {
    binding: WorthQueryApplicationIdempotencyBinding,
    resolution: WorthQueryApplicationIdempotencyResolution,
    _private: (),
}

impl WorthQueryAdmittedIdempotencyRead {
    pub(crate) const fn mint(
        binding: WorthQueryApplicationIdempotencyBinding,
        resolution: WorthQueryApplicationIdempotencyResolution,
    ) -> Self {
        Self {
            binding,
            resolution,
            _private: (),
        }
    }

    pub const fn binding(&self) -> WorthQueryApplicationIdempotencyBinding {
        self.binding
    }

    pub const fn resolution(&self) -> &WorthQueryApplicationIdempotencyResolution {
        &self.resolution
    }

    pub fn into_resolution(self) -> WorthQueryApplicationIdempotencyResolution {
        self.resolution
    }
}

/// Resolve consumes the handle and returns the inherited resolution taxonomy.
pub fn resolve_recovery_handle(
    phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<
        '_,
    >,
    handle: WorthQueryRecoveryHandle,
    authority: &WorthQueryRecoveryEffectAuthority,
    admitted_read: WorthQueryAdmittedIdempotencyRead,
) -> Result<
    WorthQueryApplicationIdempotencyResolution,
    super::super::recovery_handle::WorthQueryRecoveryTransitionDenial,
> {
    let handle = admit_funded_effect(phase, handle, authority, relinquish_effect_refusal)?;
    let handle = handle.admit(|handle| {
        if admitted_read.binding() != handle.binding().idempotency() {
            // Handle is right; the read is foreign. Nothing was resolved, so
            // this relinquishes rather than terminates — the caller can pair
            // the same commit's recovery with the right read (Q8.21-L11).
            return Err(WorthQueryRecoveryHandleDenial::new(
                WorthQueryRecoveryHandleDenialKind::ForeignIdempotencyRead,
            ));
        }
        Ok(())
    })?;
    if handle
        .binding()
        .provider_posture_kind()
        .is_some_and(|posture| posture == WorthQueryExternalDispatchPostureKind::Unresolved)
    {
        // Unresolved external posture stays unresolved — resolve must not
        // upgrade it. This one *consumes* rather than relinquishes on purpose:
        // authority, handle, and read were all correct, so resolve really ran.
        // It simply has no resolution to report. Retrying it would ask the same
        // question of the same unresolved posture (Q8.21-L11).
        let _ = handle.consume(phase, RecoveryClaimDisposition::Consumed)?;
        return Err(
            super::super::recovery_handle::WorthQueryRecoveryTransitionDenial::Terminal(
                WorthQueryRecoveryHandleDenial::new(
                    WorthQueryRecoveryHandleDenialKind::UnresolvedExternalPosture,
                ),
            ),
        );
    }
    let _ = handle.consume(phase, RecoveryClaimDisposition::Consumed)?;
    Ok(admitted_read.into_resolution())
}
