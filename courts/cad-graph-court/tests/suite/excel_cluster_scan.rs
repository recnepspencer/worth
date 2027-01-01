//! A formula summing a whole cluster records one dependency on it, however
//! many rows it holds: after a cold reopen of 65,536 summed cells an edit
//! to another cluster leaves the graph cold, and an edit inside the
//! cluster evaluates the sum once.

use std::sync::atomic::Ordering;

use cad_graph_court::{allocations_during, reader};
use worth_home::Home;
use worth_id::EntityId;
use worth_relational::{DerivedReads, Unproduced, MAIN};
use worth_store::RamDisk;
use worth_value::Value;

use super::excel_derived::{
    cell, edit, home, int, int_of, on_sheet, sheet, shown, Calls, FLAG, FORMULA, RESULT, VALUE,
};

/// `RESULT = sum of VALUE over the cluster TARGET->VALUE names`.
fn cluster_sum(reads: &mut DerivedReads<'_, '_>, formula: EntityId) -> Result<i64, Unproduced> {
    let cluster = int_of(reads.get(formula, FLAG)?) as u64;
    let mut sum = 0;
    reads.scan_cluster(cluster, VALUE, |_, fields| {
        if let Some(Value::Int(value)) = fields.first() {
            sum += value;
        }
    })?;
    Ok(sum)
}

/// A checkpointed home whose one formula sums a cluster of `rows` cells;
/// answers it reopened cold, the formula, one cell of the summed cluster
/// and one of an unrelated cluster.
fn summed_cluster(rows: i64, calls: &Calls) -> (Home, EntityId, EntityId, EntityId) {
    let disk = RamDisk::new();
    let (formula, inside, outside) = {
        let home = home(sheet((calls, cluster_sum), None), &disk);
        let (inside, _) = home
            .act(MAIN, |tx| {
                reader(tx)?;
                cell(tx, 2, 1)
            })
            .unwrap();
        // In commits of at most 16,384 cells, each well inside one
        // commit's size.
        let mut left = rows - 1;
        while left > 0 {
            let chunk = left.min(16_384);
            (home.act(MAIN, |tx| {
                (0..chunk).try_for_each(|_| cell(tx, 2, 1).map(drop))
            }))
            .unwrap();
            left -= chunk;
        }
        let ((formula, outside), _) = home
            .act(MAIN, |tx| {
                let outside = cell(tx, 3, 5)?;
                let formula = on_sheet(tx, FORMULA, 2)?;
                tx.put(formula, FLAG, int(2))?;
                Ok((formula, outside))
            })
            .unwrap();
        assert_eq!(shown(&home, formula, RESULT), rows);
        home.checkpoint().unwrap();
        (formula, inside, outside)
    };
    calls.store(0, Ordering::SeqCst);
    (
        home(sheet((calls, cluster_sum), None), &disk),
        formula,
        inside,
        outside,
    )
}

#[test]
fn a_cluster_scan_over_sixty_five_thousand_rows_ignores_other_clusters_after_a_cold_reopen() {
    const ROWS: i64 = 65_536;
    let small_calls = Calls::default();
    let (small, _, _, small_outside) = summed_cluster(1_024, &small_calls);
    let calls = Calls::default();
    let (home, formula, inside, outside) = summed_cluster(ROWS, &calls);

    // Compare settlement and publication separately from paging in the
    // edited row. The complete cold edit must also stay below the former
    // 1,024-cell cost (725 allocations, including graph hydration), plus
    // the 46 a clean open leaves to its first write (publishing the store
    // epoch and incarnation record) and up to 8 for lazy WRSTPIX2 directory
    // window reads along the PTree path. Neither grows with the rows.
    let cost = |home: &Home, outside| {
        let ((receipt, commit), total) = allocations_during(|| {
            let mut tx = home.begin(MAIN, None).unwrap();
            tx.put(outside, VALUE, int(6)).unwrap();
            allocations_during(|| home.commit(tx).into_result().unwrap())
        });
        assert!(total.count <= 725 + 46 + 8, "{total:?}");
        assert_eq!(receipt.derived().phases, 0);
        (receipt, commit)
    };
    let (unrelated, allocated) = cost(&home, outside);
    let (_, small_allocated) = cost(&small, small_outside);
    println!(
        "cluster scan: unrelated edit {:?}; commit allocations {} at 65,536 rows vs {} at 1,024",
        unrelated.derived(),
        allocated.count,
        small_allocated.count
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "a cold reopen or an unrelated edit ran the scan"
    );
    assert_eq!(unrelated.derived().evaluated, 0);
    assert_eq!(unrelated.derived().range_checks, 0);
    assert!(
        allocated.count <= small_allocated.count * 5 / 4 + 64,
        "an unrelated edit grew with the summed cluster: {} vs {}",
        allocated.count,
        small_allocated.count
    );

    let feed = home.subscribe_transactions().unwrap();
    let summed = edit(&home, |tx| tx.put(inside, VALUE, int(2)));
    let events = feed.poll().unwrap().0;
    let work = events.last().unwrap().work.as_ref().unwrap();
    assert!(work.global_scans >= 1, "{work:?}");
    println!("cluster scan: in-cluster edit {:?}", summed.derived());
    assert_eq!(
        (calls.load(Ordering::SeqCst), summed.derived().evaluated),
        (1, 1)
    );
    assert_eq!(shown(&home, formula, RESULT), ROWS + 1);
}

#[test]
fn inserting_the_first_scanned_value_into_a_cold_cluster_recomputes_the_sum() {
    let disk = RamDisk::new();
    let calls = Calls::default();
    let open = || home(sheet((&calls, cluster_sum), None), &disk);
    let first = open();
    let ((formula, empty), _) = first
        .act(MAIN, |tx| {
            reader(tx)?;
            let formula = on_sheet(tx, FORMULA, 2)?;
            tx.put(formula, FLAG, int(2))?;
            Ok((formula, on_sheet(tx, super::excel_derived::CELL, 2)?))
        })
        .unwrap();
    assert_eq!(shown(&first, formula, RESULT), 0);
    first.checkpoint().unwrap();
    drop(first);

    // Insert just the scanned aspect, without changing placement or edges.
    calls.store(0, Ordering::SeqCst);
    let cold = open();
    edit(&cold, |tx| tx.put(empty, VALUE, int(9)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(shown(&cold, formula, RESULT), 9);
}
