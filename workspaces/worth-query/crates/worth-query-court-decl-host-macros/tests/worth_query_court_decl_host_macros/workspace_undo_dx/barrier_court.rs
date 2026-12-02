//! Row 5(b): an open Query obligation on the workspace refuses undo and redo,
//! moves nothing, and lifts the moment it settles.
use worth_query_host::facade::application_entry::WorthQueryApplicationRequestExt as _;
use worth_query_host::facade::undo::UndoRewindBarrier;
use worth_query_host::facade::WorthQueryUserFacingRefusal as _;

use super::*;
use crate::branch_merge_dx::program::EditStockAction;

#[test]
fn an_open_obligation_refuses_undo_and_redo_until_it_settles() {
    on_each_medium("obligation", |desk| {
        desk.labelled("Receive five", "bolt", Edit::Receive(5));
        desk.labelled("Receive two", "bolt", Edit::Receive(2));
        desk.labelled("Receive one", "bolt", Edit::Receive(1));
        desk.undone();
        let unpinned_tip = desk.pins();
        let session = desk.session();
        let scope = session.fresh_scope();
        let request = session.request(&scope);
        let held = EditStock {
            sku: "bolt".to_owned(),
            by: 9_001,
            edit: Edit::Retitle("unexecuted".to_owned()),
        };
        let operation = request
            .mutate(held)
            .without_source()
            .idempotency_owned(9_001)
            .map_err(|(_, _, cause)| cause)
            .unwrap()
            .retain_durable_operation::<StockProgram, EditStockAction>(
                &request,
                desk.home.runtime(),
            )
            .map_err(|(_, cause)| cause)
            .expect("the workspace holds an open obligation");

        let held_at = desk.cursor();
        assert_eq!(
            held_at.undo_blocked,
            Some(UndoRewindBarrier::ObligationUnsettled),
            "the toolbar knows before anyone asks"
        );
        for refused in [desk.undo(held_at.head), desk.redo(held_at.head)] {
            let denial = refused.expect_err("an open obligation holds the workspace");
            assert!(
                matches!(
                    denial,
                    UndoDenial::RewindBlocked(UndoRewindBarrier::ObligationUnsettled)
                ),
                "{denial:?}"
            );
            let told = denial.user_summary();
            assert!(
                told.code()
                    .is_some_and(|code| code.starts_with("query.host.undo")),
                "{told:?}"
            );
            assert!(denial.user_message().contains("still running"), "{told:?}");
        }
        assert_eq!(desk.cursor().head, held_at.head, "nothing moved");
        assert_eq!(desk.on_hand("bolt"), 107);
        assert_eq!(desk.pins(), unpinned_tip, "no pin was taken or released");

        operation
            .close_unexecuted(&request)
            .map_err(|(_, cause)| cause)
            .expect("the obligation settles unexecuted");
        assert_eq!(desk.cursor().undo_blocked, None);
        desk.redone();
        assert_eq!(desk.on_hand("bolt"), 108);
        desk.undone();
        desk.undone();
        assert_eq!(
            desk.on_hand("bolt"),
            105,
            "the settled workspace steps again"
        );
    });
}
