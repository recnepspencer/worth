use super::{
    families::{
        checkpoint::read_checkpoint, physical_work::read_physical_work, wal::read_wal_segment,
    },
    unknown_artifact::{relative_path, unknown_artifact},
    BoundedMediaWalk, OfflineArtifactDuplicateEvidence, OfflineArtifactObservation,
    OfflineIntegrityOutcome as Outcome, OfflineUnknownPhysicalReason,
};
use std::path::Path;
use worth_foundational::{
    PhysicalArtifactFamily as Family, PhysicalArtifactGeneration, PhysicalArtifactIdentity,
    PhysicalByteRange,
};
use worth_store_physical_format::integrity_declarations::families::WAL_FRAME_V1_HEADER_BYTES;
use worth_store_physical_format::integrity_declarations::{
    families::PHYSICAL_WORK_OBLIGATION_V6_RECORD_BYTES,
    wal_payloads::PhysicalRecordFormatDeclaration,
};

mod checkpoint_evidence;
use super::families::root_manifest::OfflineRootManifestFacts;
pub(crate) use checkpoint_evidence::SelectedCheckpointEvidence;

pub(crate) struct ObservedJournals {
    pub(crate) artifacts: Vec<OfflineArtifactObservation>,
    pub(crate) checkpoint: SelectedCheckpointEvidence,
}

