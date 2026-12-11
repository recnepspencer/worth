//! How a live page keeps its rows: a sparse change moves only the rows it
//! changed, and a batch over a quarter of the rows rebuilds them all;
//! either way the page is the one a fresh query reads.

use worth_query_host::Pace;

use super::super::fixture::Seen;
use super::{commit, fill, held, matches_fresh, world, Account, TopAccounts, World};

const ROWS: i64 = 40;

#[test]
fn a_sparse_change_moves_its_rows_and_a_dense_batch_rebuilds() {
    let World { editor, viewer, .. } = world();
    let rows = fill(&editor, ROWS);
    let (mut page, _) = held(viewer.live(TopAccounts, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(3));
    let first = page.stats();
    assert!(first.used_bulk_rebuild, "the first page is built whole");
    assert_eq!(first.last_rows_touched, 40);

    commit(&editor, |w| w.set(rows[0], Account::RANK, 100));
    assert_eq!(page.poll(), Seen::Rows(3));
    matches_fresh(&page, &viewer);
    let sparse = page.stats();
    assert!(!sparse.used_bulk_rebuild, "one changed row is moved alone");
    assert_eq!(sparse.last_rows_touched, 1);

    let dense = 11;
    commit(&editor, |w| {
        for row in rows.iter().skip(1).take(dense) {
            w.set(*row, Account::RANK, 200)?;
        }
        Ok(())
    });
    assert_eq!(page.poll(), Seen::Rows(3));
    matches_fresh(&page, &viewer);
    let rebuilt = page.stats();
    assert!(
        rebuilt.used_bulk_rebuild,
        "{dense} of {ROWS} rows changed is past a quarter: rebuilt"
    );
    assert_eq!(rebuilt.last_rows_touched, 40);

    commit(&editor, |w| {
        for row in rows.iter().skip(20).take(10) {
            w.set(*row, Account::RANK, -1)?;
        }
        Ok(())
    });
    assert_eq!(page.poll(), Seen::Rows(3));
    matches_fresh(&page, &viewer);
    let quarter = page.stats();
    assert!(!quarter.used_bulk_rebuild, "a quarter of the rows is moved");
    assert_eq!(quarter.last_rows_touched, 10);
}
