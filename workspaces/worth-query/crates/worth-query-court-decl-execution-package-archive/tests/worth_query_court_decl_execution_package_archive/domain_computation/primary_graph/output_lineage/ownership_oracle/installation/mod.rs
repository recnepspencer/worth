//! Real MODE2 installation; its handler/candidate code is shared with topology_entry.
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::fixture_values::positive_length::PositiveLength;
use crate::domain_computation::primary_graph::output_lineage::ownership_oracle::*;
use worth_query_execution::facade::application_installation::in_memory_program;
use worth_query_execution::facade::application_installation::WorthQueryApplicationLimits;
use worth_query_execution::facade::application_installation::WorthQueryProgramApplicationRuntime;
use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use worth_foundational::facade::ApplicationBuildIdentity;
use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OwnerSchema;
impl worth_query_decl::facade::application_schema::fragment::Fragment for OwnerSchema {
    type Truth = worth_query_decl::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "OwnerSchema";
    type Bindings = worth_query_decl::facade::application_schema::fragment::NoBindings;
    type Members = (OwnerMembers,);
}
impl worth_query_decl::facade::application_schema::ApplicationSchema for OwnerSchema {
    const OWNER: &'static str = "worth.query.test.mixed-owner";
    const NAME: &'static str = "OwnerSchema";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration() -> Result<
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclaration<Self>,
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        worth_query_decl::facade::application_schema::fragment::declare(Self)
    }
    fn visit_compensating_action<
        V: worth_query_decl::facade::application_aftermath::ApplicationCorrectionVisitor<Self>,
    >(
        source: std::any::TypeId,
        visitor: V,
    ) -> V::Output {
        worth_query_decl::facade::application_schema::fragment::visit_compensating_action(
            Self, source, visitor,
        )
    }
}
impl worth_query_decl::facade::application_schema::ApplicationSchemaComposition for OwnerSchema {
    type Contributions = (OwnerMembers,);
}
impl OwnerSchema {
    pub fn declaration() -> Result<
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclaration<Self>,
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        <Self as worth_query_decl::facade::application_schema::ApplicationSchema>::declaration()
    }
}

impl TopologyModelBinding for OwnerSchema {}

impl ApplicationOperationAuthorization<OwnerSchema> for TotalRegionOutput {
    type Mode = PrincipalOnly;
}
pub struct OwnerMembers;
impl worth_query_decl::facade::application_schema::ApplicationSchemaContribution<OwnerSchema>
    for OwnerMembers
{
    const IDENTITY:
        worth_query_decl::facade::application_schema::ApplicationSchemaContributionIdentity =
        worth_query_decl::facade::application_schema::ApplicationSchemaContributionIdentity::new(
            "worth.query.test.mixed-owner-members",
        );
    type Members = (TopologyRecords, facts::FactsRecords, OwnerMembersContracts);
}

pub struct OwnerMembersContracts;
impl worth_query_decl::facade::application_schema::fragment::Registration<OwnerSchema>
    for OwnerMembersContracts
{
    fn register(
        schema: worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<
            OwnerSchema,
        >,
    ) -> Result<
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<
            OwnerSchema,
        >,
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        Ok({
            let schema = base_model::declare(schema);
            region_output::declare(schema)
                .operation_requires_principal(TotalRegionOutput::reference::<OwnerSchema>())
                .application_query(planar_query_definition::<OwnerSchema>())
                .application_query_binding::<PlanarReadBinding<OwnerSchema>>()
        })
    }
}

