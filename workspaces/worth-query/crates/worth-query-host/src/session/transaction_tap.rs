//! Reports each settled session call to its Home's open transaction taps.
//!
//! While no tap is open a call pays one relaxed load and nothing else. While
//! one is, the call's work is counted as a delta on the caller's own ledger,
//! or on a ledger opened for that call alone when the caller has none.
use std::sync::Arc;

use worth_execution::{WorkLedgerSink, WorkLedgerSnapshot};
use worth_query_declaration::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{
        ApplicationOperationMarkerIdentity, ApplicationSchema, ApplicationSchemaMember as Member,
    },
};
use worth_query_execution::facade::application_home_integration::home_branch_observation;
use worth_query_execution::facade::primary_graph::WorthQueryApplicationCommitReceipt;
use worth_query_publication::facade::application_entry::{
    WorthQueryEditEnvelopeExecutionDenial, WorthQueryEditEnvelopeOutcome,
};

use super::{WorthQueryHostSession, WorthQuerySessionCommit, WorthQuerySessionRunDenial};
use crate::application_home::diagnostics::{
    TransactionEvent, TransactionKind, TransactionOutcome, WorkLedgerSummary,
};

mod outcome;

type RunResult<R, D> = Result<WorthQuerySessionCommit<R>, WorthQuerySessionRunDenial<D>>;
type BatchResult<E> =
    Result<Result<WorthQueryEditEnvelopeOutcome, E>, WorthQueryEditEnvelopeExecutionDenial>;

/// What a batch reports as its operation: the envelope, whatever its stages.
const BATCH_OPERATION: &str = "edit_envelope";

impl<Schema: ApplicationSchema, Program> WorthQueryHostSession<'_, Schema, Program> {
    /// Runs one action and, while a tap is open, reports it.
    pub(in crate::session) fn tapped_action<Binding: ApplicationMutationBinding<Schema>>(
        &self,
        call: impl FnOnce(&Self) -> RunResult<Binding::Result, Binding::Denial>,
    ) -> RunResult<Binding::Result, Binding::Denial> {
        let taps = self.home.transaction_taps();
        if !taps.is_active() {
            return call(self);
        }
        let operation =
            <Binding::Operation as ApplicationOperationMarkerIdentity<Schema>>::IDENTIFIER;
        let (result, work) = self.counting_work(call);
        let mut event = self.transaction_event(TransactionKind::Action, operation, work);
        match &result {
            Ok(commit) => self.record_commit(&mut event, commit.receipt()),
            Err(denial) => event.outcome = outcome::run_refusal(denial),
        }
        taps.publish(event);
        result
    }

    /// Commits one batch and, while a tap is open, reports it.
    pub(in crate::session) fn tapped_batch<E>(
        &self,
        call: impl FnOnce(&Self) -> BatchResult<E>,
    ) -> BatchResult<E> {
        let taps = self.home.transaction_taps();
        if !taps.is_active() {
            return call(self);
        }
        let (result, work) = self.counting_work(call);
        let settled = match &result {
            Ok(Err(_)) => return result,
            Ok(Ok(settled)) => Ok(settled),
            Err(denial) => Err(denial),
        };
        let mut event = self.transaction_event(TransactionKind::Batch, BATCH_OPERATION, work);
        match settled {
            Ok(WorthQueryEditEnvelopeOutcome::Committed(committed)) => {
                self.record_commit(&mut event, committed.receipt());
            }
            Ok(settled) => event.outcome = outcome::batch_refusal(settled),
            Err(denial) => event.outcome = outcome::reported_refusal(denial),
        }
        taps.publish(event);
        result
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

    fn counting_work<T>(&self, call: impl FnOnce(&Self) -> T) -> (T, WorkLedgerSummary) {
        let (session, mut mark) = self.counting();
        let result = call(&session);
        (result, session.take_work_since(&mut mark))
    }

    fn transaction_event(
        &self,
        kind: TransactionKind,
        operation: &str,
        work_ledger: WorkLedgerSummary,
    ) -> TransactionEvent {
        let branch_name = home_branch_observation(self.home.graph_runtime(), self.settings.branch)
            .map(|observed| observed.branch_identity().name().as_str().to_owned())
            .unwrap_or_default();
        TransactionEvent {
            seq: 0,
            kind,
            operation_id: operation.to_owned(),
            branch_name,
            outcome: TransactionOutcome::Committed { revision: None },
            resulting_head: None,
            changed_record_count: 0,
            emitted_effect_count: 0,
            aftermath_correlation_family: None,
            work_ledger,
        }
    }

    /// The commit's revision and counts, and the declared correlation family
    /// of the external effect it dispatched.
    fn record_commit(
        &self,
        event: &mut TransactionEvent,
        receipt: &WorthQueryApplicationCommitReceipt,
    ) {
        let reference = receipt.committed_changes().commit_reference();
        event.outcome = TransactionOutcome::Committed {
            revision: Some(reference.version_id.as_u64()),
        };
        event.changed_record_count =
            u64::try_from(receipt.changed_record_count()).unwrap_or(u64::MAX);
        event.emitted_effect_count =
            u64::try_from(receipt.emitted_effect_count()).unwrap_or(u64::MAX);
        if receipt.external_dispatch().is_some() {
            event.aftermath_correlation_family = self.correlation_family(&event.operation_id);
        }
    }

    fn correlation_family(&self, operation: &str) -> Option<String> {
        let schema = self.home.graph_runtime().installed_schema();
        let members = schema.installed_declaration().members();
        members.iter().find_map(|member| match member {
            Member::OperationExternalEffect {
                operation: declared,
                correlation_family,
                ..
            } if declared == operation => Some(correlation_family.as_str().to_owned()),
            _ => None,
        })
    }
}
