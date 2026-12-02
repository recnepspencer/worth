//! Drive the retained original under the current receiver request.
use super::*;
impl QueryJournalPublication {
    pub(in crate::query_journal) fn advance(
        &mut self,
        serving: &ServingPhysicalRuntime,
        request: &ExecutionRequest<'_, '_>,
    ) -> QueryJournalNativeProgress {
        use QueryJournalNativeProgress as Outcome;
        self.resume();
        if let Some(outcome) = self.outcome() {
            return outcome;
        }
        let worker_pending = {
            let state = self.state();
            !state.invalid
                && matches!(
                    &state.endpoint,
                    Endpoint::Ready(operation) if operation.worker_is_pending()
                )
        };
        if worker_pending && request.consult().is_ok() {
            return Outcome::Pending;
        }
        let journal = match journal(serving, self.journal) {
            Ok(journal) => journal,
            Err(cause) => return Outcome::Refused(cause),
        };
        let run = |_: Option<&ExecutionResourceLease<'_>>| {
            request
                .run_native_with_checkpoint(|_| {
                    let admission = self.state().admission.take();
                    if let Some(admission) = admission {
                        let start = match admission.advance(&journal) {
                            OrderedJournalPublicationAdmissionProgress::Pending(original) => {
                                self.state().admission = Some(original);
                                return;
                            }
                            OrderedJournalPublicationAdmissionProgress::Started(start) => start,
                        };
                        match start {
                            OrderedJournalPublicationStart::Ready {
                                operation,
                                recovery,
                            } => self.install(operation, recovery),
                            OrderedJournalPublicationStart::AlreadyCommitted(committed) => {
                                self.accept(committed)
                            }
                            OrderedJournalPublicationStart::Refused(cause) => {
                                self.state().endpoint = Endpoint::Refused(cause)
                            }
                        }
                    }
                    if self.state().invalid {
                        self.stop();
                    } else {
                        self.step(&journal);
                    }
                })
                .map(|_| ())
        };
        let awaiting_worker =
            matches!(&self.state().endpoint, Endpoint::Ready(op) if op.awaiting_worker());
        let result = if awaiting_worker {
            // The worker owns the submitted step. No caller work can advance
            // it until terminal visibility, so check controls without funding
            // a fresh Native scope on each poll.
            request.consult()
        } else if request.is_leased() {
            request.in_scope(run).and_then(|result| result)
        } else {
            run(None)
        };
        self.resume();
        if let Some(outcome) = self.outcome() {
            return outcome;
        }
        if let Err(cause) = result {
            self.stop();
            self.resume();
            if let Some(outcome) = self.outcome() {
                return outcome;
            }
            return Outcome::Refused(QueryJournalDenial::Execution(cause));
        }
        Outcome::Pending
    }
}
