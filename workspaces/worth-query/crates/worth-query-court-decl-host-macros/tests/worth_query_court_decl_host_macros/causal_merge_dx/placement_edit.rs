//! An authored relation edit with no coupled output writer.
use super::frame_dependency::{
    link_placement, placement_target, Frame, FrameRow, PlacedOn, Placement,
};
use super::schema::*;
use super::Failure;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = LinkFrameInput, operation = LinkFrameOp, binding = LinkFrameBinding,
    delivery = FrameLinked, result = UnitApplicationValueBinding,
    decision = Placement, program, principal_only,
    access(
        read_entities: [Part, Frame];
        read_fields: [PartRow::COL.id, FrameRow::COL.id];
        links: [PlacedOn];
    )
)]
pub struct LinkFrame {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub frame: u64,
}

pub struct LinkFrameHandler;
impl OperationHandler<PartSchema, LinkFrameBinding> for LinkFrameHandler {
    fn decide(
        &self,
        input: &LinkFrame,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, LinkFrameBinding>,
    ) -> Result<Placement, Failure> {
        placement_target(input.part, input.frame, reader)
    }

    fn build_candidate(
        &self,
        input: &LinkFrame,
        placement: Placement,
        writer: &mut CandidateWriter<'_, PartSchema, LinkFrameBinding>,
    ) -> Result<(), Failure> {
        link_placement(input.part, input.frame, placement, writer)
    }
}
