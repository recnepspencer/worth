//! Install the application-wide truth as part of the Home's service handoff.
use super::DirectoryHome;
use crate::application_home::home_config::GlobalInitialStateFn;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::application_installation::{
    GlobalQueryApplication, GlobalQueryInstallation, GlobalQueryInstallationDenial,
};
use worth_runtime_world::facade::GlobalRelationalWorld;

#[derive(Debug)]
pub enum GlobalHomeOpenDenial {
    MissingGlobalDeclaration,
    BlobCustodyUnreadable,
    Declaration(GlobalQueryInstallationDenial),
    Memory(worth_relational::facade::runtime::RelationalRuntimeConstructionDenial),
    Directory(worth_store_application::GlobalDirectoryOpenDenial),
}

worth_query_admission::query_denial_report!(
    GlobalHomeOpenDenial, "query.host.global.open",
    "The Home could not open its global records.",
    match {
        Self::MissingGlobalDeclaration => (InvalidInput),
        Self::BlobCustodyUnreadable => (Indeterminate),
        Self::Declaration(_) => (InvalidInput),
        Self::Memory(_) => (Defect),
        Self::Directory(_) => (Indeterminate),
    }
);

pub(super) fn memory<S: ApplicationSchema>(
    request: &ExecutionRequest<'_, '_>,
    seed: Option<GlobalInitialStateFn<'_, S>>,
    blob_custody: bool,
) -> Result<Option<GlobalQueryApplication<S>>, GlobalHomeOpenDenial> {
    use GlobalHomeOpenDenial as Denial;
    let Some((mut installation, definition)) =
        GlobalQueryInstallation::<S>::prepare_for_home(blob_custody)
            .map_err(Denial::Declaration)?
    else {
        return without_declaration(seed);
    };
    let mut world = GlobalRelationalWorld::memory(definition).map_err(Denial::Memory)?;
    installation
        .bind_indexes(&mut world)
        .map_err(|reason| Denial::Declaration(GlobalQueryInstallationDenial::Index(reason)))?;
    if let Some(seed) = seed {
        installation
            .initialize(&world, request, seed)
            .map_err(Denial::Declaration)?;
    }
    Ok(Some(GlobalQueryApplication::new(
        installation,
        Arc::new(world),
    )))
}

pub(super) fn directory<S: ApplicationSchema>(
    home: &mut DirectoryHome,
    request: &ExecutionRequest<'_, '_>,
    seed: Option<GlobalInitialStateFn<'_, S>>,
    blob_custody: bool,
) -> Result<Option<GlobalQueryApplication<S>>, GlobalHomeOpenDenial> {
    use GlobalHomeOpenDenial as Denial;
    let Some((mut installation, definition)) =
        GlobalQueryInstallation::<S>::prepare_for_home(blob_custody)
            .map_err(Denial::Declaration)?
    else {
        return without_declaration(seed);
    };
    let world = home
        .install_global_relational(definition, request, |world| {
            installation.bind_indexes(world)
        })
        .map_err(Denial::Directory)?;
    let journal = home
        .global_reachability_entries()
        .map_err(|_| Denial::BlobCustodyUnreadable)?;
    world
        .blob_staging()
        .readmit_journal(&journal)
        .map_err(|_| Denial::BlobCustodyUnreadable)?;
    if let Some(seed) = seed {
        installation
            .initialize(&world, request, seed)
            .map_err(Denial::Declaration)?;
    }
    Ok(Some(GlobalQueryApplication::new(installation, world)))
}

fn without_declaration<S>(
    seed: Option<GlobalInitialStateFn<'_, S>>,
) -> Result<Option<GlobalQueryApplication<S>>, GlobalHomeOpenDenial> {
    if seed.is_some() {
        return Err(GlobalHomeOpenDenial::MissingGlobalDeclaration);
    }
    Ok(None)
}
