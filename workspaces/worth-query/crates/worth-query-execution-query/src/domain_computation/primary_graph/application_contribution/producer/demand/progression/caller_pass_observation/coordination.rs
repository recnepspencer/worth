use super::*;
use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;

impl<Schema>
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>
{
    /// Counts new authoritative commits, independently of readiness marks.
    #[doc(hidden)]
    pub fn producer_publications_at_root_on_this_thread_for_test(
        &self,
        root: worth_relational::facade::identity::EntityId,
    ) -> u64 {
        PUBLICATIONS.with(|publications| {
            publications
                .borrow()
                .get(&(self.authority_identity().as_u64(), root))
                .copied()
                .unwrap_or(0)
        })
    }
    /// Counts publication handoffs whose member is sealed in the advance's record.
    #[doc(hidden)]
    pub fn producer_recorded_publications_at_root_on_this_thread_for_test(
        &self,
        root: worth_relational::facade::identity::EntityId,
    ) -> u64 {
        PUBLICATION_RECORDS.with(|records| {
            records
                .borrow()
                .get(&(self.authority_identity().as_u64(), root))
                .copied()
                .unwrap_or(0)
        })
    }
    #[doc(hidden)]
    #[doc(hidden)]
    #[doc(hidden)]
    pub fn interleave_before_owned_reobservation_for_test(
        &self,
        action: impl FnOnce() + Send + 'static,
    ) {
        self.primary_provider
            .application_attempt_operation_control_ref()
            .caller_pass
            .arm_interleaving(action);
    }
}
