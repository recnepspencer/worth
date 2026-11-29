use super::*;
use std::{
    pin::pin,
    task::Poll,
    time::{Duration, SystemTime},
};
use worth_harness::tooling::future_driver::poll_once;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::declaration::authentication::{
    WorthQueryExternalPrincipalIdentity, WorthQueryPrincipalMappingStatus,
};
use worth_query_host::facade::{admission::authenticated_principal as authentication, runtime::*};

worth_query_decl::facade::worth_query_authentication_method!(LocalMethod);
worth_query_decl::facade::worth_query_authentication_audience!(RequiredFeatureAudience);
worth_query_decl::facade::worth_query_principal_issuer!(RequiredFeatureInvalidLocalIssuer);

pub fn configuration() -> program::ExampleConfiguration {
    program::ExampleConfiguration {
        source: PlanarSourceRuntime::new(PlanarSourceAdjustmentHandler),
        topology: TopologyConfiguration {
            final_feature: planar_final_feature_runtime(),
            setup_calls: Arc::new(AtomicUsize::new(0)),
            invariant_calls: Arc::new(AtomicUsize::new(0)),
            invariant_probe: Arc::new(AtomicUsize::new(0)),
            invariant_read_observer: None,
            producer_authorization_denials: Arc::new(AtomicUsize::new(0)),
            producer_domain_denial: Arc::new(AtomicBool::new(false)),
        },
    }
}

#[allow(
    dead_code,
    reason = "The default-policy example and shared-service example compile this module independently"
)]
pub fn install<const ERASE: bool>(
    configuration: program::ExampleConfiguration,
    seeded: impl FnOnce(),
) -> Result<
    installation::WorthQueryProgramApplicationRuntime<ExampleSchema, ExampleProgram<ERASE>>,
    installation::WorthQueryApplicationPreparationDenial,
> {
    install_configured(configuration, build_identity(), limits(), seeded)
}

pub fn install_configured<const ERASE: bool>(
    configuration: program::ExampleConfiguration,
    build_identity: installation::ApplicationBuildIdentity,
    limits: installation::WorthQueryApplicationLimits,
    seeded: impl FnOnce(),
) -> Result<
    installation::WorthQueryProgramApplicationRuntime<ExampleSchema, ExampleProgram<ERASE>>,
    installation::WorthQueryApplicationPreparationDenial,
> {
    install_rings_configured(configuration, build_identity, limits, 0, seeded)
}

pub fn build_identity() -> installation::ApplicationBuildIdentity {
    installation::ApplicationBuildIdentity::parse("27120000-0000-4000-8000-000000000001").unwrap()
}

/// Seed the same reference application with additional isolated rings.
pub fn install_rings_configured<const ERASE: bool>(
    configuration: program::ExampleConfiguration,
    build_identity: installation::ApplicationBuildIdentity,
    limits: installation::WorthQueryApplicationLimits,
    extra_rings: usize,
    seeded: impl FnOnce(),
) -> Result<
    installation::WorthQueryProgramApplicationRuntime<ExampleSchema, ExampleProgram<ERASE>>,
    installation::WorthQueryApplicationPreparationDenial,
> {
    let program = ApplicationProgramAuthoring::<ExampleSchema, ExampleProgram<ERASE>>::begin()
        .with_schema(&<ExampleSchema as worth_query_decl::facade::application_schema::ApplicationSchema>::declaration().expect("the completed schema is valid"))
        .validated_program()
        .unwrap();
    installation::in_memory_program(
        program,
        <ExampleSchema as worth_query_decl::facade::application_schema::ApplicationSchema>::declaration().unwrap(),
        (configuration,),
        build_identity,
        limits,
        |_, graph, installed| {
            seeded();
            seed_graph(graph, installed, extra_rings)?;
            Ok(())
        },
    )
}
/// Actual bootstrap records shared by the Memory and Directory entrances.
pub fn seed_graph(
    graph: &mut primary_graph::WorthQueryPrimaryGraphBootstrap<ExampleSchema>,
    installed: &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<
        ExampleSchema,
    >,
    extra_rings: usize,
) -> Result<(), primary_graph::WorthQueryPrimaryGraphInstallationDenial> {
    let principal = installed
        .principal_binding(ConsumerPrincipalBinding::reference::<ExampleSchema>())
        .unwrap();
    graph.bind_principal(
        &principal,
        primary_graph::WorthQueryApplicationPrincipalKey::new("model-owner").unwrap(),
        1_u64,
        external_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for ring in 0..=extra_rings {
        let prefix = if ring == 0 {
            "anchor".to_owned()
        } else {
            format!("ring-{}", ring - 1)
        };
        for (name, x, y) in [("a", 1, 1), ("b", 10, 1), ("c", 1, 10)] {
            let key = format!("{prefix}-{name}");
            graph.bind_entity(
                primary_graph::WorthQueryApplicationEntitySeed::new(
                    Body::reference::<ExampleSchema>(),
                    entity_key(&key),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        worth_query_topology_entry::TopologyRecords,
                        worth_query_topology_entry::Body,
                        worth_query_topology_entry::PlanarPosition,
                        "BodyKey",
                    ),
                    key.clone(),
                )
                .field(
                    select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
                        worth_query_topology_entry::TopologyRecords,
                        worth_query_topology_entry::Body,
                        worth_query_topology_entry::Geometry,
                        "Length",
                    ),
                    length(y + 1),
                )
                .field(
                    select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(
                        worth_query_topology_entry::TopologyRecords,
                        worth_query_topology_entry::Body,
                        worth_query_topology_entry::PlanarPosition,
                        "PositionX",
                    ),
                    length(x),
                )
                .field(
                    select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
                        worth_query_topology_entry::TopologyRecords,
                        worth_query_topology_entry::Body,
                        worth_query_topology_entry::PlanarPosition,
                        "PositionY",
                    ),
                    length(y),
                ),
            )?;
            graph.bind_relation(primary_graph::WorthQueryApplicationRelationSeed::new(
                BodyEditor::reference::<ExampleSchema>(),
                format!("{key}-model-owner"),
                entity_key(&key),
                primary_graph::WorthQueryApplicationEntityKey::new("model-owner").unwrap(),
            ))?;
        }
        for (from, to) in [("a", "b"), ("b", "c"), ("c", "a")] {
            graph.bind_relation(primary_graph::WorthQueryApplicationRelationSeed::new(
                PlanarSuccessor::reference::<ExampleSchema>(),
                if ring == 0 {
                    format!("successor-{from}-{to}")
                } else {
                    format!("{prefix}-successor-{from}-{to}")
                },
                entity_key(&format!("{prefix}-{from}")),
                entity_key(&format!("{prefix}-{to}")),
            ))?;
        }
    }
    Ok(())
}
fn entity_key(key: &str) -> primary_graph::WorthQueryApplicationEntityKey<ExampleSchema, Body> {
    primary_graph::WorthQueryApplicationEntityKey::new(key).unwrap()
}
pub fn length(value: u64) -> worth_query_consumer_values::PositiveLength {
    worth_query_consumer_values::PositiveLength::new(value).unwrap()
}
pub fn limits() -> installation::WorthQueryApplicationLimits {
    let policy = worth_foundational::ExecutionRequestPolicy::new(
        worth_foundational::ExecutionPosture::Serial,
        worth_foundational::DeterminismContract::CanonicalBitwise,
        worth_foundational::ExecutionBudget::new(
            std::num::NonZeroUsize::MIN,
            None,
            Some(8_000_000),
        ),
    );
    limits_for_policy(policy)
}

