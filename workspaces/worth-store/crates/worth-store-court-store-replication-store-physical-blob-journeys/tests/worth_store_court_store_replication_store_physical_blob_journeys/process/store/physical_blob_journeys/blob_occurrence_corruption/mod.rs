use crate::physical_blob_journeys::selected_media::{
    assert_record_damaged, inspect, selected_blobs, selected_record,
};
use worth_store_physical_format::BlobRecordKind;

#[allow(unused_imports)]
use crate::physical_blob_journeys::blob_occurrence_corruption::*;

#[test]
fn missing_occurrence_on_real_extent_fails_independent_offline_custody() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("store");
    std::fs::create_dir(&root).unwrap();
    write_two_byte_blob(&root);

    let before = selected_blobs(&root);
    let chunk = before
        .iter()
        .filter(|(_, kind)| *kind == BlobRecordKind::Chunk)
        .collect::<Vec<_>>();
    assert_eq!(chunk.len(), 1);
    let chunk = chunk[0].0.record();

    omit_occurrence_and_reseal_inner_and_outer_frames(&root);

    let after = inspect(&root);
    assert_record_damaged(&after, chunk, "blob_record");
    for (placement, _) in before {
        if placement.record() != chunk {
            assert_eq!(
                selected_record(&after, placement.record()).placement,
                placement
            );
        }
    }
}
