use super::{config, scratch_dir, Durability, Error, FsMedia, Store};
#[cfg(unix)]
use crate::{Landing, ScriptedMedia};
#[cfg(unix)]
use worth_store::MediaOp;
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

/// Keeps every capture off the newest page index: takes each index's lock
/// before the manifest names it, and lets the one it replaced go once the
/// manifest no longer does. Windows locks would also stop the writer's own
/// reads of the index.
#[cfg(unix)]
#[derive(Clone, Default)]
struct Turnover {
    dir: std::path::PathBuf,
    held: std::sync::Arc<std::sync::Mutex<Vec<std::fs::File>>>,
}

#[cfg(unix)]
impl Turnover {
    fn landed(&self, op: MediaOp, name: &str, landing: Landing) {
        if (op, landing) != (MediaOp::AtomicReplace, Landing::After) {
            return;
        }
        let mut held = self.held.lock().unwrap();
        if name.starts_with("pages/index-") {
            let index = std::fs::File::open(self.dir.join(name)).unwrap();
            index.lock().unwrap();
            held.push(index);
        } else if name == "manifest" && held.len() > 1 {
            held.remove(0);
        }
    }
}

#[cfg(unix)]
#[test]
fn a_capture_a_checkpoint_overtakes_starts_again_and_continuous_turnover_is_bounded() {
    use worth_store::BudgetResource;
    let dir = scratch_dir("snapshot-turnover");
    let turnover = Turnover {
        dir: dir.clone(),
        ..Turnover::default()
    };
    let locks = turnover.clone();
    let media =
        ScriptedMedia::new(FsMedia::open(&dir).unwrap()).with_hook(move |op, name, landing| {
            locks.landed(op, name, landing);
            Ok(())
        });
    let (writer, _) = Store::open(media, config(3)).unwrap();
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
        // Every index the reader reaches is replaced before it may share it.
        let reader = scope.spawn(capture);
        while !reader.is_finished() {
            publish();
        }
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

        // One whose turnover ends in time reads the revision it ended on.
        let reader = scope.spawn(capture);
        let newest = publish();
        turnover.held.lock().unwrap().clear();
        assert_eq!(reader.join().unwrap(), Ok(newest));
    });
}
