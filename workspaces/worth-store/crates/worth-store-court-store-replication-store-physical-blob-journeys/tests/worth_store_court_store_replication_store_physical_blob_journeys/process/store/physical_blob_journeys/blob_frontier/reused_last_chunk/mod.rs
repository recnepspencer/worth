use crate::physical_blob_journeys::selected_media::{assert_blob_counts, inspect};
use worth_store_physical_format::BlobRecordKind;

#[allow(unused_imports)]
use crate::physical_blob_journeys::blob_frontier::reused_last_chunk::*;

use worth_store_physical_format::decode_blob_record;

use {
    worth_store_testkit_store::fixture::admitted_blob_scope,
    worth_store_testkit_store::fixture::serving_from_initialization,
    worth_store_testkit_store::fixture::serving_from_open,
};
use {
    worth_store_testkit_store::physical_blob_journeys::blob_frontier::assert_record_binding,
    worth_store_testkit_store::physical_blob_journeys::blob_frontier::selected_blob_records,
    worth_store_testkit_store::physical_blob_journeys::blob_frontier::CHUNK,
};

#[test]
fn unfinished_session_whose_sixty_fourth_chunk_is_reused_observes_clean() {
    let directory = tempfile::tempdir().unwrap();
    let scope = admitted_blob_scope("c11.blob.frontier.reused-last-chunk.scope");
    let serving = serving_from_initialization(directory.path());
    publish_reused_chunk(&serving, &scope);

    let blobs = serving.blobs().unwrap();
    let mut ingest = begin(&blobs, &scope, 66);
    let mut half = [0_u8; CHUNK / 2];
    for ordinal in 0..=REUSED_FILL {
        half.fill(ordinal);
        ingest.push(&half).unwrap();
        ingest.push(&half).unwrap();
    }
    assert_eq!(ingest.frontier().next_chunk_ordinal(), 64);
    drop(ingest);
    serving.close();

    let reopened = serving_from_open(directory.path());
    let mut frontier = None;
    let mut reuse = None;
    for (record, bytes) in selected_blob_records(&reopened) {
        match decode_blob_record(&bytes) {
            Ok(worth_store_physical_format::BlobRecordV1::SessionFrontier(value)) => {
                assert!(frontier.replace(value).is_none(), "one automatic frontier");
            }
            Ok(worth_store_physical_format::BlobRecordV1::ChunkReuseClaimV2(value)) => {
                assert!(reuse.replace((record, value.claim())).is_none());
            }
            _ => {}
        }
    }
    reopened.close();
    let frontier = frontier.expect("the 64th chunk publishes the automatic frontier");
    let (claim_record, claim) = reuse.expect("the 64th chunk reuses the published chunk");
    assert_eq!(claim.destination_session(), frontier.session());
    assert_eq!(claim.destination_ordinal(), 63);
    assert_eq!(frontier.next_chunk_ordinal(), 64);
    assert_record_binding(claim_record, frontier.last_chunk_record());
    assert_ne!(
        frontier.last_chunk_record(),
        claim.selected_chunk(),
        "the frontier names the claim row, not the chunk it reuses"
    );

    assert_blob_counts(
        directory.path(),
        &[
            (BlobRecordKind::SessionDeclared, 2),
            (BlobRecordKind::SessionFrontier, 1),
            (BlobRecordKind::ChunkReuseClaimV2, 1),
            (BlobRecordKind::Chunk, 64),
        ],
    );
}

#[test]
fn published_objects_made_of_a_reused_chunk_observe_clean() {
    let directory = tempfile::tempdir().unwrap();
    let scope = admitted_blob_scope("c11.blob.frontier.reused-published.scope");
    let serving = serving_from_initialization(directory.path());
    publish_reused_chunk(&serving, &scope);
    publish_reused_chunk(&serving, &scope);
    publish_reused_chunk(&serving, &scope);
    let reuse_claims = selected_blob_records(&serving)
        .into_iter()
        .filter(|(_, bytes)| {
            matches!(
                decode_blob_record(bytes),
                Ok(worth_store_physical_format::BlobRecordV1::ChunkReuseClaimV2(_))
            )
        })
        .count();
    assert_eq!(reuse_claims, 2, "both later objects reuse the first chunk");
    serving.close();

    assert_blob_counts(
        directory.path(),
        &[
            (BlobRecordKind::Chunk, 1),
            (BlobRecordKind::ChunkReuseClaimV2, 2),
            (BlobRecordKind::TreeNode, 3),
            (BlobRecordKind::GenerationPublished, 3),
        ],
    );
    let mut chunks = Vec::new();
    let summary = inspect(directory.path())
        .blobs(
            &worth_store_inspect::BlobSelection::default(),
            true,
            |entry| {
                chunks.push(entry.chunks_verified);
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(summary.matched_generations, 3);
    assert_eq!(chunks, [Some(1); 3]);
}
