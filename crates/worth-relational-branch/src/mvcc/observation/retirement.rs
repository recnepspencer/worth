//! Cooperative retirement of this observation's share, never another reader's.
use super::*;
use crate::branch::basis::AdmittedRelationalBranchBasisInner;
use crate::history::retention::RetentionBusy;
use std::sync::Arc;
use worth_relational_contracts::internal_port::ThreadSafeArc;

pub(super) type RetiringBranchBasis =
    AdmittedRelationalBranchBasisInner<ThreadSafeArc<RelationalBranchRoot>>;

// Preserve the typed root on reads. Only exclusive retirement must carry the
// last root and its obligations across bounded cleanup steps.
pub(super) fn take_last_basis_share(
    shared: SharedAdmittedRelationalBranchBasisInner,
) -> Option<RetiringBranchBasis> {
    let AdmittedRelationalBranchBasisInner {
        descriptor,
        identity,
        admission_identity,
        root,
        _authority,
        retention,
        retention_binding,
        publication_cell,
        registry_lease,
    } = Arc::into_inner(shared.into_arc())?;
    Some(RetiringBranchBasis {
        descriptor,
        identity,
        admission_identity,
        root: root.into(),
        _authority,
        retention,
        retention_binding,
        publication_cell,
        registry_lease,
    })
}

#[derive(Debug)]
pub struct RelationalObservationRetirement {
    shared: Option<SharedAdmittedRelationalBranchBasisInner>,
    exclusive: Option<RetiringBranchBasis>,
    retention_released: bool,
}

impl RelationalBranchObservation {
    pub(crate) fn into_retirement(self) -> RelationalObservationRetirement {
        RelationalObservationRetirement {
            shared: Some(self.inner),
            exclusive: None,
            retention_released: false,
        }
    }
}

impl RelationalObservationRetirement {
    pub fn from_original_basis(basis: AdmittedRelationalBranchBasis) -> Self {
        Self {
            shared: Some(basis.inner),
            exclusive: None,
            retention_released: false,
        }
    }

    /// The caller borrows the authentic owner throughout this step. Its live
    /// head/retired-root inventory prevents provider custody destruction here.
    pub fn advance(&mut self) -> Result<bool, RetentionBusy> {
        let complete = self.advance_retaining_allocation()?;
        if complete {
            self.exclusive.take();
        }
        Ok(complete)
    }

    /// Sealed memory close retains the real disarmed inner allocation in the
    /// same cache entry until explicitly unbudgeted reclamation.
    pub fn advance_retaining_allocation(&mut self) -> Result<bool, RetentionBusy> {
        if let Some(shared) = self.shared.take() {
            self.exclusive = take_last_basis_share(shared);
            return Ok(self.exclusive.is_none());
        }
        let Some(inner) = self.exclusive.as_mut() else {
            return Ok(true);
        };
        if !self.retention_released {
            if !inner.retention.try_retire() {
                return Err(RetentionBusy);
            }
            self.retention_released = true;
            return Ok(false);
        }
        if let Some(lease) = inner.registry_lease.get_mut()
            && !lease.try_retire()
        {
            return Err(RetentionBusy);
        }
        // Both business obligations are disarmed before ordinary field Drop.
        Ok(true)
    }
}
