//! What wakes a grouped view, from the moment it is built: a commit to a
//! field its query reads or it groups or folds by, and nothing else. Any
//! number of unrelated commits while it sleeps leaves a later move as
//! sparse as it is.

use worth_query_host::{Frame, GroupDelta};

use super::super::fixture::text;
use super::{commit, fold, key, noise, region_board, regions, set, world, Account, World};

#[test]
fn a_grouped_view_watches_only_its_fields_before_its_first_poll() {
    let World { editor, viewer, .. } = world();
    let row = super::insert(&editor, "row", "us", 1);
    let mut board = region_board(&viewer);
    noise(&editor, 300, &[row]);
    let stats = board.live.stats();
    assert_eq!(board.wakes(), 0, "no unrelated commit woke it");
    assert_eq!((stats.wakes_delivered, stats.evaluations), (0, 0));
    set(&editor, row, Account::REGION, key("eu"));
    assert_eq!(board.wakes(), 1, "the grouped field wakes it");
    assert!(matches!(board.poll(), Frame::Reset(_)));
    assert_eq!(board.groups, regions(&viewer));
}

#[test]
fn unrelated_commits_while_asleep_never_make_a_move_dense() {
    let World { editor, viewer, .. } = world();
    let rows = commit(&editor, |w| {
        (0..40)
            .map(|at| {
                let region = if at % 2 == 0 { "us" } else { "eu" };
                w.insert(super::account(&format!("a{at:02}"), region, at))
            })
            .collect::<Result<Vec<_>, _>>()
    });
    let mut board = region_board(&viewer);
    board.poll();
    let woken = board.wakes();
    noise(&editor, 300, &rows[..1]);
    commit(&editor, |w| {
        for (at, row) in rows.iter().enumerate() {
            w.set(*row, Account::NOTE, text(&format!("all{at}")))?;
        }
        Ok(())
    });
    assert_eq!(board.wakes(), woken, "asleep through all of it");
    set(&editor, rows[0], Account::REGION, key("eu"));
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
