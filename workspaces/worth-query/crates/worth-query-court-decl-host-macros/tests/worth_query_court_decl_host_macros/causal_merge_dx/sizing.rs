//! The actions an owner runs on a part: each sets one of its sides.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, *},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::*;

use super::schema::*;
use super::{execution, Failure};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = WidenInput, operation = WidenOp, binding = WidenBinding,
    delivery = PartWidened, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Part>, program, principal_only,
    access(
        read_entities: [Part];
        read_fields: [PartRow::COL.id];
        reads_records: [PartFacts];
        writes: [PartRow::COL.width];
    )
)]
pub struct Widen {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub width: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = WidenAndMeasureInput, operation = WidenAndMeasureOp, binding = WidenAndMeasureBinding,
    delivery = PartWidenedAndMeasured, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Part>, program, principal_only,
    access(
        read_entities: [Part];
        read_fields: [PartRow::COL.id];
        reads_records: [PartFacts];
        writes: [PartRow::COL.width];
    )
)]
pub struct WidenAndMeasure {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub width: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = DeepenInput, operation = DeepenOp, binding = DeepenBinding,
    delivery = PartDeepened, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Part>, program, principal_only,
    access(
        read_entities: [Part];
        read_fields: [PartRow::COL.id];
        reads_records: [PartFacts];
        writes: [PartRow::COL.depth];
    )
)]
pub struct Deepen {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub depth: u64,
}

pub struct PartHandler;

/// Resolve the part and observe its facts, as both actions do.
fn observed<Binding>(
    part: u64,
    reader: &mut DecisionReader<'_, '_, '_, PartSchema, Binding>,
) -> Result<ObservedTarget<Part>, Failure>
where
    Binding:
        worth_query_decl::facade::application_operation::ApplicationMutationBinding<PartSchema>,
{
    let id = PartRow::COL.id.checked().map_err(execution)?;
    let mut view = reader.fragment(Records).map_err(execution)?;
    let part = view.resolve(id, part).map_err(execution)?;
    view.read(&part, PartFacts, &mut |_, _| Ok(()))
        .map_err(execution)?;
    view.target(&part).map_err(execution)
}

/// Apply one size edit to the observed part.
fn resize<Binding>(
    edit: PartSize,
    part: ObservedTarget<Part>,
    writer: &mut CandidateWriter<'_, PartSchema, Binding>,
) -> Result<(), Failure>
where
    Binding:
        worth_query_decl::facade::application_operation::ApplicationMutationBinding<PartSchema>,
{
    let edit = edit.into_edit().map_err(execution)?;
    let mut view = writer.fragment(Records).map_err(execution)?;
    let part = view.target(&part).map_err(execution)?;
    view.apply_edit(&part, PartFacts, edit).map_err(execution)
}

impl OperationHandler<PartSchema, WidenBinding> for PartHandler {
    fn decide(
        &self,
        input: &Widen,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, WidenBinding>,
    ) -> Result<ObservedTarget<Part>, Failure> {
        observed(input.part, reader)
    }
    fn build_candidate(
        &self,
        input: &Widen,
        part: ObservedTarget<Part>,
        writer: &mut CandidateWriter<'_, PartSchema, WidenBinding>,
    ) -> Result<(), Failure> {
        let edit = PartSize {
            width: FieldEdit::Set(input.width),
            depth: FieldEdit::Keep,
        };
        resize(edit, part, writer)
    }
}

impl OperationHandler<PartSchema, WidenAndMeasureBinding> for PartHandler {
    fn decide(
        &self,
        input: &WidenAndMeasure,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, WidenAndMeasureBinding>,
    ) -> Result<ObservedTarget<Part>, Failure> {
        observed(input.part, reader)
    }
    fn build_candidate(
        &self,
        input: &WidenAndMeasure,
        part: ObservedTarget<Part>,
        writer: &mut CandidateWriter<'_, PartSchema, WidenAndMeasureBinding>,
    ) -> Result<(), Failure> {
        let edit = PartSize {
            width: FieldEdit::Set(input.width),
            depth: FieldEdit::Keep,
        };
        resize(edit, part, writer)
    }
}

impl OperationHandler<PartSchema, DeepenBinding> for PartHandler {
    fn decide(
        &self,
        input: &Deepen,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, DeepenBinding>,
    ) -> Result<ObservedTarget<Part>, Failure> {
        observed(input.part, reader)
    }
    fn build_candidate(
        &self,
        input: &Deepen,
        part: ObservedTarget<Part>,
        writer: &mut CandidateWriter<'_, PartSchema, DeepenBinding>,
    ) -> Result<(), Failure> {
        let edit = PartSize {
            width: FieldEdit::Keep,
            depth: FieldEdit::Set(input.depth),
        };
        resize(edit, part, writer)
    }
}
