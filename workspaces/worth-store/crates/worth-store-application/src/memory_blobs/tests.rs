use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::Barrier;

use super::CHUNK_BYTES;
use crate::facade::{
    BlobError, BlobKey, BlobNamespace, BlobPutOptions, BlobWritePrecondition, MemoryBlobStore,
};
use sha2::{Digest, Sha256};

fn address(ns: &str, key: &str) -> (BlobNamespace, BlobKey) {
    (
        BlobNamespace::parse(ns).unwrap(),
        BlobKey::parse(key).unwrap(),
    )
}

#[test]
fn stream_ranges_and_reader_holds_survive_shared_key_deletions() {
    let store = MemoryBlobStore::new();
    let (ns, key) = address("assets", "samples/first");
    let (other_ns, other_key) = address("backups", "second");
    let mut bytes = vec![7; CHUNK_BYTES];
    bytes.extend(vec![91; CHUNK_BYTES]);
    bytes.extend([13; 10]);

    let mut upload = store
        .begin_put(&ns, &key, BlobPutOptions::default())
        .unwrap();
    upload.write_chunk(&bytes[..3]).unwrap();
    assert_eq!(
        upload
            .copy_from_reader(&mut Cursor::new(&bytes[3..]))
            .unwrap(),
        (bytes.len() - 3) as u64
    );
    let head = upload.commit().unwrap();
    assert_eq!(head.byte_len, bytes.len() as u64);
    assert_eq!(head.chunk_count, 3);
    assert_eq!(head.etag.bytes(), <[u8; 32]>::from(Sha256::digest(&bytes)));
    assert_eq!(
        store
            .put(&other_ns, &other_key, &bytes, BlobPutOptions::default())
            .unwrap()
            .etag,
        head.etag,
    );

    let mut reader = store.open_read(&ns, &key).unwrap().unwrap();
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                assert!(store.delete(&ns, &key).unwrap());
                assert_eq!(store.reclaim_unreferenced(3).unwrap().reclaimed_chunks, 0);
                let mut other_reader = store.open_read(&other_ns, &other_key).unwrap().unwrap();
                let mut actual = Vec::new();
                other_reader.read_to_end(&mut actual).unwrap();
                assert_eq!(actual, bytes);
                assert!(store.delete(&other_ns, &other_key).unwrap());
            })
            .join()
            .unwrap();
    });
    assert_eq!(store.reclaim_unreferenced(3).unwrap().reclaimed_chunks, 0);

    let mut result = [0; 8];
    let start = CHUNK_BYTES - 3;
    assert_eq!(
        reader
            .read_range(start as u64..(start + 8) as u64, &mut result)
            .unwrap(),
        8
    );
    assert_eq!(result, bytes[start..start + 8]);
    reader.seek(SeekFrom::End(-5)).unwrap();
    let mut tail = Vec::new();
    reader.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, [13; 5]);
    reader.rewind().unwrap();
    let mut actual = Vec::new();
    reader.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, bytes);

    drop(reader);
    let first = store.reclaim_unreferenced(1).unwrap();
    let rest = store.reclaim_unreferenced(2).unwrap();
    assert_eq!(first.reclaimed_chunks, 1);
    assert_eq!(rest.reclaimed_chunks, 2);
    assert_eq!(
        first.reclaimed_bytes + rest.reclaimed_bytes,
        bytes.len() as u64
    );
}

#[test]
fn conditional_commit_linearizes_and_abandoned_upload_leaves_no_key() {
    let store = MemoryBlobStore::new();
    let (ns, key) = address("assets", "raced");
    let options = BlobPutOptions {
        precondition: BlobWritePrecondition::IfAbsent,
        ..Default::default()
    };
    let mut one = store.begin_put(&ns, &key, options.clone()).unwrap();
    let mut two = store.begin_put(&ns, &key, options).unwrap();
    one.write_chunk(b"one").unwrap();
    two.write_chunk(b"two").unwrap();
    let race = Barrier::new(2);
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            race.wait();
            one.commit()
        });
        race.wait();
        let second = two.commit();
        (first.join().unwrap(), second)
    });
    let current = match (first, second) {
        (Ok(winner), Err(BlobError::PreconditionFailed))
        | (Err(BlobError::PreconditionFailed), Ok(winner)) => winner,
        outcome => panic!("unexpected upload race outcome {outcome:?}"),
    };

    let expected = BlobPutOptions {
        precondition: BlobWritePrecondition::IfEtagMatches(current.etag),
        ..Default::default()
    };
    store
        .put(&ns, &key, b"replacement", expected.clone())
        .unwrap();
    assert!(matches!(
        store.begin_put(&ns, &key, expected),
        Err(BlobError::PreconditionFailed)
    ));
    let _prior_orphans = store.reclaim_unreferenced(8).unwrap();

    let key = BlobKey::parse("abandoned").unwrap();
    let mut abandoned = store
        .begin_put(&ns, &key, BlobPutOptions::default())
        .unwrap();
    abandoned.write_chunk(&vec![42; CHUNK_BYTES]).unwrap();
    assert_eq!(store.reclaim_unreferenced(8).unwrap().reclaimed_chunks, 0);
    drop(abandoned);
    assert!(store.head(&ns, &key).unwrap().is_none());
    assert_eq!(
        store.reclaim_unreferenced(8).unwrap().reclaimed_bytes,
        CHUNK_BYTES as u64
    );
}

