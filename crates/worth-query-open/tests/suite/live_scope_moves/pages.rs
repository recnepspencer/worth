//! Tied rows keep their places on every live page when one of them moves.

use std::sync::Arc;
use worth_query_ops::{OpsLiveExt, OpsQueryPageExt};

use worth_query_decl::ScopeKey;
use worth_query_host::{GrantTarget, Pace, SnapshotRead, MAIN};
use worth_query_ops::QueryPlan;

use super::super::fixture::{grant, Held, Seen, VIEWER};
use super::views::{changes, relayed, Source};
use super::{
    shown, visible, world, FirstOfCode, Item, Kind, Lowest, MoveOp, OfCode, World, DENIED, HIDDEN,
    LIMIT, SEEN,
};

#[test]
fn visible_scope_move_keeps_page_membership() {
    for to in [SEEN[1], SEEN[2]] {
        let world = world();
        let rows = world.tied(4, SEEN[0]);
        let reader = &world.reader;
        let mut top = Held::new(reader.live(Lowest, Pace::immediate()).unwrap());
        let mut page = Held::new(reader.live(OfCode { code: 1 }, Pace::immediate()).unwrap());
        assert_eq!(
            (top.poll(), page.poll()),
            (Seen::Rows(LIMIT), Seen::Rows(4))
        );
        let before = shown(page.rows());
        for &row in &rows {
            world.place(row, to);
            assert_eq!((top.poll(), page.poll()), (Seen::Quiet, Seen::Quiet));
            assert_eq!(shown(page.rows()), before);
            assert_eq!(shown(page.rows()), Kind::OfCode(1).read(reader));
            assert_eq!(shown(top.rows()), Kind::Lowest.read(reader));
        }
        let indexed = reader.pin().unwrap().query(OfCode { code: 1 }).unwrap();
        assert!(matches!(indexed.plan(), QueryPlan::Ordered { .. }));
        assert_eq!(shown(indexed.rows()), Kind::Lowest.listing(&before));
    }
}

/// A moved row that later leaves the page and returns is patched back in
/// where a fresh page has it, not where its new scope would sort it.
#[test]
fn an_edit_after_a_visible_move_patches_the_page_in_place() {
    for to in [SEEN[1], SEEN[2]] {
        let world = world();
        let rows = world.tied(8, SEEN[0]);
        let reader = &world.reader;
        let mut page = Held::new(reader.live(OfCode { code: 1 }, Pace::immediate()).unwrap());
        let mut top = Held::new(
            (reader.live(FirstOfCode { code: 1 }, Pace::immediate()))
                .unwrap()
                .with_fold(Item::RANK),
        );
        page.poll();
        top.poll();
        world.place(rows[0], to);
        for &row in &rows {
            for (code, count) in [(2, 7), (1, 8)] {
                world.run(vec![MoveOp::SetCode { row, code }]).unwrap();
                page.poll();
                top.poll();
                assert_eq!(shown(page.rows()), Kind::OfCode(1).expected(reader));
                assert_eq!(shown(top.rows()), Kind::FirstOfCode(1).expected(reader));
                assert_eq!(top.folded().unwrap().count, count);
            }
        }
    }
}

/// Leaving for a scope the reader may not read, and returning through
/// another it may, puts the row back in its own place.
#[test]
fn a_row_returning_from_a_hidden_scope_takes_its_place_again() {
    let world = world();
    let rows = world.tied(5, SEEN[0]);
    let reader = &world.reader;
    let mut top = Held::new(reader.live(Lowest, Pace::immediate()).unwrap());
    top.poll();
    let whole = shown(top.rows());
    for away in [HIDDEN, DENIED] {
        for back in SEEN {
            world.place(rows[0], away);
            assert_eq!(top.poll(), Seen::Rows(LIMIT));
            assert_eq!(shown(top.rows()), Kind::Lowest.expected(reader));
            assert!(top.rows().iter().all(|row| row.entity() != rows[0].id()));
            world.place(rows[0], back);
            assert_eq!(top.poll(), Seen::Rows(LIMIT));
            assert_eq!(shown(top.rows()), whole);
        }
    }
}

