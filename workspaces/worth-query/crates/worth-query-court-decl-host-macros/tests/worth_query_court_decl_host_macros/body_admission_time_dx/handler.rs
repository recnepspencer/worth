//! The noting handler records the trusted admission instant it reads from
//! its `DecisionReader`, never the caller's clock or `SystemTime::now()`.
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryOperationBodyDenial,
};

use super::schema::*;
use worth_query_decl::facade::application_schema::CanonicalTimestamp;

pub struct NoteDeskHandler;

impl OperationHandler<DeskSchema, NoteDeskBinding> for NoteDeskHandler {
    fn decide(
        &self,
        input: &NoteDesk,
        reader: &mut DecisionReader<'_, '_, '_, DeskSchema, NoteDeskBinding>,
    ) -> Result<NoteDecision, HandlerFailure<WorthQueryOperationBodyDenial>> {
        let noted_at = reader.admitted_at().map_err(HandlerExecutionDenial::new)?;
        let desk = reader.resolve_entity(DeskRow::COL.desk_id, input.desk)?;
        let target = reader.write_target(&desk)?;
        Ok(NoteDecision { target, noted_at })
    }

    fn build_candidate(
        &self,
        _input: &NoteDesk,
        decision: NoteDecision,
        writer: &mut CandidateWriter<'_, DeskSchema, NoteDeskBinding>,
    ) -> Result<CanonicalTimestamp, HandlerFailure<WorthQueryOperationBodyDenial>> {
        let desk = writer
            .projected_entity(&decision.target)
            .map_err(HandlerExecutionDenial::new)?;
        writer
            .write_field(&desk, DeskRow::COL.noted_at, decision.noted_at)
            .map_err(HandlerExecutionDenial::new)?;
        Ok(decision.noted_at)
    }
}
