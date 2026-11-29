use crate::domain_computation::primary_graph::tests::inbound_admission::fixture::*;
use crate::domain_computation::primary_graph::tests::inbound_admission::schema::NotificationTarget;
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationRelationSeed;

pub fn installed_world_with_verifier(
    verifier: Arc<
        dyn worth_query_execution::facade::domain_computation::WorthQueryInboundOccurrenceVerifier,
    >,
) -> InboundWorld {
    worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test(|active_phase| {
        let phase = &active_phase;

        let declaration = InboundTestSchema::declaration().unwrap();
        let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
            "inbound_admission_test",
            1,
            0,
        ))
        .application_schema(declaration.clone())
        .validate()
        .unwrap();
        let admitted = WorthQueryInstallationAdmissionProfile::new("support", "configuration")
            .admit(package)
            .unwrap();
        let installation = WorthQueryExecutionRuntimeInstaller::new()
            .install(WorthQueryInstallationGeneration::initial(), [admitted])
            .unwrap();
        let (runtime, authority) = installation.into_parts();
        let schema = runtime
            .installed_packages()
            .bind_application_schema(declaration)
            .unwrap();
        let binding = schema
            .principal_binding(IdentityBinding::reference())
            .unwrap();
        let mut bootstrap = authority
            .prepare_primary_graph(
                &phase.bootstrap_for_test(),
                &runtime,
                &schema,
                product_world_resources_for_test(worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system()),
            )
            .unwrap();
        bootstrap
            .bind_principal(
                &binding,
                WorthQueryApplicationPrincipalKey::new("principal").unwrap(),
                1_u64,
                external_identity(),
                WorthQueryPrincipalMappingStatus::Enabled,
            )
            .unwrap();
        bootstrap
            .bind_entity(
                WorthQueryApplicationEntitySeed::new(
                    Target::reference(),
                    WorthQueryApplicationEntityKey::new("target").unwrap(),
                )
                .field(select_field::<_, _, _, String, _, _>(crate::domain_computation::primary_graph::tests::inbound_admission::schema::InboundModel, Target, crate::domain_computation::primary_graph::tests::inbound_admission::schema::TargetFacts, "TargetKey"), "target".to_owned()),
            )
            .unwrap();
        bootstrap
            .bind_relation(WorthQueryApplicationRelationSeed::new(
                NotificationTarget::reference(),
                "notification-target",
                WorthQueryApplicationEntityKey::new("principal").unwrap(),
                WorthQueryApplicationEntityKey::new("target").unwrap(),
            ))
            .unwrap();
        let invariant = bootstrap.retain_invariant_projection_authority();
        let application = bootstrap
            .publish_application_runtime(
                &phase.bootstrap_for_test(),
                runtime,
                authority,
                schema,
                worth_signal::facade::runtime::SignalConditionalEvaluationBudget::development(),
            )
            .unwrap();
        let operation = application
            .installed_schema()
            .installed_operation(NotifyOperation::reference())
            .unwrap();
        let verifier = application
            .install_inbound_occurrence_verifier(&operation, verifier)
            .unwrap();
        InboundWorld {
            application,
            invariant,
            verifier,
        }
    })
}
