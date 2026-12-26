//! Cold admission of a clean image, the first writer, and the boundary
//! between them: opening, reading and closing a clean home write nothing,
//! and only the first record reserves the epoch and logs the incarnation.
mod abandoned_claims;
mod activation;
mod segment_adoption;
mod wal_adoption;

use std::time::Duration;

use worth_home::{Home, OpenReport};
use worth_relational::MAIN;
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

use super::fixture::{clock, config, label, open, principal, schema, LENGTH};

/// A home closed with a checkpoint: an empty WAL past it.
fn clean() -> RamDisk {
    let disk = RamDisk::new();
    open(&disk, schema(), &clock()).close().unwrap();
    disk
}

/// A home whose records were all synced and covered, never checkpointed
/// since: a clean image with a non-empty WAL.
fn logged() -> RamDisk {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    home.act(MAIN, |tx| tx.put_record(principal(6), vec![Value::UInt(1)]))
        .unwrap();
    drop(home);
    disk.crash();
    disk
}

fn reopen(disk: &RamDisk) -> (Home, OpenReport) {
    Home::open(RamMedia::new(disk), schema(), config(&clock())).unwrap()
}

/// Every media operation `home` performed was a read.
fn unchanged(home: &Home) {
    let m = home.media_counters();
    assert!(m.reads > 0);
    assert_eq!(
        (
            m.writes,
            m.write_bytes,
            m.syncs(),
            m.atomic_replaces,
            m.truncations,
            m.removals
        ),
        (0, 0, 0, 0, 0, 0)
    );
}

fn record(home: &Home) -> Option<Vec<Value>> {
    home.home_records().unwrap().get(principal(7)).unwrap()
}

#[test]
fn cold_open_reads_and_an_unchanged_close_only_read_media() {
    for rows in [1, 1024] {
        for checkpointed in [true, false] {
            let disk = RamDisk::new();
            let home = open(&disk, schema(), &clock());
            let id = home
                .act(MAIN, |tx| {
                    for i in 1..rows {
                        label(tx, &format!("row{i}"), i);
                    }
                    Ok(label(tx, "cold", 0))
                })
                .unwrap()
                .0;
            if checkpointed {
                home.close().unwrap();
            }
            drop(home);
            disk.crash();
            for _ in 0..2 {
                let (home, report) = reopen(&disk);
                assert!(!report.writer_active);
                assert_eq!(report.from_checkpoint, checkpointed);
                assert_eq!(report.replayed == 0, checkpointed);
                // The lock is held: a second writer is refused.
                assert!(Home::open(RamMedia::new(&disk), schema(), config(&clock())).is_err());
                assert_eq!(
                    home.begin(MAIN, None).unwrap().get(id, LENGTH).unwrap(),
                    Some(vec![Value::Int(4)])
                );
                unchanged(&home);
                home.close().unwrap();
                unchanged(&home);
            }
        }
    }
}

#[test]
fn only_the_first_writer_after_repeated_reads_advances_the_epoch_and_incarnation() {
    for disk in [clean(), logged()] {
        let (_, first) = reopen(&disk);
        for _ in 0..3 {
            let (home, report) = reopen(&disk);
            assert_eq!(
                (report.epoch, report.incarnation, report.writer_active),
                (first.epoch, first.incarnation, false)
            );
            assert_eq!(home.epoch().get(), first.epoch);
            unchanged(&home);
        }
        let (home, _) = reopen(&disk);
        let base = home.last_lsn().get();
        for i in 0..2 {
            let receipt = home
                .act(MAIN, |tx| tx.put_record(principal(7), vec![Value::UInt(i)]))
                .unwrap()
                .1;
            // The incarnation is logged just before the first record.
            assert_eq!(receipt.lsn(), base + 2 + i);
            assert_eq!(receipt.stamp().epoch().get(), first.epoch);
        }
        drop(home);
        disk.crash();
        let (home, report) = reopen(&disk);
        assert!(!report.writer_active);
        assert_eq!(
            (report.epoch, report.incarnation),
            (first.epoch + 1, first.incarnation + 1)
        );
        assert_eq!(record(&home), Some(vec![Value::UInt(1)]));
    }
}

