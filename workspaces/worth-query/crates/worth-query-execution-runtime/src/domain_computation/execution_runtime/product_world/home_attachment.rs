//! Adopt Home's existing World root and services; this path constructs no owner.
use super::*;
use worth_runtime_world::facade::*;

impl WorthQueryProductRuntime {
    pub(crate) fn attach_home_world_ports(
        relational: WorthQueryProductRelationalInstallation,
        bridge: &worth_runtime_bridge::facade::BridgeReadmittedAuthoredAssembly,
        resources: WorthQueryProductWorldResources,
        publication: RuntimeWorldPublicationPort<(), (), (), (), ()>,
        branch: RuntimeWorldBranchPort,
        observation: RuntimeWorldObservationPort,
        inspection: RuntimeWorldInspectionPort,
        recovery: RuntimeWorldRecoveryPort,
        root: ProductBranchObservation,
        maintenance: std::sync::Arc<dyn crate::ports::HomeMaintenanceAfterAdvancement>,
        branch_program_source_owner: std::sync::Arc<worth_proof::InstalledBranchProgramSourceOwner>,
        branches: &ObservedProductBranches,
    ) -> Result<Self, WorthQueryProductRuntimeInstallationDenial> {
        let WorthQueryProductRelationalInstallation {
            services,
            basis,
            source,
        } = relational;
        if root.owner_identity().durable().is_none()
            || !root
                .basis()
                .relational_basis()
                .observation()
                .issued_from(&basis)
            || !bridge.readmits_authoritative_source_profile(&source.authoritative_source_profile())
        {
            return Err(home_denial(
                "Home root does not select its exact installed Native/Bridge basis",
            ));
        }
        let ports = world_ports::WorthQueryProductWorldPorts::attached(
            root.owner_identity(),
            publication,
            branch,
            observation,
            inspection,
            recovery,
        )
        .map_err(|cause| home_denial("Home World owner is unavailable").with_world(cause))?;
        let (budgets, clock, _, _) = super::resources::into_world_installation_resources(resources);
        let cleanup_capacity = match (
            budgets.live_product_branches().get(),
            budgets.retained_product_unpublished_records().get(),
        ) {
            (Some(branches), Some(recovery)) => Some(
                branches
                    .checked_add(recovery)
                    .ok_or_else(|| home_denial("Owner cleanup capacity overflow"))?,
            ),
            _ => None,
        };
        let owner_cleanup =
            owner_cleanup::WorthQueryProductBranchOwnerCleanupRegistry::new(cleanup_capacity);
        let activations =
            activation::WorthQueryProductActivationRegistry::new(budgets.live_product_branches())
                .map_err(|cause| {
                home_denial("Home activation registry initialization refused")
                    .with_activation(cause)
            })?;
        if !branches.branches().iter().any(|branch| branch == &root) {
            return Err(home_denial(
                "selected Home root is absent from its actual World inventory",
            ));
        }
        for branch in branches.branches() {
            activations
                .reserve()
                .map_err(|cause| {
                    home_denial("Home branch activation admission refused").with_activation(cause)
                })?
                .commit(branch);
        }
        let signal = bridge.signal_owner();
        let mut product = Self::from_parts(
            ports,
            source,
            activations,
            clock,
            services.lifecycle_port(),
            signal.basis_port(),
            super::signal_lifecycle::SignalLifecycleServices::AuthoredHome,
            super::observed::ObservedSignalWriter::Directory(signal.mutation_port()),
            owner_cleanup,
            root.branch_identity().clone(),
            root.lifecycle_incarnation(),
            None,
        );
        product.fields_mut().branch_program_source_owner = Some(branch_program_source_owner);
        product.home_maintenance = Some(maintenance);
        Ok(product)
    }
}

fn home_denial(detail: impl Into<String>) -> WorthQueryProductRuntimeInstallationDenial {
    WorthQueryProductRuntimeInstallationDenial::new(detail.into())
}
