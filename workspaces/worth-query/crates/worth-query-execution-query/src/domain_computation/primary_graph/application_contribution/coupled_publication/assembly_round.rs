//! Execute one Native assembly callback under the request’s candidate custody.
use super::*;

impl<S: ApplicationSchema> RelationalAuthoredCoupledProducerAssembly
    for CoupledApplicationAssembly<'_, '_, '_, S>
{
    fn discovers_authored_stages(&self) -> bool {
        self.all_stage_captures()
            .first()
            .is_some_and(|stage| stage.discovery.is_some())
    }

    fn assemble(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        candidate: &mut RelationalAuthoredCoupledCandidate<'_>,
    ) -> Result<ControlFlow<()>, RelationalCoupledAssemblyFailure> {
        // Native may abandon a candidate to load one of its 256 symbol buckets
        // and call this logical envelope again (at most 257 attempts). A real
        // refusal belongs to the envelope, so no later callback may erase it.
        if self.denial.borrow().is_some() {
            self.broke.set(true);
            return Ok(ControlFlow::Break(()));
        }
        self.broke.set(false);
        // Each round starts at the prefix with fresh positions.
        self.owe_at(0);
        if !self.abort_writers(execution) {
            self.broke.set(true);
            return Ok(ControlFlow::Break(()));
        }
        if self
            .application
            .primary_provider
            .application_attempt_operation_control_ref()
            .take_break_without_subject()
        {
            self.broke.set(true);
            return Ok(ControlFlow::Break(()));
        }
        // A cold-symbol retry abandoned the complete candidate without an
        // effect (G4/D1619). Route rounds are per candidate, while the original
        // execution request still pays all work and Native bounds retries by
        // its 256 buckets. Cold placement cannot consume a logical route round.
        *self.rounds.borrow_mut() = synchronous_outputs::rounds::limits::ProducerRoundBudget::new(
            self.demands.round_limits,
        );
        *self.ledger.borrow_mut() = ledger::DerivationLedger::default();
        *self.consumed.borrow_mut() = worth_execution::ExecutionOrderedMap::default();
        self.reopens.borrow_mut().clear();
        *self.alignments.borrow_mut() = Default::default();
        *self.candidate_reads.borrow_mut() = Default::default();
        self.successors.set(0);
        self.superseding.set(false);
        let round = self
            .next_candidate_round
            .replace(AuthoredCandidateRound::ColdRetry);
        let prepared = self
            .application
            .primary_provider
            .reset_candidate_read_support(&self.root)
            .map_err(|cause| {
                CoupledSourceReadStop::Query(
                    execution::denial::candidate_support_denied(cause).into(),
                )
            })
            .and_then(|()| self.prepare(execution, candidate, round));
        match prepared {
            Ok(()) => Ok(ControlFlow::Continue(())),
            Err(CoupledSourceReadStop::Native(cause)) => Err(cause),
            Err(CoupledSourceReadStop::Query(cause)) => {
                self.denial
                    .borrow_mut()
                    .get_or_insert_with(|| cause.into_output_denial());
                self.broke.set(true);
                Ok(ControlFlow::Break(()))
            }
        }
    }
}
