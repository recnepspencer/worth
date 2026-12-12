//! Vary retired journal volume independently of the retained suffix. A
//! single overwritten Home record keeps the live graph and blob index fixed.
use std::sync::Arc;

use worth_relational::{Home, MAIN};
use worth_store::{Media, RamDisk, RamMedia, Store, StoreConfig};
use worth_value::{BlobRef, Value};

use super::fixture::{clock, config, open, principal, schema};
use super::gates::{Gate, Gated, GatedMedia};

const OLD: &str = "wal/0000000000000001.wal";

fn measure(history: usize, suffix: usize) -> (usize, usize, usize) {
    let disk = RamDisk::new();
    let clock = clock();
    let home = open(&disk, schema(), &clock);
    let id = home.store().home();
    let blob = home.store().blobs().put(b"pinned").unwrap();
    let reference = Value::blob(BlobRef::new(blob.to_bytes(), blob.to_bytes(), 6));
    let key = principal(27);
    let write = |n| {
        home.act(MAIN, |tx| {
            tx.put_record(key, vec![reference.clone(), Value::Int(n)])
        })
        .unwrap();
    };
    for n in 1..=history {
        write(-(n as i64));
    }
    let old = disk.contents(OLD).unwrap();
    home.checkpoint().unwrap();
    for n in 1..=suffix {
        write(n as i64);
    }
    drop(home);
    disk.crash();

    // Sample the physical decoder before the Home appends its incarnation.
    // Store alone reserves an epoch but does not change this clean suffix.
    let (_, scan) = Store::open(RamMedia::new(&disk), StoreConfig::new(id)).unwrap();
    let frames = scan.report().frames_scanned;
    assert_eq!(frames, suffix);
    // Even if retirement was interrupted, recovery may list and unlink
    // the old segment but must never read it.
    RamMedia::new(&disk).atomic_replace(OLD, &old).unwrap();
    let media = GatedMedia::new(&disk, Gated::RecoveryReads, &Arc::new(Gate::default()));
    let (home, report) = Home::open_shared(media.clone(), schema(), config(&clock)).unwrap();
    let reads = media.reads.lock().unwrap().clone();
    let total = reads.values().sum::<usize>();
    assert_eq!(total as u64, media.observer().snapshot().read_bytes);
    assert!(!reads.contains_key(OLD));
    assert!(disk.contents(OLD).is_none());
    let bytes = |suffix: &str| {
        reads
            .iter()
            .filter(|(name, _)| name.ends_with(suffix))
            .map(|(_, n)| *n)
            .sum::<usize>()
    };
    let (wal, index) = (bytes(".wal"), bytes(".idx"));
    assert!(wal > 0 && index > 0);
    assert_eq!(bytes(".seg"), 0);
    assert_eq!(
        report.replayed,
        suffix,
        "history={history} retired={} decoded={frames} reads={reads:?}",
        old.len()
    );
    assert_eq!(
        home.home_records().unwrap().get(key).unwrap(),
        Some(vec![reference, Value::Int(suffix as i64)])
    );
    assert_eq!(home.store().blobs().read_all(blob).unwrap(), b"pinned");
    (wal, index, total - wal)
}

#[test]
fn cold_recovery_reads_only_the_live_indexes_and_retained_suffix() {
    let base = measure(1, 1);
    for scale in [10, 100] {
        assert_eq!(measure(scale, 1), base);
        let (wal, index, other) = measure(1, scale);
        assert_eq!((index, other), (base.1, base.2));
        assert!(wal > base.0 && wal <= scale * base.0);
    }
}
