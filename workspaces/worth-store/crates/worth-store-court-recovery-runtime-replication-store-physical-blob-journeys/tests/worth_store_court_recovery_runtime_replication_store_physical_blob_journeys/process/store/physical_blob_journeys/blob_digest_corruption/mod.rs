use crate::physical_blob_journeys::selected_media::{
    assert_record_damaged, inspect, selected_record,
};
use worth_store_inspect::{BlobSelection, InspectionDenialKind};

#[allow(unused_imports)]
use crate::physical_blob_journeys::blob_digest_corruption::*;

use worth_store_testkit_store::fixture::serving_from_open;

#[test]
fn damaged_inner_digest_field_localizes_without_inventing_an_observed_digest() {
    let (root, scope, published, limits) = one_chunk_store("c11.digest-field.corrupt");
    let identity = mutate_selected_chunk(
        root.path(),
        crate::physical_blob_journeys::blob_digest_corruption::Mutation::StoredDigestField,
    );
    assert_record_damaged(&inspect(root.path()), identity, "blob_record");

    let serving = serving_from_open(root.path());
    let blobs = serving.blobs().unwrap();
    let mut read = blobs.read(published, &scope, 0, 1, limits).unwrap();
    let error = read.read_next(&mut [0; 1]).unwrap_err();
    assert!(
        matches!(
            error,
            worth_store::physical_runtime::BlobReadFailure::ChunkFrameCorruption { ordinal: 0, .. }
        ),
        "stored-digest field damage has no trustworthy observed content digest: {error:?}"
    );
    let target = read
        .damaged_chunk_scrub_target()
        .unwrap()
        .expect("selected inner frame failure retains exact chunk identity");
    assert_eq!(target.scope().blob_record_identity().unwrap().0, identity);
}

#[test]
fn malformed_chunk_length_localizes_to_selected_chunk_record() {
    let (root, scope, published, limits) = one_chunk_store("c11.chunk-length.corrupt");
    let identity = mutate_selected_chunk(
        root.path(),
        crate::physical_blob_journeys::blob_digest_corruption::Mutation::ContentLengthField,
    );
    assert_record_damaged(&inspect(root.path()), identity, "blob_record");

    let serving = serving_from_open(root.path());
    let blobs = serving.blobs().unwrap();
    let mut read = blobs.read(published, &scope, 0, 1, limits).unwrap();
    let error = read.read_next(&mut [0; 1]).unwrap_err();
    assert!(
        matches!(
            error,
            worth_store::physical_runtime::BlobReadFailure::ChunkFrameCorruption { ordinal: 0, .. }
        ),
        "structurally malformed selected frame must identify its chunk: {error:?}"
    );
    let target = read.damaged_chunk_scrub_target().unwrap().unwrap();
    assert_eq!(target.scope().blob_record_identity().unwrap().0, identity);
}

#[test]
fn valid_chunk_with_resealed_changed_content_blames_parent_edge_not_chunk() {
    let (root, scope, published, limits) = one_chunk_store("c11.valid-chunk.wrong-edge");
    let identity = mutate_selected_chunk(
        root.path(),
        crate::physical_blob_journeys::blob_digest_corruption::Mutation::ValidChangedContent,
    );
    let inspected = inspect(root.path());
    let chunk = selected_record(&inspected, identity);
    assert!(DecodedBlobChunkFrameV1::decode(&chunk.bytes).is_ok());
    let denial = inspected
        .blobs(&BlobSelection::default(), true, |_| Ok(()))
        .unwrap_err();
    assert_eq!(denial.kind(), InspectionDenialKind::DamagedArtifact);
    assert_eq!(denial.subject(), "blob_chunk_tree");

    let serving = serving_from_open(root.path());
    let blobs = serving.blobs().unwrap();
    let mut read = blobs.read(published, &scope, 0, 1, limits).unwrap();
    let error = read.read_next(&mut [0; 1]).unwrap_err();
    assert!(
        matches!(
            error,
            worth_store::physical_runtime::BlobReadFailure::TreeDamaged
        ),
        "{error:?}"
    );
    assert!(
        read.damaged_chunk_scrub_target().unwrap().is_none(),
        "a valid chunk must not acquire a false chunk-damage target"
    );
}
