use std::collections::BTreeSet;
use std::fmt::Write;

use sha2::{Digest, Sha256};
use worth_execution::ExecutionRequest;
use worth_query_execution::facade::query_obligations::{QueryObligationDenial, QueryOutputBlob};
use worth_store_application::{
    BlobError, BlobKey, BlobNamespace, BlobPutOptions, BlobStore, BlobWritePrecondition,
    HomeBlobStoreSource,
};

type Denial = QueryObligationDenial;

const PAGE_SIZE: usize = 64;
const IO_WINDOW_BYTES: usize = 256 * 1024;

pub(super) struct OutputBlobs(pub(super) HomeBlobStoreSource);

impl OutputBlobs {
    pub(super) fn retain(
        &self,
        request: &ExecutionRequest<'_, '_>,
        payloads: Vec<Vec<u8>>,
    ) -> Result<Vec<QueryOutputBlob>, Denial> {
        self.with_store(|store| retain(&store, request, payloads))
    }

    pub(super) fn read(
        &self,
        request: &ExecutionRequest<'_, '_>,
        blob: QueryOutputBlob,
    ) -> Result<Vec<u8>, Denial> {
        self.with_store(|store| read(&store, request, blob))
    }

    pub(super) fn reconcile(
        &self,
        request: &ExecutionRequest<'_, '_>,
        retained: &BTreeSet<QueryOutputBlob>,
    ) -> Result<(), Denial> {
        self.with_store(|store| reconcile(&store, request, retained))
    }

    fn with_store<T>(
        &self,
        operation: impl FnOnce(BlobStore<'_>) -> Result<T, Denial>,
    ) -> Result<T, Denial> {
        self.0
            .with_blobs(operation)
            .ok_or(Denial::OwnerUnavailable)?
            .map_err(storage)?
    }
}

fn retain(
    store: &BlobStore<'_>,
    request: &ExecutionRequest<'_, '_>,
    payloads: Vec<Vec<u8>>,
) -> Result<Vec<QueryOutputBlob>, Denial> {
    let namespace = namespace();
    let mut references = Vec::with_capacity(payloads.len());
    for payload in payloads {
        request.consult().map_err(Denial::Execution)?;
        if payload.is_empty() {
            return Err(Denial::ObligationSubjectMismatch);
        }
        let blob = QueryOutputBlob {
            sha256: Sha256::digest(&payload).into(),
            bytes: payload.len() as u64,
        };
        let key = key(blob);
        if let Some(head) = store.head(&namespace, &key).map_err(storage)? {
            verify(blob, head.etag.bytes(), head.byte_len)?;
        } else {
            let mut upload = store
                .begin_put(
                    &namespace,
                    &key,
                    BlobPutOptions {
                        precondition: BlobWritePrecondition::IfAbsent,
                        ..Default::default()
                    },
                )
                .map_err(storage)?;
            for bytes in payload.chunks(IO_WINDOW_BYTES) {
                request.consult().map_err(Denial::Execution)?;
                upload.write_chunk(bytes).map_err(storage)?;
            }
            let head = upload.commit().map_err(storage)?;
            verify(blob, head.etag.bytes(), head.byte_len)?;
        }
        references.push(blob);
    }
    Ok(references)
}

fn read(
    store: &BlobStore<'_>,
    request: &ExecutionRequest<'_, '_>,
    blob: QueryOutputBlob,
) -> Result<Vec<u8>, Denial> {
    let mut reader = store
        .open_read(&namespace(), &key(blob))
        .map_err(storage)?
        .ok_or(Denial::UnknownObligation)?;
    verify(blob, reader.head().etag.bytes(), reader.head().byte_len)?;
    let size = usize::try_from(blob.bytes).map_err(|_| Denial::MalformedFrame)?;
    let mut result = vec![0; size];
    let mut offset = 0;
    let mut digest = Sha256::new();
    for bytes in result.chunks_mut(IO_WINDOW_BYTES) {
        request.consult().map_err(Denial::Execution)?;
        let end = offset + bytes.len() as u64;
        if reader.read_range(offset..end, bytes).map_err(storage)? != bytes.len() {
            return Err(Denial::Checksum);
        }
        digest.update(bytes);
        offset = end;
    }
    if <[u8; 32]>::from(digest.finalize()) != blob.sha256 {
        return Err(Denial::Checksum);
    }
    Ok(result)
}

fn reconcile(
    store: &BlobStore<'_>,
    request: &ExecutionRequest<'_, '_>,
    retained: &BTreeSet<QueryOutputBlob>,
) -> Result<(), Denial> {
    let namespace = namespace();
    for &blob in retained {
        request.consult().map_err(Denial::Execution)?;
        let head = store
            .head(&namespace, &key(blob))
            .map_err(storage)?
            .ok_or(Denial::UnknownObligation)?;
        verify(blob, head.etag.bytes(), head.byte_len)?;
    }
    let mut after = None;
    loop {
        request.consult().map_err(Denial::Execution)?;
        let page = store
            .list_prefix(&namespace, "", after.as_ref(), PAGE_SIZE)
            .map_err(storage)?;
        for head in page.items {
            request.consult().map_err(Denial::Execution)?;
            let blob = QueryOutputBlob {
                sha256: head.etag.bytes(),
                bytes: head.byte_len,
            };
            if head.key != key(blob) {
                return Err(Denial::MalformedFrame);
            }
            if !retained.contains(&blob) {
                store.delete(&namespace, &head.key).map_err(storage)?;
            }
        }
        let Some(cursor) = page.next_cursor else {
            return Ok(());
        };
        after = Some(cursor);
    }
}

fn verify(blob: QueryOutputBlob, digest: [u8; 32], bytes: u64) -> Result<(), Denial> {
    if blob.sha256 == digest && blob.bytes == bytes {
        Ok(())
    } else {
        Err(Denial::Checksum)
    }
}

fn namespace() -> BlobNamespace {
    BlobNamespace::parse("_worth.query-outputs").expect("reserved Query namespace is valid")
}

fn key(blob: QueryOutputBlob) -> BlobKey {
    let mut hex = String::with_capacity(64);
    for byte in blob.sha256 {
        write!(hex, "{byte:02x}").expect("format into a string");
    }
    BlobKey::parse(&hex).expect("SHA-256 hex is a valid blob key")
}

fn storage(cause: BlobError) -> Denial {
    Denial::Storage(cause.to_string())
}
