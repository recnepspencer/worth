pub use std::sync::Arc;
pub use worth_query_host::facade::application_installation::ApplicationBuildIdentity;
use worth_query_host::facade::declaration::application_schema::fragment::select_field;

pub use worth_query_host::facade::{
    application_contribution::{
        WorthQueryApplicationConditionalBinding, WorthQueryApplicationConditionalPackageContract,
        WorthQueryApplicationConditionalProducerAccess, WorthQueryApplicationContribution,
        WorthQueryApplicationContributionContracts, WorthQueryApplicationContributionSetup,
    },
    application_installation::{self, WorthQueryApplicationLimits},
    declaration::{
        application_program::{
            ApplicationArtifactDependency, ApplicationArtifactRetention,
            ApplicationArtifactSuccession, ApplicationDerivedArtifact, ApplicationFeature,
            ApplicationFeatureInputLeaf, ApplicationFeatureSpec, ApplicationLocalityGranule,
            ApplicationLocalityScope, ApplicationNoOutputGraph, ApplicationOutputPort,
            ApplicationProgramAuthoring, ApplicationProgramDefinition, ApplicationProgramIdentity,
            ApplicationProgramOutputs, ApplicationRootComposition, ApplicationRuleLeaf,
        },
        application_query::ApplicationQueryParameterSet,
        application_schema::ApplicationSchemaComposition,
    },
    domain, primary_graph, product, runtime,
};

pub use super::adapters::{
    block_on, ClockController, ClockSource, ContactCounters, CourtroomClock, IntentProjector,
    Invoker, Predicate, PrincipalSource,
};
pub use super::contract::{self, TemporalReadyNode};
pub use super::schema::current_read::TemporalIntentCurrentReadBinding;
pub use super::schema::*;
pub use super::world::{
    admit_identity_adapter, request_scope, resources::product_world_resources, seed::seed_graph,
};

pub struct TemporalInstallationProgram;
pub struct TemporalInstallationFeature;
pub struct TemporalArtifactOutput;
pub struct TemporalArtifactLocality;
pub struct TemporalArtifact;

impl ApplicationFeature<TemporalHostSchema> for TemporalInstallationFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "worth.query.host.temporal-installation-feature.v1";
}

impl ApplicationOutputPort<TemporalHostSchema, TemporalInstallationFeature>
    for TemporalArtifactOutput
{
    type Value = IntentQueryResultBinding;
    const IDENTITY: &'static str = "worth.query.host.temporal-artifact-output.v1";
}

impl ApplicationLocalityScope for TemporalArtifactLocality {
    const IDENTITY: &'static str = "worth.query.host.temporal-artifact-locality.v1";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Partition;
}

impl ApplicationDerivedArtifact<TemporalHostSchema, TemporalInstallationFeature>
    for TemporalArtifact
{
    type Output = TemporalArtifactOutput;
    type Locality = TemporalArtifactLocality;
    const IDENTITY: &'static str = "worth.query.host.temporal-artifact.v1";
    const RETENTION: ApplicationArtifactRetention = ApplicationArtifactRetention::Disposable;
    const SUCCESSION: ApplicationArtifactSuccession = ApplicationArtifactSuccession::Recompute;
    const REQUIRED: bool = false;
    const PRODUCER_FAMILY: &'static str = "worth.query.host.temporal-producer.v1";
    const DEPENDENCIES: &'static [ApplicationArtifactDependency] =
        &[ApplicationArtifactDependency::new(
            "worth.query.host.temporal-intent.v1",
        )];
    const REUSE_RULE: &'static str = "worth.query.host.temporal-same-basis.v1";

    const STOPPED_OUTCOME: &'static str = "worth.query.host.temporal-artifact-stopped.v1";
}

impl ApplicationProgramDefinition<TemporalHostSchema> for TemporalInstallationProgram {
    type Contributions = <TemporalHostSchema as ApplicationSchemaComposition>::Contributions;
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;

    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("worth.query.host.temporal-installation.v1");

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![
            ApplicationFeatureSpec::root::<TemporalHostSchema, TemporalInstallationFeature>()
                .derived_artifact::<TemporalArtifact>()
                .conditional_operation::<ExecuteTemporal>()
                .operation::<AmendTemporal>()
                .native_action::<super::writeback_grant::SummaryBinding>()
                .finish_action()
                .finish(),
        ]
    }
}

pub fn validated_program(
) -> worth_query_host::facade::declaration::application_program::ValidatedApplicationProgram<
    TemporalHostSchema,
    TemporalInstallationProgram,
> {
    ApplicationProgramAuthoring::<TemporalHostSchema, TemporalInstallationProgram>::begin()
        .validated_program()
        .expect("the temporal installation program has no authored output obligations")
}

pub struct TemporalContributionConfiguration {
    pub installation_predicate: Predicate,
    pub definition_predicate: Arc<Predicate>,
    pub clock_source: ClockSource,
    pub clock_control: ClockController,
    pub contacts: ContactCounters,
    pub install_route: bool,
    pub definition_only: bool,
    pub multi_intent_targets: bool,
    pub temporal_condition: Option<domain::WorthQueryTemporalCondition>,
}