pub(crate) fn observe_journals(
    root: &Path,
    store: Option<[u8; 16]>,
    walk: &mut BoundedMediaWalk,
    retirements: &mut super::retirement_evidence::RetirementEvidence,
    selected_root: Option<&OfflineRootManifestFacts>,
) -> ObservedJournals {
    let mut observations = Vec::new();
    let format =
        selected_root.and_then(|root| PhysicalRecordFormatDeclaration::decode(root.format).ok());
    if walk.exhausted_reason().is_some() {
        return ObservedJournals {
            artifacts: observations,
            checkpoint: SelectedCheckpointEvidence::Unavailable(Outcome::Indeterminate(
                walk.exhausted_reason().expect("checked exhaustion"),
            )),
        };
    }
    let pending = root.join("families/physical-work");
    if let Ok(scan) = walk.scan_directory(&pending, 2) {
        for path in scan.entries {
            let Some(identity) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(pending_identity)
            else {
                observations.push(unknown_artifact(root, &path, 3, walk));
                continue;
            };
            let relative = relative_path(root, &path);
            let outcome = match walk.acquire(&path, 3) {
                Err(outcome) => outcome,
                Ok(acquired) if acquired.is_alias() => {
                    observations.push(alias(
                        root,
                        &path,
                        acquired.physical_alias_of.as_ref().unwrap(),
                        Family::PhysicalWorkObligation,
                        format!(
                            "operation:{:016x}:{:016x}:{:016x}",
                            identity.0, identity.1, identity.2
                        ),
                        Some(identity.1),
                        PHYSICAL_WORK_OBLIGATION_V6_RECORD_BYTES as u64,
                    ));
                    continue;
                }
                Ok(acquired) => match store {
                    Some(store) => {
                        read_physical_work(&acquired.bytes, store, identity, walk.counters_mut())
                            .map_or_else(|outcome| outcome, |()| Outcome::Intact)
                    }
                    None => {
                        Outcome::Unknown(OfflineUnknownPhysicalReason::StoreIdentityUnavailable)
                    }
                },
            };
            walk.record_outcome(&outcome);
            observations.push(project(
                &relative,
                Family::PhysicalWorkObligation,
                format!(
                    "operation:{:016x}:{:016x}:{:016x}",
                    identity.0, identity.1, identity.2
                ),
                Some(identity.1),
                0,
                PHYSICAL_WORK_OBLIGATION_V6_RECORD_BYTES as u64,
                outcome,
            ));
        }
    }
    let wal = root.join("families/wal");
    if let Ok(scan) = walk.scan_directory(&wal, 2) {
        let mut wal_coverage = super::wal_coverage::WalCoverage::new(scan.incomplete_reason);
        for path in scan.entries {
            let Some((segment, generation)) = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(wal_identity)
            else {
                observations.push(unknown_artifact(root, &path, 3, walk));
                continue;
            };
            let relative = relative_path(root, &path);
            match walk.acquire(&path, 3) {
                Err(outcome) => {
                    wal_coverage.unresolved(&outcome);
                    walk.record_outcome(&outcome);
                    observations.push(project(
                        &relative,
                        Family::WalFrame,
                        format!("wal:{segment}:{generation}:0"),
                        Some(generation),
                        0,
                        0,
                        outcome,
                    ));
                }
                Ok(acquired) if acquired.is_alias() => {
                    wal_coverage.unresolved(&Outcome::Unknown(
                        OfflineUnknownPhysicalReason::PhysicalAliasNotReinspected,
                    ));
                    observations.push(alias(
                        root,
                        &path,
                        acquired.physical_alias_of.as_ref().unwrap(),
                        Family::WalFrame,
                        format!("wal:{segment}:{generation}:0"),
                        Some(generation),
                        acquired.byte_length as u64,
                    ));
                }
                Ok(acquired) => {
                    let maximum = walk.maximum_entries();
                    let frames = read_wal_segment(
                        &acquired.bytes,
                        segment,
                        generation,
                        maximum,
                        walk.counters_mut(),
                    );
                    for frame in frames {
                        if let Some((start, end)) = frame.lsn {
                            wal_coverage.admit(segment, generation, start, end);
                            // A `WRSTWAL1` frame is its fixed header then its
                            // payload; there is no footer.
                            let begin = frame.offset as usize + WAL_FRAME_V1_HEADER_BYTES;
                            let payload_end = (frame.offset + frame.length) as usize;
                            retirements.observe(
                                (start, end),
                                store,
                                format,
                                &acquired.bytes[begin..payload_end],
                            );
                        } else {
                            wal_coverage.unresolved(&frame.outcome);
                        }
                        walk.record_outcome(&frame.outcome);
                        observations.push(project(
                            &relative,
                            Family::WalFrame,
                            format!("wal:{segment}:{generation}:{}", frame.offset),
                            Some(generation),
                            frame.offset,
                            frame.length,
                            frame.outcome,
                        ));
                    }
                }
            }
        }
        observations.extend(wal_coverage.finish(walk));
    }
    let checkpoint = root.join("families/checkpoint.current");
    let checkpoint_evidence = if checkpoint.try_exists().unwrap_or(true) {
        observe_checkpoint(
            root,
            &checkpoint,
            store,
            None,
            walk,
            &mut observations,
            selected_root,
        )
    } else {
        SelectedCheckpointEvidence::Absent
    };
    let staging = root.join("staging");
    if let Ok(scan) = walk.scan_directory(&staging, 1) {
        for path in scan.entries {
            let sequence = path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix("checkpoint-")?.strip_suffix(".candidate"))
                .and_then(hex_word);
            if let Some(sequence) = sequence {
                observe_checkpoint(
                    root,
                    &path,
                    store,
                    Some(sequence),
                    walk,
                    &mut observations,
                    None,
                );
            }
        }
    }
    ObservedJournals {
        artifacts: observations,
        checkpoint: checkpoint_evidence,
    }
}

