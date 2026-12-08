//! Journal selection becomes visible after base publication.
use super::{operation::*, outcome::*, *};
use crate::physical_runtime::anchored_publication::{AcceptedMutation, Settlement};
use crate::physical_runtime::{
    AnchoredRecordStepSettlementFailure, PhysicalMutationAttempt, PhysicalMutationOutcome,
    PhysicalMutationTerminalFact, PhysicalPreSealCancellationDenial, PhysicalRecordId,
    PreparedPhysicalMutation,
};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

type SettlementFailure = AnchoredRecordStepSettlementFailure;
type OpFailure = OrderedJournalOperationFailure;

impl JournalProgress {
    pub(super) fn visible_terminal(&self) -> Option<Arc<OrderedJournalPublicationTerminal>> {
        self.accepted.as_ref()?.visible_terminal()
    }

    pub(super) fn recorded_or_visible(&self) -> bool {
        self.accepted
            .as_ref()
            .is_some_and(AcceptedMutation::has_terminal)
    }
}

impl JournalPublicationShared {
    pub(in crate::physical_runtime) fn mark_terminal_visible(&self) {
        let mut state = self.state();
        if state
            .progress
            .accepted
            .as_mut()
            .is_some_and(AcceptedMutation::publish_terminal)
        {
            state.live = false;
        }
    }

    pub(super) fn finish_visible(&self, fact: &PhysicalMutationTerminalFact) {
        self.finish(fact, None);
        self.mark_terminal_visible();
    }

    pub(super) fn readmit_committed(&self) -> Option<OrderedJournalCommitted> {
        let (terminal, expected) = {
            let state = self.state();
            let progress = &state.progress;
            (
                progress.visible_terminal()?,
                progress.accepted.as_ref().map(|step| step.identity),
            )
        };
        if terminal.failure.is_some()
            || terminal.source != self.identity
            || terminal.mutation != expected
        {
            return None;
        }
        let published = terminal.published?;
        let entry = published.entry();
        let Some(PhysicalMutationOutcome::Completed(actual)) = terminal.outcome.as_ref() else {
            return None;
        };
        let [record] = actual.persisted_records() else {
            return None;
        };
        if Some(actual.mutation_identity()) != expected
            || actual.mutation_identity().runtime_identity() != self.identity.runtime
            || entry.position() != self.identity.position
            || entry.payload_sha256() != self.identity.digest
            || entry.payload_bytes() != self.identity.bytes
            || entry.record() != PhysicalRecordId::from_persisted(*record)
        {
            return None;
        }
        Some(OrderedJournalCommitted { terminal })
    }

    pub(in crate::physical_runtime) fn finish(
        &self,
        fact: &PhysicalMutationTerminalFact,
        failure: Option<SettlementFailure>,
    ) {
        let (mutation, duplicate, retired) = {
            let mut state = self.state();
            let progress = &mut state.progress;
            let step = progress
                .accepted
                .as_mut()
                .expect("journal mutation accepted");
            if !step.begin_settlement(fact) {
                if let Some(cause) = failure
                    && let Some(original) = step.fact.clone()
                    && let Some(terminal) = step.recorded_terminal()
                {
                    *terminal = Arc::new(OrderedJournalPublicationTerminal {
                        source: terminal.source,
                        mutation: terminal.mutation,
                        outcome: Some(original.outcome()),
                        published: terminal.published,
                        failure: terminal
                            .failure
                            .or(Some(OrderedJournalTerminalFailure::Settlement(cause))),
                    });
                }
                return;
            }
            (
                step.identity,
                progress.unresolved_duplicate,
                (progress.input.take(), state.interruption.take()),
            )
        };
        let outcome = fact.outcome();
        let published = match &outcome {
            PhysicalMutationOutcome::Completed(done) => match done.persisted_records() {
                [record] => Some(OrderedJournalPublished::Committed(OrderedJournalEntry {
                    position: self.identity.position,
                    record: PhysicalRecordId::from_persisted(*record),
                    payload_sha256: self.identity.digest,
                    payload_bytes: self.identity.bytes,
                })),
                _ => None,
            },
            _ => None,
        };
        let mut failure = if duplicate {
            Some(OrderedJournalTerminalFailure::UnresolvedDuplicate)
        } else {
            failure.map(OrderedJournalTerminalFailure::Settlement)
        };
        if matches!(outcome, PhysicalMutationOutcome::Completed(_)) && published.is_none() {
            failure = failure.or(Some(OrderedJournalTerminalFailure::CompletedWithoutRecord));
        }
        if catch_unwind(AssertUnwindSafe(|| drop(retired))).is_err() {
            failure = failure.or(Some(OrderedJournalTerminalFailure::Settlement(
                SettlementFailure::ProtectionReleasePanicked,
            )));
        }
        let unresolved =
            matches!(outcome, PhysicalMutationOutcome::Indeterminate(_)) || failure.is_some();
        let terminal = Arc::new(OrderedJournalPublicationTerminal {
            source: self.identity,
            mutation: Some(mutation),
            outcome: Some(outcome),
            published,
            failure,
        });
        if let Some(owner) = self.owner.upgrade() {
            let mut state = owner.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(published) = published {
                state.record_committed(&[(self.identity.journal, published)]);
            }
            if unresolved {
                state.mark_unresolved_position(self.identity.journal, self.identity.position);
            }
        }
        self.state()
            .progress
            .accepted
            .as_mut()
            .expect("journal mutation accepted")
            .record_terminal(terminal);
    }

