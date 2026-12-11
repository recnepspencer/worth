//! What wakes a live page: a commit changing a field its query reads and
//! its principal observes, and nothing else.

use std::sync::atomic::Ordering;

use worth_query_decl::Disclosed;
use worth_query_host::{Frame, LiveStats, Pace, RowDelta};

use super::super::fixture::{text, Seen};
use super::{commit, held, insert, set, world, Account, Customer, OpenByCode, TopAccounts, World};

#[test]
fn commits_to_unread_fields_and_tables_never_wake_a_live_page() {
    let World { editor, viewer, .. } = world();
    let first = insert(&editor, "first", 1);
    let (mut page, wakes) = held(viewer.live(TopAccounts, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(1));
    let before = page.stats();
    for at in 0..50_i64 {
        commit(&editor, |w| {
            w.insert(Customer {
                name: text(&format!("c{at}")),
            })
        });
        set(&editor, first, Account::NOTE, text(&format!("n{at}")));
    }
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "no commit woke it");
    assert_eq!(page.poll(), Seen::Quiet, "nor left anything to deliver");
    assert_eq!(
        page.stats(),
        before,
        "nor cost an evaluation, a wake or a row"
    );
    set(&editor, first, Account::LABEL, text("relabelled"));
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "a read field wakes it");
    assert_eq!(page.stats().wakes_delivered, 1);
    assert_eq!(page.poll(), Seen::Rows(1));
    assert_eq!(page.stats().evaluations, before.evaluations + 1);
}

#[test]
fn every_field_a_query_compares_filters_orders_or_selects_wakes_it() {
    let World { editor, viewer, .. } = world();
    let row = insert(&editor, "row", 1);
    let (mut page, wakes) = held(
        viewer
            .live(OpenByCode { code: 1 }, Pace::immediate())
            .unwrap(),
    );
    assert_eq!(page.poll(), Seen::Rows(1));
    set(&editor, row, Account::NOTE, text("unread"));
    set(&editor, row, Account::RISK, 9);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        0,
        "unread fields wake nothing"
    );
    set(&editor, row, Account::RANK, 2);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "the selected field wakes it"
    );
    assert_eq!(page.poll(), Seen::Rows(1));
    set(&editor, row, Account::LABEL, text("renamed"));
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        2,
        "the ordered field wakes it"
    );
    assert_eq!(page.poll(), Seen::Rows(1));
    set(&editor, row, Account::OPEN, 0);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        3,
        "the filtered field wakes it"
    );
    assert_eq!(page.poll(), Seen::Rows(0), "and the row leaves");
    set(&editor, row, Account::OPEN, 1);
    assert_eq!(page.poll(), Seen::Rows(1));
    set(&editor, row, Account::CODE, 2);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        5,
        "the compared field wakes it"
    );
    assert_eq!(page.poll(), Seen::Rows(0), "and the row leaves");
}

/// What a viewer's live page shows after an editor sets the visible row's
/// risk, which the viewer may not read, to `risk`: its wakes, its next
/// poll and its stats.
fn after_withheld_edit(risk: Option<i64>) -> (u64, Seen, LiveStats) {
    let World { editor, viewer, .. } = world();
    let row = insert(&editor, "visible", 1);
    let (mut page, wakes) = held(viewer.live(TopAccounts, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(1));
    if let Some(risk) = risk {
        set(&editor, row, Account::RISK, risk);
    }
    let polled = page.poll();
    (wakes.load(Ordering::SeqCst), polled, page.stats())
}

#[test]
fn an_edit_to_a_withheld_field_of_a_visible_row_is_as_if_it_never_happened() {
    let edited = after_withheld_edit(Some(90));
    assert_eq!(edited, after_withheld_edit(None), "the twins are alike");
    assert_eq!((edited.0, edited.1), (0, Seen::Quiet));
    let World { editor, .. } = world();
    let row = insert(&editor, "visible", 1);
    let mut live = editor.live(TopAccounts, Pace::immediate()).unwrap();
    assert!(matches!(live.poll().unwrap(), Frame::Reset(_)));
    set(&editor, row, Account::RISK, 90);
    let Frame::Delta(deltas) = live.poll().unwrap() else {
        panic!("a reader of the field is told")
    };
    let [RowDelta::Update { fields, .. }] = &deltas[..] else {
        panic!("one update: {deltas:?}")
    };
    assert_eq!(fields.len(), 1);
    assert_eq!(
        fields.get(Account::RISK).unwrap(),
        Some(Disclosed::Present(90))
    );
}
