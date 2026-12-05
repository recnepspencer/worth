//! Inventory of lifecycle bindings carried by capability operation admission.
use super::{ErasedAuthorizationBasis, WorthQueryAdmittedOperation};
use crate::domain_computation::authorization::{
    WorthQueryCapabilityRevocationBinding, WorthQueryDelegationActivationBinding,
    WorthQueryElevationApprovalBinding, WorthQueryElevationCloseBinding,
    WorthQueryElevationRequestBinding, WorthQueryMandatoryReviewBinding,
};
use worth_query_execution_contracts::facade::{
    WorthQueryOperationAuthorizationDenialKind,
    WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

impl WorthQueryAdmittedOperation {
    fn check_governance_admission(&self) -> Result<(), WorthQueryOperationAuthorizationDenial> {
        if matches!(
            self.data.authorization_basis,
            ErasedAuthorizationBasis::Capability
        ) {
            return Ok(());
        }
        Err(WorthQueryOperationAuthorizationDenial::new(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::InconsistentDecision,
            ),
            &self.data.operation,
        ))
    }

    pub(super) fn bind_elevation_request(
        mut self,
        binding: WorthQueryElevationRequestBinding,
    ) -> Result<Self, WorthQueryOperationAuthorizationDenial> {
        self.check_governance_admission()?;
        self.data.authorization_basis = ErasedAuthorizationBasis::ElevationRequest { binding };
        Ok(self)
    }

    pub fn elevation_request_binding(&self) -> Option<&WorthQueryElevationRequestBinding> {
        match &self.data.authorization_basis {
            ErasedAuthorizationBasis::ElevationRequest { binding } => Some(binding),
            _ => None,
        }
    }

    pub fn take_elevation_request_binding(&mut self) -> Option<WorthQueryElevationRequestBinding> {
        match self.take_governance_authorization() {
            ErasedAuthorizationBasis::ElevationRequest { binding } => Some(binding),
            other => self.restore_governance_authorization(other),
        }
    }

    pub(super) fn bind_delegation_activation(
        mut self,
        binding: WorthQueryDelegationActivationBinding,
    ) -> Result<Self, WorthQueryOperationAuthorizationDenial> {
        self.check_governance_admission()?;
        self.data.authorization_basis = ErasedAuthorizationBasis::DelegationActivation { binding };
        Ok(self)
    }

    pub(super) fn take_delegation_activation_binding(
        &mut self,
    ) -> Option<WorthQueryDelegationActivationBinding> {
        match self.take_governance_authorization() {
            ErasedAuthorizationBasis::DelegationActivation { binding } => {
                self.retain_proposal_identity(*binding.proposal_identity());
                Some(binding)
            }
            other => self.restore_governance_authorization(other),
        }
    }

    pub(super) fn bind_capability_revocation(
        mut self,
        binding: WorthQueryCapabilityRevocationBinding,
        work: worth_query_installation::facade::WorthQueryCanonicalWorkEvidence,
    ) -> Result<Self, WorthQueryOperationAuthorizationDenial> {
        self.check_governance_admission()?;
        self.retain_delegation_proposal_canonical_work(work);
        self.data.authorization_basis = ErasedAuthorizationBasis::CapabilityRevocation { binding };
        Ok(self)
    }

    pub(super) fn take_capability_revocation_binding(
        &mut self,
    ) -> Option<WorthQueryCapabilityRevocationBinding> {
        match self.take_governance_authorization() {
            ErasedAuthorizationBasis::CapabilityRevocation { binding } => {
                self.retain_proposal_identity(*binding.proposal_identity());
                Some(binding)
            }
            other => self.restore_governance_authorization(other),
        }
    }

    pub fn retain_delegation_proposal_canonical_work(
        &mut self,
        work: worth_query_installation::facade::WorthQueryCanonicalWorkEvidence,
    ) {
        self.data.canonical_work = self.data.canonical_work.with_execution_work(work);
    }

    fn retain_proposal_identity(&mut self, identity: [u8; 32]) {
        self.data.authorization_basis = ErasedAuthorizationBasis::MaterializedProposal { identity };
    }

    fn take_governance_authorization(&mut self) -> ErasedAuthorizationBasis {
        std::mem::replace(
            &mut self.data.authorization_basis,
            ErasedAuthorizationBasis::Capability,
        )
    }

    fn restore_governance_authorization<T>(
        &mut self,
        authorization: ErasedAuthorizationBasis,
    ) -> Option<T> {
        self.data.authorization_basis = authorization;
        None
    }

    fn reserve_governance_binding<B>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Option<worth_execution::ExecutionMemoryReservation>,
        WorthQueryOperationAuthorizationDenial,
    > {
        self.check_governance_admission()?;
        execution
            .reserve_retained_memory(std::mem::size_of::<B>() as u64)
            .map_err(|cause| {
                worth_query_execution_contracts::facade::relational_read_denial(
                    cause.into(),
                    &self.data.operation,
                )
            })
    }
}

macro_rules! funded_binding {
    ($kind:ident, $binding:ty, $bind:ident, $read:ident, $take:ident) => {
        impl WorthQueryAdmittedOperation {
            pub(super) fn $bind(
                mut self,
                execution: &worth_execution::ExecutionRequest<'_, '_>,
                binding: $binding,
            ) -> Result<Self, (WorthQueryOperationAuthorizationDenial, $binding)> {
                let memory = match self.reserve_governance_binding::<$binding>(execution) {
                    Ok(memory) => memory,
                    Err(denial) => return Err((denial, binding)),
                };
                self.data.authorization_basis = ErasedAuthorizationBasis::$kind {
                    binding: Box::new(binding),
                    _binding_memory: memory,
                };
                Ok(self)
            }

            pub fn $read(&self) -> Option<&$binding> {
                match &self.data.authorization_basis {
                    ErasedAuthorizationBasis::$kind { binding, .. } => Some(binding),
                    _ => None,
                }
            }

            pub fn $take(&mut self) -> Option<$binding> {
                match self.take_governance_authorization() {
                    ErasedAuthorizationBasis::$kind {
                        binding,
                        _binding_memory: memory,
                    } => {
                        let binding = *binding;
                        drop(memory);
                        Some(binding)
                    }
                    other => self.restore_governance_authorization(other),
                }
            }
        }
    };
}

funded_binding!(
    ElevationApproval,
    WorthQueryElevationApprovalBinding,
    bind_elevation_approval,
    elevation_approval_binding,
    take_elevation_approval_binding
);
funded_binding!(
    ElevationClose,
    WorthQueryElevationCloseBinding,
    bind_elevation_close,
    elevation_close_binding,
    take_elevation_close_binding
);
funded_binding!(
    MandatoryReview,
    WorthQueryMandatoryReviewBinding,
    bind_mandatory_review,
    mandatory_review_binding,
    take_mandatory_review_binding
);