pub struct InstalledTemporalConditional {
    pub preconditions_panic: Option<super::adapters::PanicController>,
    pub clock: primary_graph::WorthQueryConditionalClockHandle<
        TemporalHostSchema,
        TemporalReadyNode,
        CourtroomClock,
    >,
    pub definition_predicate: Arc<Predicate>,
    pub clock_control: ClockController,
    pub contacts: ContactCounters,
    pub invariant: Arc<primary_graph::WorthQueryApplicationProjectionAuthority<TemporalHostSchema>>,
}

pub struct TemporalConditional;

fn installed_gate_binding() -> domain::WorthQueryApplicationConditionalOperationBinding<
    TemporalHostSchema,
    ExecuteTemporal,
    TemporalInput,
    contract::TemporalDomain,
    contract::TemporalDomainOperation,
    contract::TemporalDomainFamily,
> {
    domain::WorthQueryApplicationConditionalOperationBinding::declare(
        ExecuteTemporal::reference(),
        contract::installed_gate_operation().reference(),
    )
}

impl WorthQueryApplicationConditionalBinding<TemporalHostSchema> for TemporalConditional {
    type Configuration = TemporalContributionConfiguration;
    type Installed = Option<InstalledTemporalConditional>;
    type Operation = ExecuteTemporal;

    const IDENTITY: &'static str = "worth.query.host.courtroom.temporal-conditional.v1";
    const REQUIRED_PRODUCERS: &'static [&'static str] = &[];

    fn package_contract(
        _declaration: &worth_query_host::facade::declaration::application_schema::ErasedApplicationSchemaDeclaration,
    ) -> Result<
        WorthQueryApplicationConditionalPackageContract,
        worth_query_host::facade::application_contribution::WorthQueryOutputReadinessContractDenial,
    > {
        Ok(WorthQueryApplicationConditionalPackageContract::new(
            contract::installed_gate_operation().into_portable(),
            installed_gate_binding().portable().clone(),
            TemporalReadyNode::reference().node_identity(),
        ))
    }

    fn install(
        configuration: Self::Configuration,
        _: &WorthQueryApplicationConditionalProducerAccess<'_, TemporalHostSchema>,
        installation: &mut primary_graph::WorthQueryConditionalApplicationRuntimeInstallation<
            TemporalHostSchema,
        >,
    ) -> Result<Self::Installed, primary_graph::WorthQueryConditionalRuntimeInstallationDenial>
    {
        if !configuration.install_route {
            return Ok(None);
        }
        let schema = installation.installed_schema();
        let principal_binding = schema
            .principal_binding(TemporalPrincipalBinding::reference())
            .unwrap();
        let authentication = admit_identity_adapter(schema);
        let operation = schema
            .installed_operation(ExecuteTemporal::reference())
            .unwrap();
        let node = installation
            .installed_packages()
            .bind_conditional_application_operation(operation, &installed_gate_binding())
            .unwrap()
            .bind_node(TemporalReadyNode::reference())
            .unwrap();
        let provider = node
            .bind_authored_host_predicate_provider(configuration.installation_predicate)
            .unwrap();
        let clocked = provider
            .bind_named_clock::<CourtroomClock, _>(configuration.clock_source)
            .unwrap();
        if configuration.definition_only {
            let invariant = Arc::new(installation.retain_invariant_projection_authority());
            let clock = installation.bind_conditional_definition(clocked)?;
            return Ok(Some(InstalledTemporalConditional {
                clock,
                preconditions_panic: None,
                definition_predicate: configuration.definition_predicate,
                clock_control: configuration.clock_control,
                contacts: configuration.contacts,
                invariant,
            }));
        }
        let invariant = Arc::new(installation.retain_invariant_projection_authority());
        let (invoker, preconditions_panic) = Invoker::controlled(configuration.contacts.clone());
        let execution = primary_graph::WorthQueryTemporalOperationExecution::with_authorization(
            Arc::clone(&invariant),
            invoker,
            select_field::<_, _, _, String, _, _>(
                super::super::schema::TemporalModel,
                super::super::adapters::TemporalIntent,
                super::super::schema::IntentFacts,
                "IntentIdentityField",
            ),
            select_field::<_, _, _, u64, _, _>(
                super::super::schema::TemporalModel,
                super::super::adapters::TemporalIntent,
                super::super::schema::IntentFacts,
                "IntentRevisionField",
            ),
            select_field::<_, _, _, String, _, _>(
                super::super::schema::TemporalModel,
                super::super::adapters::TemporalIntent,
                super::super::schema::IntentFacts,
                "IntentLifecycleField",
            ),
            "active".to_string(),
            "completed".to_string(),
            primary_graph::WorthQueryPublicTemporalOperationAuthorization,
        )
        .unwrap();
        let (principal_source, _) = PrincipalSource::controlled(authentication);
        let reconstruction = primary_graph::WorthQueryTemporalReconstructionAccess::new(
            principal_binding,
            principal_source,
            select_field::<_, _, _, String, _, _>(
                super::super::schema::TemporalModel,
                super::super::adapters::TemporalIntent,
                super::super::schema::IntentFacts,
                "IntentIdentityField",
            ),
            "intent-1".to_string(),
        )
        .unwrap();
        let clock = if configuration.multi_intent_targets {
            let query = schema
                .installed_query_binding::<TemporalIntentTargetsReadBinding>()
                .unwrap();
            let conditional = clocked
                .bind_temporal_intent_projection(
                    query.into_query(),
                    ApplicationQueryParameterSet::new(),
                    IntentProjector(configuration.temporal_condition),
                    domain::WorthQueryTemporalIntentBounds::new(8, 13, 8).unwrap(),
                )
                .unwrap();
            installation.bind_temporal_operation(conditional, execution, reconstruction)?
        } else {
            let query = schema
                .installed_query_binding::<TemporalIntentCurrentReadBinding>()
                .unwrap();
            let conditional = clocked
                .bind_temporal_intent_projection(
                    query.into_query(),
                    ApplicationQueryParameterSet::new(),
                    IntentProjector(configuration.temporal_condition),
                    domain::WorthQueryTemporalIntentBounds::new(8, 13, 8).unwrap(),
                )
                .unwrap();
            installation.bind_temporal_operation(conditional, execution, reconstruction)?
        };
        Ok(Some(InstalledTemporalConditional {
            clock,
            preconditions_panic: Some(preconditions_panic),
            definition_predicate: configuration.definition_predicate,
            clock_control: configuration.clock_control,
            contacts: configuration.contacts,
            invariant,
        }))
    }
}

