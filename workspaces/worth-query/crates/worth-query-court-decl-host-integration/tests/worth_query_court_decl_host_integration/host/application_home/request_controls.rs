//! Installed Home request controls at public preview, inspection and close entry points.
use worth_query_host::facade::WorthQueryHomeCloseOptions;
use super::*;
use fixture::schema::{
    ExternalIdentity, ExternalMapping, HomeRecords, MappingTarget, Principal, PrincipalIdentity,
};
use worth_execution::time::{ControlledTime, TimeSampler};
use worth_foundational::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};
use worth_query_decl::facade::{
    application_program::{
        ApplicationFeature, ApplicationFeatureInputLeaf, ApplicationFeatureSpec,
        ApplicationNoOutputGraph, ApplicationProgramAuthoring, ApplicationProgramDefinition,
        ApplicationProgramIdentity, ApplicationProgramOutputs, ApplicationRuleLeaf,
    },
    application_schema::{
        fragment::{self, FieldSelection, Fragment, NoBindings},
        ApplicationPrincipalBindingRef, ApplicationPrincipalBindingRequirements,
        ApplicationPrincipalIdentityRequirement, ApplicationPrincipalMappingIdentityRequirement,
        ApplicationPrincipalMappingStatusRequirement, ApplicationPrincipalTargetRequirement,
        ApplicationSchema, ApplicationSchemaComposition, ApplicationSchemaContribution,
        ApplicationSchemaContributionIdentity, ApplicationSchemaDeclaration,
        ApplicationSchemaDeclarationBuilder, ApplicationSchemaDeclarationDenial,
        U64ApplicationValueBinding,
    },
    authentication::{WorthQueryExternalPrincipalIdentity, WorthQueryPrincipalMappingStatus},
};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryRequestInterruption,
    application_contribution::{
        WorthQueryAdvancementDenial, WorthQueryApplicationContribution,
        WorthQueryApplicationContributionSetup, WorthQueryManagedComputationInterruption as Stop,
    },
    application_installation::{WorthQueryApplicationLimits, WorthQueryApplicationProgramRoster},
    primary_graph::{
        WorthQueryApplicationPrincipalKey, WorthQueryPrimaryGraphInstallationDenial,
        WorthQueryRuntimeClock,
    },
    PreviewMode, WorthQueryApplicationHomeLocation, WorthQueryApplicationHomeRequest,
    WorthQueryHomeClosePolicyRefused, WorthQueryPreviewForkDenial,
    WorthQueryRetainedStorageDiagnosticsDenial,
};

struct Schema;
struct Surface;
struct IdentityBinding;
struct ControlsProgram;
struct ControlsFeature;

worth_query_decl::facade::worth_query_principal_issuer!(ControlsIssuer);

impl Fragment for Schema {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "RequestControls";
    type Bindings = NoBindings;
    type Members = (Surface,);
}

impl ApplicationSchema for Schema {
    const OWNER: &'static str = "worth.query.home-request-controls";
    const NAME: &'static str = <Self as Fragment>::NAME;

    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        fragment::declare(Self)
    }
}

impl ApplicationSchemaComposition for Schema {
    type Contributions = (Surface,);
}

impl ApplicationSchemaContribution<Schema> for Surface {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("worth.query.home-request-controls.surface.v1");
    type Members = (HomeRecords, IdentityBinding);
}

type PrincipalBinding = ApplicationPrincipalBindingRef<
    Schema,
    IdentityBinding,
    ExternalMapping,
    Principal,
    u64,
    U64ApplicationValueBinding,
>;

impl IdentityBinding {
    fn reference() -> PrincipalBinding {
        ApplicationPrincipalBindingRef::from_requirements(
            "IdentityBinding",
            ApplicationPrincipalBindingRequirements {
                mapping_identity: ApplicationPrincipalMappingIdentityRequirement::from_field(
                    FieldSelection::<
                        HomeRecords,
                        ExternalMapping,
                        ExternalIdentity,
                        WorthQueryExternalPrincipalIdentity,
                    >::at("ExternalIdentityField"),
                ),
                mapping_status: ApplicationPrincipalMappingStatusRequirement::from_field(
                    FieldSelection::<
                        HomeRecords,
                        ExternalMapping,
                        ExternalIdentity,
                        WorthQueryPrincipalMappingStatus,
                    >::at("MappingStatusField"),
                ),
                target: ApplicationPrincipalTargetRequirement::from_relation(fragment::relation(
                    HomeRecords,
                    ExternalMapping,
                    MappingTarget,
                )),
                principal_identity: ApplicationPrincipalIdentityRequirement::from_field(
                    FieldSelection::<HomeRecords, Principal, PrincipalIdentity, u64>::at(
                        "PrincipalIdentityField",
                    ),
                ),
            },
        )
    }
}

impl fragment::Registration<Schema> for IdentityBinding {
    fn register(
        declaration: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(declaration.principal_binding(Self::reference()))
    }
}

impl WorthQueryApplicationContribution<Schema> for Surface {
    type Configuration = ();

    fn configure(
        _: (),
        _: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }
}

impl ApplicationFeature<Schema> for ControlsFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "worth.query.home-request-controls-feature.v1";
}

impl ApplicationProgramDefinition<Schema> for ControlsProgram {
    type Contributions = (Surface,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;

    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("worth.query.home-request-controls.v1");

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, ControlsFeature>().finish()]
    }
}

