use std::io::Read;
use std::sync::{atomic::AtomicUsize, Arc};

use worth_query_host::facade::{
    storage::{BlobError, BlobKey, BlobNamespace},
    WorthQueryApplicationHomeLocation,
};

use super::{host_observation, opening};

#[test]
fn directory_and_memory_homes_share_named_blob_operations() {
    let directory = tempfile::tempdir().unwrap();
    let request = opening::serial();
    let execution = worth_execution::ExecutionRequest::serial(&request);
    let namespace = BlobNamespace::parse("outputs").unwrap();
    let reserved = BlobNamespace::parse("_worth.query-outputs").unwrap();
    let first = BlobKey::parse("first-output").unwrap();
    let second = BlobKey::parse("second-output").unwrap();
    let payload = b"opaque query output";
    let mut etags = Vec::new();
    for location in [
        WorthQueryApplicationHomeLocation::MemoryOnly,
        WorthQueryApplicationHomeLocation::Directory(directory.path().to_path_buf()),
    ] {
        let home = host_observation::opening::open(
            location,
            opening::build(),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
            None,
            Default::default(),
            &execution,
        );
        let store = home.blobs().unwrap();
        assert!(matches!(
            store.put(&reserved, &first, payload, Default::default()),
            Err(BlobError::ReservedNamespace)
        ));
        assert!(matches!(
            store.open_read(&reserved, &first),
            Err(BlobError::ReservedNamespace)
        ));
        let a = store
            .put(&namespace, &first, payload, Default::default())
            .unwrap();
        let b = home
            .blobs()
            .unwrap()
            .put(&namespace, &second, payload, Default::default())
            .unwrap();
        assert_eq!(a.etag, b.etag);
        etags.push(b.etag);
        assert!(store.delete(&namespace, &first).unwrap());
        assert_eq!(store.reclaim_unreferenced(2).unwrap().reclaimed_bytes, 0);
        let mut reader = store.open_read(&namespace, &second).unwrap().unwrap();
        let mut output = Vec::new();
        reader.read_to_end(&mut output).unwrap();
        assert_eq!(output, payload);
        drop(reader);
        assert!(store.delete(&namespace, &second).unwrap());
        assert_eq!(
            store.reclaim_unreferenced(2).unwrap().reclaimed_bytes,
            payload.len() as u64
        );
    }
    assert_eq!(etags[0], etags[1]);
}
