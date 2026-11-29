use std::sync::Arc;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::application_installation::ApplicationBuildIdentity;

use worth_query_host::facade::admission;
use worth_query_host::facade::application_installation;
use worth_query_host::facade::declaration;
use worth_query_host::facade::domain;
use worth_query_host::facade::primary_graph;
use worth_query_host::facade::runtime;

use super::adapters::ClockController;
use super::adapters::ClockSource;
use super::adapters::IdentityAdapter;
use super::conditional_contribution::InstalledTemporalConditional;
use super::conditional_contribution::TemporalConditional;
use super::conditional_contribution::TemporalContributionConfiguration;
use super::program;
use super::program::TemporalExampleProgram;
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(ExampleMethod);
worth_query_decl::facade::worth_query_authentication_audience!(HostAudience);
worth_query_decl::facade::worth_query_principal_issuer!(IssuerExampleIssuer);

pub struct ExampleApplication {
    pub runtime: application_installation::WorthQueryProgramApplicationRuntime<
        TemporalHostSchema,
        TemporalExampleProgram,
    >,
    pub conditional: Arc<InstalledTemporalConditional>,
    pub clock_control: ClockController,
}

impl ExampleApplication {
    pub fn publish(gate: &str) -> Self {
        Self::publish_completing(gate, "completed")
    }

    /// Publishes with the lifecycle the conditional re-entry writes on
    /// completion.
    pub fn publish_completing(gate: &str, completed_lifecycle: &str) -> Self {
        let declaration = TemporalHostSchema::declaration().expect("the example schema is valid");
        let (clock_source, clock_control) = ClockSource::due();
        let runtime = application_installation::in_memory_program(
            program::validated_program(),
            declaration,
            (TemporalContributionConfiguration {
                completed_lifecycle: completed_lifecycle.to_owned(),
                ..TemporalContributionConfiguration::new(clock_source)
            },),
            ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID"))
                .expect("embedded application build identity"),
            example_limits(None),
            |_phase, graph, installed| {
                let principal_binding = installed
                    .principal_binding(TemporalPrincipalBinding::reference())
                    .expect("the temporal principal binding must install");
                seed_graph(graph, &principal_binding, gate);
                Ok(())
            },
        )
        .expect("the validated temporal program must install");
        let conditional = runtime
            .conditional::<TemporalConditional>()
            .expect("the declared temporal conditional must install");
        Self {
            runtime,
            conditional,
            clock_control,
        }
    }
}

pub fn example_limits(
    execution_policy: Option<worth_foundational::ExecutionRequestPolicy>,
) -> application_installation::WorthQueryApplicationLimits {
    let world = product_world_resources();
    let world = match execution_policy {
        Some(policy) => world.with_execution_policy(policy),
        None => world,
    };
    application_installation::WorthQueryApplicationLimits::new(
        world,
        runtime::WorthQueryApplicationQueryResourceProfile::new(
            std::num::NonZeroUsize::new(128).expect("concurrent graph work is non-zero"),
        ),
        primary_graph::SignalConditionalEvaluationBudget::development(),
    )
}

pub fn admit_identity_adapter(
    schema: &domain::WorthQueryInstalledApplicationSchema<TemporalHostSchema>,
) -> admission::authenticated_principal::WorthQueryAdmittedAuthenticationAdapter<
    TemporalHostSchema,
    IdentityAdapter,
> {
    admission::authenticated_principal::admit_authentication_adapter(
        schema,
        admission::authenticated_principal::WorthQueryAuthenticationAdapterAdmission::new(
            admission::authenticated_principal::WorthQueryAuthenticationAudience::of(HostAudience),
            admission::authenticated_principal::WorthQueryAuthenticationMethod::of(ExampleMethod), worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system()),
        IdentityAdapter,
    )
    .expect("the example identity adapter must be admitted")
}

