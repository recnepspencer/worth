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
        let submission = serving.record_submission();
        let key = submission
            .issue_idempotency_key(PhysicalMutationIdempotencyMaterial::new([seed; 32]))
            .unwrap();
        let request = PhysicalMutationRequest::platform_durable(
            key,
            PhysicalMutationDeadline::after_milliseconds(30_000).unwrap(),
        );
        let batch = RecordAppendBatch::try_from_iter((0..count).map(|_| payload(seed))).unwrap();
        let TransitionOutcome::Success(PhysicalMutationPreparationSuccess::Prepared(prepared)) =
            submission
                .prepare_durable_append(batch, self.placement, request)
                .into_raw()
        else {
            panic!("record append {seed} must prepare")
        };
        let PhysicalMutationOutcome::Completed(completed) = prepared.start().wait() else {
            panic!("record append {seed} must complete")
        };
        completed.persisted_records().to_vec()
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
            RecordReadLimits::new(RecordByteLimit::new(1024).unwrap()),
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