#[test]
fn directory_home_checks_captured_deadlines_and_retains_pre_cancelled_close() {
    let controlled = Arc::new(ControlledTime::at_unix_secs(42));
    let sampler = Arc::new(TimeSampler::new(controlled.clone()));
    let runtime_clock = WorthQueryRuntimeClock::new(sampler.clone());
    let policy = ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(std::num::NonZeroUsize::MIN, Some(16 << 20), Some(8_000_000)),
    );
    let limits =
        WorthQueryApplicationLimits::bounded_serial(runtime_clock.admission_clock().clone())
            .with_execution_policy(policy)
            .install()
            .unwrap();
    let declaration = Schema::declaration().unwrap();
    let program = ApplicationProgramAuthoring::<Schema, ControlsProgram>::begin()
        .with_schema(&declaration)
        .validated_program()
        .unwrap();
    let request = WorthQueryApplicationHomeRequest::new(
        WorthQueryApplicationHomeLocation::Directory(fixture::location()),
        program,
        WorthQueryApplicationProgramRoster::new(),
        declaration,
        ((),),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        limits,
        |_, graph, schema| {
            let binding = schema
                .principal_binding(IdentityBinding::reference())
                .unwrap();
            graph.bind_principal(
                &binding,
                WorthQueryApplicationPrincipalKey::new("request-controls-principal").unwrap(),
                1_u64,
                WorthQueryExternalPrincipalIdentity::new(ControlsIssuer, "subject").unwrap(),
                WorthQueryPrincipalMappingStatus::Enabled,
            )?;
            Ok(())
        },
    )
    .with_authorization_time_source(runtime_clock);
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request.open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap();
    let clock = home
        .primary_graph()
        .runtime_clock()
        .admission_clock()
        .clone();
    assert!(Arc::ptr_eq(clock.sampler(), &sampler));
    let cancellation = WorthQueryCancellationSource::new();
    let scope = WorthQueryRequestScope::new(
        Some(clock.now() + Duration::from_secs(5)),
        cancellation.token(),
        clock.clone(),
    );
    assert!(home.storage().inspect_retained_storage(&scope).is_ok());
    let counters = home.storage().capture_mvcc_counters(&scope, home.active_branch()).unwrap();
    assert!(home.storage().observe_mvcc_counters(&scope, &counters).is_ok());
    assert_directory_frontier_pin(&home, &execution);
    controlled.reboot_epoch();
    assert!(matches!(
        home.inspect_retained_storage_with_scope(&scope),
        Err(WorthQueryRetainedStorageDiagnosticsDenial::Advancement(
            WorthQueryAdvancementDenial::Interrupted(Stop::DeadlineExceeded)
        )),
    ));
    assert!(matches!(
        home.fork_preview_with_scope("timed out", PreviewMode::RelationalOnly, &scope),
        Err(WorthQueryPreviewForkDenial::Advancement(
            WorthQueryAdvancementDenial::Interrupted(Stop::DeadlineExceeded)
        )),
    ));
    cancellation.cancel();
    let cancelled = WorthQueryRequestScope::new(None, cancellation.token(), clock);
    assert!(matches!(
        home.fork_preview_with_scope("cancelled", PreviewMode::RelationalOnly, &cancelled),
        Err(WorthQueryPreviewForkDenial::Advancement(
            WorthQueryAdvancementDenial::Interrupted(Stop::Cancelled)
        )),
    ));
    assert!(matches!(
        home.inspect_retained_storage_with_scope(&cancelled),
        Err(WorthQueryRetainedStorageDiagnosticsDenial::Advancement(
            WorthQueryAdvancementDenial::Interrupted(Stop::Cancelled)
        )),
    ));
    let Err(WorthQueryHomeClosePolicyRefused::Interrupted {
        owner,
        cause: WorthQueryRequestInterruption::Cancelled,
    }) = home.close_with(WorthQueryHomeCloseOptions::in_scope(policy, &cancelled))
    else {
        panic!("cancelled close must return the serving Home");
    };
    let oversized = ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(std::num::NonZeroUsize::MIN, Some(32 << 20), Some(8_000_000)),
    );
    let Err(WorthQueryHomeClosePolicyRefused::Admission {
        owner,
        cause: worth_execution::LeaseDenial::MemoryLimitExceedsParent,
    }) = owner.close_with(oversized)
    else {
        panic!("close must refuse memory above the installed ceiling");
    };
    owner.close_with(policy).unwrap().reclaim();
}


fn assert_directory_frontier_pin(
    home: &worth_query_host::facade::WorthQueryApplicationHome<Schema, ControlsProgram>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) {
    use worth_query_host::facade::storage::{LeaseState, NestedDropPolicy, PinScope, PinSpec};

    let pins = home.storage().frontier_pins().expect("installed Store");
    let (pin, manifest) = pins
        .pin(
            execution,
            PinSpec {
                scope: PinScope::new(14),
                parent_pin: None,
                nested_drop_policy: NestedDropPolicy::RefuseIfPinnedByChild,
            },
        )
        .expect("funded pin");
    let page = pins
        .list(execution, None, std::num::NonZeroUsize::MIN)
        .unwrap();
    assert_eq!(page.pins(), &[pin]);
    assert_eq!(page.next_after(), Some(pin));
    assert_eq!(pins.read(execution, pin).unwrap(), manifest);
    let expired = pins.expire(execution, pin).expect("funded expiry");
    assert_eq!(expired.pin(), pin);
    assert_eq!(expired.state(), LeaseState::Expired);
    assert!(pins
        .list(execution, None, std::num::NonZeroUsize::MIN)
        .unwrap()
        .pins()
        .is_empty());
    assert!(pins.read(execution, pin).is_err());
}
