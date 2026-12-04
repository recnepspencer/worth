use super::{ErasedAuthorizationBasis, WorthQueryAdmittedOperation};
use crate::domain_computation::authorization::WorthQueryElevationCloseBinding;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

impl WorthQueryAdmittedOperation {
    pub(super) fn bind_elevation_close(
        mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        binding: WorthQueryElevationCloseBinding,
    ) -> Result<
        Self,
        (
            WorthQueryOperationAuthorizationDenial,
            WorthQueryElevationCloseBinding,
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
        let memory = match execution
            .reserve_retained_memory(std::mem::size_of::<WorthQueryElevationCloseBinding>() as u64)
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
        self.data.authorization_basis = ErasedAuthorizationBasis::ElevationClose {
            binding: Box::new(binding),
            _binding_memory: memory,
        };
        Ok(self)
    }

    pub fn elevation_close_binding(&self) -> Option<&WorthQueryElevationCloseBinding> {
        match &self.data.authorization_basis {
            ErasedAuthorizationBasis::ElevationClose { binding, .. } => Some(binding),
            _ => None,
        }
    }

    pub fn take_elevation_close_binding(&mut self) -> Option<WorthQueryElevationCloseBinding> {
        match std::mem::replace(
            &mut self.data.authorization_basis,
            ErasedAuthorizationBasis::Capability,
        ) {
            ErasedAuthorizationBasis::ElevationClose {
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
