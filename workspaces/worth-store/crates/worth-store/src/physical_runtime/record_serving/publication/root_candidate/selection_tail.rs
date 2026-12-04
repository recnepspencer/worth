//! The root-selection tail of one successor root: its previous and current
//! selector candidates and its catalog candidate.
//!
//! No reader, planner or recovery path reads a tail before it is on media;
//! it only selects the root a publication commits. A per-commit publication
//! writes its tail at once. A WAL-first commit stages none: only the root a
//! checkpoint publishes ever writes one, linked to the root retained below
//! it, so the committed chain carries this descriptor and checkpoint encodes
//! the one tail it writes.

use worth_store_physical_format::{
    store_namespace::StableStoreIdentity, BootstrapCatalog, CurrentRootCatalogEntry,
    CurrentRootCatalogGeneration, DurableRootSelector, PhysicalRecordFormatDeclaration,
    RecordArtifactFile, RootSelectorIdentity, RootSelectorRole,
};

/// What encodes the tail of the root at `generation`, whose catalog
/// candidate is named by `publication`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct RootSelectionTail {
    store: StableStoreIdentity,
    format: PhysicalRecordFormatDeclaration,
    publication: u64,
    generation: u64,
}

/// One encoded tail artifact, written whole at offset zero.
pub(in crate::physical_runtime) struct RootSelectionTailFrame {
    pub(in crate::physical_runtime) artifact: RecordArtifactFile,
    pub(in crate::physical_runtime) bytes: Vec<u8>,
}

impl RootSelectionTail {
    /// `None` unless `catalog` is a catalog candidate and `generation` names
    /// a successor root (nonzero).
    pub(in crate::physical_runtime) const fn new(
        store: StableStoreIdentity,
        format: PhysicalRecordFormatDeclaration,
        catalog: RecordArtifactFile,
        generation: u64,
    ) -> Option<Self> {
        let RecordArtifactFile::CatalogCandidate { publication } = catalog else {
            return None;
        };
        if generation == 0 {
            return None;
        }
        Some(Self {
            store,
            format,
            publication,
            generation,
        })
    }

    /// The tail in write order (previous selector, current selector,
    /// catalog), its selectors linking this root reciprocally to `retained`,
    /// the root on media below it. `None` unless `retained` is an older,
    /// nonzero generation: a selector never links forward or to itself.
    pub(in crate::physical_runtime) fn linked_to(
        self,
        retained: u64,
    ) -> Option<[RootSelectionTailFrame; 3]> {
        if retained == 0 || retained >= self.generation {
            return None;
        }
        let retained_identity = RootSelectorIdentity::new(retained)?;
        let current_identity = RootSelectorIdentity::new(self.generation)?;
        let previous = DurableRootSelector::new(
            self.store,
            self.format,
            retained_identity,
            RootSelectorRole::Previous,
            retained,
            Some(current_identity),
            Some(self.generation),
        )?;
        let current = DurableRootSelector::new(
            self.store,
            self.format,
            current_identity,
            RootSelectorRole::Current,
            self.generation,
            Some(retained_identity),
            Some(retained),
        )?;
        let catalog = BootstrapCatalog::new(
            self.store,
            self.format,
            CurrentRootCatalogEntry::new(CurrentRootCatalogGeneration::new(self.generation)?),
        );
        Some([
            self.frame(RootSelectorRole::Previous, previous.encode().to_vec()),
            self.frame(RootSelectorRole::Current, current.encode().to_vec()),
            RootSelectionTailFrame {
                artifact: RecordArtifactFile::CatalogCandidate {
                    publication: self.publication,
                },
                bytes: catalog.encode().to_vec(),
            },
        ])
    }

    fn frame(self, role: RootSelectorRole, bytes: Vec<u8>) -> RootSelectionTailFrame {
        RootSelectionTailFrame {
            artifact: RecordArtifactFile::RootSelectorCandidate {
                role,
                publication: self.publication,
            },
            bytes,
        }
    }
}

#[cfg(test)]
#[path = "selection_tail_tests.rs"]
mod tests;
