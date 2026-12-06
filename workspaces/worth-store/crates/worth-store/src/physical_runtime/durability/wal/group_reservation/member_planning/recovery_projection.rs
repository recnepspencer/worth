use sha2::Digest;
use worth_store_physical_format::{
    BlobRecordKind, PersistedDerivedDirectoryRetirement, PersistedInlineSegmentAllocation,
    PersistedPhysicalRecoveryFrame, PersistedPhysicalRecoveryManifest,
    PersistedPhysicalRecoveryOperation, PersistedPhysicalRecoveryProjection,
    PersistedPhysicalRecoveryRootState, PersistedReleaseHeadClaim,
};

use crate::physical_runtime::PreparedPhysicalRootProjection;

use super::blob_semantic::blob_semantic;

pub(super) fn recovery_projection(
    data: &crate::physical_runtime::durability::WalBoundPhysicalDataPlan,
    root: &PreparedPhysicalRootProjection,
    blob_record_kind: Option<BlobRecordKind>,
    derived_directory_basis: Option<&crate::physical_runtime::PreparedDerivedDirectoryBasis>,
    prepared_bytes: &[Vec<u8>],
) -> PersistedPhysicalRecoveryProjection {
    let root_state = PersistedPhysicalRecoveryRootState::new(
        root.root_publication_allocation_bytes().get(),
        root.manifest_capacity_transition().identity_code(),
        root.recovery_manifest_capacity(),
        root.recovery_inline_allocations()
            .map(|allocation| {
                PersistedInlineSegmentAllocation::new(
                    allocation.segment(),
                    allocation.page_capacity(),
                    allocation.used_pages(),
                )
                .expect("ordinary planning retains a valid inline allocation")
            })
            .collect(),
        root.recovery_last_inline_record(),
        root.recovery_last_inline_segment(),
    )
    .expect("the prepared root retains an exact recovery root state");
    if let Some((copy, _)) = data.source_copy() {
        assert!(
            blob_record_kind.is_none(),
            "source-copy cannot carry blob semantic append"
        );
        let recipe = worth_store_physical_format::PersistedExtentCopyRecipe::new(
            copy.intent(),
            copy.durable_intent_lsn(),
            copy.intent_digest(),
        )
        .expect("sealed copy proof retains its canonical durable intent");
        return PersistedPhysicalRecoveryProjection::from_source_copy(
            root.source_root_generation(),
            root_state,
            recipe,
        )
        .expect("copy adoption names a current root no older than its protected source");
    }
    if data.root_only().is_some() {
        assert!(
            blob_record_kind.is_none() && derived_directory_basis.is_none(),
            "a root-only member carries no record"
        );
        let Some(retirement) = root
            .recovery_release_head_claim()
            .and_then(PersistedReleaseHeadClaim::terminal_head_retired)
        else {
            return PersistedPhysicalRecoveryProjection::vacate_sealed_pages(
                root.source_root_generation(),
                root_state,
                root.recovery_segment_removals().collect(),
            )
            .expect("a membership-only repack vacates one sealed generation");
        };
        return PersistedPhysicalRecoveryProjection::new_with_operation(
            root.source_root_generation(),
            root_state,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            PersistedPhysicalRecoveryOperation::TerminalReleaseHeadRetired(retirement.clone()),
        )
        .expect("a terminal head retired member is exactly its sealed retirement claim");
    }
    let frames = data
        .frames()
        .expect("non-copy plan carries admitted frames")
        .iter()
        .map(|frame| {
            let target = frame.basis().target();
            PersistedPhysicalRecoveryFrame::shared(
                target.persisted_subject(),
                target.coordinate(),
                frame.shared_bytes(),
            )
            .expect("the WAL-bound frame retains its exact admitted materialization")
        })
        .collect();
    let manifests = root
        .recovery_payload_manifests()
        .map(|(coordinate, bytes)| {
            PersistedPhysicalRecoveryManifest::new(*coordinate, bytes)
                .expect("the payload projection retains only governed recovery manifests")
        })
        .collect();
    let operation = if let Some(basis) = derived_directory_basis {
        let [bytes] = prepared_bytes else {
            unreachable!("classified directory append is singular")
        };
        let records = root.recovery_record_identities().collect::<Vec<_>>();
        let [record] = records.as_slice() else {
            unreachable!("classified directory append has one identity")
        };
        let binding = worth_store_physical_format::PersistedBlobSemanticRecordBinding::new(
            *record,
            sha2::Sha256::digest(bytes).into(),
            root.source_root_generation()
                .checked_add(1)
                .expect("successor generation"),
        )
        .expect("nonzero successor generation");
        assert!(root.recovery_release_head_claim().is_none());
        PersistedPhysicalRecoveryOperation::DerivedDirectory {
            binding: worth_store_physical_format::PersistedDerivedDirectoryRecordBinding::new_with_quarantine(
                binding,
                basis.indexed_through,
                basis.indexed_through_quarantine,
            ),
            retirement: Some(
                PersistedDerivedDirectoryRetirement::new(
                    basis.expected_previous,
                    root.recovery_dropped_record_identities().collect(),
                )
                .expect("classified directory retains its exact retired record set"),
            ),
        }
    } else if !root.recovery_record_anchor_advances().is_empty() {
        assert!(
            blob_record_kind.is_none() && root.recovery_release_head_claim().is_none(),
            "an anchored append carries no blob semantic or head effect"
        );
        PersistedPhysicalRecoveryOperation::RecordAnchorsAdvanced(
            worth_store_physical_format::PersistedRecordAnchorAdvances::new(
                root.recovery_record_anchor_advances().to_vec(),
                root.source_root_generation()
                    .checked_add(1)
                    .expect("successor generation"),
                root.recovery_dropped_record_identities().collect(),
            )
            .expect("an anchored append releases a unique set excluding its own records"),
        )
    } else {
        blob_semantic(blob_record_kind, prepared_bytes, root)
    };
    assert!(
        root.recovery_release_head_claim().is_none()
            || matches!(
                &operation,
                PersistedPhysicalRecoveryOperation::RecordsDropped {
                    head_effect: Some(_),
                    ..
                }
            ),
        "the pre-WAL head effect cannot be discarded by operation planning"
    );
    PersistedPhysicalRecoveryProjection::new_with_operation(
        root.source_root_generation(),
        root_state,
        root.recovery_record_identities().collect(),
        frames,
        root.recovery_placements().collect(),
        root.recovery_segment_updates().collect(),
        manifests,
        operation,
    )
    .and_then(|projection| {
        projection.with_segment_removals(root.recovery_segment_removals().collect())
    })
    .expect("a WAL-bound physical mutation has one complete recovery operation")
}
