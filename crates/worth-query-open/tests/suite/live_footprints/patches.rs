//! What a live page's frames carry: an update holds only the fields whose
//! disclosure changed, and the frames, applied in turn, rebuild the page a
//! fresh query reads through inserts, edits, reorders, rows crossing the
//! page's end and deletions.

use worth_query_decl::lowering::Disclosed;
use worth_query_host::{Frame, Pace, RowDelta, Session};

use super::super::fixture::{text, Seen};
use super::{
    apply, held, insert, matches_fresh, set, world, Account, Ledger, LedgerOp, TopAccounts, World,
};

#[test]
fn entering_and_reset_rows_do_not_expose_the_live_cache_through_text() {
    use std::sync::Arc;
    use worth_query_decl::lowering::Value;
    use worth_query_host::DisclosedEntity;

    fn label(row: &DisclosedEntity<Account>) -> &Arc<str> {
        let Some(Value::Text(label)) = row.field(Account::LABEL).and_then(|f| f.value()) else {
            panic!("expected label")
        };
        label
    }
    for hidden in [false, true] {
        let World { editor, viewer, .. } = world();
        let open = || viewer.live(TopAccounts, Pace::immediate()).unwrap();
        let mut twins = [open(), open()];
        for live in &mut twins {
            assert!(matches!(live.poll().unwrap(), Frame::Reset(page) if page.rows().is_empty()));
        }
        let account = insert(&editor, "new", 1);
        let mut polls = twins.iter_mut();
        let [a, b] = std::array::from_fn(|index| {
            if index == 1 && hidden {
                set(&editor, account, Account::RISK, 76);
            }
            let Frame::Delta(changes) = polls.next().unwrap().poll().unwrap() else {
                panic!("expected delta")
            };
            let [RowDelta::Enter { row, .. }]: [_; 1] = changes.try_into().unwrap() else {
                panic!("expected enter")
            };
            row
        });
        assert_eq!(Arc::strong_count(label(&a)), 1);
        assert!(!Arc::ptr_eq(label(&a), label(&b)));
        let mut late = open();
        let Frame::Reset(page) = late.poll().unwrap() else {
            panic!("expected reset")
        };
        assert_eq!(Arc::strong_count(label(page.rows().first().unwrap())), 1);
    }
}

#[test]
fn an_update_carries_only_the_fields_whose_disclosure_changed() {
    let World { editor, viewer, .. } = world();
    let row = insert(&editor, "first", 1);
    let mut live = viewer.live(TopAccounts, Pace::immediate()).unwrap();
    assert!(matches!(live.poll().unwrap(), Frame::Reset(_)));
    set(&editor, row, Account::LABEL, text("renamed"));
    let Frame::Delta(deltas) = live.poll().unwrap() else {
        panic!("an edit is a delta")
    };
    let [RowDelta::Update { entity, fields }] = &deltas[..] else {
        panic!("one update: {deltas:?}")
    };
    assert_eq!(*entity, row.id());
    assert_eq!(fields.len(), 1, "only the label: {fields:?}");
    assert_eq!(
        fields.get(Account::LABEL).unwrap(),
        Some(Disclosed::Present(text("renamed")))
    );
    assert_eq!(
        fields.get(Account::RANK).unwrap(),
        None,
        "the rank did not move"
    );
    set(&editor, row, Account::LABEL, text("renamed"));
    assert!(
        matches!(live.poll().unwrap(), Frame::Quiet),
        "rewriting the value it holds changes nothing disclosed"
    );
}

/// Polls `page` once, after `change`, and holds it to a fresh query.
fn step(
    page: &mut super::super::fixture::Held<Ledger, TopAccounts>,
    session: &Session<Ledger>,
    change: impl FnOnce(),
) -> Seen {
    change();
    let seen = page.poll();
    matches_fresh(page, session);
    seen
}

#[test]
fn applied_frames_rebuild_the_page_a_fresh_query_reads() {
    let World { editor, viewer, .. } = world();
    for reader in [&viewer, &editor] {
        let (mut page, _) = held(reader.live(TopAccounts, Pace::immediate()).unwrap());
        assert_eq!(page.poll(), Seen::Rows(0));
        let a = insert(&editor, "a", 10);
        let b = insert(&editor, "b", 20);
        assert_eq!(step(&mut page, reader, || ()), Seen::Rows(2));
        let c = insert(&editor, "c", 30);
        assert_eq!(step(&mut page, reader, || ()), Seen::Rows(3));
        let seen = step(&mut page, reader, || {
            set(&editor, b, Account::LABEL, text("bee"));
            set(&editor, c, Account::RISK, 7);
        });
        assert_eq!(seen, Seen::Rows(3), "edits in place");
        let seen = step(&mut page, reader, || set(&editor, a, Account::RANK, 25));
        assert_eq!(seen, Seen::Rows(3), "a reorder within the page");
        let d = insert(&editor, "d", 5);
        let seen = step(&mut page, reader, || ());
        assert_eq!(seen, Seen::Rows(3), "an insert pushes the last row off");
        let seen = step(&mut page, reader, || set(&editor, d, Account::RANK, 99));
        assert_eq!(seen, Seen::Rows(3), "a rank past the page drops it there");
        let seen = step(&mut page, reader, || {
            apply(&editor, vec![LedgerOp::DeleteAccount { row: b }]);
        });
        assert_eq!(seen, Seen::Rows(3), "a deletion pulls the next row on");
        let seen = step(&mut page, reader, || {
            apply(
                &editor,
                vec![
                    LedgerOp::DeleteAccount { row: a },
                    LedgerOp::DeleteAccount { row: c },
                ],
            );
        });
        assert_eq!(seen, Seen::Rows(1));
        apply(&editor, vec![LedgerOp::DeleteAccount { row: d }]);
        assert_eq!(step(&mut page, reader, || ()), Seen::Rows(0));
    }
}
