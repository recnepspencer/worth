use super::{execution, schema::*, Failure};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{OperationReads, UnitApplicationValueBinding},
    WorthQueryAction, WorthQueryProducer,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

type Target<E> = WorthQueryInvariantMutationTarget<GraphSchema, E>;
type Nodes = (Target<Node>, Target<Node>, Target<Node>);

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = GraphSchema, context = Desktop, namespace = GRAPHS, member,
    input = InitialInput, operation = InitialOp, binding = InitialBinding,
    result = UnitApplicationValueBinding, decision = Target<Graph>,
    outputs = InitialOutputs, require_from_query = ReadGraphQuery, principal_only,
    access(
        read_entities: [Graph];
        read_fields: [GraphRow::COL.id];
        creates: [Node];
        writes_records: [NodeFacts];
        links: [NodeOf, Link, Annotation];
    )
)]
pub struct Initialize {
    #[worth_query(scope = GraphRow::COL.id)]
    pub graph: u64,
}

macro_rules! preserve_action {
    ($intent:ident, $input:ident, $op:ident, $binding:ident, $($access:tt)*) => {
        #[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
        #[worth_query(
            schema = GraphSchema, context = Desktop, namespace = GRAPHS, member,
            input = $input, operation = $op, binding = $binding,
            result = UnitApplicationValueBinding, decision = Nodes,
            outputs = KeptOutputs, require_from_query = ReadGraphQuery, principal_only,
            access(read_entities: [Node]; $($access)*)
        )]
        pub struct $intent {
            #[worth_query(scope = GraphRow::COL.id)]
            pub graph: u64,
            pub left: u64,
            pub right: u64,
        }
    };
}

preserve_action!(Update, UpdateInput, UpdateOp, UpdateBinding,
    read_relations: [Link]; links: [Link]; unlinks: [Link];
    read_fields: [NodeRow::COL.score]; writes: [NodeRow::COL.score];
    creates: [Graph]; writes_records: [GraphFacts];);
preserve_action!(Replace, ReplaceInput, ReplaceOp, ReplaceBinding,
    links: [Link]; unlinks: [Link]; writes: [NodeRow::COL.payload];);

impl OperationReads<ReplaceOp> for Link {}

macro_rules! outputs {
    ($contract:ident, $action:ty, $a:ident, $b:ident, $c:ident) => {
        pub struct $contract;
        outputs!(@role $contract, $action, $a, "a");
        outputs!(@role $contract, $action, $b, "b");
        outputs!(@role $contract, $action, $c, "c");
        impl ApplicationMutationOutputContract<GraphSchema> for $contract {
            const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[
                <$a as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
                <$b as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
                <$c as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR,
            ];
        }
    };
    (@role $contract:ident, $action:ty, $role:ident, $name:literal) => {
        pub struct $role;
        impl WorthQueryApplicationOutputRole for $role {
            type Schema = GraphSchema;
            type Contract = $contract;
            type Entity = Node;
            type Action = $action;
            type Cardinality = WorthQueryExactlyOneOutput;
            const NAME: &'static str = $name;
        }
    };
}
outputs!(
    InitialOutputs,
    WorthQueryCreateOutput,
    CreatedA,
    CreatedB,
    CreatedC
);
outputs!(KeptOutputs, WorthQueryPreserveOutput, KeptA, KeptB, KeptC);

const FAMILY: &str = "fresh-relation.nodes";
pub struct NodeFamily;
impl WorthQueryProducerOutputFamily<GraphSchema> for NodeFamily {
    type Source = ReadGraphBinding;
    type Entity = Node;
    const IDENTITY: &'static str = FAMILY;
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[
        WorthQueryProducerApplicability::new(FAMILY, WorthQueryProducerLifecyclePosture::Initial),
        WorthQueryProducerApplicability::new(FAMILY, WorthQueryProducerLifecyclePosture::Preserve),
    ];

    fn profile_kind(_: &GraphView) -> &'static str {
        FAMILY
    }
}

#[derive(Clone)]
pub struct NodeDemand(pub u64);
impl WorthQueryApplicationOutputDemand<GraphSchema> for NodeDemand {
    type OutputFamily = NodeFamily;
    fn source_intent(&self) -> ReadGraph {
        ReadGraph { graph: self.0 }
    }
}

