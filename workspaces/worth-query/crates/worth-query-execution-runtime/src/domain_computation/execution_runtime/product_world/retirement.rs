use worth_runtime_world::facade::{
    ProductBranchRetirementReport, RuntimeWorldBranchRetirementDenial, RuntimeWorldReferenceDenial,
    RuntimeWorldServiceDenial,
};

use super::WorthQueryProductRuntime;
use crate::basis::WorthQueryProductBranchLease;

impl WorthQueryProductRuntime {
    /// Returns all component retirement work described by World. Query removes
    /// only coordination for the exact successfully retired occurrence.
    pub(crate) fn retire_product_branch_with_request(
        &self,
        observed: &WorthQueryProductBranchLease,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        admitted: Option<&worth_proof::AdmittedReferenceMove>,
    ) -> Result<
        ProductBranchRetirementReport,
        RuntimeWorldServiceDenial<RuntimeWorldBranchRetirementDenial>,
    > {
        let branches = self.fields().owner.branch_port();
        let mut retiring = observed.observation().clone();
        if let Some(admitted) = admitted {
            retiring = branches
                .admit_reference_move(retiring, admitted)
                .map_err(|denial| {
                    RuntimeWorldServiceDenial::Denied(match denial {
                        RuntimeWorldReferenceDenial::Protection(denial) => {
                            RuntimeWorldBranchRetirementDenial::Protection(denial)
                        }
                        _ => RuntimeWorldBranchRetirementDenial::OwnerUnavailable,
                    })
                })?;
        }
        let report = branches.retire_product_branch_with_request(&retiring, execution)?;
        self.fields().activations.release(
            observed.branch_identity(),
            observed.observation().lifecycle_incarnation(),
        );
        Ok(report)
    }
}

mod court_doors_for_test;
