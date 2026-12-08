use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    durable_frame_seal, encode_inline_page,
    store_namespace::{ProposedStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion},
    wal_frame::{encode_wal_frame_v1, WalFrameV1EncodeRequest},
    BootstrapCatalog, CurrentPhysicalRecordPlacement, CurrentRootCatalogEntry,
    CurrentRootCatalogGeneration, DurableFreeSpaceManifestHeader, DurableInlineRecordPlacement,
    DurablePhysicalRootManifest, InlineRecordAppend, PersistedRecordIdentity, PhysicalGeneration,
    PhysicalGenerationAuthority, PhysicalPageId, PhysicalRecordFormatDeclaration,
    PhysicalRecordSlot, PhysicalRootRoutingBlock, PhysicalSegmentId,
    PhysicalSegmentMembershipBlock, RecordSegmentPageManifestEntry,
};

pub(super) const WAL: &str = "wal/segment-1-generation-1.wal";
pub(super) const PAGE: &str =
    "families/records/segments/segment-0000000000000001-0000000000000001.pages";

pub(super) struct Store(tempfile::TempDir);

impl Store {
    pub(super) fn new() -> Self {
        let store = Self(tempfile::tempdir().unwrap());
        let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
        store.write_namespace(format);
        store.write_records(format);
        store.write_root_selectors(1, None);
        store.write(
            WAL,
            &encode_wal_frame_v1(
                WalFrameV1EncodeRequest::new(1, 1, 1, 2, b"selected append", b"redo").unwrap(),
            ),
        );
        store
    }

    pub(super) fn path(&self) -> &Path {
        self.0.path()
    }

    pub(super) fn wal(&self) -> PathBuf {
        self.path().join(WAL)
    }

    pub(super) fn write_root_selectors(&self, current_generation: u64, previous: Option<u64>) {
        use worth_store_physical_format::{
            DurableRootSelector, RootSelectorIdentity, RootSelectorRole,
        };

        let store = StoreNamespaceIdentityRecord::new(
            StoreNamespaceVersion::CURRENT,
            ProposedStoreIdentity::from_nonzero_bytes([7; 16]).unwrap(),
        )
        .published_identity();
        let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
        let current_id = RootSelectorIdentity::new(current_generation).unwrap();
        let current = DurableRootSelector::new(
            store,
            format,
            current_id,
            RootSelectorRole::Current,
            current_generation,
            previous.and_then(RootSelectorIdentity::new),
            previous,
        )
        .unwrap();
        if let Some(generation) = previous {
            let previous = DurableRootSelector::new(
                store,
                format,
                RootSelectorIdentity::new(generation).unwrap(),
                RootSelectorRole::Previous,
                generation,
                Some(current_id),
                Some(current_generation),
            )
            .unwrap();
            self.write(
                "families/records/root-previous.selector",
                &previous.encode(),
            );
        }
        self.write("families/records/root-current.selector", &current.encode());
    }

    pub(super) fn fingerprint(&self) -> [u8; 32] {
        let mut digest = Sha256::new();
        fingerprint(self.path(), self.path(), &mut digest);
        digest.finalize().into()
    }

    fn write(&self, relative: &str, bytes: &[u8]) {
        let path = self.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    fn write_namespace(&self, format: PhysicalRecordFormatDeclaration) {
        let identity = StoreNamespaceIdentityRecord::new(
            StoreNamespaceVersion::CURRENT,
            ProposedStoreIdentity::from_nonzero_bytes([7; 16]).unwrap(),
        );
        self.write("namespace/identity", &identity.encode([8; 32]));
        self.write(
            "families/records/bootstrap.catalog",
            &BootstrapCatalog::new(
                identity.published_identity(),
                format,
                CurrentRootCatalogEntry::new(CurrentRootCatalogGeneration::new(1).unwrap()),
            )
            .encode(),
        );
    }

    fn write_records(&self, format: PhysicalRecordFormatDeclaration) {
        let capacity = 8;
        let authority = PhysicalGenerationAuthority::for_canonical_physical_format();
        let generation = PhysicalGeneration::from_raw(1).unwrap();
        let segment_id = PhysicalSegmentId::from_raw(1).unwrap();
        let page_id = PhysicalPageId::from_raw(1).unwrap();
        let segment = authority
            .segment_cell(segment_id)
            .with_segment_generation(generation);
        let page = authority
            .page_cell(segment_id, page_id)
            .with_page_generation(generation);
        let slot = authority
            .slot_cell(
                segment_id,
                page_id,
                PhysicalRecordSlot::from_raw(1).unwrap(),
            )
            .with_slot_generation(generation);
        let record = PersistedRecordIdentity::new([7; 16], 1).unwrap();
        let payload = b"selected payload";
        let placement = DurableInlineRecordPlacement::legacy_unknown(
            record,
            segment,
            page,
            slot,
            1,
            payload.len() as u64,
        )
        .unwrap();
        self.write(
            PAGE,
            &encode_inline_page(
                format,
                page,
                &[InlineRecordAppend::new(record, slot, payload)],
            )
            .unwrap(),
        );

        let route = PhysicalRootRoutingBlock::leaf(
            1,
            1,
            1,
            vec![CurrentPhysicalRecordPlacement::Inline(placement)],
            capacity,
        )
        .unwrap();
        let route_bytes = route.encode(format);
        self.write(
            "families/records/roots/root-0000000000000001-block-0000000000000001.manifest",
            &route_bytes,
        );

        let member = RecordSegmentPageManifestEntry::new(page, segment, 1, 0).unwrap();
        let membership =
            PhysicalSegmentMembershipBlock::leaf(1, 1, 1, vec![member], capacity).unwrap();
        let membership_bytes = membership.encode(format);
        self.write("families/records/segment-manifests/segments-0000000000000001-block-0000000000000001.manifest", &membership_bytes);

        let free =
            DurableFreeSpaceManifestHeader::new(1, 1, capacity, 1, 0, 2, 2, 1, 1, 4096, 8, 1, None)
                .unwrap();
        let free_bytes = free.encode(format);
        self.write(
            "families/records/free-space/free-space-0000000000000001.manifest",
            &free_bytes,
        );

        let manifest = DurablePhysicalRootManifest::builder(
            1,
            1,
            capacity,
            durable_frame_seal(&free_bytes).unwrap(),
        )
        .record_count(1)
        .next_block(2)
        .next_segment_block(2)
        .routing_root(Some(
            route.reference(durable_frame_seal(&route_bytes).unwrap()),
        ))
        .segment_root(Some(
            membership.reference(durable_frame_seal(&membership_bytes).unwrap()),
        ))
        .admit()
        .unwrap();
        self.write(
            "families/records/roots/root-0000000000000001.manifest",
            &manifest.encode(format),
        );
    }
}

fn fingerprint(root: &Path, directory: &Path, digest: &mut Sha256) {
    let mut entries: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        digest.update(
            path.strip_prefix(root)
                .unwrap()
                .as_os_str()
                .as_encoded_bytes(),
        );
        if path.is_dir() {
            fingerprint(root, &path, digest);
        } else {
            digest.update(fs::read(&path).unwrap());
        }
    }
}
