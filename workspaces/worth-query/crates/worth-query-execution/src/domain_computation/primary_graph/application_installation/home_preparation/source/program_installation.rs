//! Compile configured producers and conditional providers once before Signal admission.
use super::super::*;
use super::assembly;
use super::{authored_bindings::QueryHomeAuthoredBindings, program_state::HomeServingProgramState};
use crate::domain_computation::primary_graph::{
    application_contribution::*, application_runtime::installation::home_attachment,
};
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::ApplicationOutputLineageInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_runtime_bridge::facade::{
    BridgeConditionalRuntimeBuilder, RuntimeBridge, RuntimeBridgeRelationalSource,
};
pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) struct HomeServingProgramPreparation<
    Schema: ApplicationSchemaComposition,
    Program,
> {
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) state:
        HomeServingProgramState<Schema, Program>,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) bootstrap:
        WorthQueryPrimaryGraphBootstrap<Schema>,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) services:
        home_attachment::HomeApplicationServices<Schema>,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) ordinary:
        RuntimeBridge,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) installation:
        worth_proof::BridgeProgramInstallationBinding,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) producers:
        WorthQueryInstalledApplicationProducerRegistry<Schema>,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) conditionals:
        WorthQueryInstalledApplicationConditionalRegistry<Schema>,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) producer_routes:
        WorthQueryInstalledOutputProducerRoutes,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) operations: crate::domain_computation::primary_graph::conditional_operation::lifecycle::WorthQueryConditionalOperationRegistry<Schema>,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) definition_routes: crate::domain_computation::primary_graph::conditional_operation::definition_declarations::ConditionalDefinitionDeclarations,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) readiness_routes:
        WorthQueryInstalledOutputReadinessRoutes,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) source_scope_ownership:
        Option<super::super::super::source_scope_ownership::PreparedSourceScopeOwnership>,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) metadata_readmission_authority:
        Option<worth_relational::facade::durability::HomeReadmissionMetadataAuthority>,
}
pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) struct HomeSignalProgramParts<
    Schema: ApplicationSchemaComposition,
    Program,
> {
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) prepared:
        HomeServingProgramPreparation<Schema, Program>,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) builder:
        Box<BridgeConditionalRuntimeBuilder>,
    pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) bindings:
        QueryHomeAuthoredBindings,
}
pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) fn prepare<
    Schema: ApplicationSchemaComposition,
    Program,
>(
    phase: &super::super::super::super::WorthQueryBootstrapAdvancementPhase<'_>,
    state: Box<HomeApplicationState<Schema, Program>>,
    schema: Box<InstalledNativeSchemaMeaning>,
    restore: Option<worth_relational::facade::durability::CheckpointRestoreWork>,
    source: RuntimeBridgeRelationalSource,
    ordinary: RuntimeBridge,
    seed: Option<super::super::super::super::bootstrap::WorthQueryProgramActivationSeed>,
    metadata_readmission_authority: Option<
        worth_relational::facade::durability::HomeReadmissionMetadataAuthority,
    >,
) -> Result<
    HomeSignalProgramParts<Schema, Program>,
    super::program_preparation_custody::QueryHomeSignalProgramPreparationRefused<Schema, Program>,
> {
    use super::program_preparation_custody::{
        NativeProgramInput, QueryHomeSignalProgramPreparationRefused,
    };
    let input = Box::new(NativeProgramInput {
        state,
        schema,
        restore,
        source,
        ordinary,
        seed,
        metadata_readmission_authority,
    });
    let owner = match super::admit_registered_source(
        &input.state,
        &input.schema,
        &input.source,
        &input.ordinary,
    ) {
        Ok(owner) => owner,
        Err(cause) => {
            return Err(QueryHomeSignalProgramPreparationRefused::native(
                input, cause,
            ))
        }
    };
    let NativeProgramInput {
        state,
        schema,
        restore,
        source,
        ordinary,
        seed,
        metadata_readmission_authority,
    } = *input;
    let schema = assembly::SignalBootstrapSchema {
        layout: schema.layout,
        source_initializer: schema.source_initializer,
        expected_invariant_inventory_digest: schema.expected_invariant_inventory_digest,
        receipt: Some(schema.receipt),
    };
    prepare_with_source(
        phase,
        *state,
        schema,
        restore,
        source,
        ordinary,
        seed,
        metadata_readmission_authority,
        owner,
    )
}

pub(in crate::domain_computation::primary_graph::application_installation::home_preparation) fn prepare_with_source<
    Schema: ApplicationSchemaComposition,
    Program,
