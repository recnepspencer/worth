//! Install the global declaration without a branch or a product graph.
mod action;
mod authorization;
mod blobs;
mod cross_branch_custody;
mod cross_branch_disclosure;
mod cross_branch_reads;
mod initial_state;
mod migration;
mod registry;
mod row;
mod secret_rotation;
mod typed_read;
use super::WorthQueryApplicationPreparationDenial;
use crate::domain_computation::primary_graph::root::index_installation::install_primary_graph_indexes;
use crate::domain_computation::{
    authorization::WorthQueryInstalledAuthorizationRegistry,
    execution_runtime::WorthQueryExecutionRuntimeInstaller,
    primary_graph::WorthQueryPrimaryGraphLayout,
};
pub use action::{GlobalAction, GlobalActionBuilder, GlobalCommitReceipt};
pub use authorization::GlobalQueryDenial;
pub use initial_state::GlobalInitialState;
pub use migration::{
    PreparedPrincipalRegistryMigration, PrincipalRegistryKindTransfer, PrincipalRegistryMigration,
    PrincipalRegistryMigrationDenial, PrincipalRegistryMigrationPublication,
};
pub use registry::WorthQueryPrincipalRegistryRefusal;
pub use secret_rotation::{
    SecretRotationAuthorization, SecretRotationDenial, SecretRotationReport,
};
pub use typed_read::GlobalFieldRead;
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaDeclarationDenial,
};
use worth_query_installation::facade::{
    WorthQueryInstallationAdmissionProfile, WorthQueryInstallationGeneration,
    WorthQueryInstalledApplicationSchema, WorthQueryPortableDomainIdentity,
    WorthQueryPortableDomainPackage,
};
use worth_relational::facade::{
    runtime::{RelationalRuntimeApi, RelationalRuntimeDefinition},
    schema::RelationalSchemaRegistry,
};
use worth_runtime_world::facade::GlobalRelationalWorld;

pub struct GlobalQueryApplication<S> {
    installation: GlobalQueryInstallation<S>,
    world: std::sync::Arc<GlobalRelationalWorld>,
    blob_custody: std::sync::atomic::AtomicBool,
    /// Installed projections whose keys name global records.
    custody: cross_branch_custody::GlobalCustody,
}

impl<S> GlobalQueryApplication<S> {
    pub fn new(
        installation: GlobalQueryInstallation<S>,
        world: std::sync::Arc<GlobalRelationalWorld>,
    ) -> Self {
        Self {
            installation,
            world,
            blob_custody: std::sync::atomic::AtomicBool::new(false),
            custody: cross_branch_custody::GlobalCustody::default(),
        }
    }

    pub fn world(&self) -> &GlobalRelationalWorld {
        &self.world
    }
}

pub struct GlobalQueryInstallation<S> {
    pub(super) schema: WorthQueryInstalledApplicationSchema<S>,
    pub(super) layout: WorthQueryPrimaryGraphLayout,
    pub(super) authorization: WorthQueryInstalledAuthorizationRegistry,
}

#[derive(Debug)]
pub enum GlobalQueryInstallationDenial {
    Declaration(ApplicationSchemaDeclarationDenial),
    Installation(WorthQueryApplicationPreparationDenial),
    Layout(worth_query_execution_layout::facade::WorthQuerySchemaLayoutDenial),
    Authorization(crate::facade::primary_graph::WorthQueryOperationAuthorizationDenial),
    Index(String),
    InitialState(crate::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenial),
    InitialCommit(worth_runtime_world::facade::GlobalRelationalDenial),
    InitialSnapshotRelease(
        worth_relational::facade::branch::RelationalCommitResultSnapshotReleaseDenial,
    ),
}

impl<S: ApplicationSchema> GlobalQueryInstallation<S> {
    pub fn prepare(
    ) -> Result<Option<(Self, RelationalRuntimeDefinition)>, GlobalQueryInstallationDenial> {
        Self::prepare_for_home(false)
    }

    #[doc(hidden)]
    pub fn prepare_for_home(
        blob_custody: bool,
    ) -> Result<Option<(Self, RelationalRuntimeDefinition)>, GlobalQueryInstallationDenial> {
        use GlobalQueryInstallationDenial as Denial;
        use WorthQueryApplicationPreparationDenial as ApplicationDenial;
        let (declaration, declared_global) = match S::global_declaration().map_err(Denial::Declaration)? {
            Some(declaration) => (declaration, true),
            None if blob_custody => (
                worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationBuilder::<S>::for_schema()
                    .build()
                    .map_err(Denial::Declaration)?,
                false,
            ),
            None => return Ok(None),
        };
        if declaration.declares_secret_fields() || declaration.declares_blob_fields() {
            return Err(Denial::Declaration(
                ApplicationSchemaDeclarationDenial::InvalidRecord {
                    path: format!("{}.global_fragments", S::NAME),
                },
            ));
        }
        let schema = (|| {
            let package = WorthQueryPortableDomainPackage::new(
                WorthQueryPortableDomainIdentity::new(S::OWNER, S::MAJOR, S::MINOR),
            )
            .application_schema(declaration.clone())
            .validate()
            .map_err(ApplicationDenial::Package)?;
            let admitted = WorthQueryInstallationAdmissionProfile::new(
                "global-relational",
                "application-schema",
            )
            .admit(package)
            .map_err(ApplicationDenial::Admission)?;
            let (runtime, _authority) = WorthQueryExecutionRuntimeInstaller::new()
                .install(WorthQueryInstallationGeneration::initial(), [admitted])
                .map_err(ApplicationDenial::Runtime)?
                .into_parts();
            let packages = runtime.installed_packages();
            if declared_global {
                packages.bind_global_application_schema::<S>()
            } else {
                packages.bind_application_schema(declaration)
            }
            .map_err(ApplicationDenial::Schema)
        })()
        .map_err(Denial::Installation)?;
        let (layout, registry) = worth_query_execution_layout::facade::lowering::lower_layout(
            schema.installed_declaration(),
            schema.native_contracts(),
            &RelationalSchemaRegistry::new(),
            schema.value_bindings(),
        )
        .map_err(Denial::Layout)?;
        let authorization = WorthQueryInstalledAuthorizationRegistry::compile(&schema, &layout)
            .map_err(Denial::Authorization)?;
        Ok(Some((
            Self {
                schema,
                layout,
                authorization,
            },
            RelationalRuntimeApi::builder()
                .schema_registry(registry)
                .resolve(),
        )))
    }

    pub fn bind_indexes(&mut self, world: &mut GlobalRelationalWorld) -> Result<(), String> {
        install_primary_graph_indexes(&mut self.layout, |definition| {
            world.install_index(definition)
        })
    }
}

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    /// Supply application-wide identity to the ordinary branch runtime.
    pub fn bind_principal_source(
        &self,
        runtime: &crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<S>,
    ) {
        use worth_query_execution_query::facade::domain_computation::primary_graph::resolution::GlobalPrincipalSource;
        self.bind_blob_reference_lifecycle(runtime);
        let bindings = self
            .installation
            .layout
            .principal_bindings()
            .map(|(name, layout)| (name.to_owned(), layout.clone()))
            .collect();
        runtime
            .inner()
            .bind_global_principals(GlobalPrincipalSource::new(
                std::sync::Arc::downgrade(&self.world),
                bindings,
            ));
    }
}
