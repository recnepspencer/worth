use super::DurablePhysicalRootManifest;

impl DurablePhysicalRootManifest {
    pub const fn requires_maintenance_protocol(&self) -> bool {
        self.requires_maintenance_protocol
    }

    pub fn with_maintenance_protocol(mut self) -> Self {
        self.requires_maintenance_protocol = true;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::DurablePhysicalRootManifest;
    use crate::record_framing::FRAME_SCHEMA;
    use crate::{
        DerivedFamilyRootDirectoryBinding, FreeSpaceBlockReference, FreeSpaceKey,
        IndexedThroughBlobPublication, ManifestBlockReference, PersistedRecordIdentity,
        PhysicalRecordFormatDeclaration,
    };

    fn manifest(maintenance: bool) -> DurablePhysicalRootManifest {
        let key = FreeSpaceKey::inline(1).unwrap();
        let free = FreeSpaceBlockReference::new(1, 1, 0, 41, key, key).unwrap();
        let root = DurablePhysicalRootManifest::builder(1, 9, 2, 43)
            .free_space_root(Some(free))
            .admit()
            .unwrap();
        if maintenance {
            root.with_maintenance_protocol()
        } else {
            root
        }
    }

    #[test]
    fn maintenance_is_a_payload_flag_of_the_one_root_envelope() {
        let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
        let ordinary = manifest(false).encode(format);
        let maintained = manifest(true).encode(format);
        assert_eq!(ordinary[9], FRAME_SCHEMA);
        assert_eq!(maintained[9], FRAME_SCHEMA);
        assert_eq!(ordinary.len(), maintained.len());
        assert!(!DurablePhysicalRootManifest::decode(&ordinary, u16::MAX)
            .unwrap()
            .0
            .requires_maintenance_protocol());
        assert!(DurablePhysicalRootManifest::decode(&maintained, u16::MAX)
            .unwrap()
            .0
            .requires_maintenance_protocol());
    }

    #[test]
    fn directory_bound_root_roundtrips_its_exact_marker_binding() {
        let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
        let publication = PersistedRecordIdentity::new([7; 16], 1).unwrap();
        let directory = PersistedRecordIdentity::new([7; 16], 2).unwrap();
        let route = ManifestBlockReference::new(1, 1, 0, 31, publication, directory).unwrap();
        let marker = IndexedThroughBlobPublication::new(1, publication, [9; 32]).unwrap();
        let root = DurablePhysicalRootManifest::builder(1, 9, 2, 43)
            .record_count(2)
            .next_block(2)
            .routing_root(Some(route))
            .latest_blob_publication(Some(marker))
            .derived_family_directory(Some(DerivedFamilyRootDirectoryBinding::new(
                directory,
                Some(marker),
            )))
            .admit()
            .unwrap();
        for candidate in [root.clone(), root.clone().with_maintenance_protocol()] {
            let bytes = candidate.encode(format);
            assert_eq!(bytes.len(), candidate.encoded_frame_bytes());
            assert_eq!(bytes[9], FRAME_SCHEMA);
            assert_eq!(
                DurablePhysicalRootManifest::decode(&bytes, u16::MAX)
                    .unwrap()
                    .0,
                candidate
            );
        }
        assert_eq!(
            manifest(false).encode(format).len(),
            root.encoded_frame_bytes(),
            "every root manifest has the one canonical length"
        );
    }

    #[test]
    fn quarantined_root_binds_exact_selected_record() {
        let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
        let publication = PersistedRecordIdentity::new([7; 16], 1).unwrap();
        let quarantine = PersistedRecordIdentity::new([7; 16], 2).unwrap();
        let route = ManifestBlockReference::new(1, 1, 0, 31, publication, quarantine).unwrap();
        let marker = IndexedThroughBlobPublication::new(1, publication, [9; 32]).unwrap();
        let root = DurablePhysicalRootManifest::builder(1, 9, 2, 43)
            .record_count(2)
            .next_block(2)
            .routing_root(Some(route))
            .latest_blob_publication(Some(marker))
            .latest_blob_quarantine(Some(quarantine))
            .admit()
            .unwrap();
        for candidate in [root.clone(), root.with_maintenance_protocol()] {
            let bytes = candidate.encode(format);
            assert_eq!(bytes[9], FRAME_SCHEMA);
            assert_eq!(
                DurablePhysicalRootManifest::decode(&bytes, u16::MAX)
                    .unwrap()
                    .0,
                candidate
            );
        }
    }

    #[test]
    fn tier_anchor_is_a_maintenance_only_root_binding() {
        let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
        let root = DurablePhysicalRootManifest::builder(2, 9, 2, 43)
            .tier_epoch_anchor(Some([7; 32]))
            .admit()
            .unwrap();
        assert!(root.requires_maintenance_protocol());
        let bytes = root.encode(format);
        assert_eq!(bytes[9], FRAME_SCHEMA);
        assert_eq!(
            DurablePhysicalRootManifest::decode(&bytes, u16::MAX)
                .unwrap()
                .0,
            root
        );
        let altered = DurablePhysicalRootManifest::builder(2, 9, 2, 43)
            .tier_epoch_anchor(Some([8; 32]))
            .admit()
            .unwrap();
        assert_ne!(bytes, altered.encode(format));
        assert!(DurablePhysicalRootManifest::builder(2, 9, 2, 43)
            .tier_epoch_anchor(Some([0; 32]))
            .admit()
            .is_none());
    }
}
