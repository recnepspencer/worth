use super::{execution, schema::*, Failure};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    worth_query_identity, worth_query_structured_value_binding, WorthQueryAction, WorthQueryEdit,
};
use worth_query_host::facade::historical_cursor::EntityId;
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = GraphSchema, context = Desktop, namespace = GRAPHS, member, program, principal_only,
    input = EditGraphInput, operation = EditGraphOp, binding = EditGraphBinding,
    delivery = GraphEdited, result = UnitApplicationValueBinding, decision = EditTargets,
    access(
        read_entities: [Graph, Node];
        read_fields: [GraphRow::COL.id, NodeRow::COL.key];
        read_relations: [NodeOf];
        links: [Link];
        reads_records: [GraphFacts];
        writes: [GraphRow::COL.left, GraphRow::COL.right];
    )
)]
pub struct EditGraph {
    #[worth_query(scope = GraphRow::COL.id)]
    pub graph: u64,
    pub left: bool,
    pub value: u64,
    pub add_link: bool,
}

#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Graph, aspect = GraphFacts)]
pub struct GraphEdit {
    #[worth_query(column = GraphRow::COL.left)]
    pub left: FieldEdit<u64>,
    #[worth_query(column = GraphRow::COL.right)]
    pub right: FieldEdit<u64>,
}

impl GraphEdit {
    fn set(left: bool, value: u64) -> Self {
        if left {
            Self {
                left: FieldEdit::Set(value),
                right: FieldEdit::Keep,
            }
        } else {
            Self {
                left: FieldEdit::Keep,
                right: FieldEdit::Set(value),
            }
        }
    }
}

pub struct OwnerActions;
pub type EditTargets = (
    ObservedTarget<Graph>,
    Option<(ObservedTarget<Node>, ObservedTarget<Node>)>,
);

impl OperationHandler<GraphSchema, EditGraphBinding> for OwnerActions {
    fn decide(
        &self,
        input: &EditGraph,
        reader: &mut DecisionReader<'_, '_, '_, GraphSchema, EditGraphBinding>,
    ) -> Result<EditTargets, Failure> {
        let mut view = reader.fragment(Records).map_err(execution)?;
        let graph = view
            .resolve(GraphRow::COL.id.checked().map_err(execution)?, input.graph)
            .map_err(execution)?;
        view.read(&graph, GraphFacts, &mut |_, _| Ok(()))
            .map_err(execution)?;
        let endpoints = if input.add_link {
            let c = view
                .owned_child_by_key(&graph, NodeOf, &3_u64)
                .map_err(execution)?
                .unwrap();
            let external_graph = view
                .resolve(GraphRow::COL.id.checked().map_err(execution)?, 2_u64)
                .map_err(execution)?;
            let external = view
                .owned_child_by_key(&external_graph, NodeOf, &4_u64)
                .map_err(execution)?
                .unwrap();
            Some((
                view.target(&c).map_err(execution)?,
                view.target(&external).map_err(execution)?,
            ))
        } else {
            None
        };
        Ok((view.target(&graph).map_err(execution)?, endpoints))
    }

    fn build_candidate(
        &self,
        input: &EditGraph,
        (graph, endpoints): EditTargets,
        writer: &mut CandidateWriter<'_, GraphSchema, EditGraphBinding>,
    ) -> Result<(), Failure> {
        let edit = GraphEdit::set(input.left, input.value)
            .into_edit()
            .map_err(execution)?;
        let mut view = writer.fragment(Records).map_err(execution)?;
        let graph = view.target(&graph).map_err(execution)?;
        view.apply_edit(&graph, GraphFacts, edit)
            .map_err(execution)?;
        if let Some((from, to)) = endpoints {
            let from = view.target(&from).map_err(execution)?;
            let to = view.target(&to).map_err(execution)?;
            view.link(&from, Link, &to).map_err(execution)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = GraphSchema, context = Desktop, namespace = GRAPHS, member, program, principal_only,
    input = EditAndDeriveInput, operation = EditAndDeriveOp, binding = EditAndDeriveBinding,
    delivery = GraphEditedAndDerived, result = UnitApplicationValueBinding,
    decision = CoupledEditTargets,
    access(
        read_entities: [Graph, Node];
        read_fields: [GraphRow::COL.id, NodeRow::COL.key];
        read_relations: [NodeOf];
        reads_records: [GraphFacts, NodeFacts];
        writes: [GraphRow::COL.left, GraphRow::COL.right, NodeRow::COL.note];
    )
)]
pub struct EditAndDerive {
    #[worth_query(scope = GraphRow::COL.id)]
    pub graph: u64,
    pub left: bool,
    pub value: u64,
}

pub type CoupledEditTargets = (ObservedTarget<Graph>, Option<ObservedTarget<Node>>);

#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Node, aspect = NodeFacts)]
struct NodeNoteEdit {
    #[worth_query(column = NodeRow::COL.note)]
    note: FieldEdit<u64>,
}

impl OperationHandler<GraphSchema, EditAndDeriveBinding> for OwnerActions {
    fn decide(
        &self,
        input: &EditAndDerive,
        reader: &mut DecisionReader<'_, '_, '_, GraphSchema, EditAndDeriveBinding>,
    ) -> Result<CoupledEditTargets, Failure> {
        let mut view = reader.fragment(Records).map_err(execution)?;
        let graph = view
            .resolve(GraphRow::COL.id.checked().map_err(execution)?, input.graph)
            .map_err(execution)?;
        view.read(&graph, GraphFacts, &mut |_, _| Ok(()))
            .map_err(execution)?;
        let edits_note = matches!(input.value, EDIT_OUTPUT_NOTE | EDIT_PRESERVED_OUTPUT_NOTE);
        let node = if input.left && edits_note {
            let node = view
                .owned_child_by_key(&graph, NodeOf, &1_u64)
                .map_err(execution)?
                .expect("the coupled base published node one");
            view.read(&node, NodeFacts, &mut |_, _| Ok(()))
                .map_err(execution)?;
            Some(view.target(&node).map_err(execution)?)
        } else {
            None
        };
        Ok((view.target(&graph).map_err(execution)?, node))
    }

