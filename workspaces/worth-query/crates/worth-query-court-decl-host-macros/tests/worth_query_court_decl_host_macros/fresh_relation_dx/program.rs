use std::{path::Path, time::Duration};

use super::unowned_output::{self, UnownedFeature};
use super::{actions::*, producer::*, schema::*};
use worth_query_decl::facade::{
    application_program::*,
    application_schema::{fragment::Registration, *},
    authentication::*,
    worth_query_ability, worth_query_policy, WorthQueryFeature, WorthQueryProgram,
};
use worth_query_host::facade::{
    admission::authenticated_principal::*,
    application_contribution::*,
    application_installation::ApplicationBuildIdentity,
    branches::{BranchAuthorization, MergeRecomputation},
    domain::WorthQueryInstalledApplicationSchema,
    eligibility::WorthQueryEligibilityQuestion,
    primary_graph::*,
    WorthQueryApplicationHome, WorthQueryHomeConfig,
};

worth_query_decl::facade::worth_query_authentication_method!(Method);
worth_query_decl::facade::worth_query_authentication_audience!(Audience);
worth_query_decl::facade::worth_query_principal_issuer!(Issuer);
worth_query_ability!(pub GovernBranches scoped_to Owner, in GraphSchema);
worth_query_policy!(pub GovernancePolicy in GraphSchema);

pub struct OneGraph;
impl ApplicationLocalityScope for OneGraph {
    const IDENTITY: &'static str = "fresh-relation.one-graph";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
pub struct GraphChange;
impl ApplicationChangeShape for GraphChange {
    const IDENTITY: &'static str = "fresh-relation.graph-change";
    const POSTURE: ApplicationChangePosture = ApplicationChangePosture::Reconstruct;
}

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = GraphSchema, identity = "fresh-relation.entry",
    provides(GraphOutput),
    actions((EditGraphBinding, GraphEdited), (EditAndDeriveBinding, GraphEditedAndDerived), (InspectBinding, GraphInspected)),
    locality_and_change = (OneGraph, GraphChange),
)]
pub struct Entry;

pub struct NodesFeature;
impl ApplicationFeature<GraphSchema> for NodesFeature {
    type Inputs = ApplicationFeatureInputList<GraphInput, ApplicationFeatureInputLeaf>;
    const IDENTITY: &'static str = "fresh-relation.nodes-feature";
}
impl WorthQueryFeatureReadiness<GraphSchema> for NodesFeature {
    fn delivery() -> impl worth_query_decl::facade::application_schema::fragment::RecordSelection {
        NodeRow::COL.key
    }
}
type InitialReadiness = WorthQueryProducerReadiness<NodesFeature, Initial>;
type OrdinaryReadiness = WorthQueryProducerReadiness<NodesFeature, Ordinary>;
type FreshReadiness = WorthQueryProducerReadiness<NodesFeature, Fresh>;
type Pair = WorthQueryRequiredFeaturePair<
    GraphSchema,
    NodesFeature,
    Initial,
    InitialReadiness,
    Ordinary,
    OrdinaryReadiness,
>;

impl ApplicationFeatureDefinition<GraphSchema> for NodesFeature {
    type Outputs = NodeGraph;

    fn declare_members(
        schema: ApplicationSchemaDeclarationBuilder<GraphSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<GraphSchema> {
        schema.in_feature(Self::IDENTITY, Self::members)
    }

    fn members(
        schema: ApplicationSchemaDeclarationBuilder<GraphSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<GraphSchema> {
        schema.query::<ReadGraphQuery>()
    }

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<GraphSchema, Self>()
            .required_pair::<Pair>()
            .conditional_mutation::<ReplaceBinding>()
            .finish()]
    }
}

pub struct GraphOutput;
impl ApplicationOutputPort<GraphSchema, Entry> for GraphOutput {
    type Value = GraphView;
    const IDENTITY: &'static str = "graph-output";
}
pub struct GraphInput;
impl ApplicationInputPort<GraphSchema, NodesFeature> for GraphInput {
    type Value = GraphView;
    const IDENTITY: &'static str = "graph-input";
    const REQUIRED: bool = false;
}