#[test]
fn an_advanced_read_clock_survives_close_and_a_wall_clock_rollback() {
    let disk = clean();
    let later = clock();
    later.advance(Duration::from_secs(90)).unwrap();
    let home = open(&disk, schema(), &later);
    let observed = home.clock().unwrap();
    unchanged(&home);
    // Closing must keep the later reading: it logs the incarnation.
    home.close().unwrap();
    assert!(home.media_counters().atomic_replaces > 0);
    drop(home);
    disk.crash();
    let (home, report) = reopen(&disk);
    assert!(!report.writer_active);
    assert_eq!(home.clock().unwrap(), observed);
}

#[test]
fn clean_admission_checks_the_schema_before_reserving() {
    let disk = clean();
    let (_, before) = reopen(&disk);
    let incompatible = worth_relational::Schema::builder().build().unwrap();
    assert!(Home::open(RamMedia::new(&disk), incompatible, config(&clock())).is_err());
    let (home, report) = reopen(&disk);
    assert_eq!((report.epoch, report.writer_active), (before.epoch, false));
    unchanged(&home);
}

#[test]
fn simultaneous_first_writers_publish_a_single_incarnation() {
    for disk in [clean(), logged()] {
        let (home, report) = reopen(&disk);
        let start = std::sync::Barrier::new(4);
        let base = home.last_lsn().get();
        std::thread::scope(|scope| {
            for i in 0..4u64 {
                let (home, start) = (&home, &start);
                scope.spawn(move || {
                    start.wait();
                    let receipt = home
                        .act(MAIN, |tx| {
                            tx.put_record(principal(10 + i), vec![Value::UInt(i)])
                        })
                        .unwrap()
                        .1;
                    assert_eq!(receipt.stamp().epoch().get(), report.epoch);
                });
            }
        });
        assert_eq!(home.last_lsn().get(), base + 1 + 4);
        assert_eq!(home.epoch().get(), report.epoch);
    }
}

#[test]
fn simultaneous_first_leases_publish_a_single_incarnation() {
    let disk = clean();
    let (home, report) = reopen(&disk);
    let start = std::sync::Barrier::new(4);
    let base = home.last_lsn().get();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                start.wait();
                let lease = home.stage_blob().unwrap();
                assert_eq!(home.last_lsn().get(), base + 1);
                assert_eq!(lease.lease().get() >> 32, u64::from(report.epoch));
            });
        }
    });
    assert_eq!(home.last_lsn().get(), base + 1);
}

#[test]
fn resuming_a_missing_lease_writes_nothing() {
    let disk = RamDisk::new();
    let home = open(&disk, schema(), &clock());
    // The ticket is logged; its lease never reaches the media.
    let ticket = home.begin_upload(principal(3)).unwrap().lease();
    drop(home);
    disk.crash();
    let (home, report) = reopen(&disk);
    assert!(!report.writer_active);
    assert!(home.resume_upload(principal(3), ticket).is_err());
    let missing = worth_store::LeaseId::new(u64::from(report.epoch) << 32 | 7);
    assert!(matches!(
        home.blobs().resume(missing),
        Err(worth_store::Error::LeaseMissing { .. })
    ));
    unchanged(&home);
    drop(home);
    let (_, again) = reopen(&disk);
    assert_eq!((again.epoch, again.writer_active), (report.epoch, false));
}

#[test]
fn mutating_a_read_only_home_refuses_with_read_only_snapshot() {
    let dir = std::env::temp_dir().join(format!("worth-home-ro-snapshot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let writer = Home::open(
        worth_store::FsMedia::open(&dir).unwrap(),
        schema(),
        config(&clock()),
    )
    .unwrap()
    .0;
    writer.checkpoint().unwrap();
    let reader = Home::open_read_only(&dir, schema(), config(&clock())).unwrap();
    let refused = reader.act(MAIN, |tx| tx.put_record(principal(6), vec![Value::UInt(1)]));
    assert!(
        matches!(
            refused,
            Err(worth_home::Error::Store(
                worth_store::Error::ReadOnlySnapshot
            ))
        ),
        "{refused:?}"
    );
    reader.close().unwrap();
    writer.close().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
