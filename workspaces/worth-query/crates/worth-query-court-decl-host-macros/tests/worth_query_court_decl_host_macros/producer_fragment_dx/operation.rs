//! The two operations a sketch's outline is published through, their output
//! roles, and what their producers may read of a previous publication. None
//! reads the sketch's stamp, so no outline may depend on it.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::*, application_schema::*, worth_query_operation, WorthQueryAction,
};

use super::decision::{First, Later};
use super::outline_link::OutlineLink;
use super::schema::*;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    input = FirstOutlineInput, operation = FirstOutlineOp, binding = FirstOutlineBinding,
    result = UnitApplicationValueBinding, decision = First, program,
    outputs = FirstOutputs, require_from_query = ReadSketchQuery,
    access(
        read_entities: [Sketch, Element, Outline];
        read_fields: [SketchRow::COL.id];
        reads_records: [ElementFacts];
        read_relations: [ElementOf];
        reads_one_of: [SolveCases];
        creates: [Outline];
        links: [OutlineOf, OutlineLink];
        writes_records: [OutlineFacts];
        reads_one_of: [OutlineMarkCases];
        writes_one_of: [OutlineMarkCases];
    )
)]
pub struct FirstOutline {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
}
impl ApplicationOperationAuthorization<SketchSchema> for FirstOutlineOp {
    type Mode = PrincipalOnly;
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    input = LaterOutlineInput, operation = LaterOutlineOp, binding = LaterOutlineBinding,
    result = UnitApplicationValueBinding, decision = Later, program,
    outputs = LaterOutputs, require_from_query = ReadSketchQuery,
    access(
        read_entities: [Sketch, Element, Outline];
        read_fields: [SketchRow::COL.id, OutlineRow::COL.sketch];
        reads_records: [ElementFacts, OutlineFacts];
        read_relations: [ElementOf, OutlineOf, OutlineLink];
        unlinks: [OutlineLink];
        reads_one_of: [SolveCases, OutlineMarkCases];
        writes_one_of: [OutlineMarkCases];
        writes: [OutlineRow::COL.runs, OutlineRow::COL.captured, OutlineRow::COL.predecessor];
    )
)]
pub struct LaterOutline {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
}
impl ApplicationOperationAuthorization<SketchSchema> for LaterOutlineOp {
    type Mode = PrincipalOnly;
}

worth_query_operation!(pub ReadElements for SketchSchema, input FirstOutlineInput; access {
    read_entities: [Sketch, Element];
    read_fields: [SketchRow::COL.id];
    reads_records: [ElementFacts];
    read_relations: [ElementOf];
    reads_one_of: [SolveCases];
    principal_only: [];
});
impl ApplicationOperationAuthorization<SketchSchema> for ReadElements {
    type Mode = PrincipalOnly;
}
// The same reads without the elements' solve cases.
worth_query_operation!(pub ReadElementRows for SketchSchema, input FirstOutlineInput; access {
    read_entities: [Sketch, Element];
    read_fields: [SketchRow::COL.id];
    reads_records: [ElementFacts];
    read_relations: [ElementOf];
    principal_only: [];
});

impl ApplicationOperationAuthorization<SketchSchema> for ReadElementRows {
    type Mode = PrincipalOnly;
}

pub struct FirstOutputs;
pub struct CreatedOutline;
impl WorthQueryApplicationOutputRole for CreatedOutline {
    type Schema = SketchSchema;
    type Contract = FirstOutputs;
    type Entity = Outline;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "outline";
}
impl ApplicationMutationOutputContract<SketchSchema> for FirstOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<CreatedOutline as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

pub struct LaterOutputs;
pub struct KeptOutline;
impl WorthQueryApplicationOutputRole for KeptOutline {
    type Schema = SketchSchema;
    type Contract = LaterOutputs;
    type Entity = Outline;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "outline";
}
impl ApplicationMutationOutputContract<SketchSchema> for LaterOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<KeptOutline as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}
