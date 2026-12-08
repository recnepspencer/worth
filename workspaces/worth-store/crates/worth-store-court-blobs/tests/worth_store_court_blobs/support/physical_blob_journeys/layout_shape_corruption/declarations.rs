pub(crate) use {std::fs, std::num::NonZeroU64, std::path::Path, std::time::Duration};

pub(crate) use worth_store::physical_runtime::BlobChunkSize;
pub(crate) use worth_store_physical_format::DurableArtifactFamilyId;
pub(crate) use {
    worth_store::physical_runtime::BlobCheckpointLimit,
    worth_store::physical_runtime::BlobIngestDeclaration,
    worth_store::physical_runtime::BlobReadLimits,
    worth_store::physical_runtime::ManagedPhysicalIntegrityScrubProgress,
    worth_store::physical_runtime::ManagedPhysicalIntegrityScrubRequest,
    worth_store::physical_runtime::PhysicalIndexPointKey,
    worth_store::physical_runtime::PhysicalLayoutDenial,
    worth_store::physical_runtime::PhysicalMutationDeadline,
};
pub(crate) use {
    worth_store_physical_format::integrity::PhysicalDamageCause,
    worth_store_physical_format::integrity::PhysicalFormatField,
    worth_store_physical_format::integrity::PhysicalIntegrityObservationOutcome,
    worth_store_physical_format::integrity::PhysicalIntegrityRejection,
};
pub(crate) use {
    worth_store_physical_format::BTreeNodeCellV1, worth_store_physical_format::BTreeNodeKind,
    worth_store_physical_format::BTreeNodeV1,
};

pub(crate) use {
    worth_store_testkit_store::fixture::admitted_blob_scope,
    worth_store_testkit_store::fixture::placement,
    worth_store_testkit_store::fixture::serving_from_initialization,
    worth_store_testkit_store::fixture::serving_from_open,
};

pub(crate) fn reshape_selected_catalog_leaf(
    root: &Path,
) -> worth_store_physical_format::PersistedRecordIdentity {
    crate::physical_blob_journeys::catalog_leaf_fixture::mutate_catalog_leaf(root, |payload| {
        let original = BTreeNodeV1::decode(payload).unwrap();
        assert_eq!(original.kind(), BTreeNodeKind::Leaf);
        assert_eq!(original.family_code(), 1);
        assert_eq!(original.cells().len(), 1);
        let cell = &original.cells()[0];
        assert_eq!(cell.key().len(), 24);
        let mut value = cell.leaf_value().unwrap().to_vec();
        assert_eq!(value.len(), 24);
        value.push(cell.key()[23]);
        let replacement = BTreeNodeV1::leaf(
            1,
            vec![BTreeNodeCellV1::leaf(cell.key()[..23].to_vec(), value)],
            original.previous_sibling(),
            original.next_sibling(),
        )
        .unwrap()
        .encode(16 * 1024 - 48)
        .unwrap();
        assert!(
            BTreeNodeV1::decode(&replacement).is_ok(),
            "node framing stays valid"
        );
        payload.copy_from_slice(&replacement);
    })
}