    pub(super) fn retain_unstarted(
        &self,
        prepared: PreparedPhysicalMutation,
        refusal: Option<PhysicalPreSealCancellationDenial>,
    ) {
        let existing = prepared.observe_existing_execution().map(Arc::new);
        let retired = {
            let mut state = self.state();
            let progress = &mut state.progress;
            let step = progress
                .accepted
                .as_mut()
                .expect("journal mutation accepted");
            step.retain_existing(existing, refusal);
            progress.unresolved_duplicate = refusal.is_none();
            (progress.input.take(), state.interruption.take())
        };
        self.mark_unresolved();
        drop(prepared);
        drop(retired);
    }

    pub(super) fn observe_existing(&self) {
        let existing = self
            .state()
            .progress
            .accepted
            .as_ref()
            .and_then(AcceptedMutation::existing_settlement);
        if let Some((existing, failure)) = existing
            && let Some(fact) = existing.terminal()
        {
            self.finish(&fact, failure);
            let retired = {
                let mut state = self.state();
                let step = state
                    .progress
                    .accepted
                    .as_mut()
                    .expect("journal mutation accepted");
                if !step.publish_terminal() {
                    return;
                }
                let retired = step.take_existing();
                state.live = false;
                retired
            };
            drop(retired);
        }
    }

    pub(super) fn poll_terminal(&self) -> Result<Settlement, OpFailure> {
        self.observe_existing();
        let fact = {
            let state = self.state();
            let progress = &state.progress;
            if let Some(terminal) = progress.visible_terminal() {
                return terminal_result(&terminal);
            }
            if state.preparing {
                return Ok(Settlement::Pending);
            }
            let Some(step) = &progress.accepted else {
                return Ok(Settlement::Settled);
            };
            if step.is_settling() || step.has_existing() {
                return Ok(Settlement::Pending);
            }
            if progress.unresolved_duplicate {
                return Err(OpFailure::UnresolvedDuplicate);
            }
            if let Some(cause) = step.refusal {
                return Err(OpFailure::Settlement(
                    SettlementFailure::UnstartedCancellationRefused(cause),
                ));
            }
            if step.has_worker() {
                return Ok(Settlement::Pending);
            }
            step.fact.clone()
        };
        if let Some(fact) = fact {
            self.finish(&fact, Some(SettlementFailure::WorkerUnavailable));
            self.mark_terminal_visible();
            // The persisted fact remains observable. Worker loss never issues a committed receipt.
            let terminal = self.state().progress.visible_terminal();
            return terminal
                .as_deref()
                .map_or(Ok(Settlement::Pending), terminal_result);
        }
        self.retire_unavailable();
        Err(OpFailure::Settlement(SettlementFailure::WorkerUnavailable))
    }

    fn mark_unresolved(&self) {
        if let Some(owner) = self.owner.upgrade() {
            owner
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .mark_unresolved_position(self.identity.journal, self.identity.position);
        }
    }

    fn retire_unavailable(&self) {
        let retired = {
            let mut state = self.state();
            state.live = false;
            state.stopped = true;
            (state.progress.input.take(), state.interruption.take())
        };
        drop(retired);
        self.mark_unresolved();
    }

    pub(super) fn worker(&self) -> Option<Arc<PhysicalMutationAttempt>> {
        self.state()
            .progress
            .accepted
            .as_ref()
            .and_then(AcceptedMutation::worker)
    }

    pub(super) fn wait(&self) {
        if let Some(attempt) = self.worker() {
            crate::physical_runtime::PhysicalMutationHandle::new(&attempt).wait();
        }
    }

    pub(super) fn wait_until(
        &self,
        clock: &worth_execution::MonotonicClock,
        deadline: std::time::Instant,
    ) {
        if let Some(attempt) = self.worker() {
            attempt.terminal_visible_by(clock, deadline);
        }
    }
}

fn terminal_result(terminal: &OrderedJournalPublicationTerminal) -> Result<Settlement, OpFailure> {
    if let Some(failure) = terminal.failure {
        return Err(match failure {
            OrderedJournalTerminalFailure::UnresolvedDuplicate => OpFailure::UnresolvedDuplicate,
            OrderedJournalTerminalFailure::Settlement(cause) => OpFailure::Settlement(cause),
            OrderedJournalTerminalFailure::CompletedWithoutRecord => {
                Failure::CompletedWithoutRecord.into()
            }
        });
    }
    match terminal.outcome.as_ref() {
        Some(PhysicalMutationOutcome::ProvenNoEffect(fate)) => {
            Err(Failure::ProvenNoEffect(fate.clone()).into())
        }
        Some(PhysicalMutationOutcome::Indeterminate(fate)) => {
            Err(Failure::Indeterminate(fate.clone()).into())
        }
        _ => Ok(Settlement::Settled),
    }
}