macro_rules! producer {
    ($producer:ident, $identity:literal, $binding:ident, $intent:ident, $role:ident,
     $posture:ident, $prepare:expr $(, $option:ident = $value:expr)* $(,)?) => {
        #[derive(WorthQueryProducer)]
        #[worth_query(
            schema = GraphSchema, identity = $identity, operation = $binding, family = NodeFamily,
            provider = Deriver, role = $role, reuse = "exact-source",
            applicability = &[WorthQueryProducerApplicability::new(
                FAMILY, WorthQueryProducerLifecyclePosture::$posture,
            )],
            ownership = ProducerPublicationOwnership::SourceScopeCascade,
            $($option = $value,)*
        )]
        pub struct $producer;
        impl WorthQueryApplicationProducerProvider<GraphSchema, $producer> for Deriver {
            type DenialValue = WorthQueryUndeclaredProducerDenial;
            const SEMANTIC_IDENTITY: &'static str = $identity;
            fn operation_input(&self, graph: &GraphView) -> $intent {
                ($prepare)(graph)
            }
            fn idempotency_key(&self, _: &GraphView, identity: &[u8; 32]) -> u64 {
                u64::from_le_bytes(identity[..8].try_into().unwrap())
            }
        }
    };
}

pub struct Deriver;
producer!(
    Initial,
    "fresh-relation.initial",
    InitialBinding,
    Initialize,
    CreatedA,
    Initial,
    |graph: &GraphView| Initialize { graph: graph.id },
    fresh_evaluation = true
);
producer!(
    Ordinary,
    "fresh-relation.ordinary",
    UpdateBinding,
    Update,
    KeptA,
    Preserve,
    |graph: &GraphView| Update {
        graph: graph.id,
        left: graph.left,
        right: graph.right
    }
);
producer!(
    Fresh,
    "fresh-relation.fresh",
    ReplaceBinding,
    Replace,
    KeptA,
    Preserve,
    |graph: &GraphView| Replace {
        graph: graph.id,
        left: graph.left,
        right: graph.right
    },
    fresh_evaluation = true,
    merge_only = true
);

const RELATIONAL: Option<&[WorthQueryOperationDurableCapability]> =
    Some(&[WorthQueryOperationDurableCapability::RelationalMutation]);

impl OperationHandler<GraphSchema, InitialBinding> for Deriver {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }

    fn decide(
        &self,
        input: &Initialize,
        reader: &mut DecisionReader<'_, '_, '_, GraphSchema, InitialBinding>,
    ) -> Result<Target<Graph>, Failure> {
        let graph = reader
            .resolve_entity(GraphRow::COL.id, input.graph)
            .map_err(execution)?;
        reader.mutation_target(&graph).map_err(execution)
    }

    fn build_candidate(
        &self,
        _: &Initialize,
        graph: Target<Graph>,
        writer: &mut CandidateWriter<'_, GraphSchema, InitialBinding>,
    ) -> Result<(), Failure> {
        let graph = writer.projected_entity(&graph).map_err(execution)?;
        let mut create = |key| -> Result<_, Failure> {
            let node = writer
                .create_entity_in_context(
                    &graph,
                    Node::reference(),
                    WorthQueryApplicationEntityKey::new(format!("node-{key}"))
                        .map_err(execution)?,
                )
                .map_err(execution)?;
            let mut view = writer.fragment(Records).map_err(execution)?;
            let target = node.for_fragment();
            view.write(
                &target,
                NodeFacts,
                &NodeRow {
                    key,
                    note: 0,
                    score: 0,
                    payload: None,
                },
                &mut |_, _| Ok(()),
            )
            .map_err(execution)?;
            view.link(&target, NodeOf, &graph.for_fragment())
                .map_err(execution)?;
            Ok(node)
        };
        let a = create(1)?;
        let b = create(2)?;
        let c = create(3)?;
        writer
            .link(Link::reference(), "ab", &a, &b)
            .map_err(execution)?;
        writer
            .link(Link::reference(), "bc", &b, &c)
            .map_err(execution)?;
        writer
            .link(Annotation::reference(), "annotation", &c, &a)
            .map_err(execution)?;
        writer.create_output::<CreatedA>(&a).map_err(execution)?;
        writer.create_output::<CreatedB>(&b).map_err(execution)?;
        writer.create_output::<CreatedC>(&c).map_err(execution)
    }
}

type Identity<E> = WorthQueryInvariantEntityIdentity<GraphSchema, E>;