pub fn limits_for_policy(
    policy: ExecutionRequestPolicy,
) -> installation::WorthQueryApplicationLimits {
    let world = WorthQueryProductWorldResources::install(
        RuntimeWorldBudgetInstallation {
            branches: RuntimeWorldBranchBudgetInstallation {
                live_product_branches: 4,
            },
            history: RuntimeWorldHistoryBudgetInstallation {
                retained_composite_commits: 32,
                history_metadata_bytes: 524_288,
            },
            observations: RuntimeWorldObservationBudgetInstallation {
                active_observations: 32,
            },
            publication: RuntimeWorldPublicationBudgetInstallation {
                active_publication_attempts: 4,
            },
            recovery: RuntimeWorldRecoveryBudgetInstallation {
                retained_product_unpublished_records: 4,
                retained_partial_metadata_bytes: 524_288,
            },
            retention: RuntimeWorldRetentionBudgetInstallation {
                unique_exact_component_pins: 64,
                in_flight_pin_acquisition_reservations: 16,
            },
            custody: RuntimeWorldCustodyBudgetInstallation {
                owner_created_component_custody_records: 16,
            },
        },
        worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system(),
        WorthQueryInvalidationResources::new(),
        policy,
    )
    .unwrap();
    installation::WorthQueryApplicationLimits::new(
        world,
        WorthQueryApplicationQueryResourceProfile::new(std::num::NonZeroUsize::new(32).unwrap()),
        primary_graph::SignalConditionalEvaluationBudget::development(),
    )
}

fn external_identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(RequiredFeatureInvalidLocalIssuer, "model-owner")
        .unwrap()
}
struct LocalIdentity;
impl authentication::WorthQueryAuthenticationAdapter for LocalIdentity {
    type Credential = ();
    fn configuration_identity(&self) -> &str {
        "required-feature-local-authentication"
    }
    fn validate<'a>(
        &'a self,
        _: (),
        _: &'a authentication::WorthQueryRequestScope,
    ) -> authentication::WorthQueryAuthenticationFuture<'a> {
        Box::pin(async {
            let now = SystemTime::now();
            authentication::WorthQueryValidatedExternalPrincipal::new(
                external_identity(),
                authentication::WorthQueryAuthenticationAudience::of(RequiredFeatureAudience),
                authentication::WorthQueryAuthenticationMethod::of(LocalMethod),
                now,
                now + Duration::from_secs(600),
                Vec::new(),
            )
            .map_err(|_| {
                authentication::WorthQueryAuthenticationAdapterFailure::new(
                    authentication::WorthQueryAuthenticationAdapterFailureKind::ProtocolViolation,
                )
            })
        })
    }
}
pub fn authenticate(
    application: &Application,
) -> (
    authentication::WorthQueryRequestScope,
    authentication::WorthQueryAuthenticatedExternalPrincipal<ExampleSchema>,
) {
    let cancellation = authentication::WorthQueryCancellationSource::new();
    let scope = authentication::WorthQueryRequestScope::new(None, cancellation.token(), worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system());
    let adapter = authentication::admit_authentication_adapter(
        application.installed_schema(),
        authentication::WorthQueryAuthenticationAdapterAdmission::new(
            authentication::WorthQueryAuthenticationAudience::of(RequiredFeatureAudience),
            authentication::WorthQueryAuthenticationMethod::of(LocalMethod), worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system()),
        LocalIdentity,
    )
    .unwrap();
    let principal = {
        let mut future = pin!(adapter.authenticate((), &scope));
        match poll_once(future.as_mut()) {
            Poll::Ready(result) => result.unwrap(),
            Poll::Pending => panic!("local authentication completes immediately"),
        }
    };
    (scope, principal)
}
