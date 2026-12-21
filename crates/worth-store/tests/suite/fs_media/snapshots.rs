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