impl WorthQueryApplicationContribution<TemporalHostSchema> for TemporalHostContribution {
    type Configuration = TemporalContributionConfiguration;

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<TemporalHostSchema>,
    ) -> Result<(), primary_graph::WorthQueryPrimaryGraphInstallationDenial> {
        contracts.conditional::<TemporalConditional>()?;
        Ok(())
    }

    fn configure(
        configuration: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, TemporalHostSchema>,
    ) -> Result<(), primary_graph::WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<super::writeback_grant::SummaryBinding, _>(
            super::writeback_grant::SummaryHandler,
        )?;
        setup.conditional::<TemporalConditional>(configuration)
    }
}

#[path = "contribution_installation/publishes_delivers_and_executes.rs"]
pub mod publishes_delivers_and_executes;
pub use publishes_delivers_and_executes::publishes_delivers_and_executes;

pub fn zero_route_installation_is_denied() {
    let contacts = ContactCounters::default();
    let (installation_predicate, _) = Predicate::controlled(contacts.clone());
    let (definition_predicate, _) = Predicate::controlled(contacts.clone());
    let (clock_source, clock_control) = ClockSource::due();
    let result = application_installation::in_memory_program(
        validated_program(),
        TemporalHostSchema::declaration().unwrap(),
        (TemporalContributionConfiguration {
            installation_predicate,
            definition_predicate: Arc::new(definition_predicate),
            clock_source,
            clock_control,
            contacts,
            install_route: false,
            definition_only: false,
            multi_intent_targets: false,
            temporal_condition: None,
        },),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        WorthQueryApplicationLimits::new(
            product_world_resources(1_024),
            runtime::WorthQueryApplicationQueryResourceProfile::new(
                std::num::NonZeroUsize::new(128).expect("concurrent graph work is non-zero"),
            ),
            primary_graph::SignalConditionalEvaluationBudget::development(),
        ),
        |_, _, _| Ok(()),
    );
    match result {
        Err(application_installation::WorthQueryApplicationPreparationDenial::ConditionalPublication(
            denial,
        )) => assert_eq!(
            denial.kind(),
            primary_graph::WorthQueryConditionalRuntimeInstallationDenialKind::IncompleteBindingInventory,
        ),
        Err(other) => panic!("expected incomplete conditional route denial, got {other:?}"),
        Ok(_) => panic!("a zero-route conditional installation published an application"),
    }
}

#[path = "contribution_installation/source_change.rs"]
pub mod source_change;
pub use source_change::change_input;
#[path = "contribution_installation/checkpoint.rs"]
pub mod checkpoint;
#[path = "contribution_installation/checkpoint_transition.rs"]
pub mod checkpoint_transition;
#[path = "contribution_installation/publication_limit.rs"]
pub mod publication_limit;
pub use checkpoint::application_checkpoint_restores_fresh_editable_authority;

#[path = "contribution_installation/application_fixture.rs"]
pub mod application_fixture;
#[path = "contribution_installation/definition_only.rs"]
pub mod definition_only;
#[path = "contribution_installation/request_cancellation.rs"]
pub mod request_cancellation;

#[path = "contribution_installation/directory.rs"]
pub mod directory;
