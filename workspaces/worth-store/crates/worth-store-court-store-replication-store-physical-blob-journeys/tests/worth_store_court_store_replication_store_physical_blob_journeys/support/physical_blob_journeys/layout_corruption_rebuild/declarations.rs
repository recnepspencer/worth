pub(crate) use {std::fs, std::num::NonZeroU64, std::path::Path, std::time::Duration};

pub(crate) use worth_store::physical_runtime::BlobChunkSize;
pub(crate) use worth_store_physical_format::DurableArtifactFamilyId;
pub(crate) use worth_store_physical_format::PersistedRecordIdentity;
pub(crate) use {
    worth_store::physical_runtime::BlobCheckpointLimit,
    worth_store::physical_runtime::BlobIngestDeclaration,
    worth_store::physical_runtime::BlobReadLimits,
    worth_store::physical_runtime::DeferredDerivedRetirementCause,
    worth_store::physical_runtime::LayoutRebuildLimits,
    worth_store::physical_runtime::ManagedPhysicalIntegrityScrubProgress,
    worth_store::physical_runtime::ManagedPhysicalIntegrityScrubRequest,
    worth_store::physical_runtime::PhysicalIndexPointKey,
    worth_store::physical_runtime::PhysicalLayoutDenial,
    worth_store::physical_runtime::PhysicalMutationDeadline,
    worth_store::physical_runtime::RecordByteLimit,
    worth_store::physical_runtime::RecordCountLimit,
    worth_store::physical_runtime::RecordScanOutcome,
    worth_store::physical_runtime::RecordScanRequest,
    worth_store::physical_runtime::ServingPhysicalRuntime,
};
pub(crate) use {
    worth_store_physical_format::integrity::PhysicalIntegrityObservationOutcome,
    worth_store_physical_format::integrity::PhysicalIntegrityRejection,
};

pub(crate) use {
    worth_store_testkit_store::fixture::admitted_blob_scope,
    worth_store_testkit_store::fixture::placement,
    worth_store_testkit_store::fixture::serving_from_initialization,
    worth_store_testkit_store::fixture::serving_from_open,
};

pub(crate) fn selected_record_ids(
    serving: &ServingPhysicalRuntime,
) -> Vec<PersistedRecordIdentity> {
    let mut scan = serving
        .records()
        .unwrap()
        .scan(
            worth_store::physical_runtime::RecordScanRequest::from_start()
                .with_batch_limit(worth_store::physical_runtime::RecordCountLimit::new(64).unwrap())
                .with_payload_limit(
                    worth_store::physical_runtime::RecordByteLimit::new(1).unwrap(),
                ),
        )
        .unwrap();
    let mut scratch = [0_u8; 4096];
    let mut selected = Vec::new();
    while let worth_store::physical_runtime::RecordScanOutcome::Batch(batch) =
        scan.read_next_into(&mut scratch).unwrap()
    {
        selected.extend(batch.records().iter().map(|row| {
            worth_store_physical_format::PersistedRecordIdentity::new(
                row.record_id().allocation_epoch(),
                row.record_id().ordinal(),
            )
            .unwrap()
        }));
        if batch.is_complete() {
            break;
        }
    }
    selected
}

pub(crate) fn corrupt_selected_catalog_leaf(root: &Path) -> PersistedRecordIdentity {
    crate::physical_blob_journeys::catalog_leaf_fixture::mutate_catalog_leaf(root, |payload| {
        let node = worth_store_physical_format::BTreeNodeV1::decode(payload).unwrap();
        assert_eq!(
            node.kind(),
            worth_store_physical_format::BTreeNodeKind::Leaf
        );
        assert_eq!(node.family_code(), 1);
        *payload.last_mut().unwrap() ^= 1;
    })
}
