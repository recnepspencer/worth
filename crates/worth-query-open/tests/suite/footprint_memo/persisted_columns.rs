use super::*;
use crate::suite::fixture::{EDITED_ELSEWHERE, SCOPE, VIEWER};
use crate::suite::one_job::{runs, AskOnce, SaveOnce};
use std::io::Write;
use worth_query_decl::SpatialBox;
use worth_query_open::{RamDisk, RamMedia};

fn churn(n: usize) -> ([u64; 2], u64) {
    let disk = RamDisk::new();
    let open = || open_on(RamMedia::new(&disk), config());
    let home = open();
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let id = parts(&editor, 1)[0];
    let readings = [Count::Exists(id), Count::Page];
    let pin = editor.pin().unwrap();
    for reading in &readings {
        assert_eq!(pin.once::<PartCount>(reading.clone()).unwrap(), 1);
    }
    let check = |home: &Home<Cad>, pin: &PinnedSnapshot<Cad>, reading: &Count| {
        let save = || home.save::<PartCount>(pin, reading.clone()).unwrap();
        assert_eq!(runs::<_, PartCount, _>(home, pin, save), (1, 0));
    };
    for reading in &readings {
        check(&home, &pin, reading);
    }
    drop(pin);
    let ops = (0..n)
        .map(|i| CadOp::InsertRegion {
            scope: None,
            name: text(&i.to_string()),
            area: SpatialBox::new([0.; 2], [1.; 2]).unwrap(),
            tags: Default::default(),
        })
        .collect();
    editor
        .act(Run::fresh(EditCad {
            batch: CadOps { ops },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    for reading in &readings {
        check(&home, &pin, reading);
    }
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    for _ in 0..3 {
        for reading in &readings {
            check(&home, &pin, reading);
        }
    }
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    let repeated = after.compared - before.compared;
    let repeated_lookups = after.durable_lookups - before.durable_lookups;
    assert_eq!(repeated_lookups, 0);
    drop((editor, pin));
    home.close().unwrap();
    drop(home);
    let home = open();
    let pin = home.session(who).unwrap().pin().unwrap();
    let before = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    let costs = (readings.each_ref())
        .map(|reading| allocation_counter::measure(|| check(&home, &pin, reading)).bytes_total);
    let after = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .reading_stats();
    assert_eq!(after.durable_lookups - before.durable_lookups, 2);
    for reading in &readings {
        check(&home, &pin, reading);
    }
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .reading_stats()
            .durable_lookups,
        after.durable_lookups
    );
    writeln!(std::io::stderr().lock(), "churn={n} cold bytes={costs:?} repeated comparisons={repeated} repeated durable lookups={}", repeated_lookups).unwrap();
    (costs, repeated)
}

#[test]
fn persisted_validation_excludes_unrelated_tables_and_resident_hits_skip_disk() {
    let [(small, a), (large, b)] = [50, 1000].map(churn);
    for (low, high) in small.into_iter().zip(large) {
        assert!(high <= 2 * low, "{small:?} {large:?}");
    }
    assert_eq!((a, b), (0, 0));
}

#[test]
fn persisted_row_and_table_follow_values_presence_and_disclosure() {
    let (home, editor) = editor_home();
    let reader = home.session(principal(&home, "reader", VIEWER)).unwrap();
    let id = parts(&editor, 1)[0];
    let check = |present: bool, x: u64| {
        let pin = reader.pin().unwrap();
        for (reading, expected) in [
            (Count::Exists(id), u64::from(present)),
            (Count::All, u64::from(present)),
            (Count::SumX(vec![id]), x),
            (Count::First, x),
        ] {
            assert_eq!(home.save::<PartCount>(&pin, reading).unwrap(), expected);
        }
    };
    check(true, 0);
    editor
        .act(Run::fresh(crate::suite::fixture::EditCad {
            batch: crate::suite::fixture::CadOps {
                ops: vec![crate::suite::fixture::CadOp::SetPartX { part: id, x: 8 }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    check(true, 8);
    for (scope, seen) in [(EDITED_ELSEWHERE[0], false), (SCOPE, true)] {
        editor
            .act(Run::fresh(EditCad {
                batch: CadOps {
                    ops: vec![CadOp::MovePartScope {
                        part: id,
                        scope: scope.get(),
                    }],
                },
            }))
            .and_then(Acted::executed)
            .unwrap();
        check(seen, if seen { 8 } else { 0 });
    }
    editor
        .act(Run::fresh(DeletePart { part: id }))
        .and_then(Acted::executed)
        .unwrap();
    check(false, 0);
}

#[test]
fn a_persisted_table_watch_includes_arrivals_and_departures() {
    let (home, editor) = editor_home();
    let count = || {
        let pin = editor.pin().unwrap();
        home.save::<PartCount>(&pin, Count::Page).unwrap()
    };
    assert_eq!(count(), 0);
    let row = parts(&editor, 1)[0];
    assert_eq!(count(), 1);
    editor
        .act(Run::fresh(DeletePart { part: row }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(count(), 0);
}

#[test]
fn diff_page_bounds_work_before_the_first_table_projection_mismatch() {
    fn comparison_bytes(budget: MemoBudget) -> u64 {
        let home = open_on(RamMedia::new(&RamDisk::new()), config().memo_budget(budget));
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let ids = parts(&editor, 128);
        let read = |pin: &PinnedSnapshot<Cad>| {
            // A scan records a query predicate. Named rows use direct
            // lookups and never exercise the diff page bound.
            pin.once::<PartCount>(Count::First).unwrap()
        };
        assert!(read(&editor.pin().unwrap()) < 128);
        let ops = ids
            .iter()
            .map(|&part| CadOp::SetPartX { part, x: 999 })
            .collect();
        editor
            .act(Run::fresh(EditCad {
                batch: CadOps { ops },
            }))
            .and_then(Acted::executed)
            .unwrap();
        let pin = editor.pin().unwrap();
        allocation_counter::measure(|| assert_eq!(read(&pin), 999)).bytes_total
    }

    // Every changed row refutes the reading. A one-row page
    // stops before disclosing and buffering the rest of the changed rows.
    let budget = MemoBudget::default();
    let full = comparison_bytes(budget);
    let one = comparison_bytes(budget.diff_page(NonZeroUsize::MIN));
    assert!(one < full, "one-row page {one} bytes, default {full} bytes");
}
