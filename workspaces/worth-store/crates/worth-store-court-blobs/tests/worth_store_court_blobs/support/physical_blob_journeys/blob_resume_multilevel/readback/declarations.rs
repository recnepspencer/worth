use crate::physical_blob_journeys::blob_resume_multilevel::child::{CHUNK_BYTES, TOTAL_BYTES};
pub(crate) use {std::collections::BTreeMap, std::num::NonZeroU64, std::path::Path};

pub(crate) use worth_store::physical_runtime::BlobReadLimits;
pub(crate) use worth_store_physical_format::BlobGenerationPublicationV1;
pub(crate) use {sha2::Digest, sha2::Sha256};

pub(crate) use {
    crate::physical_blob_journeys::blob_crash::SCOPE_KEY,
    worth_store_testkit_store::fixture::admitted_blob_scope,
    worth_store_testkit_store::fixture::serving_from_open,
};

/// Recomputes the child specification by absolute byte position, not from the
/// child's source buffer or a full-object expected allocation.
pub(crate) fn expected_byte(position: u64) -> u8 {
    (position.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (position >> 17)
        ^ (position >> 18).wrapping_mul(37)) as u8
}

pub(crate) fn assert_fresh_stream(
    root: &Path,
    object: [u8; 16],
    session: [u8; 16],
    publication: BlobGenerationPublicationV1,
) {
    let serving = serving_from_open(root);
    let scope = admitted_blob_scope(SCOPE_KEY);
    let blobs = serving.blobs().unwrap();
    let limits = worth_store::physical_runtime::BlobReadLimits::new(
        std::num::NonZeroU64::new(8192).unwrap(),
    );
    let published = blobs
        .resolve_publication(object, 1, &scope, limits)
        .expect("fresh C5 selected publication must resolve");
    assert_eq!(published.session().bytes(), session);
    let mut read = blobs
        .read(published, &scope, 0, TOTAL_BYTES as u64, limits)
        .expect("fresh reader must traverse the selected two-level tree");
    let mut actual = [0_u8; CHUNK_BYTES];
    let mut expected = [0_u8; CHUNK_BYTES];
    let mut actual_digest = sha2::Sha256::new();
    let mut expected_digest = sha2::Sha256::new();
    let mut position = 0_u64;
    loop {
        let used = read.read_next(&mut actual).unwrap();
        if used == 0 {
            break;
        }
        for (offset, byte) in expected[..used].iter_mut().enumerate() {
            *byte = expected_byte(position + offset as u64);
        }
        assert_eq!(
            &actual[..used],
            &expected[..used],
            "fresh streaming mismatch at byte {position}"
        );
        actual_digest.update(&actual[..used]);
        expected_digest.update(&expected[..used]);
        position += used as u64;
    }
    assert_eq!(position, TOTAL_BYTES as u64);
    assert_eq!(
        actual_digest.finalize().as_slice(),
        publication.logical_digest()
    );
    assert_eq!(
        expected_digest.finalize().as_slice(),
        publication.logical_digest()
    );
    drop(read);
    serving.close();
}

pub(crate) fn assert_independent_offline(root: &Path) {
    use crate::physical_blob_journeys::selected_media::{assert_blob_counts, inspect};
    use worth_store_inspect::BlobSelection;
    use worth_store_physical_format::BlobRecordKind;

    let inspection = inspect(root);
    let mut chunks = Vec::new();
    let summary = inspection
        .blobs(&BlobSelection::default(), true, |entry| {
            chunks.push(entry.chunks_verified);
            Ok(())
        })
        .unwrap();
    assert_eq!(summary.matched_generations, 1);
    assert_eq!(chunks, [Some(4097)]);
    assert_blob_counts(
        root,
        &[
            (BlobRecordKind::SessionDeclared, 1),
            (BlobRecordKind::SessionFrontier, 64),
            (BlobRecordKind::Chunk, 4097),
            (BlobRecordKind::TreeNode, 3),
            (BlobRecordKind::GenerationPublished, 1),
        ],
    );
}
