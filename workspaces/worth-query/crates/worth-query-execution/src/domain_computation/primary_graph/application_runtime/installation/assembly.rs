use super::super::mutation_partition::ApplicationMutationPartitions;
use super::PublishedApplicationGraph;
use crate::domain_computation::authorization::WorthQueryInstalledAuthorizationRegistry;
use crate::domain_computation::authorization::WorthQueryRuntimeClock;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphInstallationDenial;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphInstallationDenialKind;
use crate::equality_type_id::EqualityTypeId as TypeId;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_installation::facade::WorthQueryInstalledApplicationSchema;
pub(super) fn assemble_application_runtime<Schema>(
    phase: &crate::domain_computation::primary_graph::WorthQueryBootstrapAdvancementPhase<'_>,
    mut graph: PublishedApplicationGraph<
        crate::domain_computation::primary_graph::managed_bridge::WorthQueryInstalledApplicationBridge,
    >,
    installed_schema: WorthQueryInstalledApplicationSchema<Schema>,
    authorization: WorthQueryInstalledAuthorizationRegistry,
    authorization_clock: WorthQueryRuntimeClock,
    conditional_operations:
        crate::domain_computation::primary_graph::conditional_operation::WorthQueryConditionalOperationRegistry<Schema>,
    mutation_handlers: crate::domain_computation::primary_graph::handler::InstalledMutationHandlerRegistry<Schema>,
    mutation_projection: crate::domain_computation::primary_graph::WorthQueryApplicationInvariantProjectionAuthority<Schema>,
    output_producer_routes:
        crate::domain_computation::primary_graph::application_contribution::WorthQueryInstalledOutputProducerRoutes,
    output_readiness_routes:
        crate::domain_computation::primary_graph::application_contribution::WorthQueryInstalledOutputReadinessRoutes,
) -> Result<
    WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    WorthQueryPrimaryGraphInstallationDenial,
>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
{
    let execution = phase.execution_request();
    let mutation_partitions = graph
        .primary_provider
        .graph_ref()
        .with_runtime(&execution, |native| {
            ApplicationMutationPartitions::readmit(native, &execution)
        })
        .map_err(super::super::super::bootstrap::request_read_denial::read)?;
    if !graph
        .product_world_resources
        .admission_clock()
        .same_clock(authorization_clock.admission_clock())
    {
        return Err(WorthQueryPrimaryGraphInstallationDenial::new(
            WorthQueryPrimaryGraphInstallationDenialKind::AdmissionClockMismatch,
            "Product World and admission require the same monotonic clock",
        ));
    }
    super::capability_calendar::admit_capability_calendar(&authorization, &authorization_clock)?;
    let product_runtime = crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime::install(
        graph.primary_provider.graph_ref().prepare_product_source(&phase.execution_request(), &graph.relational_branch_identity)
            .map_err(|denial| WorthQueryPrimaryGraphInstallationDenial::new(
                WorthQueryPrimaryGraphInstallationDenialKind::RelationalSchemaRejected,
                format!("Product source admission: {denial:?}"),
            ))?,
        &mut *graph.bridge.conditional_lifecycle().map_err(|cause|WorthQueryPrimaryGraphInstallationDenial::new(
            WorthQueryPrimaryGraphInstallationDenialKind::RuntimeBridgeRejected,cause.detail()))?,
        graph.product_world_resources.clone(),
        graph.recovered_relational_authority.take(),
    ).map_err(|denial| WorthQueryPrimaryGraphInstallationDenial::new(
        WorthQueryPrimaryGraphInstallationDenialKind::RuntimeBridgeRejected,
        denial.detail(),
    ))?;
    let cleanup_root=match graph.bridge.conditional_operations() {
        crate::domain_computation::primary_graph::managed_bridge::conditional_owner::ConditionalOwner::Memory(owner)=>owner,
        crate::domain_computation::primary_graph::managed_bridge::conditional_owner::ConditionalOwner::Authored(_)
        |crate::domain_computation::primary_graph::managed_bridge::conditional_owner::ConditionalOwner::Stopped=>return Err(WorthQueryPrimaryGraphInstallationDenial::new(
            WorthQueryPrimaryGraphInstallationDenialKind::RuntimeBridgeRejected,"standalone installation requires its actual memory owner")),
    };
    let conditional_cleanup_owner =
        super::super::conditional_cleanup::OwnedConditionalCleanup::new(cleanup_root);
    Ok(assemble_application_runtime_with_product(
        graph,
        installed_schema,
        authorization,
        authorization_clock,
        conditional_operations,
        mutation_handlers,
        mutation_projection,
        output_producer_routes,
        output_readiness_routes,
        product_runtime,
        Some(conditional_cleanup_owner),
        mutation_partitions,
    ))
}

