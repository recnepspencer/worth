//! Meter writes only when the Home has a transaction observer, and classify
//! a refused write only when an observer keeps refusals.
use std::sync::Arc;
use std::time::{Duration, Instant};

use worth_execution::{MonotonicClock, WorkLedgerSink, WorkLedgerSnapshot};
use worth_query_declaration::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{ApplicationOperationMarkerIdentity, ApplicationSchema},
};
use worth_query_execution::facade::application_home_integration::home_branch_observation;
use worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt;
use worth_runtime_world::facade::ProductBranchObservation;

use super::{UndoHeadToken, WorthQueryHostSession};
use crate::application_home::{
    diagnostics::{RefusalFacts, RefusedWrite, SettledHead, TransactionKind, WorkLedgerSummary},
    WorthQueryApplicationHome,
};

pub(crate) mod refusal;

#[derive(Clone)]
pub(super) struct ObservedWrite {
    kind: TransactionKind,
    operation: &'static str,
    mark: WorkLedgerSnapshot,
    started: Instant,
}

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    pub(crate) fn observe_mutation<Binding: ApplicationMutationBinding<Schema>, R>(
        &self,
        kind: TransactionKind,
        refusal: impl FnOnce(&R) -> Option<RefusalFacts>,
        call: impl FnOnce(&Self) -> R,
    ) -> R {
        self.observe_write(kind, Binding::Operation::IDENTIFIER, refusal, call)
    }

    /// `refusal` classifies a result that committed nothing; it runs only
    /// while a tap keeps refusals.
    pub(super) fn observe_write<R>(
        &self,
        kind: TransactionKind,
        operation: &'static str,
        refusal: impl FnOnce(&R) -> Option<RefusalFacts>,
        call: impl FnOnce(&Self) -> R,
    ) -> R {
        let taps = self.home.transaction_taps();
        if !taps.is_active() {
            return call(self);
        }
        let refusals = taps.reports_refusals();
        let before = refusals.then(|| self.observed_head()).flatten();
        let started = MonotonicClock::system().now();
        let (mut session, mark) = self.counting();
        session.settings.observed_write = Some(ObservedWrite {
            kind,
            operation,
            mark: mark.clone(),
            started,
        });
        let result = call(&session);
        if let Some(facts) = refusals.then(|| refusal(&result)).flatten() {
            session.report_refusal(kind, operation, (mark, started), before, facts);
        }
        result
    }

    fn observed_head(&self) -> Option<ProductBranchObservation> {
        home_branch_observation(self.home.graph_runtime(), self.settings.branch).ok()
    }

    fn report_refusal(
        &self,
        kind: TransactionKind,
        operation: &'static str,
        (mut mark, started): (WorkLedgerSnapshot, Instant),
        before: Option<ProductBranchObservation>,
        facts: RefusalFacts,
    ) {
        let after = self.observed_head();
        let branch_name = after
            .as_ref()
            .or(before.as_ref())
            .map(|head| head.branch_identity().name().as_str().to_owned())
            .unwrap_or_default();
        let write = RefusedWrite {
            kind,
            operation,
            branch_name,
            head_before: before.as_ref().map(UndoHeadToken::of),
            head_after: after.as_ref().map(UndoHeadToken::of),
            work_ledger: self.take_work_since(&mut mark),
            duration: since(started),
        };
        self.home.transaction_taps().record_refusal(write, facts);
    }

    pub(super) fn report_settled_commit(&self, receipt: &WorthQueryApplicationCommitReceipt) {
        if let Some(observed) = &self.settings.observed_write {
            let work = self.take_work_since(&mut observed.mark.clone());
            WorthQueryApplicationHome::<Schema, Program>::record_head_transition(
                self.home.transaction_taps(),
                self.home.graph_runtime(),
                observed.kind,
                observed.operation,
                SettledHead::Commit(receipt, since(observed.started)),
                work,
            );
        }
    }

    /// This session counting its work, with the count it starts from.
    pub(crate) fn counting(&self) -> (Self, WorkLedgerSnapshot) {
        let mut session = self.clone();
        let before = match &self.settings.work_ledger {
            Some(shared) => shared.snapshot(),
            None => {
                session.settings.work_ledger = Some(Arc::new(WorkLedgerSink::default()));
                WorkLedgerSnapshot::default()
            }
        };
        (session, before)
    }

    /// The work this session counted after `mark`, moving `mark` to now.
    pub(crate) fn take_work_since(&self, mark: &mut WorkLedgerSnapshot) -> WorkLedgerSummary {
        let Some(ledger) = &self.settings.work_ledger else {
            return WorkLedgerSummary::default();
        };
        let now = ledger.snapshot();
        let work = WorkLedgerSummary::of(&now.delta_since(mark));
        *mark = now;
        work
    }
}

/// Monotonic time since `started`, on the clock that sampled it.
fn since(started: Instant) -> Duration {
    MonotonicClock::system()
        .now()
        .saturating_duration_since(started)
}
