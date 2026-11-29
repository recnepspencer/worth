//! Exclusive Native bootstrap finishes before Query service publication.
use super::*;
use crate::domain_computation::execution_runtime::{
    WorthQueryExecutionInstallationAuthority, WorthQueryExecutionRuntime,
};
use crate::domain_computation::primary_graph::{
    application_contribution::{
        conditional::PendingConditionalRegistry, WorthQueryInstalledApplicationProducerRegistry,
    },
    application_installation::program_admission::WorthQueryAdmittedProgramSupport,
    bootstrap::{BootstrapPublicationReservation, BootstrapPublicationStorage},
    program_occurrence::WorthQueryProgramActivationCell,
};
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;

pub(super) struct PreparedMemoryApplication<S: ApplicationSchemaComposition> {
    pub(super) graph: WorthQueryPrimaryGraphBootstrap<S>,
    pub(super) runtime: WorthQueryExecutionRuntime,
    pub(super) authority: WorthQueryExecutionInstallationAuthority,
    pub(super) installed: WorthQueryInstalledApplicationSchema<S>,
    pub(super) producers: WorthQueryInstalledApplicationProducerRegistry<S>,
    pub(super) conditionals: PendingConditionalRegistry<S>,
    pub(super) build_identity: worth_foundational::facade::ApplicationBuildIdentity,
    pub(super) conditional_budget: worth_signal::facade::runtime::SignalConditionalEvaluationBudget,
    pub(super) authorization_time_source:
        Option<crate::domain_computation::runtime_time::WorthQueryRuntimeClock>,
    pub(super) admitted_program_support: Option<WorthQueryAdmittedProgramSupport<S>>,
    pub(super) activation: WorthQueryProgramActivationCell,
}

#[inline(never)]
pub(super) fn prepare_native<Schema, Contributions>(
    phase: &super::super::super::WorthQueryBootstrapAdvancementPhase<'_>,
    declaration: ApplicationSchemaDeclaration<Schema>,
    configuration: <Contributions as WorthQueryApplicationContributionTuple<Schema>>::Configuration,
    build_identity: worth_foundational::facade::ApplicationBuildIdentity,
    limits: WorthQueryApplicationLimits,
    initial_state: impl FnOnce(
        &super::super::super::WorthQueryBootstrapAdvancementPhase<'_>,
        &mut WorthQueryPrimaryGraphBootstrap<Schema>,
        &WorthQueryInstalledApplicationSchema<Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>,
    authorization_time_source: Option<
        crate::domain_computation::runtime_time::WorthQueryRuntimeClock,
    >,
    program_admission: Option<WorthQueryProgramAdmissionStep<'_, Schema>>,
) -> Result<
    BootstrapPublicationStorage<PreparedMemoryApplication<Schema>>,
    WorthQueryApplicationPreparationDenial,
>
where
    Schema: ApplicationSchemaComposition,
    Contributions: WorthQueryApplicationContributionTuple<Schema>,
{
    use WorthQueryApplicationPreparationDenial as Denial;
    let execution = phase.execution_request();
    let super::super::prepared_meaning::PreparedInstalledMeaning {
        runtime,
        authority,
        installed,
        admitted_program_support,
        configured,
    } = super::super::prepared_meaning::prepare::<Schema, Contributions>(
        declaration,
        configuration,
        &limits,
        program_admission,
    )?;
    let (
        invariants,
        super::super::super::application_contribution::PreparedApplicationRuntimeContributions {
            handlers,
            producers,
            conditionals,
            resources,
            managed_indexes,
            readings,
        },
        activation,
    ) = super::super::contribution_preparation::prepare(
        configured,
        &runtime,
        &installed,
        &admitted_program_support,
    )?;
    let mut relational_builder = worth_relational::facade::runtime::RelationalRuntimeApi::builder()
        .profile(limits.profile.relational_profile());
    if let Some(publication) = limits
        .profile
        .publication_override(limits.maximum_publication_records)
    {
        relational_builder = relational_builder.publication(publication);
    }
    let relational_runtime = relational_builder
        .build()
        .map_err(|cause| Denial::Graph(cause.into()))?;
    let mut graph = authority
        .prepare_native_graph(phase, &runtime, &installed, relational_runtime, invariants)
        .map_err(Denial::Graph)?;
    let producers = producers
        .seal_with_support(
            build_identity,
            graph.resource_support_ref(),
            runtime.installed_packages(),
        )
        .map_err(|refused| Denial::Contributions(refused.into_cause()))?;
    super::super::source_scope_ownership::seal(
        &graph.graph.layout,
        &mut graph.graph.application_publication,
        &producers,
    )
    .map_err(Denial::Graph)?;
    let signal_policy = limits.signal_policy();
    let mut graph = graph
        .into_bootstrap(&runtime, &installed, limits.world)
        .map_err(Denial::Graph)?;
    graph.bridge_policy = limits.bridge_policy;
    graph.signal_policy = Some(signal_policy);
    graph.mutation_handlers = handlers;
    graph.resources = resources;
    graph.managed_indexes = managed_indexes;
    graph.graph.install_readings(readings);
    graph.program_activation = admitted_program_support
        .as_ref()
        .map(|_| activation.clone());
    let layout = graph.graph.retain_layout();
    super::super::source_scope_ownership::seal(
        &layout,
        graph.graph.application_publication_mut(),
        &producers,
    )
    .map_err(Denial::Graph)?;
    let storage = BootstrapPublicationReservation::prepare(&execution).map_err(Denial::Graph)?;
    if let Some(support) = &admitted_program_support {
        graph.program_activation_seed = Some(
            super::super::super::bootstrap::WorthQueryProgramActivationSeed::for_initial_program(
                &support.initial_revision,
                activation.clone(),
            ),
        );
    }
    graph.stamp_seed_admission(
        match authorization_time_source.as_ref() {
            Some(source) => source.admission_timestamp(),
            None => crate::domain_computation::runtime_time::WorthQueryRuntimeClock::system()
                .admission_timestamp(),
        }
        .ok(),
    );
    initial_state(phase, &mut graph, &installed).map_err(Denial::InitialState)?;
    Ok(storage.fill(PreparedMemoryApplication {
        graph,
        runtime,
        authority,
        installed,
        producers,
        conditionals,
        build_identity,
        conditional_budget: limits.conditionals,
        authorization_time_source,
        admitted_program_support,
        activation,
    }))
}
