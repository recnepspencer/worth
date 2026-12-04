//! Share the selected request's existing read basis.
use super::WorthQuerySelectedProductOperation;
use crate::domain_computation::primary_graph::application_query::resource_lifecycle::WorthQueryApplicationBasisLease;
use crate::domain_computation::primary_graph::shared_request_basis::SharedSelectedProductOperation;
use worth_relational::facade::mvcc::CompanionPreflightStop;

impl<'runtime, Schema> WorthQuerySelectedProductOperation<'runtime, Schema> {
    /// Retain the admitted selection's read basis in the caller's batch.
    pub fn retain_query_basis_in_batch(
        &mut self,
    ) -> Result<WorthQueryApplicationBasisLease, CompanionPreflightStop> {
        self.basis.application_basis_mut().retain_in_batch()
    }

    /// This phase preserves the issued snapshot and its program interpretation;
    /// it performs no Native registration, latest selection or program inspection.
    pub(crate) fn prepare_shared_query_basis(
        mut self,
    ) -> Result<
        SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'runtime, Schema>>,
        (Self, CompanionPreflightStop),
    > {
        if let Err(stop) = self.basis.application_basis_mut().prepare_shared() {
            return Err((self, stop));
        }
        Ok(SharedSelectedProductOperation::from_prepared_basis(self))
    }
}

mod court_doors_for_test {
    use super::*;

    impl<'runtime, Schema> WorthQuerySelectedProductOperation<'runtime, Schema> {
        #[doc(hidden)]
        pub fn prepare_shared_query_basis_for_test(
            self,
        ) -> Result<
            SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'runtime, Schema>>,
            (Self, CompanionPreflightStop),
        > {
            Self::prepare_shared_query_basis(self)
        }
    }
}
