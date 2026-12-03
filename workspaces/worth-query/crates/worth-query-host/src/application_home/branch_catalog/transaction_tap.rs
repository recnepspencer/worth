//! A branch operation's audit record, reported to its Home's open transaction
//! taps as it is written.

use worth_execution::report::Reportable;
use worth_runtime_world::facade::ProductBranchObservation;
use worth_store_application::HomeBranchAudit;

use super::decision::BranchOperation;
use crate::application_home::diagnostics::{
    TransactionEvent, TransactionKind, TransactionOutcome, WorkLedgerSummary,
};
use crate::program::InstallableProgram;
use crate::refusal_summary::refusal_category;

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Reports `audit` while a tap was open when the operation began. With
    /// `counts_work`, the event carries the work counted since the
    /// operation's previous report; a settlement recovered from an earlier
    /// call carries none, since this call did not do it.
    pub(super) fn tap(
        &self,
        audit: &HomeBranchAudit,
        refusing: Option<&dyn Reportable>,
        counts_work: bool,
    ) {
        let Some(mark) = self.work_mark else {
            return;
        };
        let work_ledger = if counts_work {
            self.session.take_work_since(&mut mark.borrow_mut())
        } else {
            WorkLedgerSummary::default()
        };
        let outcome = match &audit.refusal {
            Some(code) => TransactionOutcome::Refused {
                report_code: code.clone(),
                category: refusing.map(refusal_category),
                domain_refusal_code: None,
            },
            None => TransactionOutcome::Committed {
                revision: audit.revision,
            },
        };
        self.session
            .home
            .transaction_taps()
            .publish(TransactionEvent {
                seq: 0,
                kind: TransactionKind::BranchOperation,
                operation_id: audit.operation.clone(),
                branch_name: audit.branch.clone(),
                outcome,
                resulting_head: None,
                changed_record_count: 0,
                emitted_effect_count: 0,
                aftermath_correlation_family: None,
                work_ledger,
            });
    }
}

impl<P: InstallableProgram> BranchOperation<'_, '_, P> {
    /// Report only a completed native step, using the observation that settled it.
    pub(super) fn tap_workspace_step(&self, operation: &str, moved: &ProductBranchObservation) {
        if let Some(mark) = self.work_mark {
            let work = self.session.take_work_since(&mut mark.borrow_mut());
            self.session
                .home
                .transaction_taps()
                .publish_workspace_movement(operation, moved, work);
        }
    }
}
