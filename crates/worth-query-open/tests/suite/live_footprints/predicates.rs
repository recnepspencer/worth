//! Equality is only a scheduling filter. Replay the Lean wake vector
//! and compare the rows rebuilt from frames with independent reads.

use std::sync::atomic::Ordering;
use worth_query_ops::OpsLiveExt;
use worth_query_ops::OpsLiveGroupExt;

use worth_query_decl::ScopeKey;
use worth_query_host::{
    CursorRefusal, Frame, GrantTarget, GroupDelta, Pace, SnapshotRead, TickSpan,
};
use worth_query_ops::LiveStats;

use super::super::fixture::{grant, text, Held, Seen, EDITOR, SCOPE};
use super::{
    apply, held, insert, set, world, Account, AtRisk, ByRank, Ledger, LedgerOp, OpenByCode, World,
};

fn fresh(page: &Held<Ledger, OpenByCode>, reader: &worth_query_host::Session<Ledger>, code: i64) {
    let query = reader.pin().unwrap().query(OpenByCode { code }).unwrap();
    assert_eq!(page.rows().len(), query.rows().len());
    for (row, expected) in page.rows().iter().zip(query.rows()) {
        assert_eq!(row.entity(), expected.entity());
        assert_eq!(row.field(Account::CODE), expected.field(Account::CODE));
        assert_eq!(row.field(Account::RANK), expected.field(Account::RANK));
        assert_eq!(row.field(Account::LABEL), expected.field(Account::LABEL));
        assert_eq!(row.field(Account::OPEN), expected.field(Account::OPEN));
    }
}

#[test]
fn births_edits_moves_and_deletes_follow_the_proved_wake_vector() {
    let World { editor, viewer, .. } = world();
    let mut pages = [1, 2, 3].map(|code| {
        let (mut page, wakes) = held(viewer.live(OpenByCode { code }, Pace::immediate()).unwrap());
        assert_eq!(page.poll(), Seen::Rows(0));
        (code, page, wakes)
    });
    // An unindexed rank can also rule out all four changes.
    let (mut fallback, calls) = held(viewer.live(ByRank { rank: 30 }, Pace::immediate()).unwrap());
    assert_eq!(fallback.poll(), Seen::Rows(0));
    let mut actual = Vec::new();
    let mut observe = || {
        for (code, page, wakes) in &mut pages {
            let before = page.stats().evaluations;
            page.poll();
            let called = wakes.swap(0, Ordering::SeqCst);
            assert_eq!(page.stats().evaluations - before, called);
            actual.push(called);
            fresh(page, &viewer, *code);
        }
        actual.push(calls.swap(0, Ordering::SeqCst));
        assert_eq!(fallback.poll(), Seen::Quiet);
    };
    let row = insert(&editor, "bolt", 3);
    observe();
    set(&editor, row, Account::RANK, 9);
    observe();
    set(&editor, row, Account::CODE, 2);
    observe();
    apply(&editor, vec![LedgerOp::DeleteAccount { row }]);
    observe();

    assert_eq!(actual, wake_vector("predicateVector"));
}

pub(super) fn wake_vector(name: &str) -> Vec<u64> {
    let model = include_str!("../../../../../proofs/lean/live_footprint/LiveFootprint.lean");
    let (_, vector) = model
        .split_once(&format!("def {name} : List Nat := ["))
        .unwrap();
    let (values, _) = vector.split_once(']').unwrap();
    values
        .split(',')
        .map(|n| n.trim().parse().unwrap())
        .collect()
}

fn hidden_batch(hidden_code: i64) -> (Seen, LiveStats, u64) {
    let World {
        home,
        editor,
        viewer,
        ..
    } = world();
    let office = ScopeKey::__from_raw_storage(5);
    grant(
        &home,
        ("office", editor.principal()),
        EDITOR,
        GrantTarget::Scope(office),
    );
    let other = insert(&editor, "visible", 1);
    set(&editor, other, Account::CODE, 2);
    let hidden = apply(
        &editor,
        vec![LedgerOp::InsertAccount {
            scope: Some(office.get()),
            label: text("hidden"),
            rank: 1,
            code: hidden_code,
        }],
    )
    .accounts[0];
    let (mut page, calls) = held(
        viewer
            .live(OpenByCode { code: 1 }, Pace::immediate())
            .unwrap(),
    );
    assert_eq!(page.poll(), Seen::Rows(0));
    // A hidden candidate must never let another entity's visible change
    // through the fence for the whole batch.
    apply(
        &editor,
        vec![
            LedgerOp::SetAccountRank {
                row: hidden,
                value: 4,
            },
            LedgerOp::SetAccountRank {
                row: other,
                value: 5,
            },
        ],
    );
    (page.poll(), page.stats(), calls.load(Ordering::SeqCst))
}

