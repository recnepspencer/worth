//! An independent producer updates an existing node without claiming a publication.
use super::{actions::*, execution, program::*, schema::*, Failure};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::*,
    application_program::*,
    application_schema::{fragment::*, *},
    WorthQuery, WorthQueryAction, WorthQueryProducer, WorthQueryRow,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = GraphSchema, context = Desktop, namespace = GRAPHS, member, principal_only,
    input = ScoreInput, operation = ScoreOp, binding = ScoreBinding,
    result = UnitApplicationValueBinding, decision = WorthQueryInvariantMutationTarget<GraphSchema, Node>,
    outputs = ScoreOutputs, require_from_query = ReadGraphQuery,
    access(read_entities: [Graph, Node]; read_fields: [GraphRow::COL.id, NodeRow::COL.key, NodeRow::COL.score];
           read_relations: [NodeOf]; writes: [NodeRow::COL.score];)
)]
pub struct ScoreNode {
    #[worth_query(scope = GraphRow::COL.id)]
    pub graph: u64,
    pub score: u64,
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = GraphSchema, root = Node, namespace = GRAPHS, member)]
pub struct StoredScore {
    #[worth_query(field = NodeRow::COL.score)]
    pub score: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = GraphSchema, context = Desktop, namespace = GRAPHS, member,
    result = StoredScore, public = true, root = Node, scope = NodeRow::COL.key,
    cardinality = Many, limits = 8,
)]
pub struct ReadScore {
    #[worth_query(scope)]
    pub node: u64,
}

pub struct ScoreOutputs;
pub struct Scored;
impl WorthQueryApplicationOutputRole for Scored {
    type Schema = GraphSchema;
    type Contract = ScoreOutputs;
    type Entity = Node;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "scored";
}
impl ApplicationMutationOutputContract<GraphSchema> for ScoreOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<Scored as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

const FAMILY: &str = "fresh-relation.independent-score";
const INITIAL: WorthQueryProducerApplicability =
    WorthQueryProducerApplicability::new(FAMILY, WorthQueryProducerLifecyclePosture::Initial);
pub struct ScoreFamily;
impl WorthQueryProducerOutputFamily<GraphSchema> for ScoreFamily {
    type Source = ReadGraphBinding;
    type Entity = Node;
    const IDENTITY: &'static str = FAMILY;
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[INITIAL];
    fn profile_kind(_: &GraphView) -> &'static str {
        FAMILY
    }
}

#[derive(Clone)]
pub struct ScoreDemand(u64);
impl WorthQueryApplicationOutputDemand<GraphSchema> for ScoreDemand {
    type OutputFamily = ScoreFamily;
    fn source_intent(&self) -> ReadGraph {
        ReadGraph { graph: self.0 }
    }
}

#[derive(WorthQueryProducer)]
#[worth_query(
    schema = GraphSchema, identity = "fresh-relation.score", operation = ScoreBinding,
    family = ScoreFamily, provider = Scorer, role = Scored, reuse = "exact-source",
    applicability = &[INITIAL], ownership = ProducerPublicationOwnership::Independent
)]
pub struct ScoreProducer;
pub struct Scorer;
impl WorthQueryApplicationProducerProvider<GraphSchema, ScoreProducer> for Scorer {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = "fresh-relation.score";
    fn operation_input(&self, graph: &GraphView) -> ScoreNode {
        ScoreNode {
            graph: graph.id,
            score: graph.left,
        }
    }
    fn idempotency_key(&self, _: &GraphView, identity: &[u8; 32]) -> u64 {
        u64::from_le_bytes(identity[..8].try_into().unwrap())
    }
}
impl OperationHandler<GraphSchema, ScoreBinding> for Scorer {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &ScoreNode,
        reader: &mut DecisionReader<'_, '_, '_, GraphSchema, ScoreBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<GraphSchema, Node>, Failure> {
        let graph = reader
            .resolve_entity(GraphRow::COL.id, input.graph)
            .map_err(execution)?;
        let node = reader
            .owned_child_by_key(NodeOf, &graph, &4_u64)
            .map_err(execution)?
            .expect("graph two has an authored node");
        reader.write_target(&node).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &ScoreNode,
        node: WorthQueryInvariantMutationTarget<GraphSchema, Node>,
        writer: &mut CandidateWriter<'_, GraphSchema, ScoreBinding>,
    ) -> Result<(), Failure> {
        let node = writer.projected_entity(&node).map_err(execution)?;
        writer
            .write_field(&node, NodeRow::COL.score, input.score)
            .map_err(execution)?;
        writer.preserve_output::<Scored>(&node).map_err(execution)
    }
}

