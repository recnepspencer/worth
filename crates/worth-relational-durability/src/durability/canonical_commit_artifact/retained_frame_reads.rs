//! Export journal frames through the same cell and sticky damage state as body reads.
use crate::durability::canonical_commit_artifact::verified_frame::VerifiedCanonicalCommitFrame as Artifact;
use crate::durability::data::RelationalCheckpointDirectory;
use branch::history::commit::envelope_residency::source_readmission::original_frame_stop;
use branch::history::commit::envelope_residency::{
    EnvelopeBacking, RelationalCommitEnvelopeResidency,
};
use branch::history::commit::index_entry::RelationalCommitIndexEntry;
use contracts::durability::canonical_commit_artifact::encode_denial::RelationalCanonicalCommitArtifactEncodeDenial as Denial;
use contracts::durability::data::recovery_stop::RelationalRecoveryStop as Stop;
use contracts::storage::data::storage_unavailable::{
    RelationalStorageSubject, RelationalStorageUnavailable,
    RelationalStorageUnavailableCause as Cause,
};
use worth_relational_branch::internal_port as branch;
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::durability::medium::read_protection::RelationalDurableOwnedReadRefusal as Refusal;

/// Strict capture reads original frames only; resident body encoding is forbidden.
pub fn require_original_artifact(
    cell: &RelationalCommitEnvelopeResidency,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    original: Option<(
        &std::sync::Arc<dyn worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource>,
        &worth_relational_storage::internal_port::durability::medium::read_protection::RelationalDurableReadProtection,
    )>,
) -> Result<Artifact, contracts::durability::data::recovery_stop::RelationalRecoveryStop> {
    contracts::execution::request_custody::check_request(execution).map_err(Stop::Request)?;
    let mut loan = cell.loan_artifact_source();
    if let Some(failure) = loan.damage() {
        return Err(failure.into());
    }
    let position = loan.position();
    let result = (|| {
        let failure = |cause| {
            contracts::durability::data::recovery_stop::RelationalRecoveryStop::from(
                RelationalStorageUnavailable {
                    subject: RelationalStorageSubject::Envelope(position),
                    cause,
                },
            )
        };
        if let EnvelopeBacking::SelectedCheckpoint { entry, directory } = loan.backing() {
            return selected_artifact(
                entry,
                native_directory(directory.as_ref()),
                execution,
                1 << 30,
            );
        }
        let bytes = match loan.backing() {
            EnvelopeBacking::Memory {
                original: Some(bytes),
                ..
            } => bytes.clone(),
            EnvelopeBacking::Memory { .. } => return Err(failure(Cause::SourceUnavailable)),
            EnvelopeBacking::SelectedCheckpoint { .. } => {
                unreachable!("selected source handled before byte dispatch")
            }
            EnvelopeBacking::Journal { entry, source, .. } => {
                let (actual, protection) =
                    original.ok_or_else(|| failure(Cause::SourceUnavailable))?;
                if !std::sync::Arc::ptr_eq(actual, source) {
                    return Err(failure(Cause::SourceUnavailable));
                }
                protection
                    .read_commit_owned_at(actual, execution, entry.position, 1 << 30)
                    .map_err(|cause| {
                        worth_relational_storage::internal_port::durability::medium::owned_read_stop::owned_stop(
                            cause,
                            RelationalStorageSubject::Envelope(entry.position),
                        )
                    })?
            }
        };
        let artifact =
            Artifact::from_owned_original(bytes, execution).map_err(original_frame_stop)?;
        if let EnvelopeBacking::Journal { entry, .. } = loan.backing() {
            artifact.check_index(entry)?;
        }
        Ok(artifact)
    })();
    if let Err(stop) = &result {
        loan.remember_original_failure(stop);
    }
    result
}