>(
    phase: &super::super::super::super::WorthQueryBootstrapAdvancementPhase<'_>,
    state: HomeApplicationState<Schema, Program>,
    schema: assembly::SignalBootstrapSchema,
    restore: Option<worth_relational::facade::durability::CheckpointRestoreWork>,
    source: RuntimeBridgeRelationalSource,
    ordinary: RuntimeBridge,
    seed: Option<super::super::super::super::bootstrap::WorthQueryProgramActivationSeed>,
    metadata_readmission_authority: Option<
        worth_relational::facade::durability::HomeReadmissionMetadataAuthority,
    >,
    owner: worth_query_execution_lineage::facade::primary_graph::root::home_retirement::PrimaryGraphSourceCustody,
) -> Result<
    HomeSignalProgramParts<Schema, Program>,
    super::program_preparation_custody::QueryHomeSignalProgramPreparationRefused<Schema, Program>,
> {
    use super::program_preparation_custody::HomeProgramInstallationCustody;
    let (state, mut bootstrap) = assembly::prepare(state, schema, restore, owner);
    bootstrap.program_activation_seed = seed;
    let mut custody = HomeProgramInstallationCustody::from_meaning(
        state,
        bootstrap,
        source,
        ordinary,
        metadata_readmission_authority,
    );
    use super::program_preparation_denial::QueryHomeSignalProgramPreparationDenial as D;
    let result = (|| -> Result<(), D> {
        let ctx = &mut *custody;
        ctx.install_contributions(phase)?;
        ctx.prepare_services(phase)?;
        ctx.builder = Some(Box::new(
            BridgeConditionalRuntimeBuilder::with_signal_policy(
                ctx.ordinary.clone(),
                ctx.signal_policy(),
            )
            .map_err(|cause| D::Bridge(Box::new(cause)))?,
        ));
        ctx.install_temporal_bindings()?;
        let services = ctx.services.as_ref().expect("actual prepared services");
        let builder = ctx.builder.as_mut().expect("actual programme builder");
        if let Some(readings) = services.provider.graph_ref().readings() {
            readings
                .install_signal_readings(builder)
                .map_err(|cause| D::Bridge(Box::new(cause)))?;
        }
        let producers = ctx
            .producers
            .as_ref()
            .expect("original configured producers");
        ctx.producer_routes = Some(
            producers
                .install_signal_routes(builder)
                .map_err(D::PrimaryGraph)?,
        );
        ctx.definition_routes = Some(crate::domain_computation::primary_graph::conditional_operation::install_pending_definitions(
            std::mem::take(&mut ctx.definition_pending), builder, &services.participation)
            .map_err(|cause| D::Conditional(Box::new(cause)))?);
        ctx.readiness_routes = Some(
            install_output_readiness_routes(
                &ctx.readiness,
                builder,
                &services.participation,
                ctx.definition_routes
                    .as_mut()
                    .expect("actual installed definition owner"),
            )
            .map_err(|cause| D::Conditional(Box::new(cause)))?,
        );
        producers
            .validate_readiness_routes(
                ctx.readiness_routes
                    .as_ref()
                    .expect("actual readiness routes"),
            )
            .map_err(D::PrimaryGraph)?;
        {
            let mut lineage = services
                .provider
                .graph_ref()
                .output_lineage_ref()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            lineage.install_output_families(producers.output_family_bindings());
            lineage.install_owned_output_families(producers.source_scope_owned_families());
        }
        let services = ctx.services.as_mut().expect("actual prepared services");
        services.resources = std::mem::take(
            &mut ctx
                .bootstrap
                .as_mut()
                .expect("original bootstrap")
                .resources,
        )
        .install(
            &phase.execution_request(),
            Some(builder),
            services.provider.application_resource_support_ref(),
        )
        .map_err(D::PrimaryGraph)?;
        ctx.bindings = Some(
            QueryHomeAuthoredBindings::from_installed_program(builder, &phase.execution_request())
                .map_err(|cause| D::Authored(Box::new(cause)))?,
        );
        ctx.bindings
            .as_ref()
            .expect("actual fresh bindings")
            .admit_routes(
                ctx.producer_routes
                    .as_mut()
                    .expect("actual producer routes"),
                ctx.readiness_routes
                    .as_mut()
                    .expect("actual readiness routes"),
                ctx.definition_routes
                    .as_mut()
                    .expect("actual authored definition declarations"),
                ctx.operations.as_ref().expect("actual temporal routes"),
            )
            .map_err(|cause| D::Authored(Box::new(cause)))?;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(custody.finish()),
        Err(cause) => Err(custody.refuse(cause)),
    }
}
