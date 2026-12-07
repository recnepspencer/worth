//! The selected route's declared tier must agree with its durable arena ID
//! under the validated free-space header epoch, not merely its frame bytes.

use sha2::{Digest, Sha256};
use worth_store::physical_runtime::IntegrityAdmittedRecoveryWalFrame;
use worth_store_physical_format::{
    arena_tier_at_epoch, decode_checkpoint_certificate, CheckpointCertificateKind,
    CurrentPhysicalRecordPlacement, DurableFreeSpaceManifestHeader, PhysicalTierClass,
    RecordArtifactFile, TierEpochActivationV1, TierEpochCheckpointCertificateV1,
    TierEpochWalFrameWitnessV1,
};
use worth_store_recovery_physics::{
    SelectedTierEpochCustodySource, VerifiedSelectedTierEpochCustody,
};

use super::{PageObservationFailure, TierEvidence};

pub(super) fn validate(
    generation: u64,
    placements: &[CurrentPhysicalRecordPlacement],
    header: &DurableFreeSpaceManifestHeader,
    root_anchor: Option<[u8; 32]>,
    evidence: TierEvidence<'_>,
) -> Result<Option<VerifiedSelectedTierEpochCustody>, PageObservationFailure> {
    let invalid = || PageObservationFailure::InvalidManifest {
        target: None,
        artifact: RecordArtifactFile::FreeSpaceManifest { generation },
    };
    if header.tier_epoch_start().is_some() != root_anchor.is_some() {
        return Err(invalid());
    }
    let authorization =
        selected_epoch_authorization(header, root_anchor, &evidence).ok_or_else(invalid)?;
    for placement in placements {
        match placement {
            CurrentPhysicalRecordPlacement::Inline(inline)
                if inline.tier_class() != PhysicalTierClass::Primary =>
            {
                return Err(invalid());
            }
            CurrentPhysicalRecordPlacement::Extent(extent)
                if extent.arena_range().arena().get() >= header.next_arena()
                    || extent.tier_class()
                        != arena_tier_at_epoch(
                            header.tier_epoch_start(),
                            extent.arena_range().arena(),
                        ) =>
            {
                return Err(invalid());
            }
            _ => {}
        }
    }
    authorization
        .map(|basis| {
            VerifiedSelectedTierEpochCustody::admit_selected_tier(
                evidence.selection,
                evidence.checkpoint.ok_or_else(invalid)?,
                header,
                basis.intent,
                basis.intent_frame,
                basis.completed_frame,
                basis.source,
            )
            .map_err(|_| invalid())
        })
        .transpose()
}

struct TierAuthorization {
    intent: TierEpochActivationV1,
    intent_frame: TierEpochWalFrameWitnessV1,
    completed_frame: TierEpochWalFrameWitnessV1,
    source: SelectedTierEpochCustodySource,
}

