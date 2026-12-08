use std::path::Path;

use worth_store_physical_format::{
    decode_extent_chunk, DurableExtentManifest, ExtentArenaFrameLayout, ExtentChunkFrame,
    PhysicalGeneration, PhysicalGenerationAuthority, RecordArtifactFile,
    EXTENT_ARENA_MANIFEST_FRAME_BYTES,
};
use worth_store_testkit_recovery_runtime::arena_inspection::recover_dry_run;

use crate::pre_final::independent_copy_intent::{produced_copy_intents, IndependentCopyIntent};

pub(crate) fn assert_unpublished_copy(
    root: &Path,
    selected_root: u64,
    expected_byte: u8,
    ready: bool,
) -> IndependentCopyIntent {
    let data = recover_dry_run(root);
    assert_eq!(data["root_generation"], selected_root);
    assert_eq!(data["arena_ranges"]["selected_extents"], 1);
    assert_eq!(data["arena_ranges"]["arenas_checked"], 1);

    let intents = produced_copy_intents(root);
    assert_eq!(intents.len(), 1);
    let intent = intents[0];
    let source = read_arena_range(root, intent.source);
    let (source_manifest, format) =
        DurableExtentManifest::decode(&source[..EXTENT_ARENA_MANIFEST_FRAME_BYTES]).unwrap();
    assert_eq!(source_manifest.extent().get(), intent.extent);
    assert_eq!(source_manifest.generation(), intent.source_generation);
    assert_eq!(source_manifest.logical_bytes(), intent.payload_bytes);

    let destination = read_arena_range(root, intent.destination);
    let staged_manifest = DurableExtentManifest::new(
        format,
        source_manifest.record(),
        PhysicalGenerationAuthority::for_canonical_physical_format()
            .record_extent_cell(source_manifest.extent())
            .with_extent_generation(
                PhysicalGeneration::from_raw(intent.destination_generation).unwrap(),
            ),
        intent.payload_bytes,
        source_manifest.maximum_frame_bytes(),
        source_manifest.chunk_count(),
        source_manifest.alignment(),
    )
    .unwrap();
    if ready {
        assert_eq!(
            DurableExtentManifest::decode(&destination[..EXTENT_ARENA_MANIFEST_FRAME_BYTES])
                .unwrap(),
            (staged_manifest, format),
        );
    }
    let layout = ExtentArenaFrameLayout::new(format, source_manifest.alignment()).unwrap();
    let chunks = if ready {
        staged_manifest.chunk_count()
    } else {
        1
    };
    for ordinal in 1..=chunks {
        let frame = ExtentChunkFrame::of(staged_manifest, layout, ordinal).unwrap();
        let start = frame.offset() as usize;
        let end = start + frame.length() as usize;
        let (payload, _) =
            decode_extent_chunk(&destination[start..end], frame.coordinate()).unwrap();
        assert_eq!(payload.len(), frame.payload_bytes() as usize);
        assert!(payload.iter().all(|&byte| byte == expected_byte));
    }
    intent
}

fn read_arena_range(root: &Path, [arena, offset, length]: [u64; 3]) -> Vec<u8> {
    use std::io::{Read, Seek, SeekFrom};

    let path = root
        .join("families/records/arenas")
        .join(RecordArtifactFile::ExtentArena { arena }.file_name());
    let mut file = std::fs::File::open(path).unwrap();
    file.seek(SeekFrom::Start(offset)).unwrap();
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes).unwrap();
    bytes
}
