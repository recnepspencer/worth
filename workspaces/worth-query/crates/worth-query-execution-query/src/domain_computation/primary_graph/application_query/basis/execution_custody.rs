use super::super::resource_lifecycle::{
    WorthQueryApplicationBasisIdentity, WorthQueryApplicationBasisLease,
    WorthQueryApplicationBasisReleaseReceipt,
};
use crate::domain_computation::primary_graph::product_operation::WorthQuerySelectedProductOperation;
use worth_query_execution_runtime::facade::ports::ProductObservationLeaseInternalPort as _;

/// The basis admitted by the query pipeline owns the exact selected World
/// occurrence and its matching application component lease.
pub struct WorthQueryApplicationQueryBasisCustody {
    product: crate::basis::WorthQueryProductObservationLease,
    application_basis: WorthQueryApplicationBasisLease,
}

impl WorthQueryApplicationQueryBasisCustody {
    pub fn from_selected<Schema>(
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        shared: &crate::domain_computation::primary_graph::shared_request_basis::SharedSelectedProductOperation<WorthQuerySelectedProductOperation<'_, Schema>>,
    ) -> Result<Self, worth_query_execution_lineage::facade::basis_retention_stop::SelectedQueryBasisRetentionStop>{
        let (product, application_basis) = runtime.retain_selected_query_basis_admitted(shared)?;
        Ok(Self::new(product, application_basis))
    }

    pub fn new(
        product: crate::basis::WorthQueryProductObservationLease,
        application_basis: WorthQueryApplicationBasisLease,
    ) -> Self {
        Self {
            product,
            application_basis,
        }
    }

    pub fn from_issued_selected<Schema>(
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        selected: &crate::domain_computation::primary_graph::WorthQuerySelectedProductOperation<'_, Schema>,
    ) -> Result<Self, worth_query_execution_lineage::facade::basis_retention_stop::SelectedQueryBasisRetentionStop>{
        let (product, basis) = runtime.retain_issued_query_basis_admitted(selected)?;
        Ok(Self::new(product, basis))
    }

    pub fn retained_product(&self) -> crate::basis::WorthQueryProductObservationLease {
        self.product.retained_clone()
    }

    pub fn selected_product(&self) -> &crate::basis::WorthQueryProductObservationLease {
        &self.product
    }

    /// The selected snapshot may serve a fresh security stage only while its
    /// complete World occurrence and Relational owner still match that stage.
    pub fn can_reuse_security_snapshot_at(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        current: &worth_runtime_world::facade::ProductBranchObservation,
    ) -> bool {
        self.product.observation() == current
            && self.application_basis.identity().runtime_instance_id()
                == current
                    .basis()
                    .relational_basis()
                    .identity()
                    .runtime_instance_id()
            && self.application_basis.is_live(execution)
    }

    pub fn reusable_security_snapshot(
        &self,
        selected_program: Option<&crate::domain_computation::primary_graph::program_occurrence::WorthQueryProgramSupportInterpretation>,
    ) -> Option<&worth_relational::facade::snapshots::SnapshotHandle> {
        self.application_basis
            .carries_selected_program_interpretation(selected_program)
            .then(|| self.application_basis.snapshot_handle())
    }

    pub fn can_reuse_security_snapshot_at_native(
        &self,
        current: &worth_runtime_world::facade::ProductBranchObservation,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
    ) -> bool {
        self.product.observation() == current
            && self.application_basis.identity().runtime_instance_id()
                == current
                    .basis()
                    .relational_basis()
                    .identity()
                    .runtime_instance_id()
            && self.application_basis.is_live_at(runtime)
    }

    pub(crate) fn retained_program_revision(
        &self,
    ) -> Option<&worth_query_declaration::facade::application_program::ApplicationProgramRevision>
    {
        self.application_basis.retained_program_revision()
    }

    /// Permission can reuse the source selection's snapshot when the exact
    /// Product basis already completed its own program-inspection phase.
    pub fn reusable_permission_snapshot(
        &self,
    ) -> Option<&worth_relational::facade::snapshots::SnapshotHandle> {
        self.application_basis
            .selected_program_inspected()
            .then(|| self.application_basis.snapshot_handle())
    }

    /// The selected World occurrence's Relational branch observation: the
    /// basis every read under this custody answers at.
    pub fn relational_observation(
        &self,
    ) -> worth_relational::facade::mvcc::RelationalBranchObservation {
        self.product
            .observation()
            .basis()
            .relational_basis()
            .observation()
    }

    pub fn identity(&self) -> &WorthQueryApplicationBasisIdentity {
        self.application_basis.identity()
    }

    pub fn version_id(&self) -> worth_relational::facade::identity::VersionId {
        self.application_basis.version_id()
    }

    pub fn snapshot_handle(&self) -> &worth_relational::facade::snapshots::SnapshotHandle {
        self.application_basis.snapshot_handle()
    }

    pub fn is_live(&self, execution: &worth_execution::ExecutionRequest<'_, '_>) -> bool {
        self.application_basis.is_live(execution)
    }

    pub fn is_live_at(
        &self,
        runtime: &worth_relational::facade::runtime::RelationalRuntime,
    ) -> bool {
        self.application_basis.is_live_at(runtime)
    }

    pub fn release(self) -> WorthQueryApplicationBasisReleaseReceipt {
        self.application_basis.release()
    }
}
