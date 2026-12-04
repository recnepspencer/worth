//! Settle a managed run's actual handoff and spill ephemeral recovery custody.
use super::*;

impl ManagedRunCustody {
    pub(super) fn identity(&self) -> Option<ManagedRunObligationIdentity> {
        *self
            .identity
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn has_ephemeral_lease(&self) -> bool {
        self.ephemeral
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }

    pub(super) fn release_ephemeral_lease(&self) {
        self.ephemeral
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
    }

    pub(super) fn settle(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        original_attempt: &str,
    ) -> Result<bool, QueryObligationDenial> {
        // Cleanup can already own the reentrant journal publisher. If a
        // different caller is settling this run, let that owner finish after
        // the current publisher leaves instead of waiting in reverse order.
        let _driver = match self.settlement.try_lock() {
            Ok(driver) => driver,
            Err(std::sync::TryLockError::Poisoned(cause)) => cause.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Ok(false),
        };
        let posture = self
            .posture
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let recovery = *self
            .recovery
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut identity = self.identity();
        if identity.is_none() {
            let branch = self
                .ephemeral
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .map(|run| run.branch);
            let Some(branch) = branch else {
                return Ok(true);
            };
            if posture.is_none() && recovery.is_none() {
                return Ok(false);
            }
            let Some((retained, pending)) = self.history.retain_managed_run(
                request,
                &self.logical,
                original_attempt,
                Some(branch),
            )?
            else {
                if posture.is_some_and(|(posture, _)| posture.resources_released()) {
                    self.release_ephemeral_lease();
                    return Ok(true);
                }
                return Ok(false);
            };
            *self
                .identity
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(retained);
            if let Some(cause) = pending {
                return Err(cause);
            }
            identity = Some(retained);
        }
        let identity = identity.expect("durable custody issued before handoff");
        if !self
            .history
            .settle_managed_run_retention(request, identity)?
        {
            if self.has_ephemeral_lease() {
                *self
                    .identity
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            } else if posture.is_some_and(|(posture, _)| posture.resources_released()) {
                return Ok(true);
            }
            return Err(QueryObligationDenial::ManagedRunPending { identity });
        }
        self.release_ephemeral_lease();
        let original = *self
            .original
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(original) = original {
            self.history
                .associate_managed_run_original(request, identity, original)?;
        }
        if let Some(recovery) = recovery {
            self.history
                .associate_managed_run_recovery(request, identity, recovery)?;
        }
        if let Some((posture, attempt)) = posture {
            self.history
                .record_managed_run_handoff(request, identity, posture, &attempt)?;
            return Ok(posture.resources_released());
        }
        Ok(false)
    }
}
