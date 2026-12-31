//! What wakes a live page: a commit changing a field its query reads and
//! its principal observes, and nothing else, from the moment it opens.

use std::sync::atomic::Ordering;
use worth_query_ops::{OpsLiveExt, OpsSessionExt};

use worth_query_decl::lowering::Disclosed;
use worth_query_host::{Frame, Pace, RowDelta};
use worth_query_ops::LiveStats;

use super::super::fixture::{text, Seen};
use super::{apply, held, insert, set, world, Account, LedgerOp, OpenByCode, TopAccounts, World};

#[test]
fn commits_to_unread_fields_and_tables_never_wake_a_live_page() {
    let World { editor, viewer, .. } = world();
    let first = insert(&editor, "first", 1);
    let (mut page, wakes) = held(viewer.live(TopAccounts, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(1));
    let before = page.stats();
    for at in 0..50_i64 {
        apply(
            &editor,
            vec![LedgerOp::InsertCustomer {
                name: text(&format!("c{at}")),
            }],
        );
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

/// Same visible fields, disjoint values. Measure scheduling separately from
/// delivery, including quiet polls and both sides of the move.
#[test]
fn a_parameter_move_leaves_one_page_and_enters_only_the_other() {
    for shared in [false, true] {
        disjoint_pages(shared);
    }
}

fn disjoint_pages(shared: bool) {
    for count in [2_u32, 10, 100] {
        let World {
            home,
            editor,
            viewer,
            ..
        } = world();
        let controller = shared.then(|| viewer.live_streams().unwrap());
        let row = insert(&editor, "bolt", 1);
        // Open code 1 last so the rank edit reaches a sibling on the shared watch.
        let mut pages: Vec<_> = (1..=i64::from(count))
            .rev()
            .map(|code| {
                let query = OpenByCode { code };
                let mut live = match &controller {
                    Some(streams) => streams.live(query, Pace::immediate()),
                    None => viewer.live(query, Pace::immediate()),
                }
                .unwrap();
                let wakes = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
                let observed = wakes.clone();
                live.on_dirty(move || {
                    observed.fetch_add(1, Ordering::SeqCst);
                })
                .unwrap();
                let Frame::Reset(page) = live.poll().unwrap() else {
                    panic!("first poll resets")
                };
                assert_eq!(page.rows().len(), usize::from(code == 1));
                let before = live.stats();
                (code, live, wakes, before)
            })
            .collect();
        let watches = if shared { 1 } else { u64::from(count) };
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .census()
                .unwrap()
                .live_subscriptions,
            watches
        );
        set(&editor, row, Account::RANK, 9);
        let (mut callbacks, mut evaluations) = (0, 0);
        for (code, live, wakes, before) in &mut pages {
            let frame = live.poll().unwrap();
            let after = live.stats();
            let called = wakes.swap(0, Ordering::SeqCst);
            assert_eq!(called, after.wakes_delivered - before.wakes_delivered);
            assert_eq!(called, u64::from(*code == 1));
            assert_eq!(after.evaluations - before.evaluations, called);
            callbacks += called;
            evaluations += after.evaluations - before.evaluations;
            if *code == 1 {
                let Frame::Delta(changes) = frame else {
                    panic!("the matching page changed")
                };
                let [RowDelta::Update { entity, fields }] = &changes[..] else {
                    panic!("expected one patch")
                };
                assert_eq!(*entity, row.id());
                assert_eq!(fields.len(), 1);
                assert_eq!(
                    fields.get(Account::RANK).unwrap(),
                    Some(Disclosed::Present(9))
                );
            } else {
                assert!(matches!(frame, Frame::Quiet));
            }
        }
        assert_eq!(
            (callbacks, evaluations),
            (1, 1),
            "{count} pages, one rank patch"
        );
        set(&editor, row, Account::CODE, 2);
        for (code, mut live, wakes, _) in pages {
            let before = live.stats();
            let frame = live.poll().unwrap();
            let expected = u64::from(code <= 2);
            assert_eq!(wakes.load(Ordering::SeqCst), expected);
            assert_eq!(live.stats().evaluations - before.evaluations, expected);
            if code > 2 {
                assert!(matches!(frame, Frame::Quiet));
                continue;
            }
            let Frame::Delta(changes) = frame else {
                panic!("both sides of the move must change")
            };
            match (code, &changes[..]) {
                (1, [RowDelta::Leave(id)]) => assert_eq!(*id, row.id()),
                (2, [RowDelta::Enter { at: 0, row: added }]) => {
                    assert_eq!(added.entity(), row.id());
                    assert_eq!(added.value(Account::RANK).unwrap(), Disclosed::Present(9));
                }
                _ => panic!("wrong membership for code {code}"),
            }
        }
        assert_eq!(
            worth_query_ops::OpsHome::new(&home)
                .census()
                .unwrap()
                .live_subscriptions,
            0
        );
    }
}

#[test]
fn a_live_page_watches_only_its_fields_before_its_first_poll() {
    let World { editor, viewer, .. } = world();
    let first = insert(&editor, "first", 1);
    let (page, wakes) = held(viewer.live(TopAccounts, Pace::immediate()).unwrap());
    let folded = viewer
        .live(TopAccounts, Pace::immediate())
        .unwrap()
        .with_fold(Account::CODE);
    let fold_wakes = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let woken = fold_wakes.clone();
    (folded.on_dirty(move || {
        woken.fetch_add(1, Ordering::SeqCst);
    }))
    .unwrap();
    for at in 0..5_i64 {
        apply(
            &editor,
            vec![LedgerOp::InsertCustomer {
                name: text(&format!("c{at}")),
            }],
        );
        set(&editor, first, Account::NOTE, text(&format!("n{at}")));
    }
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "no unread commit woke it");
    assert_eq!(page.stats().wakes_delivered, 0);
    assert_eq!(fold_wakes.load(Ordering::SeqCst), 0);
    set(&editor, first, Account::CODE, 4);
    assert_eq!(
        (
            wakes.load(Ordering::SeqCst),
            fold_wakes.load(Ordering::SeqCst)
        ),
        (0, 1),
        "the folded field is watched from the fold on"
    );
    assert_eq!(folded.stats().wakes_delivered, 1);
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

#[test]
fn one_slot_resync_rearms_both_the_page_and_the_exact_change_stream() {
    for initial_poll in [false, true] {
        let World { editor, viewer, .. } = super::configured(|c| {
            c.delivery(worth_query_open::DeliveryPolicy {
                live_capacity: std::num::NonZeroUsize::MIN,
                ..Default::default()
            })
        });
        let row = insert(&editor, "bolt", 1);
        let (mut page, calls) = held(
            viewer
                .live(OpenByCode { code: 1 }, Pace::immediate())
                .unwrap(),
        );
        if initial_poll {
            assert_eq!(page.poll(), Seen::Rows(1));
        }
        let mut stream = viewer.changes().unwrap();
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wake = count.clone();
        stream
            .on_dirty(move || {
                wake.fetch_add(1, Ordering::SeqCst);
            })
            .unwrap();
        for rank in [2, 3] {
            set(&editor, row, Account::RANK, rank);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(stream.poll().unwrap(), Frame::Reset(1));
        assert_eq!(page.poll(), Seen::Rows(1));
        assert_eq!(
            page.rows()[0].value(Account::RANK).unwrap(),
            Disclosed::Present(3)
        );
        set(&editor, row, Account::RANK, 4);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(count.load(Ordering::SeqCst), 2);
        let Frame::Delta(edits) = stream.poll().unwrap() else {
            panic!("stream stayed lagged")
        };
        assert_eq!(edits.len(), 1);
        assert_eq!(edits[0].entity, row.id());
        assert_eq!(page.poll(), Seen::Rows(1));
        assert_eq!(
            page.rows()[0].value(Account::RANK).unwrap(),
            Disclosed::Present(4)
        );
    }
}

#[test]
fn closing_a_live_handle_releases_the_callback_even_if_the_handle_is_kept() {
    use std::sync::{Arc, Mutex};
    let World {
        home,
        viewer,
        editor,
        ..
    } = world();
    let controller = viewer.live_streams().unwrap();
    let page = Arc::new(Mutex::new(
        controller.live(TopAccounts, Pace::immediate()).unwrap(),
    ));
    let close = Arc::downgrade(&page);
    let sibling = viewer.changes().unwrap();
    page.lock()
        .unwrap()
        .on_dirty(move || {
            let _hold = &sibling;
            close.upgrade().unwrap().lock().unwrap().close();
            controller
                .live(TopAccounts, Pace::immediate())
                .unwrap()
                .close();
        })
        .unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .census()
            .unwrap()
            .live_subscriptions,
        2
    );
    insert(&editor, "trigger", 1);
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .census()
            .unwrap()
            .live_subscriptions,
        0
    );
    assert!(page.lock().unwrap().poll().is_err());
}