/// Undo, redo, a branch switch and a merge each carry a move with them.
#[test]
fn moves_carried_by_history_and_branches_keep_every_view_fresh() {
    let world = world();
    let rows = world.tied(6, SEEN[0]);
    let World { editor, reader, .. } = &world;
    let side = editor.branches().create("side").unwrap();
    grant(
        &world.home,
        ("reader@side", reader.principal()),
        VIEWER,
        GrantTarget::Branch(side),
    );
    let mut views = Source::Session(reader).views(1);
    views.push(changes(reader));
    let mut check = |stage: &str, switched: bool| {
        for view in &mut views {
            if switched {
                view.wake();
            }
            view.settle(reader, stage);
        }
    };
    check("opened", false);
    world.place(rows[0], SEEN[1]);
    check("moved", false);
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    check("undone", false);
    editor
        .history()
        .redo(&editor.branch_head().unwrap())
        .unwrap();
    check("redone", false);
    editor.branches().switch(side).unwrap();
    world.place(rows[1], SEEN[1]);
    world.place(rows[2], SEEN[2]);
    reader.branches().switch(side).unwrap();
    check("switched away", true);
    reader.branches().switch(MAIN).unwrap();
    check("switched back", true);
    editor.branches().switch(MAIN).unwrap();
    editor.branches().merge_branch(side, None, None).unwrap();
    check("merged", false);
    world
        .run(vec![MoveOp::SetRank {
            row: rows[1],
            rank: 4,
        }])
        .unwrap();
    check("edited", false);
}

/// Rows the reader may not see move and change among scopes it may not
/// read: no view wakes to a frame, and no page, cursor or count moves.
#[test]
fn moves_between_unreadable_scopes_are_unobservable() {
    let world = world();
    world.tied(5, SEEN[0]);
    let hidden = world.tied(3, HIDDEN);
    let reader = &world.reader;
    let streams = Arc::new(reader.live_streams().unwrap());
    let mut live = Held::new(
        reader
            .live(Lowest, Pace::immediate())
            .unwrap()
            .with_fold(Item::RANK),
    );
    let mut views = Source::Shared(&streams).views(1);
    views.push(relayed(&streams).unwrap());
    let observe = || {
        let first = Kind::Lowest.after(reader, None).unwrap();
        let next = first.next().unwrap().clone();
        let second = Kind::Lowest.after(reader, Some(&next)).unwrap();
        (
            shown(first.rows()),
            next.as_bytes().to_vec(),
            shown(second.rows()),
            second.next().is_none(),
            visible(reader),
        )
    };
    // Register before the first poll so LiveStats counts every callback.
    live.on_dirty(|| {}).unwrap();
    live.poll();
    for view in &mut views {
        view.settle(reader, "opened");
    }
    let stats = live.stats();
    let (before, folded) = (observe(), live.folded());
    for (step, to) in [DENIED, ScopeKey::__from_raw_storage(40), HIDDEN, DENIED]
        .into_iter()
        .enumerate()
    {
        if to == ScopeKey::__from_raw_storage(40) {
            let editor = world.editor.principal();
            let edits = super::super::fixture::OWNER;
            grant(
                &world.home,
                ("elsewhere", editor),
                edits,
                GrantTarget::Scope(to),
            );
        }
        for &row in &hidden {
            world.place(row, to);
            world
                .run(vec![MoveOp::SetRank {
                    row,
                    rank: step as i64,
                }])
                .unwrap();
        }
        assert_eq!(live.poll(), Seen::Quiet);
        assert_eq!(live.stats(), stats);
        assert_eq!(live.folded(), folded);
        assert_eq!(observe(), before);
        for view in &mut views {
            view.assert_asleep();
            view.settle(reader, "hidden move");
        }
    }
}
