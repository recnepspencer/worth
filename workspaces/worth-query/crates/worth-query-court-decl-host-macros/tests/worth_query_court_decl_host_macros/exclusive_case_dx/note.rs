//! The actions that take a note apart. The covered and uncovered actions run
//! the same steps; only the access their operations install differs.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{fragment::*, UnitApplicationValueBinding},
    WorthQueryAction,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, ObservedTarget, OperationHandler,
};

use super::schema::*;
use super::{execution, Failure};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub enum NoteStep {
    RemoveRemark,
    Unlink,
    Delete,
}

/// The dimension and the note, as the decision read them.
pub struct NoteTargets {
    dimension: ObservedTarget<Dimension>,
    note: ObservedTarget<Note>,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = RetireNoteInput, operation = RetireNoteOp, binding = RetireNoteBinding,
    delivery = NoteRetired, result = UnitApplicationValueBinding,
    decision = NoteTargets, program, principal_only,
    access(
        read_entities: [Dimension, Note];
        read_fields: [DimensionRow::COL.id, NoteRow::COL.id];
        read_relations: [DimensionNotes];
        reads_records: [RemarkFacts];
        removes: [RemarkFacts,];
        unlinks: [DimensionNotes];
        deletes: [Note];
    )
)]
pub struct RetireNote {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub dimension: u64,
    pub note: u64,
    pub step: NoteStep,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    input = InspectNoteInput, operation = InspectNoteOp, binding = InspectNoteBinding,
    delivery = NoteInspected, result = UnitApplicationValueBinding,
    decision = NoteTargets, program, principal_only,
    access(
        read_entities: [Dimension, Note];
        read_fields: [DimensionRow::COL.id, NoteRow::COL.id];
        read_relations: [DimensionNotes];
        reads_records: [RemarkFacts];
    )
)]
pub struct RetireNoteUncovered {
    #[worth_query(scope = DimensionRow::COL.id)]
    pub dimension: u64,
    pub note: u64,
    pub step: NoteStep,
}

pub struct NoteHandler;

impl OperationHandler<SketchSchema, RetireNoteBinding> for NoteHandler {
    fn decide(
        &self,
        input: &RetireNote,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, RetireNoteBinding>,
    ) -> Result<NoteTargets, Failure> {
        targets(input.dimension, input.note, reader)
    }
    fn build_candidate(
        &self,
        input: &RetireNote,
        decision: NoteTargets,
        writer: &mut CandidateWriter<'_, SketchSchema, RetireNoteBinding>,
    ) -> Result<(), Failure> {
        retire(input.step, decision, writer)
    }
}

impl OperationHandler<SketchSchema, InspectNoteBinding> for NoteHandler {
    fn decide(
        &self,
        input: &RetireNoteUncovered,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, InspectNoteBinding>,
    ) -> Result<NoteTargets, Failure> {
        targets(input.dimension, input.note, reader)
    }
    fn build_candidate(
        &self,
        input: &RetireNoteUncovered,
        decision: NoteTargets,
        writer: &mut CandidateWriter<'_, SketchSchema, InspectNoteBinding>,
    ) -> Result<(), Failure> {
        retire(input.step, decision, writer)
    }
}

fn targets<B: ApplicationMutationBinding<SketchSchema>>(
    dimension: u64,
    note: u64,
    reader: &mut DecisionReader<'_, '_, '_, SketchSchema, B>,
) -> Result<NoteTargets, Failure> {
    let id = DimensionRow::COL.id.checked().map_err(execution)?;
    let mut view = reader.fragment(Records).map_err(execution)?;
    let dimension = view.resolve(id, dimension).map_err(execution)?;
    view.relations_from(&dimension, DimensionNotes)
        .map_err(execution)?;
    let id = NoteRow::COL.id.checked().map_err(execution)?;
    let note = view.resolve(id, note).map_err(execution)?;
    view.observe(&note).map_err(execution)?;
    view.read(&note, RemarkFacts, &mut |_, _| Ok(()))
        .map_err(execution)?;
    Ok(NoteTargets {
        dimension: view.target(&dimension).map_err(execution)?,
        note: view.target(&note).map_err(execution)?,
    })
}

fn retire<B: ApplicationMutationBinding<SketchSchema>>(
    step: NoteStep,
    decision: NoteTargets,
    writer: &mut CandidateWriter<'_, SketchSchema, B>,
) -> Result<(), Failure> {
    let mut view = writer.fragment(Records).map_err(execution)?;
    let dimension = view.target(&decision.dimension).map_err(execution)?;
    let note = view.target(&decision.note).map_err(execution)?;
    match step {
        NoteStep::RemoveRemark => view.remove_aspect(&note, RemarkFacts),
        NoteStep::Unlink => view.unlink(&dimension, DimensionNotes, &note),
        NoteStep::Delete => view.delete(&note),
    }
    .map_err(execution)
}
