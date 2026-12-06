//! Materialize legacy registry records only during an admitted Home transition.
mod registry_rows;

use registry_rows::{RegistryKinds, RegistryRows};

use super::{GlobalQueryApplication, GlobalQueryInstallation, GlobalQueryInstallationDenial};
use crate::facade::application_home_integration::WorthQueryHomeProgramTransitionReadSource;
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_relational::facade::{
    mvcc::RelationalTransactionIntent,
    runtime::{RelationalRuntime, RelationalRuntimeDefinition},
    transactions::WorkerIntentBatch,
};
use worth_runtime_world::facade::{
    GlobalRelationalWorld, RuntimeWorldObservationPort, SubstrateWritePosture,
};

/// A declared record kind to lift from the predecessor to global truth.
/// The two schemas use the same aspect and field names for transferred data.
pub struct PrincipalRegistryKindTransfer {
    pub predecessor: String,
    pub global: String,
}

/// The predecessor registry's entity and relation kinds and their global destinations.
pub struct PrincipalRegistryMigration {
    pub entities: Vec<PrincipalRegistryKindTransfer>,
    pub relations: Vec<PrincipalRegistryKindTransfer>,
    pub maximum_work_per_kind: NonZeroUsize,
}

#[derive(Debug)]
pub enum PrincipalRegistryMigrationDenial {
    DivergentBranchPrincipalRegistry { branch: String },
    Inventory,
    InvalidRegistry,
    ReadRegistry,
    GlobalDefinition(GlobalQueryInstallationDenial),
    DestinationHasRecords,
    DestinationMissing,
    Preparation,
    Commit(GlobalQueryInstallationDenial),
}

/// A frozen import batch from the exact predecessor registry.
pub struct PreparedPrincipalRegistryMigration<S> {
    installation: GlobalQueryInstallation<S>,
    definition: RelationalRuntimeDefinition,
    publication: PrincipalRegistryMigrationPublication,
}

impl<S: ApplicationSchema> PreparedPrincipalRegistryMigration<S> {
    pub fn prepare(
        migration: &PrincipalRegistryMigration,
        source: &WorthQueryHomeProgramTransitionReadSource<'_, '_>,
        native: &RelationalRuntime,
        observation: &RuntimeWorldObservationPort,
    ) -> Result<Self, PrincipalRegistryMigrationDenial> {
        use PrincipalRegistryMigrationDenial as Denial;
        let request = source.execution_request();
        let inventory = observation
            .observe_installed_product_branches(&request)
            .map_err(|_| Denial::Inventory)?;
        let main = observation
            .observe_root_product_branch()
            .map_err(|_| Denial::Inventory)?;
        let predecessor = source.predecessor_layout();
        let legacy_kinds = RegistryKinds::bind(migration, predecessor, |kind| &kind.predecessor)?;
        let source_rows =
            RegistryRows::read(&legacy_kinds, source.predecessor_visibility(), &request)?;
        for branch in inventory.branches() {
            if branch.branch_identity() == main.branch_identity() {
                continue;
            }
            let visibility = native
                .read_truth()
                .project_observation(&branch.basis().relational_basis().observation())
                .map_err(|_| Denial::ReadRegistry)?;
            let branch_rows = RegistryRows::read(&legacy_kinds, &visibility, &request)?;
            if !source_rows.same_registry(&branch_rows) {
                return Err(Denial::DivergentBranchPrincipalRegistry {
                    branch: branch.branch_identity().name().as_str().to_owned(),
                });
            }
        }
        let (installation, definition) = GlobalQueryInstallation::prepare()
            .map_err(Denial::GlobalDefinition)?
            .ok_or(Denial::InvalidRegistry)?;
        let kinds = RegistryKinds::bind(migration, &installation.layout, |kind| &kind.global)?;
        if !legacy_kinds.carries_principal_registry(predecessor, &kinds, &installation.layout) {
            return Err(Denial::InvalidRegistry);
        }
        let batch = source_rows.lower(migration, predecessor, &installation)?;
        let publication = PrincipalRegistryMigrationPublication { batch, kinds };
        Ok(Self {
            installation,
            definition,
            publication,
        })
    }

    pub fn digest(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        worth_foundational::facade::HomeProgramTransitionBodyDigest,
        PrincipalRegistryMigrationDenial,
    > {
        worth_relational::facade::runtime::home_program_transition_body_digest(
            request,
            &RelationalTransactionIntent::ordinary(),
            std::slice::from_ref(&self.publication.batch),
        )
        .map_err(|_| PrincipalRegistryMigrationDenial::Preparation)
    }

    pub fn into_destination(
        self,
    ) -> (
        RelationalRuntimeDefinition,
        GlobalQueryInstallation<S>,
        PrincipalRegistryMigrationPublication,
    ) {
        (self.definition, self.installation, self.publication)
    }
}

/// The import batch already sealed into the original Home transition intent.
pub struct PrincipalRegistryMigrationPublication {
    batch: WorkerIntentBatch,
    kinds: RegistryKinds,
}

impl PrincipalRegistryMigrationPublication {
    pub fn publish<S: ApplicationSchema>(
        self,
        application: &GlobalQueryApplication<S>,
        request: &ExecutionRequest<'_, '_>,
        resuming: bool,
        may_initialize: bool,
    ) -> Result<(), PrincipalRegistryMigrationDenial> {
        use GlobalQueryInstallationDenial as Installation;
        use PrincipalRegistryMigrationDenial as Denial;
        let write = application
            .world()
            .admit_write(SubstrateWritePosture::Live)
            .map_err(|cause| Denial::Commit(Installation::InitialCommit(cause)))?;
        match write.read().rev().sequence().position() {
            0 if may_initialize => {}
            0 => return Err(Denial::DestinationMissing),
            1 if resuming => {
                let (mut installation, definition) = GlobalQueryInstallation::<S>::prepare()
                    .map_err(Denial::GlobalDefinition)?
                    .ok_or(Denial::InvalidRegistry)?;
                let mut expected =
                    GlobalRelationalWorld::memory(definition).map_err(|_| Denial::Preparation)?;
                installation
                    .bind_indexes(&mut expected)
                    .map_err(|cause| Denial::GlobalDefinition(Installation::Index(cause)))?;
                let expected_write = expected
                    .admit_write(SubstrateWritePosture::Live)
                    .map_err(|cause| Denial::Commit(Installation::InitialCommit(cause)))?;
                commit(expected_write, request, self.batch)?;
                let expected = expected.snapshot().map_err(|_| Denial::ReadRegistry)?;
                let actual = RegistryRows::read(&self.kinds, write.read().visibility(), request)?;
                let expected = RegistryRows::read(&self.kinds, expected.visibility(), request)?;
                return actual
                    .same_registry(&expected)
                    .then_some(())
                    .ok_or(Denial::DestinationHasRecords);
            }
            _ => return Err(Denial::DestinationHasRecords),
        }
        commit(write, request, self.batch)
    }
}

fn commit(
    write: worth_runtime_world::facade::GlobalRelationalWrite<'_>,
    request: &ExecutionRequest<'_, '_>,
    batch: WorkerIntentBatch,
) -> Result<(), PrincipalRegistryMigrationDenial> {
    use GlobalQueryInstallationDenial as Installation;
    use PrincipalRegistryMigrationDenial as Denial;
    write
        .commit(request, batch, request.allocation_policy())
        .map_err(|cause| Denial::Commit(Installation::InitialCommit(cause)))?
        .release()
        .map_err(|cause| Denial::Commit(Installation::InitialSnapshotRelease(cause)))?;
    Ok(())
}
