use super::{ErasedAuthorizationBasis, WorthQueryAdmittedOperation};
use crate::domain_computation::authorization::WorthQueryElevationApprovalBinding;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

impl WorthQueryAdmittedOperation {
    pub(super) fn bind_elevation_approval(
        mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        binding: WorthQueryElevationApprovalBinding,
    ) -> Result<
        Self,
        (
            WorthQueryOperationAuthorizationDenial,
            WorthQueryElevationApprovalBinding,
        ),
    > {
        if !matches!(
            self.data.authorization_basis,
            ErasedAuthorizationBasis::Capability
        ) {
            return Err((
                WorthQueryOperationAuthorizationDenial::new(
                    WorthQueryOperationAuthorizationDenialKind::Refused(
                        AuthorizationRefusal::InconsistentDecision,
                    ),
                    &self.data.operation,
                ),
                binding,
            ));
        };
        let memory = match execution.reserve_retained_memory(std::mem::size_of::<
            WorthQueryElevationApprovalBinding,
        >() as u64)
        {
            Ok(memory) => memory,
            Err(stop) => {
                return Err((
                    worth_query_execution_runtime::facade::relational_read_denial(
                        stop.into(),
                        &self.data.operation,
                    ),
                    binding,
                ))
            }
        };
        self.data.authorization_basis = ErasedAuthorizationBasis::ElevationApproval {
            binding: Box::new(binding),
            _binding_memory: memory,
        };
        Ok(self)
    }

    pub fn elevation_approval_binding(&self) -> Option<&WorthQueryElevationApprovalBinding> {
        match &self.data.authorization_basis {
            ErasedAuthorizationBasis::ElevationApproval { binding, .. } => Some(binding),
            _ => None,
        }
    }

    pub fn take_elevation_approval_binding(
        &mut self,
    ) -> Option<WorthQueryElevationApprovalBinding> {
        match std::mem::replace(
            &mut self.data.authorization_basis,
            ErasedAuthorizationBasis::Capability,
        ) {
            ErasedAuthorizationBasis::ElevationApproval {
                binding,
                _binding_memory: memory,
            } => {
                let binding = *binding;
                drop(memory);
                Some(binding)
            }
            other => {
                self.data.authorization_basis = other;
                None
            }
        }
    }
}