pub fn export_artifact(
    cell: &RelationalCommitEnvelopeResidency,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
) -> Result<Artifact, Denial> {
    contracts::execution::request_custody::check_request(execution).map_err(Denial::Request)?;
    // Capture journal read protection before holding the cell, so protected
    // owned reads never wait on a provider while the envelope loan is held.
    let journal = match cell.loan_artifact_source().backing() {
        EnvelopeBacking::Journal { entry, source, .. } => {
            Some((entry.position, std::sync::Arc::clone(source)))
        }
        _ => None,
    };
    let captured = match journal {
        None => Ok(None),
        Some((position, source)) => {
            use worth_relational_storage::internal_port::durability::medium::read_protection::RelationalDurableReadProtection as Protection;
            match Protection::capture_journal_when_available(&source, execution) {
                Ok(protection) => Ok(Some((source, protection))),
                Err(Refusal::UnsupportedProvider) => Ok(None),
                Err(cause) => Err(owned_export_denial(cause, position)),
            }
        }
    };
    let mut loan = cell.loan_artifact_source();
    if let Some(failure) = loan.damage() {
        return Err(Denial::StorageUnavailable(failure));
    }
    if let EnvelopeBacking::Memory {
        original: Some(bytes),
        ..
    } = loan.backing()
    {
        return Artifact::from_owned_original(bytes.clone(), execution).map_err(frame_copy_denial);
    }
    if let EnvelopeBacking::SelectedCheckpoint { entry, directory } = loan.backing() {
        let result = selected_artifact(
            entry,
            native_directory(directory.as_ref()),
            execution,
            contracts::durability::canonical_commit_artifact::frame_contract::MAXIMUM_ARTIFACT_BYTES
                as u64,
        );
        if let Err(stop) = &result {
            loan.remember_original_failure(stop);
        }
        return result.map_err(export_stop);
    }
    if let EnvelopeBacking::Memory { .. } = loan.backing()
        && let Some(commit) = loan.resident_position()
    {
        return crate::durability::canonical_commit_artifact::frame_encoding::encode_canonical_frame_for_request(&commit, execution);
    }
    let EnvelopeBacking::Journal { entry, source, .. } = loan.backing() else {
        return Err(Denial::PayloadEncoding {
            detail: "memory envelope has no performed position".into(),
        });
    };
    let failure = |cause| RelationalStorageUnavailable {
        subject: RelationalStorageSubject::Envelope(entry.position),
        cause,
    };
    const LIMIT: u64 =
        contracts::durability::canonical_commit_artifact::frame_contract::MAXIMUM_ARTIFACT_BYTES
            as u64;
    let result = match captured {
        Err(cause) => Err(cause),
        Ok(Some((actual, protection))) if std::sync::Arc::ptr_eq(&actual, source) => {
            match protection.read_commit_owned_at(&actual, execution, entry.position, LIMIT) {
                Err(cause) => Err(owned_export_denial(cause, entry.position)),
                Ok(bytes) => Artifact::from_owned_original(bytes, execution)
                    .map_err(frame_copy_denial)
                    .and_then(|artifact| verify_exported_entry(entry, artifact, failure)),
            }
        }
        Ok(_) => {
            // Cold sources without protected owned reads certify no length
            // before reading; reserve the complete bounded temporary first.
            let _read = execution
                .reserve_retained_memory(LIMIT)
                .map_err(|cause| Denial::Request(cause.into()))?;
            match source.read_commit(entry.position, LIMIT) {
                Err(cause) => Err(Denial::StorageUnavailable(failure(cause))),
                Ok(bytes) => Artifact::copy_frame_original(&bytes, execution)
                    .map_err(frame_copy_denial)
                    .and_then(|artifact| verify_exported_entry(entry, artifact, failure)),
            }
        }
    };
    if matches!(&result, Err(Denial::Frame(cause)) if frame_proves_damage(cause)) {
        loan.remember_damage(failure(Cause::Damaged));
    }
    if let Err(Denial::StorageUnavailable(failure)) = &result {
        loan.remember_damage(*failure);
    }
    match result {
        Err(cause) => Err(cause),
        Ok(artifact) => {
            contracts::execution::request_custody::check_request(execution)
                .map_err(Denial::Request)?;
            Ok(artifact)
        }
    }
}

fn verify_exported_entry(
    entry: &RelationalCommitIndexEntry,
    artifact: Artifact,
    failure: impl Fn(Cause) -> RelationalStorageUnavailable,
) -> Result<Artifact, Denial> {
    if artifact.position() != entry.position
        || artifact.commit_id() != entry.commit.commit_id
        || artifact.payload_digest().as_bytes() != &entry.payload_digest
    {
        return Err(Denial::StorageUnavailable(failure(
            Cause::IntegrityMismatch,
        )));
    }
    Ok(artifact)
}

