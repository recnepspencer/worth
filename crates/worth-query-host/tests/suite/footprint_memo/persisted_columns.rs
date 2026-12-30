use super::*;
use crate::suite::fixture::{Region, EDITED_ELSEWHERE, SCOPE, VIEWER};
use crate::suite::one_job::{DemandOnce, PersistOnce};
use std::io::Write;
use worth_query_decl::SpatialBox;
use worth_query_host::{RamDisk, RamMedia};

fn churn(n: usize) -> ([u64; 2], u64) {
    let disk = RamDisk::new();
    let open = || open_on(RamMedia::new(&disk), config());
    let home = open();
    let who = principal(&home, "editor", EDITOR);
    let editor = home.session(who).unwrap();
    let id = parts(&editor, 1)[0];
    let rows = [id.id()];
    let readings = [
        Reading::for_rows(b"one", &rows),
        Reading::whole_tables(b"all"),
    ];
    let pin = editor.pin().unwrap();
    for reading in readings {
        assert_eq!(
            pin.ask_once::<PartCount>(reading, |r, _| Ok(u64::from(r.exists(id)?)))
                .unwrap(),
            1
        );
    }
    let check = |home: &Home<Cad>, pin: &PinnedSnapshot<Cad>, reading| {
        assert_eq!(
            home.save::<PartCount>(pin, reading, |_, _| panic!("recomputed"))
                .unwrap(),
            1
        );
    };
    for reading in readings {
        check(&home, &pin, reading);
    }
    drop(pin);
    editor
        .act::<Edit, _>(Run::Fresh, who, None, |w| {
            for i in 0..n {
                w.insert(Region {
                    name: text(&i.to_string()),
                    area: SpatialBox::new([0.; 2], [1.; 2]).unwrap(),
                    tags: Default::default(),
                })?;
            }
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    for reading in readings {
        check(&home, &pin, reading);
    }
    let before = home.diagnostics().reading_stats();
    for _ in 0..3 {
        for reading in readings {
            check(&home, &pin, reading);
        }
    }
    let after = home.diagnostics().reading_stats();
    let repeated = after.compared - before.compared;
    let repeated_lookups = after.durable_lookups - before.durable_lookups;
    assert_eq!(repeated_lookups, 0);
    drop((editor, pin));
    home.close().unwrap();
    drop(home);
    let home = open();
    let pin = home.session(who).unwrap().pin().unwrap();
    let before = home.diagnostics().reading_stats();
    let costs = readings
        .map(|reading| allocation_counter::measure(|| check(&home, &pin, reading)).bytes_total);
    let after = home.diagnostics().reading_stats();
    assert_eq!(after.durable_lookups - before.durable_lookups, 2);
    for reading in readings {
        check(&home, &pin, reading);
    }
    assert_eq!(
        home.diagnostics().reading_stats().durable_lookups,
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
    let rows = [id.id()];
    let check = |expected| {
        let pin = reader.pin().unwrap();
        for reading in [
            Reading::for_rows(b"one", &rows),
            Reading::whole_tables(b"all"),
        ] {
            let result = home
                .save::<PartCount>(&pin, reading, |r, _| {
                    Ok(if r.exists(id)? {
                        1 + r.view(id)?.x as u64
                    } else {
                        0
                    })
                })
                .unwrap();
            assert_eq!(result, expected);
        }
    };
    check(1);
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.set(id, Part::X, 8)
        })
        .and_then(Acted::executed)
        .unwrap();
    check(9);
    for (scope, expected) in [(EDITED_ELSEWHERE[0], 0), (SCOPE, 9)] {
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                w.move_scope(id, scope)
            })
            .and_then(Acted::executed)
            .unwrap();
        check(expected);
    }
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(id))
        .and_then(Acted::executed)
        .unwrap();
    check(0);
}

#[test]
fn a_persisted_table_watch_includes_arrivals_and_departures() {
    let (home, editor) = editor_home();
    let count = || {
        let pin = editor.pin().unwrap();
        home.save::<PartCount>(&pin, Reading::whole_tables(b"count"), |reads, _| {
            Ok(reads
                .query(crate::suite::fixture::PartsByName)?
                .rows()
                .len() as u64)
        })
        .unwrap()
    };
    assert_eq!(count(), 0);
    let row = parts(&editor, 1)[0];
    assert_eq!(count(), 1);
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(row))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(count(), 0);
}

#[test]
fn an_unlowered_home_identity_forces_recomputation_on_reopen() {
    let disk = RamDisk::new();
    let home = open_on(RamMedia::new(&disk), config());
    let who = principal(&home, "editor", EDITOR);
    let rows = [who];
    let reading = Reading::for_rows(b"principal", &rows);
    let pin = home.session(who).unwrap().pin().unwrap();
    home.save::<PartCount>(&pin, reading, |_, _| Ok(1)).unwrap();
    drop(pin);
    home.close().unwrap();
    drop(home);
    let home = open_on(RamMedia::new(&disk), config());
    let pin = home.session(who).unwrap().pin().unwrap();
    let result = observed(&home, || {
        pin.ask_once::<PartCount>(reading, |_, _| Ok(1)).unwrap()
    });
    assert_eq!(result, (1, Memo::Produced));
}

#[test]
fn diff_page_bounds_work_before_the_first_table_projection_mismatch() {
    fn comparison_bytes(budget: MemoBudget) -> u64 {
        let home = open_on(RamMedia::new(&RamDisk::new()), config().memo_budget(budget));
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let ids = parts(&editor, 128);
        let read = |pin: &PinnedSnapshot<Cad>| {
            pin.ask_once::<PartCount>(Reading::whole_tables(b"first"), |reads, _| {
                Ok(reads.view(ids[0])?.x as u64)
            })
            .unwrap()
        };
        assert_eq!(read(&editor.pin().unwrap()), 0);
        editor
            .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
                for &id in &ids {
                    w.set(id, Part::X, 999)?;
                }
                Ok(())
            })
            .and_then(Acted::executed)
            .unwrap();
        let pin = editor.pin().unwrap();
        allocation_counter::measure(|| assert_eq!(read(&pin), 999)).bytes_total
    }

    // Every changed row refutes the whole-table reading. A one-row page
    // stops before disclosing and buffering the rest of the changed rows.
    let budget = MemoBudget::default();
    let full = comparison_bytes(budget);
    let one = comparison_bytes(budget.diff_page(NonZeroUsize::MIN));
    assert!(one < full, "one-row page {one} bytes, default {full} bytes");
}
