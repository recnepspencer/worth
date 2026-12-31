//! How a live page keeps its rows: a sparse change moves only the rows it
//! changed, and a batch over a quarter of the rows rebuilds them all;
//! either way the page is the one a fresh query reads. Density counts the
//! page's rows whose read fields changed, however many fields each
//! changed, and never another table's rows or a field it does not read.

use worth_query_host::Pace;
use worth_query_ops::OpsLiveExt;

use super::super::fixture::{text, Seen};
use super::{
    account, commit, fill, held, matches_fresh, world, Account, Customer, Sheet, Titles,
    TopAccounts, World,
};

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

#[test]
fn density_counts_changed_rows_not_their_fields() {
    let World { editor, viewer, .. } = world();
    fill(&editor, ROWS);
    let (mut page, _) = held(viewer.live(TopAccounts, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(3));
    commit(&editor, |w| {
        w.insert(account("low", -2))?;
        w.insert(account("lower", -3))
    });
    assert_eq!(page.poll(), Seen::Rows(3));
    matches_fresh(&page, &viewer);
    let stats = page.stats();
    assert!(!stats.used_bulk_rebuild, "two rows of six fields each");
    assert_eq!(stats.last_rows_touched, 2);
}

#[test]
fn other_tables_and_unread_fields_never_count_toward_density() {
    let World { editor, viewer, .. } = world();
    let rows = fill(&editor, ROWS);
    let (mut page, _) = held(viewer.live(TopAccounts, Pace::immediate()).unwrap());
    assert_eq!(page.poll(), Seen::Rows(3));
    commit(&editor, |w| {
        for at in 0..200 {
            w.insert(Customer {
                name: text(&format!("c{at}")),
            })?;
        }
        for (at, row) in rows.iter().enumerate() {
            w.set(*row, Account::NOTE, text(&format!("n{at}")))?;
        }
        Ok(())
    });
    commit(&editor, |w| w.set(rows[5], Account::RANK, -1));
    assert_eq!(page.poll(), Seen::Rows(3));
    matches_fresh(&page, &viewer);
    let stats = page.stats();
    assert!(!stats.used_bulk_rebuild, "one read row changed");
    assert_eq!(stats.last_rows_touched, 1);
}

#[test]
fn a_wide_row_counts_once_toward_density() {
    let World { editor, viewer, .. } = world();
    commit(&editor, |w| {
        (0..ROWS).try_for_each(|at| w.insert(Sheet::titled(&format!("s{at:02}"))).map(drop))
    });
    let (mut page, _) = held(viewer.live(Titles, Pace::immediate()).unwrap());
    assert!(matches!(page.poll(), Seen::Rows(_)));
    commit(&editor, |w| {
        (0..ROWS / 4).try_for_each(|at| w.insert(Sheet::titled(&format!("t{at:02}"))).map(drop))
    });
    assert!(matches!(page.poll(), Seen::Rows(_)));
    let stats = page.stats();
    assert!(
        !stats.used_bulk_rebuild,
        "a quarter of the rows, ten fields each"
    );
    assert_eq!(stats.last_rows_touched, 10);
}
