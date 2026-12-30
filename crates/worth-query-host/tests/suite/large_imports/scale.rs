//! What a warm answer costs after an import, at one and ten times the rows,
//! counted by the global allocator.
use super::*;
use crate::suite::fixture::text;
use crate::suite::graph_walks::program::{
    edit as graph_edit, graph_home, nodes, Degree, Node, Tag,
};
use crate::suite::one_job::DemandOnce;
use worth_query_host::ScopeKey;

mod accumulation;

/// Bytes allocated by checking 63 warm readings after an import of `count`
/// rows, once a first reading has made the comparison they share.
fn checked_after(count: usize) -> u64 {
    let (home, s) = assembly(workers(0));
    let ids = edit(&s, |d| {
        (0..64)
            .map(|_| d.insert(solid(50., 9)))
            .collect::<Result<Vec<_>, _>>()
    });
    assert_eq!(sweep(&s, &ids).len(), 64);
    import(&s, count, |_| Ok(()));
    assert!(sweep(&s, &ids[..1]).is_empty());
    let hits = home.memo_stats().unwrap().hits;
    let bytes = allocation_counter::measure(|| assert!(sweep(&s, &ids[1..]).is_empty()));
    assert_eq!(home.memo_stats().unwrap().hits, hits + 63);
    bytes.bytes_total
}

#[test]
fn a_warm_lookup_costs_the_same_after_a_tenfold_import() {
    let [small, large] = [550, 5_500].map(checked_after);
    assert!(large <= small * 2, "{small} {large}");
}

/// Bytes allocated by reading one row under a footprint naming `count`.
fn admitted_among(count: usize) -> u64 {
    let (_home, s) = assembly(workers(0));
    let ids = edit(&s, |d| {
        (0..count)
            .map(|_| d.insert(solid(50., 9)))
            .collect::<Result<Vec<_>, _>>()
    });
    let rows: Vec<_> = ids.iter().map(|id| id.id()).collect();
    let mut bytes = 0;
    s.pin()
        .unwrap()
        .ask_once::<Measure>(Reading::for_rows(b"wide", &rows), |c, _| {
            // Warm the page cache, then count the admissions alone.
            for &id in &ids[..50] {
                c.exists(id)?;
            }
            let measured = allocation_counter::measure(|| {
                for &id in &ids[..50] {
                    assert!(c.exists(id).unwrap());
                }
            });
            bytes = measured.bytes_total;
            Ok(0)
        })
        .unwrap();
    bytes
}

#[test]
fn admitting_a_named_row_costs_the_same_in_a_tenfold_footprint() {
    let [small, large] = [200, 2_000].map(admitted_among);
    assert!(large <= small * 2, "{small} {large}");
}

#[test]
fn a_large_import_keeps_named_rows_warm_until_their_fields_change() {
    let (_home, editor, reader) = graph_home();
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
        let ran = Cell::new([false; 2]);
        let pin = reader.pin().unwrap();
        let label = pin
            .ask_once::<Degree>(Reading::for_rows(b"node", &[node.id()]), |c, _| {
                ran.set([true, false]);
                Ok(u64::from(c.view(node)?.label.as_str() == "moved"))
            })
            .unwrap();
        let name = pin
            .ask_once::<Degree>(
                Reading::for_rows(b"tag", &[tag.id(), other.id()]),
                |c, _| {
                    ran.set([ran.get()[0], true]);
                    Ok(u64::from(c.view(tag)?.name.as_str() == "old"))
                },
            )
            .unwrap();
        (ran.get(), label, name)
    };
    assert_eq!(observe(), ([true, true], 0, 1));
    // 90,000 rows move more than the 262,144 cells a comparison names.
    for _ in 0..9 {
        graph_edit(&editor, |w| {
            (0..10_000).try_for_each(|_| w.insert(Tag { name: text("new") }).map(drop))
        });
    }
    assert_eq!(
        observe(),
        ([false, false], 0, 1),
        "the import left both rows alone"
    );
    // The tag reading observes both identities but reads only tag's name.
    graph_edit(&editor, |w| w.set(other, Tag::NAME, text("changed")));
    assert_eq!(observe(), ([false, false], 0, 1));
    graph_edit(&editor, |w| w.set(tag, Tag::NAME, text("changed")));
    assert_eq!(observe(), ([false, true], 0, 0));
    assert_eq!(observe(), ([false, false], 0, 0));
    graph_edit(&editor, |w| w.set(node, Node::LABEL, text("moved")));
    assert_eq!(observe(), ([true, false], 1, 0));
    graph_edit(&editor, |w| w.delete(other));
    assert_eq!(observe(), ([false, true], 1, 0));
    assert_eq!(observe(), ([false, false], 1, 0));
}
