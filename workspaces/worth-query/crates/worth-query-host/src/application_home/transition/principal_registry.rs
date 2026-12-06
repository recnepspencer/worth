//! Publish a frozen registry image before the successor branch contracts serve.
use super::{
    super::runtime::DirectoryHome, refusal::WorthQueryHomeProgramTransitionDenial as Denial,
};
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_installation::{
    GlobalQueryApplication, PreparedPrincipalRegistryMigration, PrincipalRegistryMigrationDenial,
    PrincipalRegistryMigrationPublication,
};

pub(super) struct RegistryImport<S> {
    pub(super) application: Arc<GlobalQueryApplication<S>>,
    pub(super) publication: PrincipalRegistryMigrationPublication,
}

impl<S: ApplicationSchema> RegistryImport<S> {
    pub(super) fn open(
        migration: PreparedPrincipalRegistryMigration<S>,
        home: &mut DirectoryHome,
        request: &ExecutionRequest<'_, '_>,
        resuming: bool,
    ) -> Result<Self, Denial> {
        let (definition, mut installation, publication) = migration.into_destination();
        let world = home
            .install_global_relational(definition, request, |world| {
                installation.bind_indexes(world)
            })
            .map_err(Denial::PrincipalRegistryDestination)?;
        if !resuming
            && world
                .snapshot()
                .map_err(|_| {
                    Denial::PrincipalRegistry(PrincipalRegistryMigrationDenial::ReadRegistry)
                })?
                .rev()
                .sequence()
                .position()
                != 0
        {
            return Err(Denial::PrincipalRegistry(
                PrincipalRegistryMigrationDenial::DestinationHasRecords,
            ));
        }
        Ok(Self {
            application: Arc::new(GlobalQueryApplication::new(installation, world)),
            publication,
        })
    }

    pub(super) fn publish(
        self,
        request: &ExecutionRequest<'_, '_>,
        resuming: bool,
        may_initialize: bool,
    ) -> Result<(), Denial> {
        self.publication
            .publish(self.application.as_ref(), request, resuming, may_initialize)
            .map_err(Denial::PrincipalRegistry)
    }
}