    fn build_candidate(
        &self,
        input: &EditAndDerive,
        (graph, node): CoupledEditTargets,
        writer: &mut CandidateWriter<'_, GraphSchema, EditAndDeriveBinding>,
    ) -> Result<(), Failure> {
        let edit = GraphEdit::set(input.left, input.value)
            .into_edit()
            .map_err(execution)?;
        let mut view = writer.fragment(Records).map_err(execution)?;
        let graph = view.target(&graph).map_err(execution)?;
        view.apply_edit(&graph, GraphFacts, edit)
            .map_err(execution)?;
        if let Some(node) = node {
            let node = view.target(&node).map_err(execution)?;
            let edit = NodeNoteEdit {
                note: FieldEdit::Set(input.value),
            }
            .into_edit()
            .map_err(execution)?;
            view.apply_edit(&node, NodeFacts, edit).map_err(execution)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Observation {
    pub nodes: [EntityId; 3],
    pub links: Vec<(EntityId, EntityId)>,
    pub annotation: Vec<AnnotationObservation>,
    pub node_one_values: (u64, u64),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AnnotationObservation {
    pub endpoints: (EntityId, EntityId),
    pub identity: (u32, u64, u32),
}

worth_query_structured_value_binding!(pub ObservationBinding for Observation {
    identity: worth_query_identity!(GRAPHS, result)
});

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = GraphSchema, context = Desktop, namespace = GRAPHS, member, program, principal_only,
    input = InspectInput, operation = InspectOp, binding = InspectBinding,
    delivery = GraphInspected, result = ObservationBinding, decision = Observation,
    access(
        read_entities: [Graph, Node];
        read_fields: [GraphRow::COL.id, NodeRow::COL.key, NodeRow::COL.note, NodeRow::COL.score];
        read_relations: [NodeOf, Link, Annotation];
    )
)]
pub struct Inspect {
    #[worth_query(scope = GraphRow::COL.id)]
    pub graph: u64,
}

impl OperationHandler<GraphSchema, InspectBinding> for OwnerActions {
    fn decide(
        &self,
        input: &Inspect,
        reader: &mut DecisionReader<'_, '_, '_, GraphSchema, InspectBinding>,
    ) -> Result<Observation, Failure> {
        let graph = reader
            .resolve_entity(GraphRow::COL.id, input.graph)
            .map_err(execution)?;
        let mut child = |key| -> Result<_, Failure> {
            let node = reader
                .owned_child_by_key(NodeOf, &graph, &key)
                .map_err(execution)?;
            Ok(node.expect("the graph owns this keyed node"))
        };
        let nodes = [child(1_u64)?, child(2_u64)?, child(3_u64)?];
        let mut links = Vec::new();
        let mut annotation = Vec::new();
        for node in &nodes {
            links.extend(
                reader
                    .relations_from(Link::reference(), node)
                    .map_err(execution)?
                    .iter()
                    .map(|edge| (edge.from().entity_id(), edge.to().entity_id())),
            );
            annotation.extend(
                reader
                    .relations_from(Annotation::reference(), node)
                    .map_err(execution)?
                    .iter()
                    .map(|edge| {
                        let id = edge.relation_id();
                        AnnotationObservation {
                            endpoints: (edge.from().entity_id(), edge.to().entity_id()),
                            identity: (
                                id.partition_value(),
                                id.local_slot_value(),
                                id.generation_value(),
                            ),
                        }
                    }),
            );
        }
        links.sort_unstable();
        let node_one_values = (
            reader
                .field(&nodes[0], NodeRow::COL.note)
                .map_err(execution)?
                .unwrap(),
            reader
                .field(&nodes[0], NodeRow::COL.score)
                .map_err(execution)?
                .unwrap(),
        );
        Ok(Observation {
            nodes: nodes.map(|node| node.entity_id()),
            links,
            annotation,
            node_one_values,
        })
    }

    fn build_candidate(
        &self,
        _: &Inspect,
        observation: Observation,
        _: &mut CandidateWriter<'_, GraphSchema, InspectBinding>,
    ) -> Result<Observation, Failure> {
        Ok(observation)
    }
}
