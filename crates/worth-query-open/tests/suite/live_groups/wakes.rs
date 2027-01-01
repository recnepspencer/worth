//! What wakes a grouped view, from the moment it is built: a commit to a
//! field admitting a row to its query, or one it groups or folds by, and
//! nothing else; a field the query only selects or orders by is never read.
//! Any number of unrelated commits while it sleeps leaves a later move as
//! sparse as it is.

use worth_query_decl::lowering::{Declares, Query, WorthQuery};
use worth_query_decl::EntityRef;
use worth_query_host::{Frame, GroupDelta, Pace};
use worth_query_ops::OpsLiveGroupExt;

use super::super::fixture::text;
use super::{
    account_op, fold, key, noise, region_board, regions, run, world, Account, Board, Desk, DeskOp,
    OpenAccounts, OpenLabels, World,
};

/// Forty open accounts, alternately in "us" and "eu", the `at`-th holding
/// `at`.
fn forty(editor: &worth_query_host::Session<Desk>) -> Vec<EntityRef<Account>> {
    run(
        editor,
        (0..40)
            .map(|at| {
                let region = if at % 2 == 0 { "us" } else { "eu" };
                account_op(None, &format!("a{at:02}"), region, at)
            })
            .collect(),
    )
    .accounts
    .to_vec()
}

/// A region board over `query` sleeps through one commit making `edit` to
/// every one of forty rows, and a later move stays sparse.
fn sleeps_through_every_row<Q: WorthQuery<From = Account>>(
    query: Q,
    ops_for: fn(EntityRef<Account>, usize) -> Vec<DeskOp>,
) where
    Desk: Declares<Query, Q>,
{
    let World { editor, viewer, .. } = world();
    let rows = forty(&editor);
    let live = viewer.live(query, Pace::immediate()).unwrap();
    let mut board = Board::new(live.grouped(Account::REGION, Account::BALANCE));
    assert!(matches!(board.poll(), Frame::Reset(_)));
    let (woken, evaluations) = (board.wakes(), board.live.stats().evaluations);
    let ops = rows
        .iter()
        .enumerate()
        .flat_map(|(at, row)| ops_for(*row, at))
        .collect();
    run(&editor, ops);
    assert_eq!(board.wakes(), woken, "no field it reads changed");
    assert_eq!(board.poll(), Frame::Quiet);
    assert_eq!(board.live.stats().evaluations, evaluations);
    run(
        &editor,
        vec![DeskOp::SetAccountRegion {
            row: rows[0],
            value: key("eu"),
        }],
    );
    assert!(matches!(board.poll(), Frame::Delta(_)));
    assert_eq!(board.groups, regions(&viewer));
    let stats = board.live.stats();
    assert!(!stats.used_bulk_rebuild, "the edited rows cost nothing");
    assert_eq!(
        (stats.last_rows_touched, stats.last_buckets_touched),
        (1, 2)
    );
}

#[test]
fn a_grouped_view_never_reads_a_field_its_query_only_selects_or_orders_by() {
    sleeps_through_every_row(OpenLabels, |row, at| {
        vec![DeskOp::SetAccountLabel {
            row,
            value: text(&format!("relabel{at}")),
        }]
    });
}

#[test]
fn a_grouped_view_over_a_query_selecting_nothing_reads_no_other_field() {
    sleeps_through_every_row(OpenAccounts, |row, at| {
        vec![
            DeskOp::SetAccountNote {
                row,
                value: text(&format!("note{at}")),
            },
            DeskOp::SetAccountLabel {
                row,
                value: text(&format!("relabel{at}")),
            },
        ]
    });
}

#[test]
fn a_grouped_view_watches_only_its_fields_before_its_first_poll() {
    let World { editor, viewer, .. } = world();
    let row = super::insert(&editor, "row", "us", 1);
    let mut board = region_board(&viewer);
    noise(&editor, 300, &[row]);
    let stats = board.live.stats();
    assert_eq!(board.wakes(), 0, "no unrelated commit woke it");
    assert_eq!((stats.wakes_delivered, stats.evaluations), (0, 0));
    run(
        &editor,
        vec![DeskOp::SetAccountRegion {
            row,
            value: key("eu"),
        }],
    );
    assert_eq!(board.wakes(), 1, "the grouped field wakes it");
    assert!(matches!(board.poll(), Frame::Reset(_)));
    assert_eq!(board.groups, regions(&viewer));
}

#[test]
fn unrelated_commits_while_asleep_never_make_a_move_dense() {
    let World { editor, viewer, .. } = world();
    let rows = forty(&editor);
    let mut board = region_board(&viewer);
    board.poll();
    let woken = board.wakes();
    noise(&editor, 300, &rows[..1]);
    run(
        &editor,
        rows.iter()
            .enumerate()
            .map(|(at, row)| DeskOp::SetAccountNote {
                row: *row,
                value: text(&format!("all{at}")),
            })
            .collect(),
    );
    assert_eq!(board.wakes(), woken, "asleep through all of it");
    run(
        &editor,
        vec![DeskOp::SetAccountRegion {
            row: rows[0],
            value: key("eu"),
        }],
    );
    let Frame::Delta(changes) = board.poll() else {
        panic!("a move is a delta")
    };
    let evens: Vec<i64> = (2..40).step_by(2).collect();
    let odds: Vec<i64> = (0..40).filter(|at| at % 2 == 1 || *at == 0).collect();
    assert_eq!(
        changes,
        vec![
            GroupDelta::Upsert {
                key: key("eu"),
                aggregate: fold(&odds)
            },
            GroupDelta::Upsert {
                key: key("us"),
                aggregate: fold(&evens)
            },
        ]
    );
    let stats = board.live.stats();
    assert!(!stats.used_bulk_rebuild, "one row moved among 40");
    assert_eq!(
        (stats.last_rows_touched, stats.last_buckets_touched),
        (1, 2)
    );
}
