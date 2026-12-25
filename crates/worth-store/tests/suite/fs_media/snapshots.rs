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

/// Holds a capture at the page index it is about to share: a writer's
/// exclusion of that index, taken by hand. Windows locks would also stop the
/// writer's own reads of it.
#[cfg(unix)]
fn withheld(dir: &std::path::Path, generation: u64) -> std::fs::File {
    let index = dir.join(format!("pages/index-{generation:016x}"));
    let file = std::fs::File::open(index).unwrap();
    file.lock().unwrap();
    file
}

#[cfg(unix)]
#[test]
fn a_capture_a_checkpoint_overtakes_starts_again_and_continuous_turnover_is_bounded() {
    use worth_store::BudgetResource;
    let dir = scratch_dir("snapshot-turnover");
    let (writer, _) = Store::open(FsMedia::open(&dir).unwrap(), config(3)).unwrap();
    let publish = || {
        let root = writer.pages().write(b"root", &[]).unwrap();
        writer.checkpoint(&[root], writer.last_lsn()).unwrap();
        root
    };
    let capture = || {
        let directory = SnapshotDirectory::open(&dir).unwrap();
        Store::open_snapshot(directory, config(3), |_, roots, _| Ok::<_, Error>(roots[0]))
            .map(|(_, root)| root)
    };
    publish();
    std::thread::scope(|scope| {
        let held = withheld(&dir, 1);
        let reader = scope.spawn(capture);
        let newest = publish();
        drop(held);
        assert_eq!(reader.join().unwrap(), Ok(newest));

        // Every index the reader reaches is replaced before it may share it.
        let mut generation = 2;
        let mut held = withheld(&dir, generation);
        let reader = scope.spawn(capture);
        while !reader.is_finished() {
            publish();
            generation += 1;
            held = withheld(&dir, generation);
        }
        drop(held);
        let error = reader.join().unwrap().unwrap_err();
        assert!(matches!(
            error,
            Error::BudgetExceeded {
                resource: BudgetResource::SnapshotAttempts,
                limit: 8,
                ..
            }
        ));
        assert!(error.spec().retryable);
    });
    assert!(capture().is_ok());
}
