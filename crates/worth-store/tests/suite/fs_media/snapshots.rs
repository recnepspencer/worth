use super::{config, scratch_dir, Durability, Error, FsMedia, Store};
use worth_store::{MediaCounterSnapshot, SnapshotDirectory};

#[test]
fn snapshot_admission_and_media_both_refuse_writes() {
    let dir = scratch_dir("snapshot");
    let (writer, _) = Store::open(FsMedia::open(&dir).unwrap(), config(3)).unwrap();
    let id = writer.blobs().put(b"committed blob").unwrap();
    let receipt = writer
        .commit(b"published", Durability::StrictFullSync, ())
        .unwrap()
        .durable()
        .unwrap();
    let directory = SnapshotDirectory::open(&dir).unwrap();
    let (snapshot, ()) = Store::open_snapshot(directory, config(3), |reader, _, records| {
        assert_eq!(reader.read_blob(id)?, b"committed blob");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].stamp(), receipt.stamp());
        Ok::<_, Error>(())
    })
    .unwrap();
    assert!(snapshot
        .commit(b"denied", Durability::MemoryOnly, ())
        .is_err());
    assert!(snapshot.checkpoint(&[], snapshot.last_lsn()).is_err());
    assert!(snapshot.pages().write(b"denied", &[]).is_err());
    assert!(snapshot.blobs().writer().is_err());
    assert!(snapshot.blobs().put(b"denied").is_err());
    let ops = snapshot.media_counters();
    assert!(ops.read_bytes > 0);
    assert_eq!(
        MediaCounterSnapshot {
            reads: 0,
            read_bytes: 0,
            ..ops
        },
        MediaCounterSnapshot::default()
    );
    drop(writer);
    let (_, recovered) = Store::open(FsMedia::open(&dir).unwrap(), config(3)).unwrap();
    assert_eq!(recovered.records().len(), 1);
}

#[test]
fn checkpoint_publication_restarts_capture_and_continuous_turnover_is_bounded() {
    use std::cell::Cell;
    use worth_store::BudgetResource;
    let dir = scratch_dir("snapshot-turnover");
    let (writer, _) = Store::open(FsMedia::open(&dir).unwrap(), config(3)).unwrap();
    let root = writer.pages().write(b"root", &[]).unwrap();
    let publish = || writer.checkpoint(&[root], writer.last_lsn()).unwrap();
    publish();
    let directory = SnapshotDirectory::open(&dir).unwrap();
    let attempts = Cell::new(0);
    let capture = |changes| {
        attempts.set(0);
        Store::open_snapshot(directory.clone(), config(3), |_, _, _| {
            attempts.set(attempts.get() + 1);
            if attempts.get() <= changes {
                publish();
            }
            Ok::<_, Error>(attempts.get())
        })
    };
    assert_eq!(capture(1).unwrap().1, 2);
    // A finite number of forced changes also terminates with a missing cap.
    let error = capture(16).err().unwrap();
    assert!(
        matches!(error, Error::BudgetExceeded { resource: BudgetResource::SnapshotAttempts, limit, .. } if limit == attempts.get())
    );
    assert!(error.spec().retryable);
}
