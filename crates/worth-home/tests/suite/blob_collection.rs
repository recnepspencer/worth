//! Collection deletes beside commits, and knows when nothing is owed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use worth_authz::FieldPolicy;
use worth_home::Home;
use worth_relational::{AspectDecl, Schema, MAIN};
use worth_store::{BlobId, RamDisk, ReclaimLimits};
use worth_value::{BlobRef, Clock, Value};

use super::fixture::{clock, config, open, principal, LABEL, NODE};
use super::gates::{spawn, Gate, Gated, GatedMedia};

fn schema() -> Schema {
    Schema::builder()
        .table(NODE)
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .build()
        .unwrap()
}

fn reference(id: BlobId) -> Value {
    Value::blob(BlobRef::new(id.to_bytes(), id.to_bytes(), 1))
}

fn collect(home: &Home) -> u64 {
    home.reclaim_blobs(ReclaimLimits::UNBOUNDED)
        .unwrap()
        .report
        .objects_removed
}

#[test]
fn a_commit_publishes_while_a_collection_is_deleting() {
    let gate = Arc::new(Gate::default());
    let media = GatedMedia::new(&RamDisk::new(), Gated::BlobIndex, &gate);
    let home = Home::open_shared(media, schema(), config(&clock()))
        .unwrap()
        .0;
    let garbage = home.blobs().put(b"g").unwrap();
    // The checkpoint of a pass would write the index of a blob this new.
    home.checkpoint().unwrap();
    gate.arm();
    let collecting = {
        let home = home.clone();
        spawn(move || collect(&home))
    };
    gate.await_parked();
    let writer = home.clone();
    let row = principal(1);
    spawn(move || {
        writer
            .act(MAIN, |tx| tx.put_record(row, vec![Value::Int(1)]))
            .unwrap();
    })
    .finish("a commit beside the deletes");
    gate.release();
    assert_eq!(collecting.finish("the collection"), 1);
    assert!(!home.blobs().contains(garbage).unwrap());
}

/// Each round names a blob nothing else does, drops it, and names it again
/// while collections run back to back. A commit finds the blob collected and
/// is refused, or publishes and keeps its bytes.
#[test]
fn a_blob_named_again_beside_collections_is_kept_or_the_commit_refused() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let row = principal(2);
    let blob = home.blobs().put(b"r").unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|threads| {
        let (home, done) = (&home, &done);
        threads.spawn(move || {
            while !done.load(Ordering::SeqCst) {
                collect(home);
            }
        });
        threads.spawn(move || {
            let (mut kept, mut round) = (0, 0);
            while kept < 200 {
                round += 1;
                assert!(round < 100_000, "commits get through");
                let named = home.act(MAIN, |tx| tx.put_record(row, vec![reference(blob)]));
                if named.is_err() {
                    assert!(!home.blobs().contains(blob).unwrap(), "{named:?}");
                    assert_eq!(home.blobs().put(b"r").unwrap(), blob);
                    continue;
                }
                assert_eq!(home.blobs().read_all(blob).unwrap(), b"r");
                kept += 1;
                home.act(MAIN, |tx| tx.delete_record(row)).unwrap();
            }
            done.store(true, Ordering::SeqCst);
        });
    });
}

#[test]
fn a_finished_collection_is_owed_again_after_a_write_or_an_uploads_expiry() {
    let time = clock();
    let home = open(&RamDisk::new(), schema(), &time);
    assert!(home.blob_reclaim_due().unwrap(), "never collected");
    let mut upload = home.begin_upload(principal(3)).unwrap();
    upload.push(b"abandoned").unwrap();
    upload.flush().unwrap();
    let expires = upload.lease().expires_at();
    drop(upload);
    while home.blob_reclaim_due().unwrap() {
        collect(&home);
    }
    let end = home.last_lsn();
    let wait = expires.unix_micros() - time.wall().unwrap().unix_micros();
    let wait = Duration::from_micros(u64::try_from(wait).unwrap());
    time.advance(wait - Duration::from_micros(1)).unwrap();
    assert!(!home.blob_reclaim_due().unwrap());
    time.advance(Duration::from_micros(1)).unwrap();
    assert_eq!(home.last_lsn(), end, "no write marks an expiry");
    assert!(home.blob_reclaim_due().unwrap());
    let pass = home.reclaim_blobs(ReclaimLimits::UNBOUNDED).unwrap();
    assert_eq!(pass.uploads_retired, 1);
    assert!(home.last_lsn() > end, "the pass retired the upload");
    while home.blob_reclaim_due().unwrap() {
        collect(&home);
    }
    assert_eq!(home.blobs().inventory().unwrap().chunks, 0);
    home.act(MAIN, |tx| tx.put_record(principal(4), vec![Value::Int(1)]))
        .unwrap();
    assert!(home.blob_reclaim_due().unwrap());
}

#[test]
fn a_blob_only_a_snapshot_keeps_leaves_the_next_pass_owed() {
    let home = open(&RamDisk::new(), schema(), &clock());
    let row = principal(5);
    let blob = home.blobs().put(b"s").unwrap();
    home.act(MAIN, |tx| tx.put_record(row, vec![reference(blob)]))
        .unwrap();
    let records = home.home_records().unwrap();
    home.act(MAIN, |tx| tx.delete_record(row)).unwrap();
    for _ in 0..3 {
        assert_eq!(collect(&home), 0);
    }
    assert!(home.blob_reclaim_due().unwrap());
    drop(records);
    assert_eq!(collect(&home), 1, "dropping the snapshot logged nothing");
    assert!(!home.blob_reclaim_due().unwrap());
}
