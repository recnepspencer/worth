//! Resize the scoped part through its two dimension fields.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_schema::UnitApplicationValueBinding, WorthQueryAction};
use worth_query_host::facade::primary_graph::*;

use super::{execution, schema::*, sizing::PartHandler, Failure};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = ResizeInput, operation = ResizeOp, binding = ResizeBinding,
    delivery = Resized, result = UnitApplicationValueBinding,
    decision = ResizedPart, program, principal_only,
    access(
        read_fields: [PartRow::COL.width, PartRow::COL.depth];
        writes: [PartRow::COL.width, PartRow::COL.depth];
    )
)]
pub struct Resize {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub increase: u64,
}

pub struct ResizedPart {
    target: WorthQueryInvariantMutationTarget<PartSchema, Part>,
    width: u64,
    depth: u64,
}

impl OperationHandler<PartSchema, ResizeBinding> for PartHandler {
    fn decide(
        &self,
        input: &Resize,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, ResizeBinding>,
    ) -> Result<ResizedPart, Failure> {
        let part = reader.scope().clone();
        let width = reader.field(&part, PartRow::COL.width)?.unwrap();
        let depth = reader.field(&part, PartRow::COL.depth)?.unwrap();
        Ok(ResizedPart {
            target: reader.mutation_target(&part)?,
            width: width + input.increase,
            depth: depth + input.increase,
        })
    }

    fn build_candidate(
        &self,
        _: &Resize,
        part: ResizedPart,
        writer: &mut CandidateWriter<'_, PartSchema, ResizeBinding>,
    ) -> Result<(), Failure> {
        let target = writer.projected_entity(&part.target).map_err(execution)?;
        writer
            .write_field(&target, PartRow::COL.width, part.width)
            .map_err(execution)?;
        writer
            .write_field(&target, PartRow::COL.depth, part.depth)
            .map_err(execution)
    }
}
