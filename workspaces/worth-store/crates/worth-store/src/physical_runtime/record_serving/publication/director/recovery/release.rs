use sha2::{Digest, Sha256};
use worth_store_physical_format::{
    BlobReclaimSourceBasisV1, BlobSessionDeclarationV1, DropSetManifestV2, DropSetManifestV3,
    OriginalDropReservedV1, PersistedPhysicalRecoveryOperation,
    PersistedPhysicalRecoveryProjection, PersistedRecordIdentity, PersistedReleaseHeadClaim,
};

use super::{append, RecordPublicationDirector, StagingFailure};
use crate::physical_runtime::{
    record_serving::{
        access::manifest_routing::ManifestReader, PreparedPhysicalRootProjection,
        PreparedReleasedDirectoryRebinding,
    },
    recovery::replay_wal::{DropRedo, RedoMember},
    PhysicalRecordId, PhysicalRecordReader, RecordByteLimit, RecordReadLimits,
    RecoveryReplayReason as Replay, ServingPhysicalRuntime,
};

impl RecordPublicationDirector {
    pub(super) fn verify_replay_head_path(
        &self,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
        prepared: &crate::physical_runtime::record_serving::planning::prepared_payload::PreparedRecordPayloadPlan,
    ) -> Result<(), StagingFailure> {
        let Some(claim) = prepared.release_head_effect.as_ref() else {
            return Ok(());
        };
        let claim = claim.tree_claim();
        let source = &prepared.source_root;
        let key = match claim.mutation() {
            worth_store_physical_format::ReleaseCustodyHeadMutationV1::Upsert { next, .. } => {
                next.key()
            }
            worth_store_physical_format::ReleaseCustodyHeadMutationV1::RetireTerminal {
                expected_prior,
            } => expected_prior.key(),
        };
        let limits =
            super::super::release_head_preparation::release_head_limits(self.format.declaration())
                .map_err(|failure| append(Replay::ReleaseCustodyRequired, failure))?;
        let path = crate::physical_runtime::record_serving::access::release_custody_head::read_release_head_path(
            allocation, self.residency.clone(), self.format, self.access, source, key, limits,
        ).map_err(|failure| append(Replay::ReleaseCustodyRequired, failure))?;
        if claim.source_root() != source.release_custody_head_root() || path != claim.source_path()
        {
            return Err(Replay::ReleaseCustodyRequired.into());
        }
        Ok(())
    }

    pub(super) fn project_recovered_release(
        &self,
        runtime: &ServingPhysicalRuntime,
        member: &RedoMember,
        projection: &PersistedPhysicalRecoveryProjection,
        drop: Option<&DropRedo>,
        prepared: &mut PreparedPhysicalRootProjection,
    ) -> Result<(), StagingFailure> {
        use PersistedPhysicalRecoveryOperation as Operation;
        let Operation::RecordsDropped {
            binding,
            head_effect,
            directory_replacement,
        } = projection.operation()
        else {
            if let Operation::TerminalReleaseHeadRetired(retirement) = projection.operation() {
                if member.binding.group().member_count().get() != 1 {
                    return Err(Replay::ReleaseCustodyRequired.into());
                }
                let reader = runtime
                    .records()
                    .map_err(|_| Replay::ReleaseCustodyRequired)?;
                let declaration = BlobSessionDeclarationV1::decode(&read_bound(
                    &reader,
                    retirement.declaration_record(),
                    retirement.declaration_frame_sha256(),
                )?)
                .map_err(|_| Replay::ReleaseCustodyRequired)?;
                let basis = retirement.source_basis();
                if declaration.store() != runtime.store_identity().bytes()
                    || declaration.session() != basis.session()
                    || declaration.object() != basis.object()
                {
                    return Err(Replay::ReleaseCustodyRequired.into());
                }
                prepared.release_head_effect = Some(
                    PersistedReleaseHeadClaim::TerminalHeadRetired(retirement.clone()),
                );
            }
            return Ok(());
        };
        if member.binding.group().member_count().get() != 1 {
            return Err(Replay::ReleaseCustodyRequired.into());
        }
        let reader = runtime
            .records()
            .map_err(|_| Replay::ReleaseCustodyRequired)?;
        let source = &prepared.source_root;
        let records = match drop.ok_or(Replay::ReleaseCustodyRequired)? {
            DropRedo::Failed(descriptor) => {
                let bytes = read_bound(
                    &reader,
                    descriptor.manifest_record(),
                    descriptor.manifest_frame_sha256(),
                )?;
                let manifest = DropSetManifestV2::decode(&bytes)
                    .map_err(|_| Replay::ReleaseCustodyRequired)?;
                if manifest.count() != descriptor.manifest_count()
                    || manifest.source_basis_digest() != descriptor.source_basis_digest()
                    || manifest.reclaim_attempt() != descriptor.reclaim_attempt()
                    || manifest.store() != runtime.store_identity().bytes()
                    || descriptor.store() != manifest.store()
                    || descriptor.source_root_generation() != source.generation()
                {
                    return Err(Replay::ReleaseCustodyRequired.into());
                }
                manifest.dropped().to_vec()
            }
            DropRedo::Released(descriptor) => {
                let head = head_effect.as_ref().ok_or(Replay::ReleaseCustodyRequired)?;
                let next = head.next();
                let descriptor_base = descriptor.base();
                let manifest = DropSetManifestV3::decode(&read_bound(
                    &reader,
                    next.manifest_record(),
                    next.manifest_frame_sha256(),
                )?)
                .map_err(|_| Replay::ReleaseCustodyRequired)?;
                let reservation = OriginalDropReservedV1::decode(&read_bound(
                    &reader,
                    next.reservation_record(),
                    next.reservation_frame_sha256(),
                )?)
                .map_err(|_| Replay::ReleaseCustodyRequired)?;
                if manifest.source_basis()
                    != BlobReclaimSourceBasisV1::ReleasedGeneration(head.source_basis())
                    || manifest.reclaim_attempt() != descriptor_base.reclaim_attempt()
                    || manifest.store() != runtime.store_identity().bytes()
                    || manifest.count() != descriptor_base.manifest_count()
                    || descriptor_base.store() != manifest.store()
                    || descriptor_base.source_root_generation() != source.generation()
                    || next.descriptor_record() != binding.record()
                    || next.descriptor_frame_sha256() != binding.record_payload_sha256()
                    || next.manifest_record() != descriptor_base.manifest_record()
                    || next.manifest_frame_sha256() != descriptor_base.manifest_frame_sha256()
                    || next.predecessor() != descriptor_base.predecessor()
                    || next.cumulative_dropped() != descriptor_base.cumulative_dropped()
                    || next.terminal() != descriptor_base.terminal()
                    || reservation.store() != manifest.store()
                    || reservation.reclaim_attempt() != manifest.reclaim_attempt()
                    || reservation.manifest_record() != next.manifest_record()
                    || reservation.manifest_frame_sha256() != next.manifest_frame_sha256()
                    || reservation.source_basis_digest() != next.source_basis_digest()
                    || reservation.reserved_selected_generation() != source.generation()
                    || reservation.request() != descriptor.custody().request()
                    || reservation.request().idempotency()
                        != member.binding.idempotency_identity().bytes()
                    || reservation.request().fingerprint() != member.binding.fingerprint().bytes()
                {
                    return Err(Replay::ReleaseCustodyRequired.into());
                }
                prepared.release_head_effect =
                    Some(PersistedReleaseHeadClaim::Upsert(head.clone()));
                manifest.dropped().to_vec()
            }
        };
        if records
            .iter()
            .any(|record| prepared.records.contains(record))
        {
            return Err(Replay::ReleaseCustodyRequired.into());
        }
        if let Some(replacement) = directory_replacement {
            let previous = replacement.expected_previous();
            read_bound(
                &reader,
                previous.directory_record(),
                replacement.expected_previous_payload_sha256(),
            )?;
            let next = replacement.next();
            prepared
                .set_released_directory_rebinding(
                    next.record().record(),
                    PreparedReleasedDirectoryRebinding::from_selected_source(
                        previous,
                        replacement.expected_previous_payload_sha256(),
                        next.record().record_payload_sha256(),
                        next.indexed_through_quarantine().flatten(),
                    ),
                )
                .ok_or(Replay::ReleaseCustodyRequired)?;
        }
        prepared.release_anchored_records(&records);
        Ok(())
    }