fn observe_checkpoint(
    root: &Path,
    path: &Path,
    store: Option<[u8; 16]>,
    sequence: Option<u64>,
    walk: &mut BoundedMediaWalk,
    observations: &mut Vec<OfflineArtifactObservation>,
    selected_root: Option<&OfflineRootManifestFacts>,
) -> SelectedCheckpointEvidence {
    let relative = relative_path(root, path);
    let acquired = walk.acquire(path, 2);
    match (acquired, store) {
        (Ok(acquired), _) if acquired.is_alias() => {
            observations.push(alias(
                root,
                path,
                acquired.physical_alias_of.as_ref().unwrap(),
                Family::CheckpointStreamHeader,
                format!("checkpoint-candidate:{}", sequence.unwrap_or(0)),
                sequence,
                acquired.byte_length as u64,
            ));
            SelectedCheckpointEvidence::Unavailable(Outcome::Unknown(
                OfflineUnknownPhysicalReason::PhysicalAliasNotReinspected,
            ))
        }
        (Err(outcome), _) => {
            walk.record_outcome(&outcome);
            observations.push(project(
                &relative,
                Family::CheckpointStreamHeader,
                "checkpoint-header".into(),
                sequence,
                0,
                0,
                outcome.clone(),
            ));
            SelectedCheckpointEvidence::Unavailable(outcome)
        }
        (Ok(acquired), None) => {
            let outcome = Outcome::Unknown(OfflineUnknownPhysicalReason::StoreIdentityUnavailable);
            observations.push(project(
                &relative,
                Family::CheckpointStreamHeader,
                "checkpoint-header".into(),
                sequence,
                0,
                acquired.byte_length as u64,
                outcome.clone(),
            ));
            SelectedCheckpointEvidence::Unavailable(outcome)
        }
        (Ok(acquired), Some(store)) => {
            let maximum = walk.maximum_entries();
            let mut stream = read_checkpoint(
                &acquired.bytes,
                store,
                sequence,
                maximum,
                walk.counters_mut(),
            );
            let evidence = checkpoint_evidence::validate(root, selected_root, &stream, walk);
            if sequence.is_none() {
                checkpoint_evidence::localize_dependency_failure(&mut stream, &evidence);
            }
            for record in stream.records {
                walk.record_outcome(&record.outcome);
                observations.push(project(
                    &relative,
                    record.family,
                    format!(
                        "checkpoint:{}:{}:{}",
                        record.sequence.unwrap_or(0),
                        record.kind,
                        record.offset
                    ),
                    record.sequence,
                    record.offset,
                    record.length,
                    record.outcome,
                ));
            }
            evidence
        }
    }
}

fn alias(
    root: &Path,
    path: &Path,
    first: &Path,
    family: Family,
    identity: String,
    generation: Option<u64>,
    length: u64,
) -> OfflineArtifactObservation {
    project(
        &relative_path(root, path),
        family,
        identity,
        generation,
        0,
        length,
        Outcome::Unknown(OfflineUnknownPhysicalReason::PhysicalAliasNotReinspected),
    )
    .with_duplicate(OfflineArtifactDuplicateEvidence::PhysicalAlias {
        first_path: relative_path(root, first).into(),
    })
}

fn pending_identity(name: &str) -> Option<(u64, u64, u64)> {
    let parts: Vec<_> = name
        .strip_prefix("effect-")?
        .strip_suffix(".pending")?
        .split('-')
        .collect();
    if parts.len() != 3 {
        return None;
    }
    Some((
        hex_word(parts[0])?,
        hex_word(parts[1])?,
        hex_word(parts[2])?,
    ))
}
fn hex_word(word: &str) -> Option<u64> {
    let value = u64::from_str_radix(word, 16).ok()?;
    (value != 0 && format!("{value:016x}") == word).then_some(value)
}
fn wal_identity(name: &str) -> Option<(u64, u64)> {
    let (segment, generation) = name
        .strip_prefix("segment-")?
        .strip_suffix(".wal")?
        .split_once("-generation-")?;
    let segment: u64 = segment.parse().ok()?;
    let generation: u64 = generation.parse().ok()?;
    (segment != 0
        && generation != 0
        && format!("segment-{segment}-generation-{generation}.wal") == name)
        .then_some((segment, generation))
}
fn project(
    path: &str,
    family: Family,
    identity: String,
    generation: Option<u64>,
    offset: u64,
    length: u64,
    outcome: Outcome,
) -> OfflineArtifactObservation {
    OfflineArtifactObservation::new(
        path,
        family.into(),
        PhysicalArtifactIdentity::new(identity).unwrap(),
        generation
            .and_then(PhysicalArtifactGeneration::encoded)
            .unwrap_or(PhysicalArtifactGeneration::NotEncoded),
        PhysicalByteRange::new(offset, length).ok(),
        outcome,
    )
}