fn prior<B: ApplicationMutationBinding<GraphSchema>>(
    reader: &mut DecisionReader<'_, '_, '_, GraphSchema, B>,
) -> Result<(Identity<Node>, Identity<Node>, Identity<Node>), Failure>
where
    Node: OperationReads<B::Operation>,
{
    Ok((
        reader
            .prior_output_preserved_or_created::<UpdateBinding, KeptA, InitialBinding, CreatedA>()
            .map_err(execution)?,
        reader
            .prior_output_preserved_or_created::<UpdateBinding, KeptB, InitialBinding, CreatedB>()
            .map_err(execution)?,
        reader
            .prior_output_preserved_or_created::<UpdateBinding, KeptC, InitialBinding, CreatedC>()
            .map_err(execution)?,
    ))
}

impl OperationHandler<GraphSchema, UpdateBinding> for Deriver {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }

    fn decide(
        &self,
        input: &Update,
        reader: &mut DecisionReader<'_, '_, '_, GraphSchema, UpdateBinding>,
    ) -> Result<Nodes, Failure> {
        let (a, b, c) = prior(reader)?;
        match input.left {
            REMOVE_BASE_LINK => {
                reader
                    .relations_from(Link::reference(), &a)
                    .map_err(execution)?;
            }
            REMOVE_NEW_LINK => {
                reader
                    .relations_from(Link::reference(), &c)
                    .map_err(execution)?;
            }
            _ => {}
        }
        Ok((
            reader.write_target(&a).map_err(execution)?,
            reader.mutation_target(&b).map_err(execution)?,
            reader.mutation_target(&c).map_err(execution)?,
        ))
    }

    fn build_candidate(
        &self,
        input: &Update,
        (a, b, c): Nodes,
        writer: &mut CandidateWriter<'_, GraphSchema, UpdateBinding>,
    ) -> Result<(), Failure> {
        let a = writer.projected_entity(&a).map_err(execution)?;
        let b = writer.projected_entity(&b).map_err(execution)?;
        let c = writer.projected_entity(&c).map_err(execution)?;
        match input.left {
            REMOVE_BASE_LINK => writer
                .unlink(Link::reference(), &a, &b)
                .map_err(execution)?,
            REMOVE_NEW_LINK => writer
                .unlink(Link::reference(), &c, &b)
                .map_err(execution)?,
            EDIT_OUTPUT_NOTE => writer
                .write_field(&a, NodeRow::COL.score, 10)
                .map_err(execution)?,
            CREATE_UNCLAIMED_GRAPH => super::unowned_output::create_graph(writer, &a)?,
            _ => {}
        }
        if matches!(input.left, 1 | EDIT_PRESERVED_OUTPUT_NOTE) {
            writer
                .link(Link::reference(), "cb", &c, &b)
                .map_err(execution)?;
        }
        if input.right == 1 {
            writer
                .link(Link::reference(), "ba", &b, &a)
                .map_err(execution)?;
        }
        writer.preserve_output::<KeptA>(&a).map_err(execution)?;
        writer.preserve_output::<KeptB>(&b).map_err(execution)?;
        writer.preserve_output::<KeptC>(&c).map_err(execution)
    }
}

impl OperationHandler<GraphSchema, ReplaceBinding> for Deriver {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }

    fn decide(
        &self,
        _: &Replace,
        reader: &mut DecisionReader<'_, '_, '_, GraphSchema, ReplaceBinding>,
    ) -> Result<Nodes, Failure> {
        let (a, b, c) = prior(reader)?;
        Ok((
            reader.mutation_target(&a).map_err(execution)?,
            reader.mutation_target(&b).map_err(execution)?,
            reader.mutation_target(&c).map_err(execution)?,
        ))
    }

    fn build_candidate(
        &self,
        input: &Replace,
        (a, b, c): Nodes,
        writer: &mut CandidateWriter<'_, GraphSchema, ReplaceBinding>,
    ) -> Result<(), Failure> {
        let a = writer.projected_entity(&a).map_err(execution)?;
        let b = writer.projected_entity(&b).map_err(execution)?;
        let c = writer.projected_entity(&c).map_err(execution)?;
        if matches!(input.left, 1 | REMOVE_BASE_LINK | REMOVE_NEW_LINK) && input.right == 1 {
            writer
                .link(Link::reference(), "ac", &a, &c)
                .map_err(execution)?;
            if input.graph == 1 && input.left == 1 {
                let mut view = writer.fragment(Records).map_err(execution)?;
                view.stage_and_write_blob(&a.for_fragment(), NodeRow::COL.payload, &vec![42; 2 * 1024 * 1024])
                    .map_err(execution)?;
            }
        }
        writer.preserve_output::<KeptA>(&a).map_err(execution)?;
        writer.preserve_output::<KeptB>(&b).map_err(execution)?;
        writer.preserve_output::<KeptC>(&c).map_err(execution)
    }
}