pub struct DeriveNodes;
impl ApplicationConnectionIdentity for DeriveNodes {
    const IDENTITY: &'static str = "fresh-relation.derive-nodes";
}
impl ApplicationOccurrenceConnectionBinding<GraphSchema, Entry, NodesFeature> for DeriveNodes {}
impl WorthQueryApplicationRequiredOutputConnection<GraphSchema> for DeriveNodes {
    type Source = EditAndDeriveBinding;
    type Demand = NodeDemand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        edit: &EditAndDerive,
    ) -> Result<NodeDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(NodeDemand(edit.graph))
    }
}
impl WorthQueryApplicationRequiredOutputSource<GraphSchema, DeriveNodes> for EditAndDeriveBinding {
    fn demand_from_source(
        edit: &EditAndDerive,
    ) -> Result<NodeDemand, WorthQueryRequiredOutputConnectionDenial> {
        <DeriveNodes as WorthQueryApplicationRequiredOutputConnection<GraphSchema>>::demand_from_source(edit)
    }
}
pub type NodeGraph = ApplicationOutputGraph<
    ApplicationConnectionRef<
        GraphSchema,
        Entry,
        GraphOutput,
        NodesFeature,
        GraphInput,
        DeriveNodes,
    >,
    ApplicationOutputLeaf,
>;

thread_local! {
    pub(super) static DEFER_OUTPUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static DECLARE_OUTPUT_READ: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub struct Contracts;
impl Registration<GraphSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<GraphSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<GraphSchema>, ApplicationSchemaDeclarationDenial>
    {
        let schema = Entry::declare_members(schema);
        let path = ApplicationAuthorizationPathBuilder::from_principal(Owner::reference());
        let schema = NodesFeature::declare_members(UnownedFeature::declare_members(schema))
            .operation_read_field(
                super::readings::NodeScoreRead::reference(),
                NodeRow::COL.key,
            )
            .operation_read_field(
                super::readings::GraphPopulationRead::reference(),
                GraphRow::COL.right,
            )
            .declared_operation::<EditGraphOp>(definition(EditGraphOp::reference()))
            .application_mutation_binding::<EditGraphBinding>()
            .declared_operation::<EditAndDeriveOp>(definition(EditAndDeriveOp::reference()))
            .application_mutation_binding::<EditAndDeriveBinding>()
            .declared_operation::<InspectOp>(definition(InspectOp::reference()))
            .application_mutation_binding::<InspectBinding>()
            .declared_operation::<InitialOp>(definition(InitialOp::reference()))
            .application_mutation_binding::<InitialBinding>()
            .declared_operation::<UpdateOp>(definition(UpdateOp::reference()))
            .application_mutation_binding::<UpdateBinding>()
            .declared_operation::<ReplaceOp>(definition(ReplaceOp::reference()))
            .application_mutation_binding::<ReplaceBinding>()
            .policy(GovernancePolicy::reference())
            .ability(GovernBranches::reference())
            .ability_policy(
                GovernBranches::reference(),
                GovernancePolicy::reference(),
                [path.allow(Owner::reference())],
            );
        let schema = unowned_output::register_operations(schema);
        Ok(if DECLARE_OUTPUT_READ.get() {
            schema.operation_read_relation(ReplaceOp::reference(), Link::reference())
        } else {
            schema
        })
    }
}

pub(super) fn definition<Op, Input>(
    operation: ApplicationOperationRef<GraphSchema, Op, Input>,
) -> ApplicationOperationDefinition<GraphSchema, Op, Input> {
    operation
        .definition()
        .no_external_effect()
        .no_aftermath()
        .finish()
}

pub struct GraphContribution;
impl ApplicationSchemaContribution<GraphSchema> for GraphContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("fresh-relation.contribution");
    type Members = (
        Records,
        OwnerBinding,
        Contracts,
        super::readings::NodeScoreRead,
        super::readings::GraphPopulationRead,
    );
}
impl WorthQueryApplicationContribution<GraphSchema> for GraphContribution {
    type Configuration = ();

    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<GraphSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.feature::<Pair>()?;
        contracts.producer::<Fresh>()?;
        contracts.conditional::<FreshReadiness>()?;
        unowned_output::contracts(contracts)?;
        Ok(())
    }

    fn configure(
        _: (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, GraphSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<EditGraphBinding, _>(OwnerActions)?;
        setup.handler::<EditAndDeriveBinding, _>(OwnerActions)?;
        setup.handler::<InspectBinding, _>(OwnerActions)?;
        setup.reading(
            super::readings::NodeScoreRead::reference(),
            super::readings::NodeScore,
        )?;
        setup.reading(
            super::readings::GraphPopulationRead::reference(),
            super::readings::GraphPopulation,
        )?;
        setup.handler::<ReplaceBinding, _>(Deriver)?;
        setup.producer::<Fresh>(Deriver)?;
        setup.conditional::<FreshReadiness>(())?;
        unowned_output::configure(setup)?;
        setup.feature::<Pair>(WorthQueryFeatureRuntime::new(
            WorthQueryFeatureRoleRuntime::new(Deriver, Deriver, ()),
            WorthQueryFeatureRoleRuntime::new(Deriver, Deriver, ()),
        ))
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = GraphSchema, identity = "fresh-relation.program",
    contributions = (GraphContribution,), features = (Entry, NodesFeature, UnownedFeature), rules = ApplicationRuleLeaf,
)]
pub struct GraphProgram;

