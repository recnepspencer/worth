use std::{
    num::{NonZeroU32, NonZeroU64},
    path::{Path, PathBuf},
};

use worth_execution::MonotonicClock;
use worth_proof::TransitionOutcome;
use worth_store_physical_backend::FilesystemAccessPosture;
use worth_store_physical_format::{wal::WalSegmentArtifactIdentity, PersistedRecordIdentity};

use crate::physical_runtime::*;

pub(super) struct Home {
    directory: tempfile::TempDir,
    pub(super) placement: AdmittedRecordPlacementPolicy,
    format: AdmittedPhysicalRecordFormat,
}

impl Home {
    pub(super) fn new() -> Self {
        let format = AdmittedPhysicalRecordFormat::admit(
            PhysicalRecordFormatDeclaration::builder().admit().unwrap(),
        );
        let placement = PhysicalRecordPlacementPolicy::builder()
            .manifest_capacity(ManifestEntryCapacity::new(64).unwrap())
            .admit(format)
            .unwrap();
        Self {
            directory: tempfile::tempdir().unwrap(),
            placement,
            format,
        }
    }

    pub(super) fn path(&self) -> &Path {
        self.directory.path()
    }

    pub(super) fn admit(&self) -> (MediaOwnedPhysicalRuntime, PhysicalRecordInitialization) {
        self.admit_with_commit(StoreCommitDurability::default())
    }

    pub(super) fn admit_with_commit(
        &self,
        commit: StoreCommitDurability,
    ) -> (MediaOwnedPhysicalRuntime, PhysicalRecordInitialization) {
        let runtime = PhysicalStore::admit(
            PhysicalRuntimeAdmission::new(MonotonicClock::system(), self.path()).unwrap(),
        )
        .unwrap();
        let TransitionOutcome::Success(media) = runtime
            .try_admit_filesystem_media(FilesystemMediaAdmission::production(
                FilesystemAccessPosture::CoordinatedServiceAccount,
            ))
            .into_raw()
        else {
            panic!("filesystem admission must succeed")
        };
        let TransitionOutcome::Success(durability) = PhysicalDurabilityDeclaration::builder()
            .commit_durability(commit)
            .group_commit(
                GroupCommitLimit::new(NonZeroU32::new(16).unwrap()),
                GroupCommitDelay::new(NonZeroU64::new(1).unwrap()),
            )
            .wal(PhysicalWalPolicy::segmented(
                WalSegmentByteLimit::new(NonZeroU64::new(8 << 20).unwrap()),
                WalSegmentInventoryLimit::new(NonZeroU32::new(64).unwrap()),
            ))
            .idempotency(PhysicalIdempotencyPolicy::new(
                IdempotencyRetentionGenerations::new(NonZeroU64::new(16).unwrap()),
                PendingUnresolvedMutationLimit::new(NonZeroU32::new(1024).unwrap()),
                LiveIdempotencyBindingLimit::new(NonZeroU32::new(4096).unwrap()),
            ))
            .checkpoint(PhysicalCheckpointPolicy::fuzzy(
                CheckpointMemoryLimit::new(NonZeroU64::new(8 << 20).unwrap()),
                RetainedWalTailLimit::new(NonZeroU64::new(32 << 20).unwrap()),
            ))
            .admit(media.physical_durability_admission_basis().unwrap())
            .into_raw()
        else {
            panic!("durability admission must succeed")
        };
        let access = PhysicalRecordAccessPolicy::builder()
            .admit(self.format)
            .unwrap();
        (
            media,
            PhysicalRecordInitialization::new(self.format, self.placement, access, durability),
        )
    }

    pub(super) fn open(
        &self,
        mode: PhysicalOpenMode,
    ) -> Result<PhysicalOpenOutcome, RecoveryFailureReport> {
        let (media, request) = self.admit();
        PhysicalStore::open_or_recover(media, request, mode)
    }

    pub(super) fn wal(&self) -> Vec<(WalSegmentArtifactIdentity, PathBuf)> {
        let mut files: Vec<_> = std::fs::read_dir(self.path().join("families/wal"))
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    WalSegmentArtifactIdentity::parse(entry.file_name().to_str().unwrap()).unwrap(),
                    entry.path(),
                )
            })
            .collect();
        files.sort_by_key(|(identity, _)| *identity);
        files
    }

    pub(super) fn record_batch(
        &self,
        serving: &ServingPhysicalRuntime,
        seed: u8,
        count: usize,
    ) -> Vec<PersistedRecordIdentity> {
        let prepared = self.prepare_batch(serving, seed, (0..count).map(|_| payload(seed)));
        let PhysicalMutationOutcome::Completed(completed) = prepared.start().wait() else {
            panic!("record append {seed} must complete")
        };
        completed.persisted_records().to_vec()
    }

    pub(super) fn prepare_batch(
        &self,
        serving: &ServingPhysicalRuntime,
        seed: u8,
        payloads: impl IntoIterator<Item = Vec<u8>>,
    ) -> PreparedPhysicalMutation {
        let submission = serving.record_submission();
        let request = mutation_request(serving, seed);
        let batch = RecordAppendBatch::try_from_iter(payloads).unwrap();
        let outcome = submission.prepare_durable_append(batch, self.placement, request);
        prepared(outcome)
    }
}

