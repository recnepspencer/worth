//! Drive a real row substitution and deletion ahead of the staged probe.
use super::super::schema::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{CanonicalF64, UnitApplicationValueBinding},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
};

type Target = WorthQueryInvariantMutationTarget<SpatialSchema, Edge>;
type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = SpatialSchema, context = Studio, namespace = SPATIAL, member,
    input = EditItemInput, operation = EditItemOp, binding = EditItemBinding,
    delivery = ItemEdited, result = UnitApplicationValueBinding,
    decision = Target, program, principal_only,
    access(
        read_entities: [Edge];
        read_fields: [EdgeRow::COL.edge_id, EdgeRow::COL.min_x, EdgeRow::COL.min_y,
            EdgeRow::COL.min_z, EdgeRow::COL.max_x, EdgeRow::COL.max_y, EdgeRow::COL.max_z];
        writes: [EdgeRow::COL.min_x, EdgeRow::COL.min_y, EdgeRow::COL.min_z,
            EdgeRow::COL.max_x, EdgeRow::COL.max_y, EdgeRow::COL.max_z];
        deletes: [Edge];
    )
)]
pub struct EditItem {
    #[worth_query(scope = EdgeRow::COL.edge_id)]
    id: u64,
    position: Option<[CanonicalF64; 3]>,
}

impl EditItem {
    pub fn move_to(id: u64, position: [f64; 3]) -> Self {
        Self {
            id,
            position: Some(position.map(CanonicalF64::from_f64)),
        }
    }

    pub fn delete(id: u64) -> Self {
        Self { id, position: None }
    }
}

fn fail(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

pub struct EditItemHandler;

impl OperationHandler<SpatialSchema, EditItemBinding> for EditItemHandler {
    fn decide(
        &self,
        input: &EditItem,
        reader: &mut DecisionReader<'_, '_, '_, SpatialSchema, EditItemBinding>,
    ) -> Result<Target, Failure> {
        let entity = reader
            .resolve_entity(EdgeRow::COL.edge_id, input.id)
            .map_err(fail)?;
        reader.entity(&entity, Edge::reference()).map_err(fail)?;
        if input.position.is_some() {
            reader.field(&entity, EdgeRow::COL.min_x).map_err(fail)?;
            reader.field(&entity, EdgeRow::COL.min_y).map_err(fail)?;
            reader.field(&entity, EdgeRow::COL.min_z).map_err(fail)?;
            reader.field(&entity, EdgeRow::COL.max_x).map_err(fail)?;
            reader.field(&entity, EdgeRow::COL.max_y).map_err(fail)?;
            reader.field(&entity, EdgeRow::COL.max_z).map_err(fail)?;
        }
        reader.mutation_target(&entity).map_err(fail)
    }

    fn build_candidate(
        &self,
        input: &EditItem,
        item: Target,
        writer: &mut CandidateWriter<'_, SpatialSchema, EditItemBinding>,
    ) -> Result<(), Failure> {
        let item = writer.projected_entity(&item).map_err(fail)?;
        if let Some([x, y, z]) = input.position {
            writer
                .write_field(&item, EdgeRow::COL.min_x, x)
                .map_err(fail)?;
            writer
                .write_field(&item, EdgeRow::COL.min_y, y)
                .map_err(fail)?;
            writer
                .write_field(&item, EdgeRow::COL.min_z, z)
                .map_err(fail)?;
            writer
                .write_field(&item, EdgeRow::COL.max_x, x)
                .map_err(fail)?;
            writer
                .write_field(&item, EdgeRow::COL.max_y, y)
                .map_err(fail)?;
            writer
                .write_field(&item, EdgeRow::COL.max_z, z)
                .map_err(fail)
        } else {
            writer.delete_entity(Edge::reference(), &item).map_err(fail)
        }
    }
}
