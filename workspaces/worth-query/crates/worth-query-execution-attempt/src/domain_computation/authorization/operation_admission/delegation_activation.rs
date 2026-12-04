use super::{ErasedAuthorizationBasis, WorthQueryAdmittedOperation};
use crate::domain_computation::authorization::WorthQueryDelegationActivationBinding;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

impl WorthQueryAdmittedOperation {
    pub fn retain_delegation_proposal_canonical_work(
        &mut self,
        work: worth_query_installation::facade::WorthQueryCanonicalWorkEvidence,
    ) {
        self.data.canonical_work = self.data.canonical_work.with_execution_work(work);
    }

    pub(super) fn bind_delegation_activation(
        mut self,
        binding: WorthQueryDelegationActivationBinding,
    ) -> Result<Self, WorthQueryOperationAuthorizationDenial> {
        if !matches!(
            self.data.authorization_basis,
            ErasedAuthorizationBasis::Capability
        ) {
            return Err(WorthQueryOperationAuthorizationDenial::new(
                WorthQueryOperationAuthorizationDenialKind::Refused(
                    AuthorizationRefusal::InconsistentDecision,
                ),
                &self.data.operation,
            ));
        }
        self.data.authorization_basis = ErasedAuthorizationBasis::DelegationActivation { binding };
        Ok(self)
    }

    pub fn delegation_activation_binding(&self) -> Option<&WorthQueryDelegationActivationBinding> {
        match &self.data.authorization_basis {
            ErasedAuthorizationBasis::DelegationActivation { binding } => Some(binding),
            _ => None,
        }
    }
}