pub struct UnownedFeature;
impl ApplicationFeature<GraphSchema> for UnownedFeature {
    type Inputs = ApplicationFeatureInputList<ScoreInputPort, ApplicationFeatureInputLeaf>;
    const IDENTITY: &'static str = "fresh-relation.score-feature";
}
impl WorthQueryFeatureReadiness<GraphSchema> for UnownedFeature {
    fn delivery() -> impl RecordSelection {
        NodeRow::COL.score
    }
}
type Ready = WorthQueryProducerReadiness<UnownedFeature, ScoreProducer>;
impl ApplicationFeatureDefinition<GraphSchema> for UnownedFeature {
    type Outputs = ScoreGraph;
    fn declare_members(
        schema: ApplicationSchemaDeclarationBuilder<GraphSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<GraphSchema> {
        schema.in_feature(Self::IDENTITY, Self::members)
    }
    fn members(
        schema: ApplicationSchemaDeclarationBuilder<GraphSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<GraphSchema> {
        schema.query::<ReadScoreQuery>()
    }
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<GraphSchema, Self>()
            .conditional_mutation::<ScoreBinding>()
            .finish()]
    }
}
pub struct ScoreInputPort;
impl ApplicationInputPort<GraphSchema, UnownedFeature> for ScoreInputPort {
    type Value = GraphView;
    const IDENTITY: &'static str = "score-input";
    const REQUIRED: bool = false;
}
pub struct ScoreConnection;
impl ApplicationConnectionIdentity for ScoreConnection {
    const IDENTITY: &'static str = "fresh-relation.score-connection";
}
impl ApplicationOccurrenceConnectionBinding<GraphSchema, Entry, UnownedFeature>
    for ScoreConnection
{
}
impl WorthQueryApplicationRequiredOutputConnection<GraphSchema> for ScoreConnection {
    type Source = EditAndDeriveBinding;
    type Demand = ScoreDemand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        input: &EditAndDerive,
    ) -> Result<ScoreDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ScoreDemand(input.graph))
    }
}
impl WorthQueryApplicationRequiredOutputSource<GraphSchema, ScoreConnection>
    for EditAndDeriveBinding
{
    fn demand_from_source(
        input: &EditAndDerive,
    ) -> Result<ScoreDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ScoreDemand(input.graph))
    }
}
pub type ScoreGraph = ApplicationOutputGraph<
    ApplicationConnectionRef<
        GraphSchema,
        Entry,
        GraphOutput,
        UnownedFeature,
        ScoreInputPort,
        ScoreConnection,
    >,
    ApplicationOutputLeaf,
>;

pub(super) fn register_operations(
    schema: ApplicationSchemaDeclarationBuilder<GraphSchema>,
) -> ApplicationSchemaDeclarationBuilder<GraphSchema> {
    schema
        .declared_operation::<ScoreOp>(definition(ScoreOp::reference()))
        .application_mutation_binding::<ScoreBinding>()
}
pub(super) fn contracts(
    contracts: &mut WorthQueryApplicationContributionContracts<GraphSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    contracts.producer::<ScoreProducer>()?;
    contracts.conditional::<Ready>()?;
    Ok(())
}
pub(super) fn configure(
    setup: &mut WorthQueryApplicationContributionSetup<'_, GraphSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    setup.handler::<ScoreBinding, _>(Scorer)?;
    setup.producer::<ScoreProducer>(Scorer)?;
    setup.conditional::<Ready>(())?;
    Ok(())
}

pub(super) fn create_graph(
    writer: &mut CandidateWriter<'_, GraphSchema, super::producer::UpdateBinding>,
    node: &WorthQueryApplicationEffectEntity<GraphSchema, Node>,
) -> Result<(), Failure> {
    let graph = writer
        .create_entity_in_context(
            node,
            Graph::reference(),
            WorthQueryApplicationEntityKey::new("unclaimed-graph").map_err(execution)?,
        )
        .map_err(execution)?;
    writer
        .fragment(Records)
        .map_err(execution)?
        .write(
            &graph.for_fragment(),
            GraphFacts,
            &GraphRow {
                id: 3,
                left: 5,
                right: 0,
            },
            &mut |_, _| Ok(()),
        )
        .map_err(execution)
}
