//! Registered readings over an owned graph and the workspace population.
use super::schema::*;
use worth_query_decl::facade::WorthQueryReading;
use worth_query_host::facade::{
    application_contribution::{
        WorthQueryManagedComputationCheckpoint as Checkpoint, WorthQueryManagedComputationDenial,
    },
    primary_graph::{
        InspectProjectionReader, WorthQueryInvariantEntityIdentity as Identity,
        WorthQueryReading as Reading,
    },
};

type Reader<'a, 'b, Operation> = InspectProjectionReader<'a, 'b, GraphSchema, Operation>;
type Computed<T> = Result<T, WorthQueryManagedComputationDenial<String>>;

#[derive(WorthQueryReading)]
#[worth_query(
    schema = GraphSchema, identity = "fresh-relation.node-score", scope = Graph,
    root = GraphRow::COL.id, context = Desktop, stopped = String,
    reads(entities(Graph, Node), relations(NodeOf))
)]
pub struct NodeScore;

impl Reading<GraphSchema> for NodeScore {
    type Observation = u64;
    type Value = u64;

    fn observe(
        &self,
        reader: &mut Reader<'_, '_, NodeScoreRead>,
        graph: &Identity<GraphSchema, Graph>,
        (): &(),
    ) -> Result<u64, String> {
        let node = reader
            .decision_owned_child_by_key::<NodeOf, _>(graph, &1_u64)
            .map_err(|cause| format!("{cause:?}"))?
            .ok_or("missing keyed child")?;
        reader
            .field(&node, NodeRow::COL.score)
            .ok_or_else(|| "missing score".into())
    }

    fn compute(&self, score: u64, _: &mut Checkpoint<'_>) -> Computed<u64> {
        Ok(score)
    }
}

#[derive(WorthQueryReading)]
#[worth_query(
    schema = GraphSchema, identity = "fresh-relation.graph-population", scope = Graph,
    root = GraphRow::COL.id, context = Desktop, stopped = String,
    reads(entities(Graph))
)]
pub struct GraphPopulation;

impl Reading<GraphSchema> for GraphPopulation {
    type Observation = (usize, u64);
    type Value = (usize, u64);

    fn observe(
        &self,
        reader: &mut Reader<'_, '_, GraphPopulationRead>,
        _: &Identity<GraphSchema, Graph>,
        (): &(),
    ) -> Result<Self::Observation, String> {
        // Every graph has right = 0. This walks the entire workspace's
        // posting list, then reads each graph to compute one aggregate.
        let graphs = reader
            .decision_select_entities(GraphRow::COL.right, 0, 256)
            .map_err(|cause| format!("{cause:?}"))?;
        let mut total = 0;
        for graph in &graphs {
            total += reader
                .field(graph, GraphRow::COL.left)
                .ok_or("missing value")?;
        }
        Ok((graphs.len(), total))
    }

    fn compute(
        &self,
        population: Self::Observation,
        _: &mut Checkpoint<'_>,
    ) -> Computed<Self::Value> {
        Ok(population)
    }
}
