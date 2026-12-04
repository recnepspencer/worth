use crate::domain_computation::execution_runtime::product_world::publication_binding::selected_program::SelectedProgramSourceRetentionDenial;

/// Query's private admission of one exact product branch occurrence.
///
/// The retained World observation owns the component and history obligations;
/// Query can project component bases but cannot mint or reconstruct them.
pub struct WorthQueryProductBranchLease {
    publication: crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding,
    read: WorthQueryProductObservationLease,
    bridge_source: std::sync::Arc<
        worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    >,
}

/// Exact World occurrence retained for read-only Query execution. It carries
/// no Bridge mutation source and therefore cannot enter a publication lane.
pub struct WorthQueryProductObservationLease {
    observation: worth_runtime_world::facade::ProductBranchObservation,
    current_security_guard: Option<worth_runtime_world::facade::ProductBranchObservation>,
}

impl WorthQueryProductObservationLease {
    pub(crate) fn new(observation: worth_runtime_world::facade::ProductBranchObservation) -> Self {
        Self {
            observation,
            current_security_guard: None,
        }
    }

    pub(crate) fn suspended_security(
        observation: worth_runtime_world::facade::ProductBranchObservation,
        current_security_guard: worth_runtime_world::facade::ProductBranchObservation,
    ) -> Self {
        Self {
            observation,
            current_security_guard: Some(current_security_guard),
        }
    }

    pub(crate) fn retained_clone(&self) -> Self {
        Self {
            observation: self.observation.clone(),
            current_security_guard: self.current_security_guard.clone(),
        }
    }

    pub(crate) const fn observation(
        &self,
    ) -> &worth_runtime_world::facade::ProductBranchObservation {
        &self.observation
    }

    pub(crate) const fn current_security_guard(
        &self,
    ) -> Option<&worth_runtime_world::facade::ProductBranchObservation> {
        self.current_security_guard.as_ref()
    }

    pub(crate) fn relational_basis(
        &self,
    ) -> &worth_relational::facade::branch::AdmittedRelationalBranchBasis {
        self.observation.basis().relational_basis()
    }

    pub fn branch_identity(&self) -> &worth_runtime_world::facade::ProductBranchIdentity {
        self.observation.branch_identity()
    }

    pub fn selected_commit(&self) -> &worth_runtime_world::facade::CompositeCommitIdentity {
        self.observation.selected_commit()
    }

    pub fn relational_basis_descriptor(
        &self,
    ) -> &worth_relational::facade::branch::RelationalBranchBasisDescriptor {
        self.relational_basis().descriptor()
    }
}

impl WorthQueryProductBranchLease {
    pub fn managed_truth_read(
        &self,
        packet: worth_runtime_bridge::facade::SnapshotReadPacket,
    ) -> crate::domain_computation::WorthQueryManagedTruthReadRequest {
        crate::domain_computation::WorthQueryManagedTruthReadRequest::from_product_observation(
            self.observation().clone(),
            packet,
        )
    }

    /// The provider keeps the exact branch and Bridge snapshot alive without
    /// receiving the product publication binding or its program authority.
    pub fn into_provider_product_observation(
        self,
    ) -> crate::domain_computation::provider_session::WorthQueryProviderProductObservation {
        crate::domain_computation::provider_session::WorthQueryProviderProductObservation::new(
            self.read.observation,
            self.bridge_source,
        )
    }

    pub(crate) fn retain_selected_program_source(
        &mut self,
        selected: &crate::domain_computation::execution_runtime::product_world::WorthQuerySelectedProgramInspection,
    ) -> Result<(), SelectedProgramSourceRetentionDenial> {
        self.publication.retain_selected_program_source(selected)
    }

    pub(crate) fn carry_selected_program_source_from(
        &mut self,
        prior: &Self,
    ) -> Result<(), SelectedProgramSourceRetentionDenial> {
        self.publication
            .carry_selected_program_source_from(&prior.publication)
    }

