pub(crate) use {std::fs, std::num::NonZeroU64, std::path::Path};

pub(crate) use worth_store::physical_runtime::BlobChunkSize;
pub(crate) use {
    worth_store::physical_runtime::AdmittedBlobScope,
    worth_store::physical_runtime::BlobCheckpointLimit,
    worth_store::physical_runtime::BlobIngestDeclaration,
    worth_store::physical_runtime::BlobReadLimits,
    worth_store::physical_runtime::PhysicalMutationDeadline,
    worth_store::physical_runtime::ServingPhysicalRuntime,
};

pub(crate) use {
    worth_store_testkit_store::fixture::admitted_blob_scope,
    worth_store_testkit_store::fixture::placement,
    worth_store_testkit_store::fixture::serving_from_initialization,
};

pub(crate) const CHUNK: usize = 64 * 1024;
#[derive(Clone, Copy)]
pub(crate) enum DamagedFrame {
    ExtentManifest,
    FirstExtentChunk,
}

pub(crate) fn assert_localized_frame_damage(damaged: DamagedFrame) {
    use crate::physical_blob_journeys::selected_media::{inspect, selected_blobs, selected_record};
    use worth_store_inspect::InspectionDenialKind;
    use worth_store_physical_format::CurrentPhysicalRecordPlacement;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let scope = admitted_blob_scope("c11.blob.unread-record.scope");
    let serving = serving_from_initialization(root);
    publish_one_chunk(&serving, &scope);
    publish_one_chunk(&serving, &scope);
    serving.close();

    let clean = selected_blobs(root);
    assert_eq!(clean.len(), 8);
    let inspection = inspect(root);
    let record = inspection
        .root_manifest()
        .latest_blob_publication()
        .unwrap()
        .record();
    let selected = selected_record(&inspection, record);
    let CurrentPhysicalRecordPlacement::Extent(extent) = selected.placement else {
        panic!("publication fixture requires an extent");
    };
    flip_extent_frame(root, extent, damaged);

    let mut observed = Vec::new();
    inspect(root)
        .visit_record_checks(|placement, outcome| {
            use worth_store_physical_format::SelectedRecordContentClass;
            let SelectedRecordContentClass::Blob(kind) = placement.content_class() else {
                outcome.unwrap();
                return;
            };
            observed.push((placement, kind));
            if placement.record() == record {
                let denial = outcome.unwrap_err();
                assert_eq!(denial.kind(), InspectionDenialKind::DamagedArtifact);
                assert_eq!(
                    denial.subject(),
                    match damaged {
                        DamagedFrame::ExtentManifest => "extent",
                        DamagedFrame::FirstExtentChunk => "extent_chunk",
                    }
                );
            } else {
                outcome.unwrap();
            }
        })
        .unwrap();
    assert_eq!(
        observed, clean,
        "every selected blob route retains its identity and kind"
    );
}

fn flip_extent_frame(
    root: &Path,
    extent: worth_store_physical_format::DurableExtentRecordPlacement,
    damaged: DamagedFrame,
) {
    use worth_store_physical_format::{
        DurableExtentManifest, ExtentArenaFrameLayout, ExtentChunkFrame, RecordArtifactFile,
        EXTENT_ARENA_MANIFEST_FRAME_BYTES,
    };

    let range = extent.arena_range();
    let path = root.join("families/records/arenas").join(
        RecordArtifactFile::ExtentArena {
            arena: range.arena().get(),
        }
        .file_name(),
    );
    let mut media = std::fs::read(&path).unwrap();
    let start = range.offset() as usize;
    let frame_offset = match damaged {
        DamagedFrame::ExtentManifest => start,
        DamagedFrame::FirstExtentChunk => {
            let frame = &media[start..start + EXTENT_ARENA_MANIFEST_FRAME_BYTES];
            let (manifest, format) = DurableExtentManifest::decode(frame).unwrap();
            assert_eq!(manifest.record(), extent.record());
            let layout = ExtentArenaFrameLayout::new(format, manifest.alignment()).unwrap();
            start + ExtentChunkFrame::of(manifest, layout, 1).unwrap().offset() as usize
        }
    };
    // A byte inside the frame seal makes this an outer checksum failure.
    media[frame_offset + 44] ^= 1;
    std::fs::write(path, media).unwrap();
}

pub(crate) fn publish_one_chunk(serving: &ServingPhysicalRuntime, scope: &AdmittedBlobScope) {
    let blobs = serving.blobs().unwrap();
    let limits =
        worth_store::physical_runtime::BlobReadLimits::new(std::num::NonZeroU64::new(128).unwrap());
    let declaration = worth_store::physical_runtime::BlobIngestDeclaration::new(
        blobs.issue_object_id(limits).unwrap(),
        worth_store::physical_runtime::BlobChunkSize::from_bytes(CHUNK as u64).unwrap(),
        CHUNK as u64,
        scope,
        worth_store::physical_runtime::BlobCheckpointLimit::bounded_horizon(16).unwrap(),
        worth_store::physical_runtime::PhysicalMutationDeadline::after_milliseconds(300_000)
            .unwrap(),
    )
    .unwrap();
    let mut ingest = blobs
        .begin_ingest(declaration, placement(), (CHUNK / 2) as u64, limits)
        .unwrap();
    ingest.push(&[63; CHUNK / 2]).unwrap();
    ingest.push(&[63; CHUNK / 2]).unwrap();
    ingest.finish().unwrap();
}