#[test]
fn a_hidden_match_cannot_wake_a_visible_nonmatch_in_the_same_batch() {
    let hit = hidden_batch(1);
    assert_eq!(hit, hidden_batch(2));
    assert_eq!((hit.0, hit.1.evaluations, hit.2), (Seen::Quiet, 1, 0));
}

fn withheld_key(risk: i64) -> (Seen, LiveStats, u64) {
    let World { editor, viewer, .. } = world();
    let row = insert(&editor, "visible", 1);
    set(&editor, row, Account::RISK, risk);
    let (mut page, calls) = held(viewer.live(AtRisk { risk: 5 }, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(0));
    set(&editor, row, Account::RANK, 9);
    let result = (page.poll(), page.stats(), calls.load(Ordering::SeqCst));
    set(&editor, row, Account::RISK, 7);
    assert_eq!(
        (page.poll(), page.stats(), calls.load(Ordering::SeqCst)),
        result
    );
    result
}

#[test]
fn an_index_on_a_withheld_parameter_never_controls_wakes() {
    let hit = withheld_key(5);
    assert_eq!(hit, withheld_key(6));
    assert_eq!((hit.0, hit.1.evaluations, hit.2), (Seen::Quiet, 2, 1));
}

#[test]
fn equal_keys_keep_independent_frames_across_reorders_and_revocation() {
    let World {
        home,
        editor,
        viewer,
        ..
    } = world();
    let a = insert(&editor, "same", 1);
    let b = insert(&editor, "same", 2);
    let open = |reader: &worth_query_host::Session<Ledger>| {
        held(
            reader
                .live(OpenByCode { code: 1 }, Pace::immediate())
                .unwrap(),
        )
    };
    let (mut one, first) = open(&editor);
    let (mut two, second) = open(&viewer);
    let (dropped, released) = open(&viewer);
    drop(dropped);
    set(&editor, a, Account::NOTE, text("unread"));
    assert_eq!(
        (first.load(Ordering::SeqCst), second.load(Ordering::SeqCst)),
        (0, 0)
    );
    assert_eq!((one.poll(), two.poll()), (Seen::Rows(2), Seen::Rows(2)));
    let leading = if one.rows()[0].entity() == a.id() {
        a
    } else {
        b
    };
    set(&editor, leading, Account::LABEL, text("zzz"));
    assert_eq!(
        (first.load(Ordering::SeqCst), second.load(Ordering::SeqCst)),
        (1, 1)
    );
    assert_eq!(released.load(Ordering::SeqCst), 0);
    assert_eq!(two.poll(), Seen::Rows(2));
    fresh(&two, &viewer, 1);
    assert_eq!(one.poll(), Seen::Rows(2));
    fresh(&one, &editor, 1);
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"viewer"),
        )
    })
    .unwrap();
    assert_eq!(second.load(Ordering::SeqCst), 2);
    assert_eq!(two.poll(), Seen::Rows(0));
    set(&editor, a, Account::RANK, 9);
    assert_eq!(two.poll(), Seen::Quiet);
    assert_eq!(second.load(Ordering::SeqCst), 2);
    assert_eq!(one.poll(), Seen::Rows(2));
    fresh(&one, &editor, 1);
}

#[test]
fn grouped_predicates_preserve_membership_while_ignoring_page_only_edits() {
    let World { editor, viewer, .. } = world();
    let row = insert(&editor, "bolt", 1);
    let mut groups = viewer
        .live(OpenByCode { code: 2 }, Pace::immediate())
        .unwrap()
        .grouped(Account::OPEN, Account::RANK);
    groups.live().on_dirty(|| {}).unwrap();
    assert!(matches!(groups.poll().unwrap(), Frame::Reset(map) if map.is_empty()));
    let before = groups.stats();
    set(&editor, row, Account::RANK, 7);
    assert!(matches!(groups.poll().unwrap(), Frame::Quiet));
    assert_eq!(groups.stats(), before);
    set(&editor, row, Account::CODE, 2);
    let Frame::Delta(delta) = groups.poll().unwrap() else {
        panic!("enter")
    };
    assert!(matches!(&delta[..], [GroupDelta::Upsert {key: 1, aggregate}] if aggregate.sum == 7));
    let before = groups.stats();
    set(&editor, row, Account::LABEL, text("other"));
    assert!(matches!(groups.poll().unwrap(), Frame::Quiet));
    assert_eq!(groups.stats(), before);
    set(&editor, row, Account::CODE, 3);
    assert!(
        matches!(groups.poll().unwrap(), Frame::Delta(d) if d == [GroupDelta::Remove {key: 1}])
    );
}