    pub(crate) fn read_lease(&self) -> WorthQueryProductObservationLease {
        self.read.retained_clone()
    }

    pub(crate) fn into_read_lease(self) -> WorthQueryProductObservationLease {
        self.read
    }

    pub(crate) const fn read_lease_ref(&self) -> &WorthQueryProductObservationLease {
        &self.read
    }
    pub(crate) fn retained_clone(&self) -> Self {
        Self {
            publication: self.publication.clone(),
            read: self.read.retained_clone(),
            bridge_source: std::sync::Arc::clone(&self.bridge_source),
        }
    }

    /// Only a retained clone shares this exact admitted mutation source owner.
    pub(crate) fn shares_retained_mutation_source(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.bridge_source, &other.bridge_source)
    }

    #[doc(hidden)]
    pub fn has_same_selected_occurrence(&self, other: &Self) -> bool {
        self.observation() == other.observation()
    }

    pub(crate) fn new(
        publication: crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding,
        bridge_source: worth_runtime_bridge::facade::RelationalBridgeObservationLease,
    ) -> Self {
        let read = WorthQueryProductObservationLease::new(publication.observation().clone());
        Self {
            publication,
            read,
            bridge_source: std::sync::Arc::new(bridge_source),
        }
    }

    pub(crate) fn observation(&self) -> &worth_runtime_world::facade::ProductBranchObservation {
        self.read.observation()
    }

    pub(crate) fn relational_basis(
        &self,
    ) -> &worth_relational::facade::branch::AdmittedRelationalBranchBasis {
        self.observation().basis().relational_basis()
    }

    pub fn branch_identity(&self) -> &worth_runtime_world::facade::ProductBranchIdentity {
        self.observation().branch_identity()
    }

    pub fn product_branch(&self) -> super::WorthQueryProductBranch {
        super::WorthQueryProductBranch::from_occurrence(self.observation().lifecycle_incarnation())
    }

    pub fn lifecycle_incarnation(&self) -> worth_runtime_world::facade::ProductBranchIncarnation {
        self.observation().lifecycle_incarnation()
    }

    pub fn reference_generation(
        &self,
    ) -> worth_runtime_world::facade::ProductBranchReferenceGeneration {
        self.observation().reference_generation()
    }

    pub fn selected_commit(&self) -> &worth_runtime_world::facade::CompositeCommitIdentity {
        self.observation().selected_commit()
    }

    pub fn relational_basis_descriptor(
        &self,
    ) -> &worth_relational::facade::branch::RelationalBranchBasisDescriptor {
        self.relational_basis().descriptor()
    }

    /// Read-only Signal generation of this selection; grants no admission.
    pub fn signal_generation_for_test(&self) -> u64 {
        self.signal_basis().observation().generation().get()
    }

    /// Read-only World reference generation of this selection; grants no admission.
    pub fn world_reference_generation_for_test(&self) -> u64 {
        self.observation().reference_generation().get()
    }

    #[doc(hidden)]
    pub fn bridge_snapshot_identity(&self) -> &worth_runtime_bridge::facade::TruthSnapshotIdentity {
        self.bridge_source.snapshot_identity()
    }

    pub(crate) fn bridge_source(
        &self,
    ) -> std::sync::Arc<worth_runtime_bridge::facade::RelationalBridgeObservationLease> {
        std::sync::Arc::clone(&self.bridge_source)
    }

    pub(crate) fn bridge_source_observation(
        &self,
    ) -> &worth_runtime_bridge::facade::RelationalBridgeObservationLease {
        &self.bridge_source
    }

    pub(crate) fn signal_basis(&self) -> &worth_signal::facade::branch::AdmittedSignalBranchBasis {
        self.observation().basis().signal_basis()
    }

    pub(crate) fn publication_binding(
        &self,
    ) -> crate::domain_computation::execution_runtime::product_world::WorthQueryProductPublicationBinding{
        self.publication.clone()
    }
}

mod court_doors_for_test;
pub(crate) mod internal_port;
