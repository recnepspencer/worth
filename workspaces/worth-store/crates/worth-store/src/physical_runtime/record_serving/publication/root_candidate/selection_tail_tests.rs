//! The root-selection tail a checkpoint encodes for the root it publishes is
//! exactly the tail a per-commit staging would have encoded and checkpoint
//! relinked to the retained root. Vectors are decided in
//! `specs/lean/committed_root_selection_tail/CommittedRootSelectionTail.lean`
//! (`vector_*`).

use worth_store_physical_format::{
    store_namespace::{
        ProposedStoreIdentity, StableStoreIdentity, StoreNamespaceIdentityRecord,
        StoreNamespaceVersion,
    },
    BootstrapCatalog, DurableRootSelector, PhysicalRecordFormatDeclaration, RecordArtifactFile,
    RootSelectorIdentity, RootSelectorRole,
};

use super::{RootSelectionTail, RootSelectionTailFrame};

const PUBLICATION: u64 = 0x5eed;

fn store() -> StableStoreIdentity {
    StoreNamespaceIdentityRecord::new(
        StoreNamespaceVersion::CURRENT,
        ProposedStoreIdentity::from_nonzero_bytes([0x37; 16]).unwrap(),
    )
    .published_identity()
}

fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder().admit().unwrap()
}

fn tail(generation: u64) -> RootSelectionTail {
    RootSelectionTail::new(
        store(),
        format(),
        RecordArtifactFile::CatalogCandidate {
            publication: PUBLICATION,
        },
        generation,
    )
    .unwrap()
}

/// `(role, identity, root generation, linked identity, linked generation)`,
/// the selector fields the Lean model's `Selector` carries.
type SelectorFields = (RootSelectorRole, u64, u64, u64, u64);

fn fields(bytes: &[u8]) -> SelectorFields {
    let selector = DurableRootSelector::decode(bytes).unwrap();
    assert_eq!(selector.store_identity(), store());
    assert_eq!(selector.format(), format());
    (
        selector.role(),
        selector.identity().get(),
        selector.root_generation(),
        selector
            .linked_selector()
            .map_or(0, RootSelectorIdentity::get),
        selector.linked_root_generation().unwrap_or(0),
    )
}

fn catalog_generation(bytes: &[u8]) -> u64 {
    let catalog = BootstrapCatalog::decode(bytes).unwrap();
    assert_eq!(catalog.store_identity(), store());
    catalog.current_root().generation().get()
}

/// The tail written for `(generation, retained)`: decoded previous and
/// current selectors and the catalog's root generation.
fn written(generation: u64, retained: u64) -> (SelectorFields, SelectorFields, u64) {
    let [previous, current, catalog] = tail(generation).linked_to(retained).unwrap();
    assert_eq!(
        artifacts(&[previous, current, catalog]),
        [
            RecordArtifactFile::RootSelectorCandidate {
                role: RootSelectorRole::Previous,
                publication: PUBLICATION
            },
            RecordArtifactFile::RootSelectorCandidate {
                role: RootSelectorRole::Current,
                publication: PUBLICATION
            },
            RecordArtifactFile::CatalogCandidate {
                publication: PUBLICATION
            },
        ]
    );
    let [previous, current, catalog] = tail(generation).linked_to(retained).unwrap();
    (
        fields(&previous.bytes),
        fields(&current.bytes),
        catalog_generation(&catalog.bytes),
    )
}

fn artifacts(frames: &[RootSelectionTailFrame; 3]) -> [RecordArtifactFile; 3] {
    frames.each_ref().map(|frame| frame.artifact)
}

#[test]
fn tail_matches_lean_conformance_vectors() {
    use RootSelectorRole::{Current, Previous};
    // vector_single_commit: the published root's predecessor is on media.
    assert_eq!(
        written(6, 5),
        ((Previous, 5, 5, 6, 6), (Current, 6, 6, 5, 5), 6)
    );
    // vector_unwritten_intermediates: a chain 6..=9 over durable root 5.
    assert_eq!(
        written(9, 5),
        ((Previous, 5, 5, 9, 9), (Current, 9, 9, 5, 5), 9)
    );
    // vector_pinned_intermediate: pinned root 7 is written and retained.
    assert_eq!(
        written(9, 7),
        ((Previous, 7, 7, 9, 9), (Current, 9, 9, 7, 7), 9)
    );
    // vector_refusals: a selector never links to itself, forward or to zero.
    assert!(tail(9).linked_to(9).is_none());
    assert!(tail(9).linked_to(10).is_none());
    assert!(tail(9).linked_to(0).is_none());
    assert!(RootSelectionTail::new(
        store(),
        format(),
        RecordArtifactFile::CatalogCandidate {
            publication: PUBLICATION
        },
        0
    )
    .is_none());
    assert!(RootSelectionTail::new(
        store(),
        format(),
        RecordArtifactFile::RootManifest { generation: 9 },
        9
    )
    .is_none());
}

/// The superseded eager lane: stage the tail linked to the source root, then
/// decode and relink the published root's selectors to `retained`.
fn eager_relinked(generation: u64, retained: u64) -> [Vec<u8>; 3] {
    let [previous, current, catalog] = tail(generation).linked_to(generation - 1).unwrap();
    if retained == generation - 1 {
        return [previous.bytes, current.bytes, catalog.bytes];
    }
    let relink = |bytes: &[u8]| {
        let selector = DurableRootSelector::decode(bytes).unwrap();
        let retained_identity = RootSelectorIdentity::new(retained).unwrap();
        match selector.role() {
            RootSelectorRole::Previous => DurableRootSelector::new(
                selector.store_identity(),
                selector.format(),
                retained_identity,
                RootSelectorRole::Previous,
                retained,
                selector.linked_selector(),
                selector.linked_root_generation(),
            ),
            RootSelectorRole::Current => DurableRootSelector::new(
                selector.store_identity(),
                selector.format(),
                selector.identity(),
                RootSelectorRole::Current,
                selector.root_generation(),
                Some(retained_identity),
                Some(retained),
            ),
        }
        .unwrap()
        .encode()
        .to_vec()
    };
    [
        relink(&previous.bytes),
        relink(&current.bytes),
        catalog.bytes,
    ]
}

#[test]
fn checkpoint_tail_is_byte_identical_to_the_relinked_eager_tail() {
    for generation in 2..=12 {
        for retained in 1..generation {
            let lazy = tail(generation).linked_to(retained).unwrap();
            let lazy = lazy.map(|frame| frame.bytes);
            assert_eq!(
                lazy,
                eager_relinked(generation, retained),
                "{generation} over {retained}"
            );
        }
    }
}
