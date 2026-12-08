use std::path::Path;

use worth_store_inspect::{
    observe_record_manifest, RecordManifestEvent, RecordManifestSelection, DEFAULT_MEMORY_MB,
};
use worth_store_physical_format::{
    decode_inline_record, CurrentPhysicalRecordPlacement, PersistedRecordIdentity,
    RecordArtifactFile,
};

use super::selected_media::{inspect, selected_catalog, selected_record};

pub(crate) fn mutate_catalog_leaf(
    root: &Path,
    mutate: impl FnOnce(&mut [u8]),
) -> PersistedRecordIdentity {
    let inspection = inspect(root);
    let identity = selected_catalog(&inspection);
    let selected = selected_record(&inspection, identity);
    let CurrentPhysicalRecordPlacement::Inline(placement) = selected.placement else {
        panic!("catalog leaf fixture requires an inline page");
    };
    let mut segment_entry = None;
    observe_record_manifest(
        root,
        RecordManifestSelection::Current,
        DEFAULT_MEMORY_MB,
        |event| {
            if let RecordManifestEvent::SegmentPage(entry) = event
                && entry.page_cell() == placement.page_cell()
            {
                assert!(segment_entry.replace(entry).is_none());
            }
        },
    )
    .expect("find selected catalog leaf segment");
    let entry = segment_entry.expect("catalog leaf page is selected");
    let path = root.join("families/records/segments").join(
        RecordArtifactFile::Segment {
            segment: placement.segment().get(),
            generation: entry.data_generation(),
        }
        .file_name(),
    );
    let mut media = std::fs::read(&path).unwrap();
    let page_bytes = inspection.record_format().page_size().bytes() as usize;
    let frame_start = entry.frame_index() as usize * page_bytes;
    let frame = &mut media[frame_start..frame_start + page_bytes];
    let (range, format) = decode_inline_record(
        frame,
        identity,
        placement.page_cell(),
        placement.slot_cell(),
    )
    .unwrap();
    assert_eq!(format, inspection.record_format());
    let node = &mut frame[range.range()];
    assert_eq!(node, selected.bytes.as_slice());
    mutate(node);
    let checksum = super::blob_digest_corruption::crc32c(&frame[..44], &frame[48..]);
    frame[44..48].copy_from_slice(&checksum.to_le_bytes());
    std::fs::write(path, media).unwrap();
    identity
}
