//! Install the proof's declared application rule and seed its authorized account.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::accounting_rule::AccountingRule;
use crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::accounting_rule::HookAccounting;
use crate::domain_computation::primary_graph::tests::application_attempt::checked_invariant_hooks::schema::*;
use worth_query_execution::facade::domain_computation::WorthQueryExecutionRuntimeInstaller;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationEntityKey;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationEntitySeed;
use worth_query_execution::facade::application_invariants::WorthQueryApplicationInvariantFactories;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationInvariantProjectionAuthority;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationPrincipalKey;
use worth_query_execution::facade::domain_computation::WorthQueryApplicationRelationSeed;
use worth_query_execution::facade::domain_computation::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::application_contribution::request_execution::advancement::with_advancement_for_test;
use worth_query_declaration::facade::application_schema::*;
use worth_query_declaration::facade::authentication::*;
use worth_query_installation::facade::*;

worth_query_declaration::worth_query_principal_issuer!(IssuerExampleIssuer);

pub struct World {
    pub application: WorthQueryPrimaryGraphApplicationRuntime<HookSchema>,
    pub binding: WorthQueryInstalledPrincipalBinding<
        HookSchema,
        IdentityBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    >,
    pub invariant: WorthQueryApplicationInvariantProjectionAuthority<HookSchema>,
}

pub fn install<const CHECKED: bool>(rule: AccountingRule<CHECKED>) -> World {
    with_advancement_for_test(|phase| {
        let declaration = HookSchema::declaration().unwrap();
        let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
            "hook_accounting_test",
            1,
            0,
        ))
        .application_schema(declaration.clone())
        .validate()
        .unwrap();
        let admitted = WorthQueryInstallationAdmissionProfile::new("support", "configuration")
            .admit(package)
            .unwrap();
        let (runtime, authority) = WorthQueryExecutionRuntimeInstaller::new()
            .install(WorthQueryInstallationGeneration::initial(), [admitted])
            .unwrap()
            .into_parts();
        let schema = runtime
            .installed_packages()
            .bind_application_schema(declaration)
            .unwrap();
        let binding = schema
            .principal_binding(IdentityBinding::reference())
            .unwrap();
        let invariant = schema
            .installed_invariant(
                HookAccounting::reference(),
                ApplicationInvariantExecutionPoint::CommitBoundary,
            )
            .unwrap();
        let mut factories = WorthQueryApplicationInvariantFactories::for_installed_schema(&schema);
        factories.bind(&invariant, move |_| Ok(rule)).unwrap();
        let mut bootstrap = authority.prepare_primary_graph_with_relational_runtime_and_invariants_for_test(
            &phase.bootstrap_for_test(), &runtime, &schema,
            worth_relational::facade::runtime::RelationalRuntimeApi::builder().build().expect("valid native runtime configuration"),
            worth_query_execution::court_doors_for_test::domain_computation::execution_runtime::product_world::resources::product_world_resources_for_test(worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system()), factories,
        ).unwrap();
        bootstrap
            .bind_principal(
                &binding,
                WorthQueryApplicationPrincipalKey::new("principal-0").unwrap(),
                1,
                WorthQueryExternalPrincipalIdentity::new(IssuerExampleIssuer, "alice").unwrap(),
                WorthQueryPrincipalMappingStatus::Enabled,
            )
            .unwrap();
        bootstrap
            .bind_entity(
                WorthQueryApplicationEntitySeed::new(
                    Account::reference(),
                    WorthQueryApplicationEntityKey::new("account-1").unwrap(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        HookSchemaRecords,
                        Account,
                        AccountPolicy,
                        "AccountIdentity",
                    ),
                    "account-1".to_owned(),
                )
                .field(
                    select_field::<_, _, _, String, _, _>(
                        HookSchemaRecords,
                        Account,
                        AccountPolicy,
                        "AccountStatus",
                    ),
                    "open".to_owned(),
                ),
            )
            .unwrap();
        bootstrap
            .bind_relation(WorthQueryApplicationRelationSeed::new(
                AccountOwner::reference(),
                "owner-1",
                WorthQueryApplicationEntityKey::new("principal-0").unwrap(),
                WorthQueryApplicationEntityKey::new("account-1").unwrap(),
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
        World {
            application,
            binding,
            invariant,
        }
    })
}
