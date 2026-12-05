//! Project exact settled Home head changes into the transaction tap.
use std::time::Duration;

use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaMember,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationCommitReceipt, WorthQueryPrimaryGraphApplicationRuntime,
};
use worth_runtime_world::facade::ProductBranchObservation;

use super::{
    TransactionEvent, TransactionKind, TransactionOutcome, TransactionTapRegistry,
    WorkLedgerSummary,
};
use crate::{application_home::WorthQueryApplicationHome, session::UndoHeadToken};

pub(crate) enum SettledHead<'a> {
    /// A write's commit and the monotonic time since its call.
    Commit(&'a WorthQueryApplicationCommitReceipt, Duration),
    Reference(&'a ProductBranchObservation),
}

impl<S: ApplicationSchema, P> WorthQueryApplicationHome<S, P> {
    /// The only projection into a Home's taps. Callers carry the exact
    /// settled occurrence from the advancement, even if the head later moves.
    pub(crate) fn record_head_transition(
        taps: &TransactionTapRegistry,
        graph: &WorthQueryPrimaryGraphApplicationRuntime<S>,
        kind: TransactionKind,
        operation: &str,
        settled: SettledHead<'_>,
        work_ledger: WorkLedgerSummary,
    ) {
        let (branch, head, revision) = match settled {
            SettledHead::Commit(receipt, _) => {
                let publication = receipt.committed_product_publication();
                (
                    publication.product_branch(),
                    UndoHeadToken::of_commit(publication),
                    receipt
                        .committed_changes()
                        .commit_reference()
                        .version_id
                        .as_u64(),
                )
            }
            SettledHead::Reference(moved) => (
                moved.branch_identity(),
                UndoHeadToken::of(moved),
                moved.reference_generation().get(),
            ),
        };
        let mut event = TransactionEvent {
            seq: 0,
            kind,
            operation_id: operation.to_owned(),
            branch_name: branch.name().as_str().to_owned(),
            outcome: TransactionOutcome::Committed {
                revision: Some(revision),
            },
            resulting_head: Some(head),
            changed_record_count: 0,
            emitted_effect_count: 0,
            aftermath_correlation_family: None,
            work_ledger,
            duration: None,
        };
        if let SettledHead::Commit(receipt, duration) = settled {
            event.duration = Some(duration);
            event.changed_record_count =
                u64::try_from(receipt.changed_record_count()).unwrap_or(u64::MAX);
            event.emitted_effect_count =
                u64::try_from(receipt.emitted_effect_count()).unwrap_or(u64::MAX);
            if receipt.external_dispatch().is_some() {
                event.aftermath_correlation_family = correlation_family(graph, operation);
            }
        }
        taps.publish(event);
    }
}

fn correlation_family<S: ApplicationSchema>(
    graph: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    operation: &str,
) -> Option<String> {
    graph
        .installed_schema()
        .installed_declaration()
        .members()
        .iter()
        .find_map(|member| match member {
            ApplicationSchemaMember::OperationExternalEffect {
                operation: declared,
                correlation_family,
                ..
            } if declared == operation => Some(correlation_family.as_str().to_owned()),
            _ => None,
        })
}
