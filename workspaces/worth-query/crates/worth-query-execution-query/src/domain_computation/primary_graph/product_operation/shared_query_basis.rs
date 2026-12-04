//! One funded final owner for an exact selected wave's Query snapshot custody.
use super::WorthQuerySelectedProductOperation;
use crate::basis::WorthQueryProductObservationLease;
use crate::domain_computation::primary_graph::application_query::resource_lifecycle::WorthQueryApplicationBasisLease;
use crate::domain_computation::primary_graph::shared_request_basis::SharedSelectedProductOperation;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

use worth_query_execution_lineage::facade::basis_retention_stop::SelectedQueryBasisRetentionStop;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
    pub fn retain_selected_query_basis_admitted(
        &self,
        shared: &SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'_, Schema>>,
    ) -> Result<
        (
            WorthQueryProductObservationLease,
            WorthQueryApplicationBasisLease,
        ),
        SelectedQueryBasisRetentionStop,
    > {
        self.retain_issued_query_basis_admitted(shared.selected())
    }

    pub fn retain_issued_query_basis_admitted(
        &self,
        selected: &WorthQuerySelectedProductOperation<'_, Schema>,
    ) -> Result<
        (
            WorthQueryProductObservationLease,
            WorthQueryApplicationBasisLease,
        ),
        SelectedQueryBasisRetentionStop,
    > {
        if !std::ptr::eq(self, selected.application()) {
            return Err(SelectedQueryBasisRetentionStop::Basis);
        }
        // The sealed progression owns the unchanged pair bound by on_product.
        // Cloning a local share cannot change its snapshot, Native root, World
        // occurrence or program guard. Actual initialized identity backing is
        // funded by the lease owner before cloning it.
        let product = selected.product().read_lease_ref();

        let basis = selected
            .request_basis()
            .application_basis()
            .retain_shared()
            .map_err(SelectedQueryBasisRetentionStop::Admission)?;
        Ok((product.retained_clone(), basis))
    }
}

mod court_doors_for_test {
    use super::*;

    impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        #[doc(hidden)]
        pub fn retain_selected_query_basis_admitted_for_test(
            &self,
            shared: &SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'_, Schema>>,
        ) -> Result<
            (
                WorthQueryProductObservationLease,
                WorthQueryApplicationBasisLease,
            ),
            SelectedQueryBasisRetentionStop,
        > {
            Self::retain_selected_query_basis_admitted(self, shared)
        }
    }
}
