pub use std::path::Path;

pub use worth_store_offline_verifier::OfflineDurableManifestWalk;
pub use {
    worth_store_physical_format::DurableFreeSpaceManifestHeader,
    worth_store_physical_format::FreeSpaceBlockReference,
    worth_store_physical_format::PhysicalFreeSpaceMembershipBlock,
    worth_store_physical_format::PhysicalRecordFormatDeclaration,
    worth_store_physical_format::RecordFreeSpaceManifestEntry,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndependentExtentRoute {
    pub arena: u64,
    pub offset: u64,
    pub length: u64,
    pub extent: u64,
    pub generation: u64,
}

/// Follows persisted root references and reads literal C11 leaf fields, without
/// the runtime placement decoder or an extent-id-to-file derivation.
pub fn current_extent_route(
    root: &Path,
    record: worth_store_physical_format::PersistedRecordIdentity,
) -> IndependentExtentRoute {
    let u64_at = |bytes: &[u8], offset: usize| {
        u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
    };
    let catalog = std::fs::read(root.join("families/records/bootstrap.catalog")).unwrap();
    let generation = u64_at(&catalog, 64);
    let manifest = std::fs::read(root.join(format!(
        "families/records/roots/root-{generation:016x}.manifest"
    )))
    .unwrap();
    assert!(manifest.len() >= 736);
    let anchor_count = usize::from(manifest[48 + 680]);
    assert!(anchor_count <= 32);
    assert_eq!(manifest.len(), 736 + anchor_count * 96);
    assert_eq!(manifest[88], 1);
    let mut pending = vec![manifest[96..168].to_vec()];
    let mut found = None;
    while let Some(reference) = pending.pop() {
        let generation = u64_at(&reference, 0);
        let block = u64_at(&reference, 8);
        let bytes = std::fs::read(root.join(format!(
            "families/records/roots/root-{generation:016x}-block-{block:016x}.manifest"
        )))
        .unwrap();
        let expected = u32::from_le_bytes(reference[20..24].try_into().unwrap());
        let stored_seal = u32::from_le_bytes(bytes[44..48].try_into().unwrap());
        assert_eq!(
            crate::durable_frame_oracle::independent_crc32c(&[&bytes[..44], &bytes[48..]]),
            stored_seal
        );
        assert_eq!(stored_seal, expected);
        assert_eq!(&bytes[10..12], &2_u16.to_le_bytes());
        let count = u16::from_le_bytes(bytes[66..68].try_into().unwrap()) as usize;
        match bytes[68] {
            1 => {
                assert_eq!(bytes.len(), 88 + count * 88);
                for entry in bytes[88..].as_chunks::<88>().0.iter() {
                    if entry[..16] != record.allocation_epoch()
                        || u64_at(entry, 16) != record.ordinal()
                    {
                        continue;
                    }
                    assert_eq!(entry[24], 2);
                    assert!(found.is_none(), "record has exactly one current route");
                    found = Some(IndependentExtentRoute {
                        arena: u64_at(entry, 32),
                        offset: u64_at(entry, 56),
                        length: u64_at(entry, 64),
                        extent: u64_at(entry, 40),
                        generation: u64_at(entry, 48),
                    });
                }
            }
            2 => {
                assert_eq!(bytes.len(), 88 + count * 72);
                pending.extend(
                    bytes[88..]
                        .as_chunks::<72>()
                        .0
                        .iter()
                        .map(|chunk| chunk.to_vec()),
                );
            }
            _ => panic!("unknown root node kind"),
        }
    }
    found.expect("record has a current extent arena route")
}

pub struct DecodedFreeSpaceTree {
    pub header: DurableFreeSpaceManifestHeader,
    pub entries: Vec<RecordFreeSpaceManifestEntry>,
}

pub fn decode_free_space_tree(
    store_root: &Path,
    generation: u64,
    format: PhysicalRecordFormatDeclaration,
    capacity: u16,
) -> DecodedFreeSpaceTree {
    let bytes = std::fs::read(store_root.join(format!(
        "families/records/free-space/free-space-{generation:016x}.manifest"
    )))
    .unwrap();
    let (header, found_format) =
        worth_store_physical_format::DurableFreeSpaceManifestHeader::decode(&bytes, capacity)
            .unwrap();
    assert_eq!(found_format, format);
    let mut entries = Vec::new();
    if let Some(reference) = header.root() {
        walk_free_space_block(store_root, reference, format, capacity, &mut entries);
    }
    assert_eq!(entries.len() as u64, header.entry_count());
    DecodedFreeSpaceTree { header, entries }
}

pub fn walk_free_space_block(
    store_root: &Path,
    reference: FreeSpaceBlockReference,
    format: PhysicalRecordFormatDeclaration,
    capacity: u16,
    entries: &mut Vec<RecordFreeSpaceManifestEntry>,
) {
    let bytes = std::fs::read(store_root.join(format!(
        "families/records/free-space/free-space-{:016x}-block-{:016x}.manifest",
        reference.generation(),
        reference.block(),
    )))
    .unwrap();
    let (block, found_format) =
        worth_store_physical_format::PhysicalFreeSpaceMembershipBlock::decode(&bytes, capacity)
            .unwrap();
    assert_eq!(found_format, format);
    assert_eq!(
        block.reference(
            worth_store_physical_format::durable_frame_seal(&bytes)
                .expect("an encoded block is a sealed frame")
        ),
        reference
    );
    if let Some(found) = block.entries() {
        entries.extend_from_slice(found);
    } else {
        for child in block.children().unwrap() {
            walk_free_space_block(store_root, *child, format, capacity, entries);
        }
    }
}

pub fn decode_routing_tree(
    store_root: &Path,
    generation: u64,
    format: PhysicalRecordFormatDeclaration,
    capacity: u16,
) -> OfflineDurableManifestWalk {
    let observation =
        worth_store_offline_verifier::walk_current_durable_record_manifest(store_root, format)
            .unwrap();
    assert_eq!(observation.root_generation(), generation);
    assert_eq!(observation.node_capacity(), capacity);
    observation
}
