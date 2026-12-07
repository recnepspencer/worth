//! C9 derivation from the independently funded raw C4 inventory. Each
//! segment's raw payload is released once its frames are admitted, so the raw
//! inventory and its admitted copies never coexist beyond one segment.
use super::*;
use crate::physical_runtime::{
    recovery_wal::wal_frame_integrity_scope_identity, FundedRecoveryWalObservations,
    PhysicalRecoveryWalResidentStage as Stage,
};
use worth_store_physical_format::integrity::{
    validate_wal_frame_prefix, PhysicalDamageCause, PhysicalIntegrityRejection,
    UntrustedPhysicalArtifact, WalFrameIntegrityValidation,
};
/// Admits every segment's frames, releasing each raw segment payload and its
/// `Scope::Recovery` backing as soon as its frames are copied. Accumulates
/// freed raw payload bytes into `released` even if an error returns early.
pub(super) fn admit_artifacts(
    discovery: &BoundedRecoveryFilesystemDiscovery,
    coordination: &PhysicalRecoveryCoordination,
    raw: &mut FundedRecoveryWalObservations,
    mut resident: Option<&mut StoreRejoinResidentLedger>,
    released: &mut u64,
    wal_bytes: u64,
) -> Result<AdmittedWalInventory, Denial> {
    let mut frames = WalRoster::empty();
    let fingerprints = fingerprints(coordination, raw.artifacts(), resident.as_deref_mut())?;
    let terminal = fingerprints.iter().map(|entry| entry.identity).max();
    let artifact_count = raw.artifacts().len();
    for ordinal in 0..artifact_count {
        {
            let artifact = &raw.artifacts()[ordinal];
            let identity = artifact
                .name()
                .to_str()
                .and_then(WalSegmentArtifactIdentity::parse)
                .ok_or(Denial::WalFate)?;
            let bytes = artifact.bytes().ok_or(Denial::WalFate)?;
            let mut offset = 0usize;
            while offset < bytes.len() {
                if frames.len() >= MAX_WAL_FRAMES {
                    return Err(Denial::BoundExceeded);
                }
                let (validation, _) = validate_wal_frame_prefix(
                    UntrustedPhysicalArtifact::from_bounded_bytes(&bytes[offset..]),
                    discovery.store_identity(),
                    wal_frame_integrity_scope_identity(identity),
                    offset as u64,
                );
                let WalFrameIntegrityValidation::Intact(validated) = validation else {
                    if Some(identity) == terminal && is_truncation(&validation) {
                        // C.8 admits the valid prefix and leaves the torn final
                        // suffix in place as quarantined residue; the artifact
                        // fingerprint still binds its exact bytes.
                        break;
                    }
                    return Err(Denial::WalFate);
                };
                let scope = validated.scope();
                let next = usize::try_from(scope.byte_range().end_exclusive())
                    .map_err(|_| Denial::BoundExceeded)?;
                if next <= offset || next > bytes.len() {
                    return Err(Denial::WalFate);
                }
                if frames.len() == frames.capacity() {
                    let old = frames.owned_heap_bytes().ok_or(Denial::BoundExceeded)?;
                    let prospective = storage::bytes::<IntegrityAdmittedRecoveryWalFrame>(
                        frames.next_capacity().map_err(native)?,
                    )
                    .map_err(native)?;
                    if let Some(resident) = resident.as_deref_mut() {
                        resident.retain(prospective).map_err(|cause| {
                            numeric(
                                cause,
                                Stage::FrameRosterGrowth,
                                artifact_count,
                                Some(ordinal),
                                Some(scope.byte_range().offset()),
                            )
                        })?;
                    }
                    frames.reserve_one(coordination).map_err(native)?;
                    if let Some(resident) = resident.as_deref_mut() {
                        resident.release(old);
                    }
                }
                let admitted = coordination
                    .admit_recovery_wal_frame(artifact, scope, scope.byte_range(), validated)
                    .map_err(|cause| {
                        match cause {
                        crate::physical_runtime::RecoveryWalIntegrityAdmissionDenial::Allocation(
                            cause,
                        ) => native(cause),
                        _ => Denial::WalFate,
                    }
                    })?;
                if let Some(resident) = resident.as_deref_mut() {
                    resident
                        .retain(admitted.owned_heap_bytes().ok_or(Denial::BoundExceeded)?)
                        .map_err(|cause| {
                            numeric(
                                cause,
                                Stage::AdmittedFrameRetain,
                                artifact_count,
                                Some(ordinal),
                                Some(scope.byte_range().offset()),
                            )
                        })?;
                }
                frames.push_reserved(admitted);
                offset = next;
            }
        }
        // The fingerprint already binds these bytes and every admitted frame
        // owns its copy: drop the raw segment and shrink Scope::Recovery now.
        let payload = raw.release_artifact_payload(ordinal);
        if let Some(resident) = resident.as_deref_mut() {
            resident.release(payload);
        }
        *released = released.saturating_add(payload);
    }
    frames.as_mut_slice().sort_unstable_by(|left, right| {
        left.lsn_start()
            .cmp(&right.lsn_start())
            .then_with(|| left.source_name().cmp(right.source_name()))
            .then_with(|| {
                left.scope()
                    .byte_range()
                    .offset()
                    .cmp(&right.scope().byte_range().offset())
            })
    });
    Ok(AdmittedWalInventory {
        wal_bytes,
        frames,
        artifacts: fingerprints,
    })
}
fn is_truncation(validation: &WalFrameIntegrityValidation<'_>) -> bool {
    matches!(
        validation,
        WalFrameIntegrityValidation::Rejected(PhysicalIntegrityRejection::Damaged(localization))
            if localization.cause() == PhysicalDamageCause::Truncated
    )
}
fn fingerprints(
    coordination: &PhysicalRecoveryCoordination,
    artifacts: &[ObservedWalArtifact],
    resident: Option<&mut StoreRejoinResidentLedger>,
) -> Result<WalRoster<WalArtifactFingerprint>, Denial> {
    if artifacts.len() as u64 > MAX_WAL_SEGMENTS.get() {
        return Err(Denial::BoundExceeded);
    }
    if let Some(resident) = resident {
        let requested =
            storage::bytes::<WalArtifactFingerprint>(artifacts.len()).map_err(native)?;
        resident.retain(requested).map_err(|cause| {
            numeric(cause, Stage::FingerprintRoster, artifacts.len(), None, None)
        })?;
    }
    let mut fingerprints =
        WalRoster::with_capacity(coordination, artifacts.len()).map_err(native)?;
    for artifact in artifacts {
        if artifact.entry_type() != NamespaceEntryType::RegularFile {
            return Err(Denial::WalFate);
        }
        let identity = artifact
            .name()
            .to_str()
            .and_then(WalSegmentArtifactIdentity::parse)
            .ok_or(Denial::WalFate)?;
        let bytes = artifact.bytes().ok_or(Denial::WalFate)?;
        fingerprints.push_reserved(WalArtifactFingerprint {
            identity,
            length: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        });
    }
    finish_inventory_identity(fingerprints.as_mut_slice())?;
    Ok(fingerprints)
}
fn native(cause: crate::physical_runtime::RecoveryWalAllocationDenial) -> Denial {
    Denial::WalAdmission {
        boundary: None,
        cause,
    }
}
fn numeric(
    cause: ResidentDenial,
    stage: Stage,
    artifact_count: usize,
    artifact_ordinal: Option<usize>,
    frame_offset: Option<u64>,
) -> Denial {
    Denial::WalResident {
        boundary: None,
        stage,
        artifact_count,
        artifact_ordinal,
        frame_offset,
        cause,
    }
}
