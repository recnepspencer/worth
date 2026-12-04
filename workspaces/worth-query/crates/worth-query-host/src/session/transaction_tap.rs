//! Meter writes only when the Home has a transaction observer.
use std::sync::Arc;

use worth_execution::{WorkLedgerSink, WorkLedgerSnapshot};
use worth_query_declaration::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{ApplicationOperationMarkerIdentity, ApplicationSchema},
};
use worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt;

use super::WorthQueryHostSession;
use crate::application_home::{
    diagnostics::{SettledHead, TransactionKind, WorkLedgerSummary},
    WorthQueryApplicationHome,
};

#[derive(Clone)]
pub(super) struct ObservedWrite {
    kind: TransactionKind,
    operation: &'static str,
    mark: WorkLedgerSnapshot,
}

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    pub(crate) fn observe_mutation<Binding: ApplicationMutationBinding<Schema>, R>(
        &self,
        kind: TransactionKind,
        call: impl FnOnce(&Self) -> R,
    ) -> R {
        self.observe_write(kind, Binding::Operation::IDENTIFIER, call)
    }

    pub(super) fn observe_write<R>(
        &self,
        kind: TransactionKind,
        operation: &'static str,
        call: impl FnOnce(&Self) -> R,
    ) -> R {
        if !self.home.transaction_taps().is_active() {
            return call(self);
        }
        let (mut session, mark) = self.counting();
        session.settings.observed_write = Some(ObservedWrite {
            kind,
            operation,
            mark,
        });
        call(&session)
    }

    pub(super) fn report_settled_commit(&self, receipt: &WorthQueryApplicationCommitReceipt) {
        if let Some(observed) = &self.settings.observed_write {
            let work = self.take_work_since(&mut observed.mark.clone());
            WorthQueryApplicationHome::<Schema, Program>::record_head_transition(
                self.home.transaction_taps(),
                self.home.graph_runtime(),
                observed.kind,
                observed.operation,
                SettledHead::Commit(receipt),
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
