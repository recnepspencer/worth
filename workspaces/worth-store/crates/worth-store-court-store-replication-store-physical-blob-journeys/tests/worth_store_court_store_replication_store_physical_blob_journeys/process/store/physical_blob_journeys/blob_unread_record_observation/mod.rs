#[allow(unused_imports)]
use crate::physical_blob_journeys::blob_unread_record_observation::*;

#[test]
fn selected_extent_can_end_in_unwritten_alignment_padding() {
    use crate::physical_blob_journeys::selected_media::selected_blobs;
    use worth_store_physical_format::{CurrentPhysicalRecordPlacement, RecordArtifactFile};

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let scope = admitted_blob_scope("blob.extent-tail-padding");
    let serving = serving_from_initialization(root);
    publish_one_chunk(&serving, &scope);
    serving.close();

    let selected = selected_blobs(root);
    assert!(selected.iter().any(|(placement, _)| {
        let CurrentPhysicalRecordPlacement::Extent(extent) = placement else {
            return false;
        };
        let range = extent.arena_range();
        let arena = RecordArtifactFile::ExtentArena {
            arena: range.arena().get(),
        };
        let file = root.join("families/records/arenas").join(arena.file_name());
        range.end() > std::fs::metadata(file).unwrap().len()
    }));
}

#[test]
fn a_damaged_extent_manifest_preserves_the_selected_record_identity() {
    assert_localized_frame_damage(DamagedFrame::ExtentManifest);
}

#[test]
fn a_damaged_extent_chunk_preserves_the_selected_record_identity() {
    assert_localized_frame_damage(DamagedFrame::FirstExtentChunk);
}