pub(super) fn mutation_request(
    serving: &ServingPhysicalRuntime,
    seed: u8,
) -> PhysicalMutationRequest {
    let submission = serving.record_submission();
    let key = submission
        .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new([seed; 32]))
        .unwrap();
    PhysicalMutationRequest::platform_durable(
        key,
        PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
    )
}

pub(super) fn prepared(outcome: PhysicalMutationPreparationOutcome) -> PreparedPhysicalMutation {
    let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) =
        outcome.into_raw()
    else {
        panic!("the live mutation must prepare")
    };
    prepared
}

pub(super) fn append_wal_group(
    serving: &ServingPhysicalRuntime,
    members: worth_proof::NonEmpty<PreparedPhysicalMutation>,
) {
    let submission = serving.record_submission();
    let appended = match submission.append_prepared_wal_group(members) {
        PhysicalWalGroupAppendOutcome::Appended(group) => group,
        PhysicalWalGroupAppendOutcome::NotAdmitted { cause, .. } => {
            panic!("group denied: {cause:?}")
        }
        _ => panic!("the WAL group must append"),
    };
    assert!(matches!(
        submission.synchronize_appended_wal_group(appended),
        PhysicalWalGroupBarrierOutcome::Durable(_),
    ));
}

pub(super) struct Selection([(PathBuf, Option<Vec<u8>>); 3]);

impl Selection {
    pub(super) fn capture(home: &Home) -> Self {
        let directory = home.path().join("families/records");
        Self(
            [
                "bootstrap.catalog",
                "root-current.selector",
                "root-previous.selector",
            ]
            .map(|name| {
                let path = directory.join(name);
                let bytes = match std::fs::read(&path) {
                    Ok(bytes) => Some(bytes),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                    Err(error) => panic!("could not read selector or catalog: {error}"),
                };
                (path, bytes)
            }),
        )
    }

    pub(super) fn restore(self) {
        for (path, bytes) in self.0 {
            if let Some(bytes) = bytes {
                std::fs::write(path, bytes).unwrap();
            } else if path.exists() {
                std::fs::remove_file(path).unwrap();
            }
        }
    }
}

pub(super) fn payload(seed: u8) -> Vec<u8> {
    vec![seed; 96]
}

pub(super) fn read_record(
    runtime: &ServingPhysicalRuntime,
    record: PersistedRecordIdentity,
) -> Vec<u8> {
    let reader = runtime.records().unwrap();
    let mut session = reader
        .open(
            PhysicalRecordId::from_persisted(record),
            RecordReadLimits::new(RecordByteLimit::new(256 * 1024).unwrap()),
        )
        .unwrap();
    let mut output = Vec::new();
    let mut buffer = [0; 128];
    loop {
        let count = session.read_next(&mut buffer).unwrap();
        if count == 0 {
            return output;
        }
        output.extend_from_slice(&buffer[..count]);
    }
}

pub(super) fn record_frame(
    runtime: &ServingPhysicalRuntime,
    record: PersistedRecordIdentity,
) -> worth_store_physical_format::RecordFrameCoordinate {
    runtime
        .records()
        .unwrap()
        .open(
            PhysicalRecordId::from_persisted(record),
            RecordReadLimits::new(RecordByteLimit::new(256 * 1024).unwrap()),
        )
        .unwrap()
        .next_chunk()
        .unwrap()
        .unwrap()
        .basis()
        .frame_coordinate()
}

/// Capture every artifact and directory under the admitted lease, so a
/// refusal test also detects replacement, deletion and namespace changes.
pub(super) fn artifact_snapshot(
    home: &Path,
) -> std::collections::BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn visit(
        root: &Path,
        directory: &Path,
        paths: &mut std::collections::BTreeMap<PathBuf, Option<Vec<u8>>>,
    ) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap().to_path_buf();
            if entry.file_type().unwrap().is_dir() {
                paths.insert(relative, None);
                visit(root, &path, paths);
            } else {
                paths.insert(relative, Some(std::fs::read(path).unwrap()));
            }
        }
    }
    let mut paths = std::collections::BTreeMap::new();
    for family in ["families", "staging"] {
        visit(home, &home.join(family), &mut paths);
    }
    paths
}