#[test]
fn history_moves_rebind_the_predicate_and_reject_the_old_branch_cursor() {
    let World { editor, .. } = world();
    let rows = super::fill(&editor, 101);
    let query = || OpenByCode { code: 1 };
    let old = editor
        .pin()
        .unwrap()
        .query(query())
        .unwrap()
        .next()
        .unwrap()
        .clone();
    let feature = editor.branches().create("feature").unwrap();
    let (mut page, calls) = held(editor.live(query(), Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(100));
    set(&editor, rows[0], Account::CODE, 2);
    page.poll();
    fresh(&page, &editor, 1);
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    page.poll();
    fresh(&page, &editor, 1);
    editor
        .history()
        .redo(&editor.branch_head().unwrap())
        .unwrap();
    page.poll();
    fresh(&page, &editor, 1);
    editor.branches().switch(feature).unwrap();
    page.poll();
    fresh(&page, &editor, 1);
    assert!(matches!(
        editor.pin().unwrap().query_with(query(), worth_query_host::QueryOptions::After(&old)),
        Err(ref e) if e.cursor_refusal() == Some(CursorRefusal::Foreign)
    ));
    set(&editor, rows[0], Account::CODE, 2);
    page.poll();
    fresh(&page, &editor, 1);
    let before = calls.load(Ordering::SeqCst);
    set(&editor, rows[0], Account::RANK, 9);
    assert_eq!(page.poll(), Seen::Quiet);
    assert_eq!(calls.load(Ordering::SeqCst), before);
}

#[test]
fn a_nonmatching_edit_does_not_delay_revocation_of_a_paced_page() {
    let World {
        home,
        editor,
        viewer,
        ..
    } = world();
    let a = insert(&editor, "a", 1);
    let b = insert(&editor, "b", 1);
    set(&editor, b, Account::CODE, 2);
    let pace = Pace::debounce(TickSpan::new(1_000_000).unwrap());
    let (mut page, calls) = held(viewer.live(OpenByCode { code: 1 }, pace).unwrap());
    assert_eq!(page.poll(), Seen::Rows(1));
    set(&editor, a, Account::RANK, 2);
    assert_eq!(page.poll(), Seen::Pending);
    let before = page.stats();
    set(&editor, b, Account::RANK, 4);
    set(&editor, a, Account::NOTE, text("ignored"));
    assert_eq!(page.poll(), Seen::Pending);
    assert_eq!(page.stats(), before);
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"viewer"),
        )
    })
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), before.wakes_delivered + 1);
    assert_eq!(page.poll(), Seen::Rows(0));
}

#[test]
fn simultaneous_point_pages_keep_distinct_predicates_and_recheck_revocation() {
    let World {
        editor,
        viewer,
        home,
        ..
    } = world();
    let a = insert(&editor, "one", 1);
    let b = insert(&editor, "two", 2);
    set(&editor, b, Account::CODE, 2);
    let page = |code| {
        let (mut page, _) = held(viewer.live(OpenByCode { code }, Pace::immediate()).unwrap());
        assert_eq!(page.poll(), Seen::Rows(1));
        page
    };
    let (mut first, mut twin, mut other, mut delayed) = (page(1), page(1), page(2), page(2));
    apply(
        &editor,
        vec![
            LedgerOp::SetAccountRank { row: a, value: 41 },
            LedgerOp::SetAccountRank { row: b, value: 42 },
        ],
    );
    for (page, code) in [(&mut first, 1), (&mut twin, 1), (&mut other, 2)] {
        assert_eq!(page.poll(), Seen::Rows(1));
        fresh(page, &viewer, code);
    }
    home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"viewer"),
        )
    })
    .unwrap();
    assert_eq!(delayed.poll(), Seen::Rows(0));
    assert_eq!(twin.poll(), Seen::Rows(0));
    assert_eq!(first.poll(), Seen::Rows(0));
}

#[test]
fn a_display_edit_and_a_key_move_follow_the_disclosed_routing_vector() {
    let World {
        home,
        editor,
        viewer,
        ..
    } = world();
    let mut pages = [1, 2, 3].map(|code| {
        let (mut page, wakes) = held(viewer.live(OpenByCode { code }, Pace::immediate()).unwrap());
        assert_eq!(page.poll(), Seen::Rows(0));
        (page, wakes)
    });
    let mut actual = Vec::new();
    let mut before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .live_dispatch();
    let mut observe = |count| {
        let now = worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .live_dispatch();
        assert_eq!(now.judged - before.judged, count);
        before = now;
        for (page, wakes) in &mut pages {
            actual.push(wakes.swap(0, Ordering::SeqCst));
            page.poll();
        }
    };
    let row = insert(&editor, "bolt", 3);
    observe(1);
    set(&editor, row, Account::RANK, 9);
    observe(1);
    set(&editor, row, Account::CODE, 2);
    observe(2);
    apply(&editor, vec![LedgerOp::DeleteAccount { row }]);
    observe(1);
    assert_eq!(actual, wake_vector("routingVector"));
}