impl WorthQueryApplicationContribution<OwnerSchema> for OwnerMembers {
    type Configuration = crate::domain_computation::primary_graph::output_lineage::ownership_oracle::commit_interruption::Interruption;
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<OwnerSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.producer::<RegionOutputProducer<OwnerSchema, false, 2>>()?;
        contracts.conditional::<RegionOutputReadiness<OwnerSchema, false, 2>>()?;
        Ok(())
    }
    fn configure(
        interruption: Self::Configuration,
        setup: &mut WorthQueryApplicationContributionSetup<'_, OwnerSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.invariant(
            PositivePlanarTurn::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            move |resolver| {
                crate::domain_computation::primary_graph::output_lineage::ownership_oracle::planar_invariant::resolve_rule(
                    resolver,
                    Arc::new(AtomicUsize::new(0)),
                    Arc::new(AtomicUsize::new(crate::domain_computation::primary_graph::output_lineage::ownership_oracle::planar_invariant::INVARIANT_PROBE_STANDARD)),
                    None,
                )
                .map(|rule| crate::domain_computation::primary_graph::output_lineage::ownership_oracle::commit_interruption::InterruptingRule { rule, interruption })
            },
        )?;
        let handler = RegionOutputHandler::running(|reader, set| {
            WorthQueryDecisionPlan::immediate(
                match reader.field(set, crate::domain_computation::primary_graph::output_lineage::ownership_oracle::facts::select_entry_set_weight()) {
                    Ok(value) => HandlerResult::Completed(value),
                    Err(cause) => HandlerResult::ExecutionDenied(cause),
                },
            )
        })
        .with_generated_payload();
        setup.handler::<RegionOutputBinding<OwnerSchema>, _>(handler)?;
        setup.producer::<RegionOutputProducer<OwnerSchema, false, 2>>(RegionOutputProvider::<2>)?;
        setup.conditional::<RegionOutputReadiness<OwnerSchema, false, 2>>(())?;
        Ok(())
    }
}
pub struct OwnerFeature;
impl ApplicationFeature<OwnerSchema> for OwnerFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "worth.query.test.mixed-owner-feature";
}
pub struct OwnerProgram;
impl ApplicationProgramDefinition<OwnerSchema> for OwnerProgram {
    type Contributions = (OwnerMembers,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleList<
        ApplicationRuleAt<
            ApplicationSharedRuleRef<OwnerSchema, PositivePlanarTurn>,
            ApplicationCommitBoundary,
        >,
        ApplicationRuleLeaf,
    >;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("worth.query.test.mixed-owner-program");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<OwnerSchema, OwnerFeature>()
            .conditional_operation::<TotalRegionOutput>()
            .finish()]
    }
}
pub type Application = WorthQueryProgramApplicationRuntime<OwnerSchema, OwnerProgram>;
pub const ANCHOR: &str = "owner-source:a";
pub fn install() -> Application {
    install_with_interruption(Default::default())
}
pub fn install_with_interruption(
    interruption: crate::domain_computation::primary_graph::output_lineage::ownership_oracle::commit_interruption::Interruption,
) -> Application {
    in_memory_program(
        ApplicationProgramAuthoring::<OwnerSchema, OwnerProgram>::begin()
        .with_schema(&OwnerSchema::declaration().unwrap()).validated_program().unwrap(),
        OwnerSchema::declaration().unwrap(), (interruption,),
        ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111").unwrap(),
        WorthQueryApplicationLimits::new(
            worth_query_execution::court_doors_for_test::domain_computation::execution_runtime::product_world::resources::product_world_resources_for_test(worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system()),
            Default::default(),
            worth_signal::facade::runtime::SignalConditionalEvaluationBudget::development()),
        |_, graph, installed| {
            let binding = installed.principal_binding(ConsumerPrincipalBinding::reference()).unwrap();
            graph.bind_principal(&binding, WorthQueryApplicationPrincipalKey::new("owner").unwrap(), 1_u64,
                worth_query_testkit_execution_primary_graph_application_contribution::domain_computation::primary_graph::tests::fixture::schema_types::external_identity("alice"),
                worth_query_decl::facade::authentication::WorthQueryPrincipalMappingStatus::Enabled)?;
            for (key, x, y) in [(ANCHOR, 1, 1), ("owner-source:b", 10, 1), ("owner-source:c", 1, 10)] {
                graph.bind_entity(WorthQueryApplicationEntitySeed::new(Body::reference(), WorthQueryApplicationEntityKey::new(key).unwrap())
                    .field(select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"), key.to_owned())
                    .field(select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(TopologyRecords, Body, Geometry, "Length"), PositiveLength::new(11).unwrap())
                    .field(select_field::<_, _, _, <PositionX as RecordSelection>::Value, _, _>(TopologyRecords, Body, PlanarPosition, "PositionX"), PositiveLength::new(x).unwrap())
                    .field(select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(TopologyRecords, Body, PlanarPosition, "PositionY"), PositiveLength::new(y).unwrap()))?;
            }
            for (from, to) in [(ANCHOR, "owner-source:b"), ("owner-source:b", "owner-source:c"), ("owner-source:c", ANCHOR)] {
                graph.bind_relation(WorthQueryApplicationRelationSeed::new(PlanarSuccessor::reference(), format!("{from}-to-{to}"),
                    WorthQueryApplicationEntityKey::new(from).unwrap(), WorthQueryApplicationEntityKey::new(to).unwrap()))?;
            }
            graph.bind_entity(WorthQueryApplicationEntitySeed::new(crate::domain_computation::primary_graph::output_lineage::ownership_oracle::facts::EntrySet::reference(), WorthQueryApplicationEntityKey::new("odd").unwrap())
                .field(crate::domain_computation::primary_graph::output_lineage::ownership_oracle::facts::select_entry_set_key(), "odd".to_owned()).field(crate::domain_computation::primary_graph::output_lineage::ownership_oracle::facts::select_entry_set_weight(), 7))?;
            Ok(())
        }).unwrap()
}
