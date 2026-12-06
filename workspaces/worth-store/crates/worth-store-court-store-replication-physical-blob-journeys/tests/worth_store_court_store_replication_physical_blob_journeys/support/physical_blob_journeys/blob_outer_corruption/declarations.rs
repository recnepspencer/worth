pub(crate) use {std::fs, std::num::NonZeroU64, std::path::Path, std::path::PathBuf};

pub(crate) use worth_store::physical_runtime::BlobChunkSize;
pub(crate) use worth_store_physical_format::PersistedRecordIdentity;
pub(crate) use {
    worth_store::physical_runtime::BlobCheckpointLimit,
    worth_store::physical_runtime::BlobIngestDeclaration,
    worth_store::physical_runtime::BlobReadFailure, worth_store::physical_runtime::BlobReadLimits,
    worth_store::physical_runtime::PhysicalMutationDeadline,
    worth_store::physical_runtime::PublishedBlobGeneration,
};

pub(crate) use {
    worth_store_testkit_store::fixture::admitted_blob_scope,
    worth_store_testkit_store::fixture::placement,
    worth_store_testkit_store::fixture::serving_from_initialization,
    worth_store_testkit_store::fixture::serving_from_open,
};

pub(crate) const CHUNK_BYTES: usize = 64 * 1024;
pub(crate) const C5_HEADER: usize = 48;
pub(crate) const C5_EXTENT_METADATA: usize = 64;
pub(crate) const C11_HEADER: usize = 48;
pub(crate) const C11_CHUNK_CLAIM: usize = 80;
pub(crate) const C11_CONTENT_PREFIX: usize = 12;

pub(crate) fn read_one_byte(
    blobs: &worth_store::physical_runtime::PhysicalBlobFacade<'_>,
    published: PublishedBlobGeneration,
    scope: &worth_store::physical_runtime::AdmittedBlobScope,
    offset: u64,
    limits: BlobReadLimits,
) -> u8 {
    let mut read = blobs.read(published, scope, offset, 1, limits).unwrap();
    let mut byte = [0_u8; 1];
    assert_eq!(read.read_next(&mut byte).unwrap(), 1);
    byte[0]
}

/// Select the sole ordinal-one C.11 frame in this three-chunk fixture. The
/// expected identity is read independently from the unmodified C.5 extent
/// metadata; corruption changes only content bytes, never that identity.
pub(crate) fn flip_middle_chunk_without_resealing_outer(root: &Path) -> PersistedRecordIdentity {
    let (path, _, inner_offset, _, record) = locate_middle_chunk(root);
    let mut media = std::fs::read(&path).unwrap();
    media[inner_offset + C11_HEADER + C11_CHUNK_CLAIM + C11_CONTENT_PREFIX] ^= 1;
    std::fs::write(path, media).unwrap();
    record
}

pub(crate) fn corrupt_middle_chunk_record_identity_reseal_outer(root: &Path) {
    let (path, outer_offset, _, outer_length, _) = locate_middle_chunk(root);
    let mut media = std::fs::read(&path).unwrap();
    let frame = &mut media[outer_offset..outer_offset + outer_length];
    frame[C5_HEADER] ^= 0x80;
    let checksum = crc32c(&frame[..44], &frame[C5_HEADER..]);
    frame[44..C5_HEADER].copy_from_slice(&checksum.to_le_bytes());
    std::fs::write(path, media).unwrap();
}

pub(crate) fn locate_middle_chunk(
    root: &Path,
) -> (PathBuf, usize, usize, usize, PersistedRecordIdentity) {
    let mut candidates = Vec::new();
    for entry in std::fs::read_dir(root.join("families/records/arenas")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "data") {
            continue;
        }
        let media = std::fs::read(&path).unwrap();
        for inner_offset in 0..media.len().saturating_sub(C11_HEADER) {
            let Some(outer_offset) = inner_offset.checked_sub(C5_HEADER + C5_EXTENT_METADATA)
            else {
                continue;
            };
            if !media[inner_offset..].starts_with(b"WRC11BLB")
                || media[inner_offset + 8] != 2
                || !media[outer_offset..].starts_with(b"WRC5FRM\0")
                || media[outer_offset + 8] != 4
            {
                continue;
            }
            let ordinal = u64::from_le_bytes(
                media[inner_offset + C11_HEADER + 32..inner_offset + C11_HEADER + 40]
                    .try_into()
                    .unwrap(),
            );
            if ordinal != 1 {
                continue;
            }
            let outer_payload = u32::from_le_bytes(
                media[outer_offset + 24..outer_offset + 28]
                    .try_into()
                    .unwrap(),
            ) as usize;
            let inner_length = C11_HEADER
                + u32::from_le_bytes(
                    media[inner_offset + 12..inner_offset + 16]
                        .try_into()
                        .unwrap(),
                ) as usize;
            if outer_offset + C5_HEADER + outer_payload > media.len()
                || inner_length != C11_HEADER + C11_CHUNK_CLAIM + C11_CONTENT_PREFIX + CHUNK_BYTES
                || outer_payload
                    <= C5_EXTENT_METADATA + C11_HEADER + C11_CHUNK_CLAIM + C11_CONTENT_PREFIX
            {
                continue;
            }
            let record = worth_store_physical_format::PersistedRecordIdentity::new(
                media[outer_offset + C5_HEADER..outer_offset + C5_HEADER + 16]
                    .try_into()
                    .unwrap(),
                u64::from_le_bytes(
                    media[outer_offset + C5_HEADER + 16..outer_offset + C5_HEADER + 24]
                        .try_into()
                        .unwrap(),
                ),
            )
            .unwrap();
            candidates.push((
                path.clone(),
                outer_offset,
                inner_offset,
                C5_HEADER + outer_payload,
                record,
            ));
        }
    }
    assert_eq!(
        candidates.len(),
        1,
        "fixture must have one ordinal-one chunk"
    );
    candidates.pop().unwrap()
}

pub(crate) fn crc32c(prefix: &[u8], payload: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in prefix.iter().chain(payload) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0x82f6_3b78 & mask);
        }
    }
    !crc
}
