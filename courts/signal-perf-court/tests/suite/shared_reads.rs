//! Repeated revisions may keep new answers and stamps, but widening
//! the unchanged part of every reader's dependencies must cost nothing.
use signal_perf_court::allocations_during;
use worth_ptree::HeapNodeStore;
use worth_signal::{Batch, FreshNode, RowChange, SettledRead};

use crate::{alone, optimized, serial, stamp, Row, RowGraph, RowReads, Rows};

fn retained_fanout(width: u64) -> u64 {
    let mut graph = RowGraph::new();
    let mut rows = Rows::new(HeapNodeStore::new());
    let source = graph.add_source(rows.clone()).unwrap();
    let mut readers = Vec::new();
    for child in 1..=32 {
        let reader = FreshNode::new(move |reads: &mut RowReads| {
            let mut sum = 0;
            for key in 0..width {
                sum += reads.row(source, &key)?.map_or(0, |row| row.value);
            }
            Ok(sum * child)
        });
        readers.push(graph.add(reader).unwrap());
    }
    let work = serial();
    graph.settle_eager(&work).unwrap();
    let mut snapshots = Vec::with_capacity(101);
    let ((), allocated) = allocations_during(|| {
        for seq in 1..=101 {
            snapshots.push(graph.clone());
            let row = Row {
                stamp: stamp(seq),
                value: seq as i64,
            };
            rows = rows.insert(0, row).unwrap();
            let mut batch = Batch::new();
            batch.rows(source, rows.clone(), [RowChange::Written { key: 0 }]);
            graph.commit(stamp(seq), batch).unwrap();
            assert_eq!(graph.settle_eager(&work).unwrap().evaluated(), 32);
        }
    });
    assert_eq!(graph.peek(readers[31]).unwrap(), Some(&(101 * 32)));
    for (seq, snapshot) in snapshots.iter().enumerate().skip(1) {
        let node = readers[0];
        assert_eq!(snapshot.peek(node).unwrap(), Some(&(seq as i64)));
        let mut reads = snapshot.recorded_reads(node).unwrap();
        assert!(
            matches!(reads.next(), Some(SettledRead::Row {key: 0, seen: Some(at), ..}) if at == stamp(seq as u64))
        );
        assert_eq!(reads.count() as u64, width - 1);
    }
    allocated.bytes()
}

#[test]
fn persistent_fanout_shares_unchanged_reads_across_revisions() {
    let _alone = alone();
    let short = retained_fanout(3);
    let wide = retained_fanout(30);
    eprintln!("101 revisions, 32 readers, 3 vs 30 dependencies: {short} vs {wide} bytes");
    if optimized() {
        assert_eq!(wide, short, "ten times as many unchanged reads");
    }
}