fn owned_export_denial(
    cause: Refusal,
    position: contracts::publication::patch::data::patch_position::PatchStreamPosition,
) -> Denial {
    let unavailable = |cause| {
        Denial::StorageUnavailable(RelationalStorageUnavailable {
            subject: RelationalStorageSubject::Envelope(position),
            cause,
        })
    };
    match cause {
        Refusal::Request(cause) => Denial::Request(cause),
        Refusal::Buffer(cause) => Denial::from(cause),
        Refusal::Storage(cause) => unavailable(cause),
        Refusal::CanonicalFrame(cause) => Denial::Frame(cause),
        Refusal::ForeignSource | Refusal::ForeignProtection | Refusal::Busy | Refusal::Bounds => {
            unavailable(Cause::SourceUnavailable)
        }
        Refusal::UnsupportedProvider | Refusal::TransitionFrame(_) => export_stop(
            worth_relational_storage::internal_port::durability::medium::owned_read_stop::owned_stop(
                cause,
                RelationalStorageSubject::Envelope(position),
            ),
        ),
    }
}

fn export_stop(stop: Stop) -> Denial {
    match stop {
        Stop::Durability(error) => match error.storage_unavailable {
            Some(failure) => Denial::StorageUnavailable(failure),
            None => Denial::Readmission(Stop::Durability(error)),
        },
        Stop::Request(cause) => Denial::Readmission(Stop::Request(cause)),
        Stop::AdmissionImage(cause) => Denial::Readmission(Stop::AdmissionImage(cause)),
        Stop::Allocation(cause) => Denial::Readmission(Stop::Allocation(cause)),
        Stop::Content(cause) => Denial::Readmission(Stop::Content(cause)),
    }
}

fn frame_proves_damage(
    cause: &contracts::durability::canonical_commit_artifact::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal,
) -> bool {
    use contracts::durability::canonical_commit_artifact::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal as Frame;
    match cause {
        Frame::UnsupportedVersion(_) | Frame::SizeLimit { .. } => false,
        Frame::InvalidVersion
        | Frame::InvalidPayloadShape
        | Frame::UnrecognizedMagic
        | Frame::TruncatedHeader { .. }
        | Frame::TruncatedPayload { .. }
        | Frame::TrailingBytes { .. }
        | Frame::DigestMismatch { .. }
        | Frame::SealMismatch => true,
        &_ => unreachable!("unhandled Relational contract variant"),
    }
}

fn frame_copy_denial(
    cause: contracts::durability::canonical_commit_artifact::frame_contract::ControlledFrameCopyDenial,
) -> Denial {
    use contracts::durability::canonical_commit_artifact::frame_contract::ControlledFrameCopyDenial as Copy;
    match cause {
        Copy::Frame(cause) => Denial::Frame(cause),
        Copy::Request(cause) => Denial::Request(cause),
        Copy::Allocation(cause) => Denial::Allocation(cause),
    }
}

pub(crate) fn selected_artifact(
    entry: &RelationalCommitIndexEntry,
    directory: &RelationalCheckpointDirectory,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    limit: u64,
) -> Result<Artifact, Stop> {
    let member = directory
        .manifest
        .canonical_members
        .member(entry.position)
        .ok_or(RelationalStorageUnavailable {
            subject: RelationalStorageSubject::Envelope(entry.position),
            cause: Cause::MissingMember,
        })?;
    let bytes = directory
        .canonical_read
        .read_member(&directory.source, execution, member, limit)
        .map_err(|cause| {
            worth_relational_storage::internal_port::durability::medium::owned_read_stop::owned_stop(
                cause,
                RelationalStorageSubject::Envelope(entry.position),
            )
        })?;
    // Only this consumer read a canonical body; generic selected reads
    // also carry derived-index members and cannot certify this event.
    directory.source.observe_canonical_member_read(member);
    if worth_relational_storage::internal_port::storage::data::member_frame::locator_for_request(
        execution,
        bytes.bytes(),
    )? != member
    {
        return Err(RelationalStorageUnavailable {
            subject: RelationalStorageSubject::Envelope(entry.position),
            cause: Cause::IntegrityMismatch,
        }
        .into());
    }
    let artifact = Artifact::from_owned_original(bytes, execution).map_err(original_frame_stop)?;
    artifact.check_index(entry)?;
    Ok(artifact)
}

fn native_directory(
    directory: &dyn branch::history::commit::envelope_residency::selected_checkpoint::SelectedCanonicalDirectory,
) -> &RelationalCheckpointDirectory {
    let directory: &dyn std::any::Any = directory;
    directory
        .downcast_ref::<RelationalCheckpointDirectory>()
        .expect("the selected canonical source retains its original Native checkpoint directory")
}