    pub(super) fn charge_recovered_drops(
        &self,
        member: &RedoMember,
        prepared: &PreparedPhysicalRootProjection,
        allocation: &crate::physical_runtime::cache::staging::OperationAllocationGrant,
    ) -> Result<(), StagingFailure> {
        let root = &prepared.source_root;
        let reader = ManifestReader::serving(
            self.residency.clone(),
            self.format,
            self.access,
            root.clone(),
        );
        let records = prepared.drop_records.iter().copied().collect::<Vec<_>>();
        self.note_released_extents(
            &reader,
            allocation,
            root.generation(),
            member.binding.mutation(),
            &records,
        )
        .map_err(|failure| append(Replay::ReleaseCustodyRequired, failure))
    }
}

/// Checks the selected frame materialization through the same reader the
/// running Store presents. The staged root remains local to startup here.
pub(super) fn verify_recovered_drop_frames(
    runtime: &ServingPhysicalRuntime,
    member: &RedoMember,
) -> Result<(), StagingFailure> {
    let crate::physical_runtime::recovery::replay_wal::RedoPayload::Projection {
        projection, ..
    } = &member.payload
    else {
        return Ok(());
    };
    let PersistedPhysicalRecoveryOperation::RecordsDropped {
        binding,
        directory_replacement,
        ..
    } = projection.operation()
    else {
        return Ok(());
    };
    let reader = runtime
        .records()
        .map_err(|_| Replay::ReleaseCustodyRequired)?;
    read_bound(&reader, binding.record(), binding.record_payload_sha256())?;
    if let Some(replacement) = directory_replacement {
        let next = replacement.next().record();
        read_bound(&reader, next.record(), next.record_payload_sha256())?;
    }
    Ok(())
}

fn read_bound(
    reader: &PhysicalRecordReader,
    record: PersistedRecordIdentity,
    digest: [u8; 32],
) -> Result<Vec<u8>, StagingFailure> {
    const MAX_CONTROL_BYTES: u32 = 64 * 1024;
    let mut read = reader
        .open(
            PhysicalRecordId::from_persisted(record),
            RecordReadLimits::new(RecordByteLimit::new(MAX_CONTROL_BYTES).unwrap()),
        )
        .map_err(|_| Replay::ReleaseCustodyRequired)?;
    let mut output = Vec::new();
    let mut scratch = [0; 1024];
    loop {
        let count = read
            .read_next(&mut scratch)
            .map_err(|_| Replay::ReleaseCustodyRequired)?;
        if count == 0 {
            break;
        }
        output.extend_from_slice(&scratch[..count]);
    }
    if <[u8; 32]>::from(Sha256::digest(&output)) != digest {
        return Err(Replay::ReleaseCustodyRequired.into());
    }
    Ok(output)
}
