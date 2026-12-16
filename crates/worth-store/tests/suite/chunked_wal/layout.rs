//! A chunked LSN keeps one exact wire span: mixed with single frames, on
//! tiny segments, across cold reopens, and through checkpoint retirement.

use worth_store::{Durability, Media, RamDisk, RamMedia};

use super::{frames, payload, MIB};
use crate::{config, open_ram};

fn mixed() -> Vec<Vec<u8>> {
    vec![
        b"one".to_vec(),
        payload(20 * MIB, 1),
        b"three".to_vec(),
        payload(32 * MIB, 2),
        payload(16 * MIB, 3),
    ]
}

/// Every single LSN reads back alone as exactly its record, which is only
/// possible when each recovered end offset is the true end of its span.
fn assert_each_lsn_reads_alone(store: &worth_store::Store, expected: &[Vec<u8>]) {
    let covered = store.covered_range(u64::MAX).unwrap();
    for (i, record) in expected.iter().enumerate() {
        let lsn = i as u64 + 1;
        let read = covered.read(lsn - 1, lsn).unwrap().records().unwrap();
        assert_eq!(read.len(), 1, "{lsn}");
        assert_eq!(read[0].lsn().get(), lsn);
        assert_eq!(read[0].payload(), record.as_slice(), "{lsn}");
    }
    let all = covered.read(0, expected.len() as u64).unwrap();
    assert_eq!(all.records().unwrap().len(), expected.len());
}

/// The recovery report counts physical frames, one per span the verified
/// scan walked, so its step bound `steps <= frames + segments` holds for
/// chunked records too; the records it recovers stay one per LSN.
fn assert_report_counts_physical_spans(disk: &RamDisk, recovery: &worth_store::Recovery) {
    let names = RamMedia::new(disk).list("wal").unwrap();
    let on_disk: usize = names
        .iter()
        .map(|name| frames(&disk.contents(&format!("wal/{name}")).unwrap()).len())
        .sum();
    let report = recovery.report();
    assert_eq!(report.segments_scanned, names.len());
    assert_eq!(report.frames_scanned, on_disk);
    assert!(report.frames_scanned > recovery.records().len());
    assert!(
        report.scan_steps <= report.frames_scanned + report.segments_scanned,
        "{} steps, {} frames, {} segments",
        report.scan_steps,
        report.frames_scanned,
        report.segments_scanned
    );
}

#[test]
fn mixed_single_and_chunked_records_keep_exact_spans_across_cold_reopens() {
    let disk = RamDisk::new();
    let mut expected = mixed();
    let (store, _) = open_ram(&disk, config(1));
    for record in &expected {
        let _ = store
            .commit(record, Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
    }
    assert_each_lsn_reads_alone(&store, &expected);
    drop(store);
    for round in 0..2_u8 {
        let (store, recovery) = open_ram(&disk, config(1));
        let payloads: Vec<&[u8]> = recovery.records().iter().map(|r| r.payload()).collect();
        let wanted: Vec<&[u8]> = expected.iter().map(Vec::as_slice).collect();
        assert_eq!(payloads, wanted);
        assert_eq!(recovery.report().truncated_bytes, 0);
        assert_report_counts_physical_spans(&disk, &recovery);
        assert_each_lsn_reads_alone(&store, &expected);
        let next = vec![round; 300];
        let _ = store
            .commit(&next, Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
        expected.push(next);
        assert_each_lsn_reads_alone(&store, &expected);
    }
}

/// On 4 KiB segments a 32 MiB record still lands whole in one fresh
/// segment, and the record after it starts the next one.
#[test]
fn a_chunked_record_on_tiny_segments_owns_one_whole_segment() {
    let small = config(1).with_segment_bytes(4096);
    let disk = RamDisk::new();
    let wide = payload(32 * MIB, 4);
    let expected = vec![vec![1; 3000], wide.clone(), vec![2; 3000]];
    let (store, _) = open_ram(&disk, small.clone());
    for record in &expected {
        let _ = store
            .commit(record, Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
    }
    drop(store);
    let media = RamMedia::new(&disk);
    let segments = media.list("wal").unwrap();
    assert_eq!(segments.len(), 3, "{segments:?}");
    let chunked = disk.contents(&format!("wal/{}", segments[1])).unwrap();
    let spans = frames(&chunked);
    assert_eq!(spans.len(), 8);
    assert!(spans.iter().all(|f| f.lsn == 2));
    assert_eq!(spans.last().unwrap().end(), chunked.len());
    let (store, recovery) = open_ram(&disk, small);
    assert_eq!(recovery.records()[1].payload(), wide.as_slice());
    assert_report_counts_physical_spans(&disk, &recovery);
    assert_each_lsn_reads_alone(&store, &expected);
}

/// A checkpoint past a chunked LSN retires its segment; reopening replays
/// only what follows, and a chunked record after the checkpoint survives.
#[test]
fn a_checkpoint_retires_chunked_segments_and_reopens_cleanly() {
    let small = config(1).with_segment_bytes(4096);
    let disk = RamDisk::new();
    let (store, _) = open_ram(&disk, small.clone());
    for record in [vec![1; 3000], payload(20 * MIB, 5), vec![2; 3000]] {
        let _ = store
            .commit(&record, Durability::StrictFullSync, ())
            .unwrap()
            .durable()
            .unwrap();
    }
    let receipt = store.checkpoint(&[], store.last_lsn()).unwrap();
    assert!(
        receipt.retired_segments >= 2,
        "{}",
        receipt.retired_segments
    );
    let after = payload(18 * MIB, 6);
    let _ = store
        .commit(&after, Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    drop(store);
    let (store, recovery) = open_ram(&disk, small);
    assert_eq!(recovery.records().len(), 1);
    assert_eq!(recovery.records()[0].payload(), after.as_slice());
    assert_eq!(recovery.records()[0].lsn().get(), 4);
    let read = store.covered_range(u64::MAX).unwrap().read(3, 4).unwrap();
    assert_eq!(read.records().unwrap()[0].payload(), after.as_slice());
}
