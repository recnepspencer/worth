//! Fork promotion settles the destination even when it held a redo tip.
use worth_query_host::facade::{
    admission::authenticated_principal::{WorthQueryCancellationSource, WorthQueryRequestScope},
    diagnostics::{TransactionKind, TransactionOutcome, TransactionTapConfig},
    forks::ForkSpec,
};

use super::*;

#[test]
fn promote_from_fork_emits_the_landed_head_and_releases_redo_custody() {
    on_each_medium("promotion-settlement", |desk| {
        let session = desk.session();
        let main = session.branch();
        let branches = session.branches();
        let fork = branches
            .fork_environment(ForkSpec::sandbox("promoted-stock"))
            .unwrap();
        let request = WorthQueryRequestScope::new(
            None,
            WorthQueryCancellationSource::new().token(),
            desk.clock.clone(),
        );
        fork.session(session.principal(), &request)
            .unwrap()
            .run(stock_edit("nut", Edit::Receive(7)))
            .unwrap();

        desk.labelled("Receive bolts", "bolt", Edit::Receive(5));
        let without_redo = desk.pins();
        assert!(desk.undone().cursor.can_redo);
        assert_eq!(desk.pins(), without_redo + 1);
        let expected = branches.observe(main).unwrap().revision();
        let key = branches
            .allocate_promotion_key(&fork, main, expected)
            .unwrap();
        let tap = desk
            .home
            .diagnostics()
            .subscribe_transactions(TransactionTapConfig::bounded(4).unwrap(), || {})
            .unwrap();

        let landed = branches
            .promote_from_fork(&fork, main, expected, key)
            .unwrap();
        // Reading the cursor can reconcile custody. Capture the physical pin
        // count before any cursor read so only promotion can release the pin.
        let after_promotion = desk.pins();
        let events = tap.drain_since(0).events;
        assert_eq!(
            (after_promotion, events.len()),
            (without_redo, 1),
            "pins and events immediately after promotion"
        );
        let head = desk.cursor().head;
        assert_eq!(head.generation(), landed.settled_revision().get());
        let event = &events[0];
        assert_eq!(event.seq, 1);
        assert_eq!(event.kind, TransactionKind::BranchOperation);
        assert_eq!(event.operation_id, "promote_from_fork");
        assert_eq!(event.branch_name, "primary");
        assert_eq!(event.resulting_head, Some(head));
        assert_eq!(
            event.outcome,
            TransactionOutcome::Committed {
                revision: Some(landed.settled_revision().get()),
            }
        );
    });
}
