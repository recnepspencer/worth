//! Primary-graph typed adapters for `WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>`.

use worth_query_execution_layout::facade::schema_layout::WorthQueryPrimaryGraphLayout;
use worth_query_execution_runtime::facade::provider_session::WorthQueryManagedGraphWorkSession;

use crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl;
use crate::domain_computation::primary_graph::application_attempt::WorthQueryApplicationSnapshotLease;
use crate::domain_computation::primary_graph::output_lineage::ProducerHandlerPreparation;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphIntegrationHandle;
use worth_query_execution_contracts::facade::StoreDenial;

pub trait ManagedGraphWorkSessionPrimaryExt {
    fn arm_coupled_handler(&mut self);

    fn coupled_handler_typed(&self) -> Option<&ProducerHandlerPreparation>;

    fn coupled_handler_typed_mut(&mut self) -> Option<&mut ProducerHandlerPreparation>;

    fn take_coupled_handler_typed(&mut self) -> Option<ProducerHandlerPreparation>;

    fn mutation_handle(&self) -> Option<&WorthQueryPrimaryGraphIntegrationHandle>;

    fn mutation_lease_typed(&self) -> Option<&WorthQueryApplicationSnapshotLease>;

    fn mutation_lease_typed_mut(&mut self) -> Option<&mut WorthQueryApplicationSnapshotLease>;

    fn take_mutation_lease_typed(&mut self) -> Option<WorthQueryApplicationSnapshotLease>;

    fn share_mutation_lease(
        &mut self,
        control: StorageControl<'_, '_>,
    ) -> Result<Option<WorthQueryApplicationSnapshotLease>, StoreDenial>;
}

impl ManagedGraphWorkSessionPrimaryExt
    for WorthQueryManagedGraphWorkSession<WorthQueryPrimaryGraphLayout>
{
    fn arm_coupled_handler(&mut self) {
        self.arm_coupled_handler_any(Box::new(ProducerHandlerPreparation::new()));
    }

    fn coupled_handler_typed(&self) -> Option<&ProducerHandlerPreparation> {
        self.coupled_handler()
            .and_then(|handler| handler.downcast_ref())
    }

    fn coupled_handler_typed_mut(&mut self) -> Option<&mut ProducerHandlerPreparation> {
        self.coupled_handler_mut()
            .and_then(|handler| handler.downcast_mut())
    }

    fn take_coupled_handler_typed(&mut self) -> Option<ProducerHandlerPreparation> {
        self.coupled_handler_typed()?;
        self.take_coupled_handler()?
            .downcast()
            .ok()
            .map(|handler| *handler)
    }

    fn mutation_handle(&self) -> Option<&WorthQueryPrimaryGraphIntegrationHandle> {
        self.mutation_lease_typed()
            .map(WorthQueryApplicationSnapshotLease::handle)
    }

    fn mutation_lease_typed(&self) -> Option<&WorthQueryApplicationSnapshotLease> {
        self.mutation_lease()
            .and_then(|lease| lease.as_any().downcast_ref())
    }

    fn mutation_lease_typed_mut(&mut self) -> Option<&mut WorthQueryApplicationSnapshotLease> {
        self.mutation_lease_mut()
            .and_then(|lease| lease.as_any_mut().downcast_mut())
    }

    fn take_mutation_lease_typed(&mut self) -> Option<WorthQueryApplicationSnapshotLease> {
        self.mutation_lease_typed()?;
        self.take_mutation_lease()?
            .into_any()
            .downcast()
            .ok()
            .map(|lease| *lease)
    }

    fn share_mutation_lease(
        &mut self,
        control: StorageControl<'_, '_>,
    ) -> Result<Option<WorthQueryApplicationSnapshotLease>, StoreDenial> {
        if self.mutation_lease().is_none() {
            return Ok(None);
        }
        let lease = self
            .take_mutation_lease_typed()
            .ok_or(StoreDenial::ConflictingBody)?;
        let (original, retained) = lease.share_original(control)?;
        self.restore_mutation_lease(Box::new(original));
        Ok(Some(retained))
    }
}