pub fn seed_graph(
    graph: &mut primary_graph::WorthQueryPrimaryGraphBootstrap<TemporalHostSchema>,
    principal_binding: &domain::WorthQueryInstalledPrincipalBinding<
        TemporalHostSchema,
        TemporalPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        declaration::application_schema::U64ApplicationValueBinding,
    >,
    gate: &str,
) {
    graph
        .bind_principal(
            principal_binding,
            primary_graph::WorthQueryApplicationPrincipalKey::new("product-example")
                .expect("the principal key is valid"),
            1_u64,
            declaration::authentication::WorthQueryExternalPrincipalIdentity::new(
                IssuerExampleIssuer,
                "product-example",
            )
            .expect("the external identity is valid"),
            declaration::authentication::WorthQueryPrincipalMappingStatus::Enabled,
        )
        .expect("the principal must seed");
    graph
        .bind_entity(
            primary_graph::WorthQueryApplicationEntitySeed::new(
                TemporalIntent::reference(),
                primary_graph::WorthQueryApplicationEntityKey::new("intent-row-1")
                    .expect("the row key is valid"),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentIdentityField",
                ),
                "intent-1".to_owned(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentRevisionField",
                ),
                1_u64,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentDueField",
                ),
                5_u64,
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentLifecycleField",
                ),
                "active".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentInputField",
                ),
                "payload".to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentGateField",
                ),
                gate.to_owned(),
            )
            .field(
                select_field::<_, _, _, String, _, _>(
                    TemporalModel,
                    TemporalIntent,
                    IntentFacts,
                    "IntentEffectField",
                ),
                "pending".to_owned(),
            ),
        )
        .expect("the intent must seed");
    graph
        .bind_relation(primary_graph::WorthQueryApplicationRelationSeed::new(
            TemporalIntentEditor::reference(),
            "intent-row-1-editor",
            primary_graph::WorthQueryApplicationEntityKey::new("intent-row-1").unwrap(),
            primary_graph::WorthQueryApplicationEntityKey::new("product-example").unwrap(),
        ))
        .expect("the seeded principal may edit the temporal intent");
}

pub fn product_world_resources() -> runtime::WorthQueryProductWorldResources {
    // Bounds this fixture World's serial request memory and deterministic work.
    let execution_policy = worth_foundational::ExecutionRequestPolicy::new(
        worth_foundational::ExecutionPosture::Serial,
        worth_foundational::DeterminismContract::CanonicalBitwise,
        worth_foundational::ExecutionBudget::new(
            std::num::NonZeroUsize::MIN,
            None,
            Some(8_000_000),
        ),
    );
    runtime::WorthQueryProductWorldResources::install(
        runtime::RuntimeWorldBudgetInstallation {
            branches: runtime::RuntimeWorldBranchBudgetInstallation {
                live_product_branches: 128,
            },
            history: runtime::RuntimeWorldHistoryBudgetInstallation {
                retained_composite_commits: 1_024,
                history_metadata_bytes: 16 * 1024 * 1024,
            },
            observations: runtime::RuntimeWorldObservationBudgetInstallation {
                active_observations: 512,
            },
            publication: runtime::RuntimeWorldPublicationBudgetInstallation {
                active_publication_attempts: 128,
            },
            recovery: runtime::RuntimeWorldRecoveryBudgetInstallation {
                retained_product_unpublished_records: 128,
                retained_partial_metadata_bytes: 16 * 1024 * 1024,
            },
            retention: runtime::RuntimeWorldRetentionBudgetInstallation {
                unique_exact_component_pins: 1_024,
                in_flight_pin_acquisition_reservations: 256,
            },
            custody: runtime::RuntimeWorldCustodyBudgetInstallation {
                owner_created_component_custody_records: 256,
            },
        },
        worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system(),
        worth_query_execution::facade::runtime::WorthQueryInvalidationResources::new(),
        execution_policy,
    )
    .expect("the example World resources are valid")
}
