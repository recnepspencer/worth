use std::io::{Read, Seek, SeekFrom};

use sha2::{Digest, Sha256};
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_store::physical_runtime::{
    BlobError, BlobKey, BlobNamespace, BlobPutOptions, BlobWritePrecondition,
    PhysicalReclaimBudget, PhysicalReclaimPassEnd,
};
use worth_store_testkit_store::fixture::{
    placement, serving_from_initialization, serving_from_open,
};

#[test]
fn mixed_width_object_keys_fit_across_leaf_and_interior_splits() {
    let directory = tempfile::tempdir().unwrap();
    let runtime = serving_from_initialization(directory.path());
    let store = runtime.blob_store(placement()).unwrap();
    let namespace = BlobNamespace::parse("a").unwrap();
    let suffix = "x".repeat(1021);
    let keys: Vec<_> = (0..18)
        .map(|index| format!("{index:02}"))
        .chain((0..64).map(|index| format!("z{index:02}{suffix}")))
        .map(|key| BlobKey::parse(&key).unwrap())
        .collect();
    for key in &keys {
        store.put(&namespace, key, &[], Default::default()).unwrap();
    }
    drop(runtime.close());

    let runtime = serving_from_open(directory.path());
    let store = runtime.blob_store(placement()).unwrap();
    let page = store.list_prefix(&namespace, "", None, keys.len()).unwrap();
    assert!(page.next_cursor.is_none());
    assert_eq!(
        page.items
            .into_iter()
            .map(|head| head.key)
            .collect::<Vec<_>>(),
        keys
    );
    for key in &keys {
        assert!(store.head(&namespace, key).unwrap().is_some());
    }
}

#[test]
fn reclaim_continues_past_live_chunks_and_retries_a_byte_deferred_chunk() {
    let directory = tempfile::tempdir().unwrap();
    let runtime = serving_from_initialization(directory.path());
    let store = runtime.blob_store(placement()).unwrap();
    let namespace = BlobNamespace::parse("assets").unwrap();
    let mut chunks = [vec![1; 256 << 10], vec![2; 256 << 10], vec![3; 256 << 10]];
    chunks.sort_by_cached_key(|chunk| <[u8; 32]>::from(Sha256::digest(chunk)));
    for (key, bytes) in [("before", &chunks[0]), ("after", &chunks[2])] {
        store
            .put(
                &namespace,
                &BlobKey::parse(key).unwrap(),
                bytes,
                Default::default(),
            )
            .unwrap();
    }
    let key = BlobKey::parse("orphan").unwrap();
    let mut upload = store
        .begin_put(&namespace, &key, Default::default())
        .unwrap();
    upload.write_chunk(&chunks[1]).unwrap();
    upload.abort().unwrap();
    let physical = runtime.reclaim_within_budget(PhysicalReclaimBudget::new(64, 64 << 20));
    assert_eq!(physical.end, PhysicalReclaimPassEnd::Drained);

    let cancellation = CancellationSource::new();
    let request =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancellation.token(), None);
    let execution = ExecutionRequest::serial(&request);
    let reclaim = |bytes| {
        runtime
            .reclaim_with_named_blobs(
                &execution,
                PhysicalReclaimBudget::new(1, bytes),
                placement(),
            )
            .unwrap()
    };
    let live = reclaim(64 << 20);
    assert_eq!(live.discovered_superseded, 1);
    assert_eq!(live.end, PhysicalReclaimPassEnd::BudgetExhausted);
    let deferred = reclaim(1);
    assert_eq!(deferred.retired_bytes, 0);
    assert_eq!(deferred.end, PhysicalReclaimPassEnd::BudgetExhausted);

    let released = store.reclaim_unreferenced(1).unwrap();
    assert_eq!(released.reclaimed_chunks, 1);
    assert_eq!(released.reclaimed_bytes, chunks[1].len() as u64);
}