#[test]
fn prefix_pagination_is_ordered_and_namespace_local() {
    let (ns, far) = address("assets", "tree/far");
    let (other, foreign) = address("backup", "tree/a");
    let store = MemoryBlobStore::new();
    for key in ["tree/far", "tree/branch/leaf", "forest", "tree/bark"] {
        store
            .put(
                &ns,
                &BlobKey::parse(key).unwrap(),
                b"",
                BlobPutOptions::default(),
            )
            .unwrap();
    }
    store
        .put(&other, &foreign, b"", BlobPutOptions::default())
        .unwrap();
    let first = store.list_prefix(&ns, "tree/", None, 2).unwrap();
    let empty = store.list_prefix(&ns, "tree/", None, 0).unwrap();
    assert!(empty.items.is_empty() && empty.next_cursor.is_none());
    let earlier_key = BlobKey::parse("forest").unwrap();
    assert_eq!(
        store
            .list_prefix(&ns, "tree/", Some(&earlier_key), 2)
            .unwrap(),
        first
    );
    let keys: Vec<_> = first.items.iter().map(|head| head.key.as_str()).collect();
    assert_eq!(keys, ["tree/bark", "tree/branch/leaf"]);
    let next = store
        .list_prefix(&ns, "tree/", first.next_cursor.as_ref(), 2)
        .unwrap();
    assert_eq!(next.items.len(), 1);
    assert_eq!(next.items[0].key, far);
    assert!(next.next_cursor.is_none());
}

#[test]
fn empty_blob_ranges_and_seek_failures_preserve_the_cursor() {
    let store = MemoryBlobStore::new();
    let (ns, key) = address("assets", "empty");
    store
        .put(&ns, &key, b"", BlobPutOptions::default())
        .unwrap();
    let mut reader = store.open_read(&ns, &key).unwrap().unwrap();
    let mut out = [37];
    assert_eq!(reader.read_range(0..0, &mut out).unwrap(), 0);
    assert_eq!(out, [37]);
    assert!(matches!(
        reader.read_range(0..1, &mut out),
        Err(BlobError::RangeOutOfBounds)
    ));
    assert_eq!(
        reader.seek(SeekFrom::End(-1)).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(reader.stream_position().unwrap(), 0);
    reader.seek(SeekFrom::Start(u64::MAX)).unwrap();
    assert_eq!(
        reader.seek(SeekFrom::Current(1)).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(reader.stream_position().unwrap(), u64::MAX);
}

#[test]
fn upload_source_error_prevents_further_writes_and_publication() {
    struct FailingSource;
    impl Read for FailingSource {
        fn read(&mut self, _out: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("source failed"))
        }
    }

    let store = MemoryBlobStore::new();
    let (ns, key) = address("assets", "failed");
    let mut upload = store
        .begin_put(&ns, &key, BlobPutOptions::default())
        .unwrap();
    let mut source = io::repeat(9).take(CHUNK_BYTES as u64).chain(FailingSource);
    assert!(matches!(
        upload.copy_from_reader(&mut source),
        Err(BlobError::SourceRead(error)) if error.kind() == io::ErrorKind::Other
    ));
    assert!(matches!(
        upload.write_chunk(b"continue"),
        Err(BlobError::UploadFailed)
    ));
    assert!(matches!(
        upload.copy_from_reader(&mut io::empty()),
        Err(BlobError::UploadFailed)
    ));
    assert!(matches!(upload.commit(), Err(BlobError::UploadFailed)));
    assert!(store.head(&ns, &key).unwrap().is_none());
    assert_eq!(store.reclaim_unreferenced(1).unwrap().reclaimed_chunks, 1);
}
