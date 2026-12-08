use worth_store_physical_format::{
    validate_blob_record_header, BTreeNodeV1, CurrentPhysicalRecordPlacement,
    DerivedFamilyRootDirectoryV1, PersistedRecordIdentity, PhysicalRecordFormatDeclaration,
    SelectedRecordContentClass,
};

use crate::{media::Media, root::SelectedRoot, InspectionDenial as Denial};

mod arena_ranges;
mod bound_records;
mod extents;
mod free_space;
mod membership;
mod routing;
mod traversal;

pub use arena_ranges::ArenaRangeSummary;

pub(crate) struct Records<'media> {
    media: &'media Media,
    pub(crate) root: &'media SelectedRoot,
    pub(crate) budget: usize,
}

impl<'media> Records<'media> {
    pub(crate) const fn new(
        media: &'media Media,
        root: &'media SelectedRoot,
        budget: usize,
    ) -> Self {
        Self {
            media,
            root,
            budget,
        }
    }

    pub(crate) const fn format(&self) -> PhysicalRecordFormatDeclaration {
        self.root.format
    }

    pub(crate) fn read(&self, identity: PersistedRecordIdentity) -> Result<Vec<u8>, Denial> {
        let placement = self
            .lookup(identity)?
            .ok_or_else(|| Denial::damaged("selected_record_reference"))?;
        self.read_placement(placement)
    }

    pub(crate) fn read_placement(
        &self,
        placement: CurrentPhysicalRecordPlacement,
    ) -> Result<Vec<u8>, Denial> {
        let length = usize::try_from(placement.payload_bytes())
            .map_err(|_| Denial::memory("record_payload"))?;
        if length > self.budget / 4 {
            return Err(Denial::memory("record_payload"));
        }
        let mut payload = Vec::new();
        payload
            .try_reserve_exact(length)
            .map_err(|_| Denial::memory("record_payload"))?;
        self.visit_payload(placement, &mut |bytes| {
            payload.extend_from_slice(bytes);
            Ok(())
        })?;
        Ok(payload)
    }

    pub(crate) fn verify_record(
        &self,
        placement: CurrentPhysicalRecordPlacement,
    ) -> Result<(), Denial> {
        if matches!(
            placement.content_class(),
            SelectedRecordContentClass::Opaque | SelectedRecordContentClass::UnknownLegacy
        ) {
            self.visit_payload(placement, &mut |_| Ok(()))
        } else {
            let bytes = self.read_placement(placement)?;
            self.validate_payload(placement, &bytes)
        }
    }

    pub(crate) fn validate_payload(
        &self,
        placement: CurrentPhysicalRecordPlacement,
        bytes: &[u8],
    ) -> Result<(), Denial> {
        match placement.content_class() {
            SelectedRecordContentClass::Opaque | SelectedRecordContentClass::UnknownLegacy => {
                Ok(())
            }
            SelectedRecordContentClass::Blob(kind) => {
                let blob = validate_blob_record_header(bytes)
                    .map_err(|_| Denial::damaged("blob_record"))?;
                if blob.kind() != kind || blob.store() != self.root.store.bytes() {
                    return Err(Denial::damaged("blob_record_binding"));
                }
                Ok(())
            }
            SelectedRecordContentClass::BTreeNode { family_code } => {
                let node = BTreeNodeV1::decode(bytes).map_err(|_| Denial::damaged("btree_node"))?;
                if node.family_code() != family_code {
                    return Err(Denial::damaged("btree_node_family"));
                }
                Ok(())
            }
            SelectedRecordContentClass::DerivedDirectory => {
                DerivedFamilyRootDirectoryV1::decode(bytes)
                    .map_err(|_| Denial::damaged("derived_family_directory"))?;
                Ok(())
            }
        }
    }

    pub(crate) fn visit_payload(
        &self,
        placement: CurrentPhysicalRecordPlacement,
        visit: &mut dyn FnMut(&[u8]) -> Result<(), Denial>,
    ) -> Result<(), Denial> {
        match placement {
            CurrentPhysicalRecordPlacement::Inline(placement) => {
                self.visit_inline(placement, visit)
            }
            CurrentPhysicalRecordPlacement::Extent(placement) => {
                self.visit_extent(placement, visit)
            }
        }
    }
}