fn selected_epoch_authorization(
    header: &DurableFreeSpaceManifestHeader,
    anchor: Option<[u8; 32]>,
    evidence: &TierEvidence<'_>,
) -> Option<Option<TierAuthorization>> {
    let Some(anchor) = anchor else {
        // An unresolved selected activation must not silently reopen an
        // unanchored namespace for new allocation.
        return evidence
            .sample
            .tier_epoch_activation()
            .is_none()
            .then_some(None);
    };
    let epoch = header.tier_epoch_start()?;
    let checkpoint = evidence.selection.checkpoint()?;
    let stream = evidence.checkpoint?;
    if stream.facts() != *checkpoint.checkpoint() {
        return None;
    }
    let selected = evidence.selection.root().selected();
    let selected_root = selected.manifest();
    let root_sha256: [u8; 32] =
        Sha256::digest(selected_root.encode(selected.selector().format())).into();
    let frames = evidence.selected_wal.iter();
    if any_frame_unwitnessable(frames.clone()) {
        return None;
    }
    let mut certificate = None;
    for frame in stream.certificate_records() {
        let Ok((kind, payload)) = decode_checkpoint_certificate(frame) else {
            return None;
        };
        if kind == CheckpointCertificateKind::TierEpoch {
            let Ok(decoded) = TierEpochCheckpointCertificateV1::decode(payload) else {
                return None;
            };
            if certificate.replace(decoded).is_some() {
                return None;
            }
        }
    }
    match certificate {
        Some(cert) => {
            let intent = cert.intent();
            let retained_activation_agrees = match evidence.sample.tier_epoch_activation() {
                None => true,
                Some(observed) => selected_pair_matches_certificate(
                    frames.clone(),
                    intent,
                    cert.intent_frame(),
                    cert.completed_frame(),
                    observed.intent(),
                    (
                        observed.intent_range().start().get(),
                        observed.intent_range().end_exclusive().get(),
                    ),
                    observed
                        .completion_range()
                        .map(|range| (range.start().get(), range.end_exclusive().get())),
                ),
            };
            let valid = cert.checkpoint() == checkpoint.checkpoint().source().identity()
                && cert.root_generation() == checkpoint.checkpoint().source().root().generation()
                && cert.root_sha256() == checkpoint.source_root_frame_sha256()
                && cert.anchor() == anchor
                && intent.epoch_anchor() == anchor
                && intent.tier_epoch_start() == epoch
                && intent.store()
                    == checkpoint
                        .checkpoint()
                        .source()
                        .identity()
                        .store_identity()
                        .bytes()
                && selected_root.generation() >= cert.root_generation()
                && (selected_root.generation() != intent.candidate_root_generation()
                    || root_sha256 == intent.candidate_root_sha256())
                && cert.completed_frame().lsn_end_exclusive()
                    <= checkpoint
                        .checkpoint()
                        .compaction_cutover()
                        .wal_cutoff_lsn_exclusive()
                // A retained pre-cutoff copy of the already-folded pair is
                // allowed only if both exact selected C9 frame witnesses
                // match. Any later, duplicate, partial, or substituted pair
                // remains a second attempt and is denied.
                && retained_activation_agrees
                && retained_witness_agrees(frames.clone(), cert.intent_frame(), &intent.encode())
                && retained_witness_agrees(
                    frames.clone(),
                    cert.completed_frame(),
                    &intent.completed().encode(),
                );
            valid.then_some(Some(TierAuthorization {
                intent,
                intent_frame: cert.intent_frame(),
                completed_frame: cert.completed_frame(),
                source: SelectedTierEpochCustodySource::SelectedCheckpointCertificate,
            }))
        }
        None => {
            let observed = evidence.sample.tier_epoch_activation()?;
            let completed_range = observed.completion_range()?;
            let intent = observed.intent();
            let intent_frame = exact_selected_frame(
                frames.clone(),
                observed.intent_range().start().get(),
                observed.intent_range().end_exclusive().get(),
                &intent.encode(),
            )?;
            let completed_frame = exact_selected_frame(
                frames.clone(),
                completed_range.start().get(),
                completed_range.end_exclusive().get(),
                &intent.completed().encode(),
            )?;
            let valid = intent.epoch_anchor() == anchor
                && intent.tier_epoch_start() == epoch
                && intent.store()
                    == checkpoint
                        .checkpoint()
                        .source()
                        .identity()
                        .store_identity()
                        .bytes()
                && selected_root.generation() == intent.candidate_root_generation()
                && root_sha256 == intent.candidate_root_sha256()
                && intent_frame.lsn_end_exclusive() <= completed_frame.lsn_start();
            valid.then_some(Some(TierAuthorization {
                intent,
                intent_frame,
                completed_frame,
                source: SelectedTierEpochCustodySource::SelectedWalPair,
            }))
        }
    }
}

/// The selected-WAL view these checks read. Admitted recovery frames are the
/// production source; it is a trait so the checks are tested on plain frames.
trait SelectedWalFrame {
    fn lsn_start(&self) -> u64;
    fn lsn_end(&self) -> u64;
    fn identity_digest(&self) -> [u8; 32];
    fn carries_payload(&self, record: &[u8]) -> bool;
}