impl worth_query_host::InstallableProgram for GraphProgram {
    type Schema = GraphSchema;

    fn branch_authorization() -> Option<BranchAuthorization<GraphSchema>> {
        let governs = || {
            WorthQueryEligibilityQuestion::new(
                Desktop,
                GovernBranches::reference(),
                OwnerRow::COL.id,
                1,
            )
        };
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .merging(governs()),
        )
    }

    fn merge_recomputation() -> MergeRecomputation<Self> {
        let plan = MergeRecomputation::new();
        if DEFER_OUTPUT.get() {
            plan
        } else {
            plan.output::<NodeGraph, _, _>(GraphRow::COL.id, NodeDemand)
        }
    }
}

pub type Home = WorthQueryApplicationHome<GraphSchema, GraphProgram>;

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(Issuer, "owner").unwrap()
}

pub fn local_owner() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(identity(), Audience, Method, Duration::from_secs(600))
        .unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<GraphSchema>,
    installed: &WorthQueryInstalledApplicationSchema<GraphSchema>,
    graph_count: u64,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed
            .principal_binding(OwnerBinding::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
        1_u64,
        identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Graph::reference(),
            WorthQueryApplicationEntityKey::new("graph").unwrap(),
        )
        .field(GraphRow::COL.id, 1_u64)
        .field(GraphRow::COL.left, 0_u64)
        .field(GraphRow::COL.right, 0_u64),
    )?;
    let external_graph = || WorthQueryApplicationEntityKey::new("external-graph").unwrap();
    let external_node = || WorthQueryApplicationEntityKey::new("external-node").unwrap();
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Graph::reference(), external_graph())
            .field(GraphRow::COL.id, 2_u64)
            .field(GraphRow::COL.left, 0_u64)
            .field(GraphRow::COL.right, 0_u64),
    )?;
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Node::reference(), external_node())
            .field(NodeRow::COL.key, 4_u64)
            .field(NodeRow::COL.note, 0_u64)
            .field(NodeRow::COL.score, 0_u64),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        NodeOf::reference(),
        "external-node-of",
        external_node(),
        external_graph(),
    ))?;
    for id in 3..=graph_count {
        let owner = || WorthQueryApplicationEntityKey::new(format!("graph-{id}")).unwrap();
        let node = || WorthQueryApplicationEntityKey::new(format!("external-node-{id}")).unwrap();
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Graph::reference(), owner())
                .field(GraphRow::COL.id, id)
                .field(GraphRow::COL.left, 0_u64)
                .field(GraphRow::COL.right, 0_u64),
        )?;
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Node::reference(), node())
                .field(NodeRow::COL.key, id + 2)
                .field(NodeRow::COL.note, 0_u64)
                .field(NodeRow::COL.score, 0_u64),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            NodeOf::reference(),
            format!("external-node-of-{id}"),
            node(),
            owner(),
        ))?;
    }
    Ok(())
}

pub fn config(
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryHomeConfig<'static, GraphSchema, GraphProgram> {
    config_with_graphs(clock, 2)
}

pub(crate) fn config_with_graphs(
    clock: &WorthQueryAdmissionClock,
    graph_count: u64,
) -> WorthQueryHomeConfig<'static, GraphSchema, GraphProgram> {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e12").unwrap();
    WorthQueryHomeConfig::new(build, ((),))
        .with_clock(clock.clone())
        .with_initial_state_rows(graph_count * 3)
        .with_initial_state(move |_, graph, installed| seed(graph, installed, graph_count))
}

pub fn open(path: Option<&Path>, clock: &WorthQueryAdmissionClock) -> Home {
    match path {
        Some(path) => Home::open_directory(path, config(clock)),
        None => Home::open_memory(config(clock)),
    }
    .unwrap_or_else(|denial| panic!("graph Home opens: {denial:?}"))
}
