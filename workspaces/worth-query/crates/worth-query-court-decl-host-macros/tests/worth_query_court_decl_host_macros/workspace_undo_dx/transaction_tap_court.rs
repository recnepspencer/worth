//! Transaction diagnostics follow settled reference moves on both media.
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::{
    application_entry::WorthQueryEditEnvelopeOutcome,
    diagnostics::{
        TransactionEvent, TransactionKind, TransactionOutcome, TransactionTapConfig,
        WorkLedgerSummary,
    },
};

use super::*;

fn assert_move(event: &TransactionEvent, operation: &str, head: UndoHeadToken, branch: &str) {
    assert_eq!(event.kind, TransactionKind::BranchOperation);
    assert_eq!(event.operation_id, operation);
    assert_eq!(event.branch_name, branch);
    assert_eq!(event.resulting_head, Some(head));
    assert_eq!(
        event.outcome,
        TransactionOutcome::Committed {
            revision: Some(head.generation())
        }
    );
    assert_eq!(
        (event.changed_record_count, event.emitted_effect_count),
        (0, 0)
    );
    assert_eq!(event.work_ledger, WorkLedgerSummary::default());
}

#[test]
fn a_transaction_tap_reports_batch_undo_redo_and_adoption_only_when_settled() {
    on_each_medium("transaction-tap", |desk| {
        let diagnostics = desk.home.diagnostics();
        let tap = diagnostics
            .subscribe_transactions(TransactionTapConfig::bounded(16).unwrap(), || {})
            .unwrap();
        let session = desk.session();
        let base = desk.cursor().head;
        let outcome = session
            .batch()
            .run(1_u64, |stages| {
                stages.push_stage::<ApplicationNoOutputGraph, _>(stock_edit(
                    "bolt",
                    Edit::Receive(5),
                ));
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap)
            .unwrap();
        let WorthQueryEditEnvelopeOutcome::Committed(receipt) = outcome else {
            panic!("batch failed: {outcome:?}");
        };
        let revision = receipt
            .receipt()
            .committed_changes()
            .commit_reference()
            .version_id
            .as_u64();
        drop(receipt);

        let changed = desk.cursor().head;
        assert!(matches!(
            session.undo().undo(base),
            Err(UndoDenial::HeadMoved { .. })
        ));
        let undone = session.undo().undo(changed).unwrap();
        let owned = session.into_owned();
        assert!(matches!(
            owned.undo().undo(undone.current_head),
            Err(UndoDenial::AtRoot)
        ));
        let redone = owned.undo().redo(undone.current_head).unwrap();
        assert!(matches!(
            owned.undo().redo(redone.current_head),
            Err(UndoDenial::AtTip)
        ));

        let escaped = owned.undo().begin_group("Escape").unwrap();
        assert!(escaped.cancel().is_ok());
        let gesture = owned.undo().begin_group("Sketch").unwrap();
        gesture.run(stock_edit("bolt", Edit::Receive(7))).unwrap();
        let adopted = gesture.adopt().map_err(|(_, denial)| denial).unwrap();
        let cursor = owned.undo().cursor().unwrap();
        assert_eq!(*cursor.head.selected_commit(), adopted.commit);
        let adopted_branch = owned
            .snapshot(|snapshot| snapshot.branch_identity().name().as_str().to_owned())
            .unwrap();

        let preview = desk
            .session()
            .fork_preview(
                "Inspect",
                worth_query_host::facade::PreviewMode::RelationalOnly,
            )
            .unwrap();
        desk.home.adopt_preview(preview).unwrap();
        let preview_head = desk.cursor().head;
        let preview_branch = owned
            .snapshot(|snapshot| snapshot.branch_identity().name().as_str().to_owned())
            .unwrap();

        let events = tap.drain_since(0).events;
        assert_eq!(events.len(), 6, "{events:#?}");
        assert!(events.iter().map(|event| event.seq).eq(1..=6));
        let batch = &events[0];
        assert_eq!(batch.kind, TransactionKind::Batch);
        assert_eq!(batch.operation_id, "edit_envelope");
        assert_eq!(batch.branch_name, "primary");
        assert_eq!(
            batch.outcome,
            TransactionOutcome::Committed {
                revision: Some(revision)
            }
        );
        assert_eq!(batch.resulting_head, Some(changed));
        assert!(batch.changed_record_count > 0);
        assert!(batch
            .work_ledger
            .invariant_evals
            .contains_key("branch-merge-non-negative-stock"));
        assert_move(&events[1], "undo", undone.current_head, "primary");
        assert_move(&events[2], "redo", redone.current_head, "primary");
        assert_eq!(events[3].kind, TransactionKind::Action);
        assert_eq!(events[3].branch_name, adopted_branch);
        assert!(events[3].work_ledger.invariant_evals_total() > 0);
        assert_move(&events[4], "adopt_gesture", cursor.head, &adopted_branch);
        assert_move(&events[5], "adopt_preview", preview_head, &preview_branch);

        drop(tap);
        assert_eq!(diagnostics.active_transaction_taps(), 0);
        owned.undo().undo(preview_head).unwrap();
        let subsequent = diagnostics
            .subscribe_transactions(TransactionTapConfig::bounded(1).unwrap(), || {})
            .unwrap();
        assert_eq!(subsequent.drain_since(0).latest_seq, 0);
    });
}