impl SelectedWalFrame for IntegrityAdmittedRecoveryWalFrame {
    fn lsn_start(&self) -> u64 {
        IntegrityAdmittedRecoveryWalFrame::lsn_start(self)
    }
    fn lsn_end(&self) -> u64 {
        IntegrityAdmittedRecoveryWalFrame::lsn_end(self)
    }
    fn identity_digest(&self) -> [u8; 32] {
        IntegrityAdmittedRecoveryWalFrame::identity_digest(self)
    }
    fn carries_payload(&self, record: &[u8]) -> bool {
        IntegrityAdmittedRecoveryWalFrame::carries_payload(self, record)
    }
}

/// Fail closed on any selected frame that could not name a witness, including
/// frames unrelated to the selected activation interval. This is the frame
/// half of `TierEpochWalFrameWitnessV1::new`; the record half is a digest.
fn any_frame_unwitnessable<'a, F: SelectedWalFrame + 'a>(
    mut frames: impl Iterator<Item = &'a F>,
) -> bool {
    frames.any(|frame| {
        frame.lsn_start() == 0
            || frame.lsn_start() >= frame.lsn_end()
            || frame.identity_digest() == [0; 32]
    })
}

fn selected_pair_matches_certificate<'a, F: SelectedWalFrame + 'a>(
    frames: impl Iterator<Item = &'a F> + Clone,
    intent: TierEpochActivationV1,
    intent_frame: TierEpochWalFrameWitnessV1,
    completed_frame: TierEpochWalFrameWitnessV1,
    observed_intent: TierEpochActivationV1,
    observed_intent_range: (u64, u64),
    observed_completed_range: Option<(u64, u64)>,
) -> bool {
    let Some((completed_start, completed_end)) = observed_completed_range else {
        return false;
    };
    observed_intent == intent
        && exact_selected_frame(
            frames.clone(),
            observed_intent_range.0,
            observed_intent_range.1,
            &intent.encode(),
        ) == Some(intent_frame)
        && exact_selected_frame(
            frames,
            completed_start,
            completed_end,
            &intent.completed().encode(),
        ) == Some(completed_frame)
}

/// The one selected frame covering `start..end`, which must carry exactly
/// `record`. Its witness binds the record by the record's own digest; no WAL
/// frame byte is hashed.
fn exact_selected_frame<'a, F: SelectedWalFrame + 'a>(
    frames: impl Iterator<Item = &'a F>,
    start: u64,
    end: u64,
    record: &[u8],
) -> Option<TierEpochWalFrameWitnessV1> {
    let mut selected = None;
    for frame in frames {
        if frame.lsn_start() < end && start < frame.lsn_end() {
            if selected.is_some()
                || frame.lsn_start() != start
                || frame.lsn_end() != end
                || !frame.carries_payload(record)
            {
                return None;
            }
            selected = Some(frame);
        }
    }
    let frame = selected?;
    TierEpochWalFrameWitnessV1::new(
        frame.lsn_start(),
        frame.lsn_end(),
        frame.identity_digest(),
        Sha256::digest(record).into(),
    )
}

/// Any still-retained frame overlapping `witness` must be exactly the frame
/// it names: same interval, same declared identity, carrying `record`, the
/// record whose digest the checkpoint certificate binds.
fn retained_witness_agrees<'a, F: SelectedWalFrame + 'a>(
    frames: impl Iterator<Item = &'a F>,
    witness: TierEpochWalFrameWitnessV1,
    record: &[u8],
) -> bool {
    let mut found = false;
    for frame in frames {
        if frame.lsn_start() < witness.lsn_end_exclusive() && witness.lsn_start() < frame.lsn_end()
        {
            if found
                || frame.lsn_start() != witness.lsn_start()
                || frame.lsn_end() != witness.lsn_end_exclusive()
                || frame.identity_digest() != witness.identity_digest()
                || !frame.carries_payload(record)
            {
                return false;
            }
            found = true;
        }
    }
    // The selected checkpoint itself transfers custody of compacted frames.
    // Any still-retained frame must agree byte-for-byte with that witness.
    true
}

#[cfg(test)]
mod tests;
