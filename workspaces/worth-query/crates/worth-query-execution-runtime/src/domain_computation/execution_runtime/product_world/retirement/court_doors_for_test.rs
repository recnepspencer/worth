//! Sealed test doors over this module's private members.
use super::*;

impl WorthQueryProductRuntime {
    #[doc(hidden)]
    pub fn retire_product_branch_for_test(
        &self,
        observed: &WorthQueryProductBranchLease,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        ProductBranchRetirementReport,
        RuntimeWorldServiceDenial<RuntimeWorldBranchRetirementDenial>,
    > {
        self.retire_product_branch_with_request(observed, execution, None)
    }
}