pub(super) fn assemble_application_runtime_with_product<Schema>(
    graph: PublishedApplicationGraph<crate::domain_computation::primary_graph::managed_bridge::WorthQueryInstalledApplicationBridge>,
    installed_schema: WorthQueryInstalledApplicationSchema<Schema>,
    authorization: WorthQueryInstalledAuthorizationRegistry,
    authorization_clock: WorthQueryRuntimeClock,
    conditional_operations: crate::domain_computation::primary_graph::conditional_operation::WorthQueryConditionalOperationRegistry<Schema>,
    mutation_handlers: crate::domain_computation::primary_graph::handler::InstalledMutationHandlerRegistry<Schema>,
    mutation_projection: crate::domain_computation::primary_graph::WorthQueryApplicationInvariantProjectionAuthority<Schema>,
    output_producer_routes: crate::domain_computation::primary_graph::application_contribution::WorthQueryInstalledOutputProducerRoutes,
    output_readiness_routes: crate::domain_computation::primary_graph::application_contribution::WorthQueryInstalledOutputReadinessRoutes,
    product_runtime: crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    conditional_cleanup_owner: Option<super::super::conditional_cleanup::OwnedConditionalCleanup>,
    mutation_partitions: ApplicationMutationPartitions,
) -> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: worth_query_installation::facade::ApplicationSchema,
{
    graph
        .primary_provider
        .install_world_history(&product_runtime);
    let runtime_authority = graph.runtime.authority_identity();
    let schema_binding = installed_schema.binding_identity();
    let application_readiness_schema_token = format!(
        "{}:{}:{}",
        schema_binding.generation(),
        schema_binding.package_identity().render_hex(),
        schema_binding.schema_identity().render_hex(),
    );
    let granular_invalidation = crate::domain_computation::primary_graph::WorthQueryGranularInvalidationInstallation::new(schema_binding.clone(), graph.primary_provider.graph_ref().clone(), crate::domain_computation::execution_runtime::product_world::WorthQueryProductSharedRoot::new(
            product_runtime.clone(),
            graph.bridge.conditional_operations(),
        ));
    let program_required_bindings = installed_schema
        .installed_mutation_binding_inventory()
        .filter(|binding| binding.requires_application_program())
        .map(|binding| TypeId::from(binding.binding_type()))
        .collect();
    let program_required_operations = installed_schema
        .installed_mutation_binding_inventory()
        .filter(|binding| binding.requires_application_program())
        .map(|binding| TypeId::from(binding.operation_type()))
        .collect();
    let workflow_guarded_operations = installed_schema
        .installed_mutation_binding_inventory()
        .filter(|binding| binding.requires_workflow_authority())
        .map(|binding| TypeId::from(binding.operation_type()))
        .collect();
    // One clock, shared. The registry hands it back to any handle that needs to
    // re-check its own deadline, which is why no recovery transition takes a
    // clock argument (R8.31).
    let authorization_clock = std::sync::Arc::new(authorization_clock);
    let inbound_custody =
        crate::domain_computation::application_aftermath::WorthQueryInboundCustody::new(
            worth_execution::MonotonicClock::from_sampler(authorization_clock.sampler().clone()),
        );
    let dispatch_journal = std::sync::Arc::new(crate::domain_computation::application_aftermath::dispatch_journal::WorthQueryDispatchJournal::process_local());
    let dispatch_journal_port: std::sync::Arc<
        dyn worth_query_execution_runtime::facade::ports::RecoveryDispatchJournalPort,
    > = std::sync::Arc::clone(&dispatch_journal)
        as std::sync::Arc<
            dyn worth_query_execution_runtime::facade::ports::RecoveryDispatchJournalPort,
        >;
    let recovery_handles = std::sync::Arc::new(
        crate::domain_computation::managed_run::WorthQueryRecoveryHandleRegistry::for_runtime(
            runtime_authority,
            std::sync::Arc::clone(&authorization_clock),
            std::sync::Arc::downgrade(&dispatch_journal_port),
        ),
    );
    let installed_operations = installed_schema.installed_view().retain_operation_catalog();
    let conditional_routes = std::sync::Arc::new(
        super::super::conditional_cleanup::ConditionalRoutes::new(conditional_operations),
    );
    let conditional_admission_port = std::sync::Arc::downgrade(&conditional_routes)
        as std::sync::Weak<
            dyn worth_query_execution_query::facade::ports::ConditionalDefinitionAdmissionPort,
        >;
    let conditional_cleanup = super::super::conditional_cleanup::ConditionalRuntimeCleanup::new(
        conditional_cleanup_owner,
        conditional_routes,
    );
    WorthQueryPrimaryGraphApplicationRuntime {
        emergency_elevation_audit: Default::default(),
        inbound_mutations: Default::default(),
        conditional_cleanup,
        inner: super::super::WorthQueryPrimaryGraphApplicationRuntimeInner::new(
            super::super::WorthQueryPrimaryGraphApplicationRuntimeFields {
                installed_schema,
                mutation_handlers,
                mutation_projection,
                installed_producers: Default::default(),
                post_conditional_teardown: Default::default(),
                output_teardown: Default::default(),
                workflow_teardown: Default::default(),
                conditional_admission_port,
                program_required_bindings,
                program_required_operations,
                workflow_guarded_operations,
                program_support: None,
                installed_conditionals: Default::default(),
                managed_indexes: Default::default(),
                reviewed_query_work: Default::default(),
                signing_owners: Default::default(),
                execution_owner: Some(graph.runtime),
                application_readiness_schema_token,
                publication: graph.publication,
                checkpoint_restore_work: graph.checkpoint_restore_work,
                authorization: std::sync::Arc::new(authorization),
                authorization_clock,
                relational_branch_identity: graph.relational_branch_identity,
                bridge: graph.bridge,
                product_runtime,
                recovered_program_source_delivery: Default::default(),
                basis_leases: Default::default(),
                granular_invalidation,
                primary_provider: super::super::super::provider::PrimaryProviderCustody::new(graph.primary_provider),
                graph_participation: Some(worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::home_retirement::PrimaryGraphParticipationCustody::new(graph.primary_graph_authority)),
                observed_source_meanings: Some(crate::domain_computation::primary_graph::application_query::observed_source::source_identity::WorthQueryObservedSourceMeaningRegistry::new(
                        runtime_authority,
                    )),
                aftermath: worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::aftermath_state::ApplicationAftermathState {
                    next_external_dispatch_attempt: std::sync::atomic::AtomicU64::new(1),
                    external_effect_transport: std::sync::OnceLock::new(),
                    inbound_verifiers: std::sync::Mutex::new(std::collections::BTreeMap::new()),
                    inbound_custody: std::sync::Arc::new(std::sync::Mutex::new(inbound_custody)),
                    transport_completion_custody: std::sync::Mutex::new(Default::default()),
                    inbound_maintenance_turn: std::sync::atomic::AtomicU64::new(0),
                    dispatch_journal,
                    recovery_handles,
                },
                outputs: worth_query_execution_query::facade::domain_computation::primary_graph::application_runtime::outputs_state::ApplicationOutputState {
                    output_producer_routes,
                    output_readiness_routes,
                    next_output_producer_attempt: std::sync::atomic::AtomicU64::new(1),
                    output_demands: Default::default(),
                    recovered_outputs: Default::default(),
                },
                mutation_partitions,
                workflow_coverage: Default::default(),
                installed_operations,
            },
        ),
    }
}
