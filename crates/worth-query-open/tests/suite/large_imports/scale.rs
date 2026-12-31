//! What a warm answer costs after an import, at one and ten times the rows,
//! counted by the global allocator.
use super::*;
use crate::suite::fixture::{config, text};
use crate::suite::graph_walks::program::{
    edit as graph_edit, graph_home, nodes, Around, Degree, Node, Tag,
};
use crate::suite::ordered_demands::program::{brought, built};
use std::sync::{Arc, Mutex};
use worth_query_decl::ScopeKey;
use worth_query_host::SnapshotRead;

mod accumulation;

/// Bytes allocated by checking 63 warm answers after an import of `count`
/// rows, once a first one has made the comparison they share.
fn checked_after(count: usize) -> u64 {
    let (home, s) = assembly(workers(0));
    let ids = edit(&s, |d| {
        (0..64)
            .map(|_| d.insert(solid(50., 9)))
            .collect::<Result<Vec<_>, _>>()
    });
    assert_eq!(sweep(&home, &s, &ids).len(), 64);
    import(&s, count, |_| Ok(()));
    assert!(sweep(&home, &s, &ids[..1]).is_empty());
    let hits = worth_query_ops::OpsHome::new(&home)
        .memo_stats()
        .unwrap()
        .hits;
    let bytes = allocation_counter::measure(|| assert!(sweep(&home, &s, &ids[1..]).is_empty()));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .hits,
        hits + 63
    );
    bytes.bytes_total
}

#[test]
fn a_warm_lookup_costs_the_same_after_a_tenfold_import() {
    let [small, large] = [550, 5_500].map(checked_after);
    assert!(large <= small * 2, "{small} {large}");
}

/// Bytes allocated by reading fifty rows again in a run that read `count`.
fn reread_among(count: usize) -> u64 {
    let (rows, bytes) = <(Arc<Mutex<Vec<EntityRef<Solid>>>>, Arc<Mutex<u64>>)>::default();
    let (read, measured) = (rows.clone(), bytes.clone());
    let home = built(
        &RamDisk::new(),
        config(),
        move |c, _| {
            let rows = read.lock().unwrap();
            for id in rows.iter() {
                assert!(c.exists(*id)?);
            }
            let again = allocation_counter::measure(|| {
                for id in &rows[..50] {
                    assert!(c.exists(*id).unwrap());
                }
            });
            *measured.lock().unwrap() = again.bytes_total;
            Ok(0)
        },
        brought,
    );
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    *rows.lock().unwrap() = edit(&s, |d| {
        (0..count)
            .map(|_| d.insert(solid(50., 9)))
            .collect::<Result<Vec<_>, _>>()
    });
    s.pin().unwrap().once::<Measure>(Gauge::Key(0)).unwrap();
    *bytes.lock().unwrap()
}

#[test]
fn reading_a_row_again_costs_the_same_in_a_run_that_read_ten_times_the_rows() {
    let [small, large] = [200, 2_000].map(reread_among);
    assert!(large <= small * 2, "{small} {large}");
}

#[test]
fn a_large_import_keeps_named_rows_warm_until_their_fields_change() {
    let (home, editor, reader) = graph_home();
    let (node, tag, other) = graph_edit(&editor, |w| {
        let node = nodes(w, ScopeKey::DEFAULT, 1)?[0];
        Ok((
            node,
            w.insert(Tag { name: text("old") })?,
            w.insert(Tag {
                name: text("initial"),
            })?,
        ))
    });
    let observe = || {
        let pin = reader.pin().unwrap();
        let ask = |around| {
            let ask = || pin.once::<Degree>(around).unwrap();
            runs::<_, Degree, _>(&home, &pin, ask)
        };
        let (label, first) = ask(Around::Labelled(node));
        let (name, second) = ask(Around::Named(tag, other));
        ([first > 0, second > 0], label, name)
    };
    assert_eq!(observe(), ([true, true], 2, 3));
    // 90,000 rows move more than the 262,144 cells a comparison names.
    for _ in 0..9 {
        graph_edit(&editor, |w| {
            (0..10_000).try_for_each(|_| w.insert(Tag { name: text("new") }).map(drop))
        });
    }
    assert_eq!(
        observe(),
        ([false, false], 2, 3),
        "the import left both rows alone"
    );
    // The tag question observes both identities but reads only tag's name.
    graph_edit(&editor, |w| w.set(other, Tag::NAME, text("changed")));
    assert_eq!(observe(), ([false, false], 2, 3));
    graph_edit(&editor, |w| w.set(tag, Tag::NAME, text("changed")));
    assert_eq!(observe(), ([false, true], 2, 7));
    assert_eq!(observe(), ([false, false], 2, 7));
    graph_edit(&editor, |w| w.set(node, Node::LABEL, text("moved")));
    assert_eq!(observe(), ([true, false], 5, 7));
    graph_edit(&editor, |w| w.delete(other));
    assert_eq!(observe(), ([false, true], 5, 7));
    assert_eq!(observe(), ([false, false], 5, 7));
}
