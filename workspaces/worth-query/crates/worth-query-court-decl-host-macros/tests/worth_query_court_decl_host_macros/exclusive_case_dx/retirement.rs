//! Actions exercising optional-style switching, unit removal and entity retirement.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, UnitApplicationValueBinding},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, ObservedTarget, OperationHandler,
};

use super::schema::*;
use super::{execution, Failure};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = SetStyleInput, operation = SetStyleOp, binding = SetStyleBinding,
    delivery = StyleSet, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Note>, program, principal_only,
    access(
        read_entities: [Note];
        read_fields: [NoteRow::COL.id];
        reads_one_of: [StyleCases];
        writes_one_of: [StyleCases];
    )
)]
pub struct SetStyle {
    #[worth_query(scope = NoteRow::COL.id)]
    pub note: u64,
    pub style: Style,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = RemovePlainStyleInput, operation = RemovePlainStyleOp,
    binding = RemovePlainStyleBinding, delivery = PlainStyleRemoved,
    result = UnitApplicationValueBinding, decision = ObservedTarget<Note>,
    program, principal_only,
    access(
        read_entities: [Note];
        read_fields: [NoteRow::COL.id];
        reads_one_of: [StyleCases];
        removes: [drawn_style::PlainAspect];
    )
)]
pub struct RemovePlainStyle {
    #[worth_query(scope = NoteRow::COL.id)]
    pub note: u64,
}

pub struct RetiredDimensionTargets {
    dimension: ObservedTarget<Dimension>,
    notes: Vec<ObservedTarget<Note>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = RetireDimensionInput, operation = RetireDimensionOp,
    binding = RetireDimensionBinding, delivery = DimensionRetired,
    result = UnitApplicationValueBinding, decision = RetiredDimensionTargets,
    program, principal_only,
    access(
        read_entities: [Dimension, Note];
        read_fields: [DimensionRow::COL.id, NoteRow::COL.id];
        read_relations: [DimensionNotes];
        unlinks: [DimensionNotes];
        deletes: [Dimension, Note];
    )
)]
pub struct RetireDimension {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub dimension: u64,
}

pub struct RetirementHandler;

impl OperationHandler<SketchSchema, SetStyleBinding> for RetirementHandler {
    fn decide(
        &self,
        input: &SetStyle,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, SetStyleBinding>,
    ) -> Result<ObservedTarget<Note>, Failure> {
        let id = NoteRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let note = view.resolve(id, input.note).map_err(execution)?;
        view.read(&note, StyleCases, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&note).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &SetStyle,
        decision: ObservedTarget<Note>,
        writer: &mut CandidateWriter<'_, SketchSchema, SetStyleBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let note = view.target(&decision).map_err(execution)?;
        view.write_one_of(&note, &input.style, &mut |_, _| Ok(()))
            .map_err(execution)
    }
}

impl OperationHandler<SketchSchema, RemovePlainStyleBinding> for RetirementHandler {
    fn decide(
        &self,
        input: &RemovePlainStyle,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, RemovePlainStyleBinding>,
    ) -> Result<ObservedTarget<Note>, Failure> {
        let id = NoteRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let note = view.resolve(id, input.note).map_err(execution)?;
        view.read(&note, StyleCases, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&note).map_err(execution)
    }

    fn build_candidate(
        &self,
        _: &RemovePlainStyle,
        decision: ObservedTarget<Note>,
        writer: &mut CandidateWriter<'_, SketchSchema, RemovePlainStyleBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let note = view.target(&decision).map_err(execution)?;
        view.remove_aspect(&note, drawn_style::PlainAspect)
            .map_err(execution)
    }
}

impl OperationHandler<SketchSchema, RetireDimensionBinding> for RetirementHandler {
    fn decide(
        &self,
        input: &RetireDimension,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, RetireDimensionBinding>,
    ) -> Result<RetiredDimensionTargets, Failure> {
        let id = DimensionRow::COL.id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let dimension = view.resolve(id, input.dimension).map_err(execution)?;
        view.observe(&dimension).map_err(execution)?;
        let mut notes = Vec::new();
        for note in view
            .relations_from(&dimension, DimensionNotes)
            .map_err(execution)?
        {
            view.observe(&note).map_err(execution)?;
            notes.push(view.target(&note).map_err(execution)?);
        }
        Ok(RetiredDimensionTargets {
            dimension: view.target(&dimension).map_err(execution)?,
            notes,
        })
    }

    fn build_candidate(
        &self,
        _: &RetireDimension,
        decision: RetiredDimensionTargets,
        writer: &mut CandidateWriter<'_, SketchSchema, RetireDimensionBinding>,
    ) -> Result<(), Failure> {
        let mut view = writer.fragment(Records).map_err(execution)?;
        let dimension = view.target(&decision.dimension).map_err(execution)?;
        for note in decision.notes {
            let note = view.target(&note).map_err(execution)?;
            view.unlink(&dimension, DimensionNotes, &note)
                .map_err(execution)?;
            view.delete(&note).map_err(execution)?;
        }
        view.delete(&dimension).map_err(execution)
    }
}
