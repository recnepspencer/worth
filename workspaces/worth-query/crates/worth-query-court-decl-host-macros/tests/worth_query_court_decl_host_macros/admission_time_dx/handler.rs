//! The stamping handler: it records the caller's dates and the trusted
//! admission instant it reads from its `DecisionReader`, never the caller's
//! clock or `SystemTime::now()`.
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryOperationBodyDenial,
};

use super::schema::*;

pub struct StampLotHandler;

type Denial = WorthQueryOperationBodyDenial;

impl OperationHandler<DatedSchema, StampLotBinding> for StampLotHandler {
    fn decide(
        &self,
        input: &StampLot,
        reader: &mut DecisionReader<'_, '_, '_, DatedSchema, StampLotBinding>,
    ) -> Result<StampDecision, HandlerFailure<Denial>> {
        let stamped_at = match (reader.admitted_at(), reader.admitted_at()) {
            (Ok(first), Ok(again)) if first == again => first,
            (Ok(first), Ok(again)) => {
                return Err(HandlerFailure::domain_refusal(
                    "admission_time_moved",
                    &format!("one decision read {first:?} and then {again:?}"),
                ))
            }
            (Err(cause), _) | (_, Err(cause)) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    cause,
                )))
            }
        };
        let target = reader
            .resolve_entity(LotRow::COL.lot_id, input.lot)
            .and_then(|lot| reader.write_target(&lot));
        match target {
            Ok(target) => Ok(StampDecision { target, stamped_at }),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &StampLot,
        decision: StampDecision,
        writer: &mut CandidateWriter<'_, DatedSchema, StampLotBinding>,
    ) -> Result<(), HandlerFailure<Denial>> {
        let written = writer.projected_entity(&decision.target).and_then(|lot| {
            writer.write_field(&lot, LotRow::COL.effective_on, input.effective_on)?;
            writer.write_field(&lot, LotRow::COL.expires_on, input.expires_on)?;
            writer.write_field(&lot, LotRow::COL.stamped_at, decision.stamped_at)
        });
        match written {
            Ok(()) => Ok(()),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
