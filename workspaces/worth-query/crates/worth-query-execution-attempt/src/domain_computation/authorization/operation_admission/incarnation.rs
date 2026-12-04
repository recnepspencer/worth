//! Home carriage remains intact after capability-to-operation progression.
use super::WorthQueryAdmittedApplicationOperation;
impl<Schema, Operation, Input, Scope>
    WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>
{
    pub(crate) fn refuse_stale_home_authority(
        &self,
        current: worth_runtime_world::facade::RuntimeWorldOwnerIdentity,
    ) -> Result<(), worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial>
    {
        self.core.refuse_stale_home_authority(current)
    }
}

impl super::WorthQueryAdmittedOperation {
    pub fn refuse_stale_home_authority(
        &self,
        current: worth_runtime_world::facade::RuntimeWorldOwnerIdentity,
    ) -> Result<(), worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial>
    {
        crate::domain_computation::authorization::refuse_stale_home_authority(
            current,
            self.home_owner,
            &self.data.operation,
        )
    }
}
