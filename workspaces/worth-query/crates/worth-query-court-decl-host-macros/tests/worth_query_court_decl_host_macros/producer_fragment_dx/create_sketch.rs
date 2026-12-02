//! Give a retirement co-anchor an authored birth after its source.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::ApplicationMutationIntent,
    application_schema::UnitApplicationValueBinding, WorthQueryAction,
};
use worth_query_host::facade::primary_graph::*;

use super::{execution, schema::*, Failure};

type Source = WorthQueryInvariantMutationTarget<SketchSchema, Sketch>;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    input = CreateSketchInput, operation = CreateSketchOp, binding = CreateSketchBinding,
    delivery = SketchCreated, result = UnitApplicationValueBinding,
    decision = Source, program, principal_only,
    access(
        read_entities: [Sketch];
        read_fields: [SketchRow::COL.id];
        creates: [Sketch];
        writes: [SketchRow::COL.id, StampRow::COL.stamp];
    )
)]
pub struct CreateSketch {
    #[worth_query(scope = SketchRow::COL.id)]
    pub source: u64,
    pub new_sketch: u64,
}

pub struct CreateSketchHandler;
impl OperationHandler<SketchSchema, CreateSketchBinding> for CreateSketchHandler {
    fn decide(
        &self,
        input: &CreateSketch,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, CreateSketchBinding>,
    ) -> Result<Source, Failure> {
        let source = reader
            .resolve_entity(SketchRow::COL.id, input.source)
            .map_err(execution)?;
        reader.mutation_target(&source).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &CreateSketch,
        source: Source,
        writer: &mut CandidateWriter<'_, SketchSchema, CreateSketchBinding>,
    ) -> Result<(), Failure> {
        let source = writer.projected_entity(&source).map_err(execution)?;
        let key = WorthQueryApplicationEntityKey::new(format!("sketch-{}", input.new_sketch))
            .map_err(execution)?;
        let created = writer
            .create_entity_in_context(&source, Sketch::reference(), key)
            .map_err(execution)?;
        writer
            .initialize_field(&created, SketchRow::COL.id, input.new_sketch)
            .map_err(execution)?;
        writer
            .initialize_field(&created, StampRow::COL.stamp, 0)
            .map_err(execution)
    }
}