#[test]
fn named_objects_reopen_and_reclaim_shared_chunks_after_the_reader_drops() {
    let directory = tempfile::tempdir().unwrap();
    let namespace = BlobNamespace::parse("assets").unwrap();
    let first = BlobKey::parse("path/a").unwrap();
    let second = BlobKey::parse("path/b").unwrap();
    let bytes = [vec![42; 256 * 1024], vec![13; 7]].concat();
    let runtime = serving_from_initialization(directory.path());
    let store = runtime.blob_store(placement()).unwrap();
    let head = store
        .put(
            &namespace,
            &first,
            &bytes,
            BlobPutOptions {
                precondition: BlobWritePrecondition::IfAbsent,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(head.chunk_count, 2);
    assert!(matches!(
        store.begin_put(
            &namespace,
            &first,
            BlobPutOptions {
                precondition: BlobWritePrecondition::IfAbsent,
                ..Default::default()
            }
        ),
        Err(BlobError::PreconditionFailed)
    ));
    assert_eq!(
        store
            .put(&namespace, &second, &bytes, Default::default())
            .unwrap()
            .etag,
        head.etag
    );
    let page = store.list_prefix(&namespace, "path/", None, 1).unwrap();
    assert_eq!(page.items[0].key, first);
    assert_eq!(page.next_cursor, Some(first.clone()));
    assert_eq!(
        store
            .list_prefix(&namespace, "path/", page.next_cursor.as_ref(), 1)
            .unwrap()
            .items[0]
            .key,
        second
    );
    drop(runtime.close());

    let runtime = serving_from_open(directory.path());
    let store = runtime.blob_store(placement()).unwrap();
    assert_eq!(store.head(&namespace, &first).unwrap(), Some(head));
    let mut reader = store.open_read(&namespace, &first).unwrap().unwrap();
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                assert!(store.delete(&namespace, &first).unwrap());
                assert!(store.delete(&namespace, &second).unwrap());
                assert_eq!(store.reclaim_unreferenced(16).unwrap().reclaimed_chunks, 0);
            })
            .join()
            .unwrap();
    });
    assert!(store.head(&namespace, &first).unwrap().is_none());
    let mut actual = Vec::new();
    reader.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, bytes);
    reader.seek(SeekFrom::End(-10)).unwrap();
    let mut tail = [0; 10];
    reader.read_exact(&mut tail).unwrap();
    assert_eq!(tail, bytes[bytes.len() - tail.len()..]);
    drop(reader);
    let reclaimed = store.reclaim_unreferenced(16).unwrap();
    assert_eq!(reclaimed.reclaimed_chunks, 2);
    assert_eq!(reclaimed.reclaimed_bytes, bytes.len() as u64);
}

#[test]
fn if_absent_is_tested_again_under_the_catalog_commit_lock() {
    let directory = tempfile::tempdir().unwrap();
    let runtime = serving_from_initialization(directory.path());
    let store = runtime.blob_store(placement()).unwrap();
    let namespace = BlobNamespace::parse("conditional").unwrap();
    let key = BlobKey::parse("one-winner").unwrap();
    let opts = BlobPutOptions {
        precondition: BlobWritePrecondition::IfAbsent,
        ..Default::default()
    };
    let mut first = store.begin_put(&namespace, &key, opts.clone()).unwrap();
    let mut second = store.begin_put(&namespace, &key, opts).unwrap();
    first.write_chunk(b"first candidate").unwrap();
    second.write_chunk(b"second candidate").unwrap();
    let start = std::sync::Barrier::new(2);
    let (result_a, result_b) = std::thread::scope(|scope| {
        let left = scope.spawn(|| {
            start.wait();
            first.commit()
        });
        start.wait();
        let right = second.commit();
        (left.join().unwrap(), right)
    });
    let winner = match (result_a, result_b) {
        (Ok(head), Err(BlobError::PreconditionFailed))
        | (Err(BlobError::PreconditionFailed), Ok(head)) => head,
        other => panic!("expected one committed object and one precondition failure: {other:?}"),
    };
    let matches_winner = BlobPutOptions {
        precondition: BlobWritePrecondition::IfEtagMatches(winner.etag),
        ..Default::default()
    };
    let mut stale = store
        .begin_put(&namespace, &key, matches_winner.clone())
        .unwrap();
    stale.write_chunk(b"stale replacement").unwrap();
    let updated = store
        .put(&namespace, &key, b"updated", matches_winner)
        .unwrap();
    assert_ne!(updated.etag, winner.etag);
    assert!(matches!(stale.commit(), Err(BlobError::PreconditionFailed)));
    assert_eq!(store.head(&namespace, &key).unwrap(), Some(updated));
}

#[test]
fn abandoned_upload_chunks_survive_the_process_only_as_reclaimable_extents() {
    const CHILD_ROOT: &str = "WORTH_NAMED_BLOB_CRASH_ROOT";
    const CHUNK: usize = 256 << 10;
    let namespace = BlobNamespace::parse("crash").unwrap();
    let key = BlobKey::parse("never-selected").unwrap();
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        let runtime = serving_from_initialization(std::path::Path::new(&root));
        let store = runtime.blob_store(placement()).unwrap();
        let mut upload = store
            .begin_put(&namespace, &key, Default::default())
            .unwrap();
        for value in 1..=8 {
            upload.write_chunk(&vec![value; CHUNK]).unwrap();
        }
        std::process::exit(71);
    }
    let directory = tempfile::tempdir().unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "process::store::physical_blob_journeys::named_objects::abandoned_upload_chunks_survive_the_process_only_as_reclaimable_extents"])
        .env(CHILD_ROOT, directory.path())
        .output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(71),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let runtime = serving_from_open(directory.path());
    let store = runtime.blob_store(placement()).unwrap();
    assert!(store.head(&namespace, &key).unwrap().is_none());
    let reclaimed = store.reclaim_unreferenced(16).unwrap();
    assert_eq!(reclaimed.reclaimed_chunks, 8);
    assert_eq!(reclaimed.reclaimed_bytes, (8 * CHUNK) as u64);
}
