use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex, MutexGuard,
};

use worth_store_physical_backend::{
    ArtifactTreeDirectory, ArtifactTreeFile, QualifiedFilesystemMedia,
};
use worth_store_physical_format::physical_work_obligation::{
    encode_physical_work_obligation_v6, PhysicalWorkObligationV6,
    PHYSICAL_WORK_OBLIGATION_V6_RECORD_BYTES,
};

use super::{
    super::{PhysicalWorkIdentity, PhysicalWorkOperationFamily},
    checkpoint_stream::CheckpointStreamRole,
    effect_classification::{journaling, PhysicalEffectExposure, PhysicalEffectJournaling},
    format_mapping::{operation_to_format, target_to_format},
    journal_counters::PhysicalRecoveryJournalCounters,
    PhysicalWorkRecoveryTarget,
};

/// Durable recovery obligations of in-flight physical effects.
pub(in crate::physical_runtime) struct PhysicalEffectJournal {
    directory: ArtifactTreeDirectory,
    initialized: Mutex<bool>,
    records_written: AtomicU64,
    directory_barriers: AtomicU64,
    /// The creation record of each open checkpoint candidate stream, by
    /// checkpoint sequence (`checkpoint_stream`).
    streams: Mutex<BTreeMap<u64, ArtifactTreeFile>>,
}

/// One effect's recovery obligation between its dispatch and its settlement.
pub(in crate::physical_runtime) struct PreparedPhysicalEffect {
    artifact: ArtifactTreeFile,
    record: PreparedObligationRecord,
    stream: CheckpointStreamRole,
}

enum PreparedObligationRecord {
    Durable,
    Deferred([u8; PHYSICAL_WORK_OBLIGATION_V6_RECORD_BYTES]),
    /// Its open checkpoint stream's durable record covers the effect.
    Covered,
}

impl PhysicalEffectJournal {
    pub(in crate::physical_runtime) fn new(media: &QualifiedFilesystemMedia) -> Self {
        let directory = journal_directory();
        let initialized = media
            .artifact_tree()
            .directory_exists(&directory)
            .unwrap_or(false);
        Self {
            directory,
            initialized: Mutex::new(initialized),
            records_written: AtomicU64::new(0),
            directory_barriers: AtomicU64::new(0),
            streams: Mutex::new(BTreeMap::new()),
        }
    }

    pub(in crate::physical_runtime) fn prepare(
        &self,
        media: &QualifiedFilesystemMedia,
        identity: PhysicalWorkIdentity,
        operation: PhysicalWorkOperationFamily,
        target: PhysicalWorkRecoveryTarget,
        payload_digest: Option<[u8; 32]>,
        exposure: PhysicalEffectExposure,
    ) -> Result<PreparedPhysicalEffect, ()> {
        let artifact = self
            .directory
            .file(&format!(
                "effect-{:016x}-{:016x}-{:016x}.pending",
                identity.runtime().get(),
                identity.generation().lifecycle().get(),
                identity.operation().get(),
            ))
            .map_err(|_| ())?;
        let stream =
            CheckpointStreamRole::of(target, |sequence| self.streams().contains_key(&sequence));
        let record = encode_record(identity, operation, target, payload_digest);
        let record = match journaling(operation, target, exposure) {
            _ if stream.covered() => PreparedObligationRecord::Covered,
            PhysicalEffectJournaling::OnlyIfRetained => PreparedObligationRecord::Deferred(record),
            PhysicalEffectJournaling::BeforeEffect => {
                self.persist(media, &artifact, &record)?;
                PreparedObligationRecord::Durable
            }
        };
        if let CheckpointStreamRole::Opens { sequence } = stream {
            // A creation journals before its effect: the stream's record is
            // durable before any of its writes.
            self.streams().insert(sequence, artifact.clone());
        }
        Ok(PreparedPhysicalEffect {
            artifact,
            record,
            stream,
        })
    }

    /// Settles the obligation of an effect that completed: a durable record
    /// is removed and its removal synchronized. A candidate's creation keeps
    /// its record for the rest of its stream; the stream's last action
    /// retires it.
    pub(in crate::physical_runtime) fn finish(
        &self,
        media: &QualifiedFilesystemMedia,
        prepared: PreparedPhysicalEffect,
    ) -> Result<(), ()> {
        match prepared.stream {
            CheckpointStreamRole::Opens { .. } => Ok(()),
            CheckpointStreamRole::Closes { sequence, .. } => {
                self.retire_own(media, &prepared)?;
                self.close_stream(media, sequence)
            }
            CheckpointStreamRole::Covered | CheckpointStreamRole::Unrelated => {
                self.retire_own(media, &prepared)
            }
        }
    }

    /// Settles the obligation of an effect refused before it started. A
    /// refused creation never opened its stream; a refused last action
    /// leaves its stream open.
    pub(in crate::physical_runtime) fn abandon(
        &self,
        media: &QualifiedFilesystemMedia,
        prepared: PreparedPhysicalEffect,
    ) -> Result<(), ()> {
        if let CheckpointStreamRole::Opens { sequence } = prepared.stream {
            self.streams().remove(&sequence);
        }
        self.retire_own(media, &prepared)
    }

    /// Keeps the obligation of an effect whose outcome is retained for
    /// inspection, writing the deferred record of a retained flush. A failed
    /// write leaves only this runtime's fence; the caller reports it as
    /// retained without a record.
    pub(in crate::physical_runtime) fn retain(
        &self,
        media: &QualifiedFilesystemMedia,
        prepared: PreparedPhysicalEffect,
    ) -> Result<(), ()> {
        let PreparedObligationRecord::Deferred(record) = prepared.record else {
            return Ok(());
        };
        self.persist(media, &prepared.artifact, &record)
    }

    fn retire_own(
        &self,
        media: &QualifiedFilesystemMedia,
        prepared: &PreparedPhysicalEffect,
    ) -> Result<(), ()> {
        let PreparedObligationRecord::Durable = prepared.record else {
            return Ok(());
        };
        self.retire(media, &prepared.artifact)
    }

    fn close_stream(&self, media: &QualifiedFilesystemMedia, sequence: u64) -> Result<(), ()> {
        let Some(record) = self.streams().remove(&sequence) else {
            return Ok(());
        };
        self.retire(media, &record)
    }

    fn retire(
        &self,
        media: &QualifiedFilesystemMedia,
        record: &ArtifactTreeFile,
    ) -> Result<(), ()> {
        self.directory_barriers.fetch_add(1, Ordering::AcqRel);
        media
            .artifact_tree()
            .remove_file_durably(record)
            .map_err(|_| ())
    }

    fn streams(&self) -> MutexGuard<'_, BTreeMap<u64, ArtifactTreeFile>> {
        self.streams
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(in crate::physical_runtime) fn counters(&self) -> PhysicalRecoveryJournalCounters {
        PhysicalRecoveryJournalCounters::new(
            self.records_written.load(Ordering::Acquire),
            self.directory_barriers.load(Ordering::Acquire),
        )
    }

    fn persist(
        &self,
        media: &QualifiedFilesystemMedia,
        artifact: &ArtifactTreeFile,
        record: &[u8; PHYSICAL_WORK_OBLIGATION_V6_RECORD_BYTES],
    ) -> Result<(), ()> {
        self.ensure_directory(media)?;
        media
            .artifact_tree()
            .write_new_obligation_record(artifact, record)
            .map_err(|_| ())?;
        self.records_written.fetch_add(1, Ordering::AcqRel);
        self.directory_barriers.fetch_add(1, Ordering::AcqRel);
        media
            .artifact_tree()
            .synchronize_directory(&self.directory)
            .map_err(|_| ())
    }

    fn ensure_directory(&self, media: &QualifiedFilesystemMedia) -> Result<(), ()> {
        let mut initialized = self
            .initialized
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *initialized {
            return Ok(());
        }
        let tree = media.artifact_tree();
        if !tree.directory_exists(&self.directory).map_err(|_| ())? {
            tree.create_directory(&self.directory).map_err(|_| ())?;
            self.directory_barriers.fetch_add(1, Ordering::AcqRel);
            tree.synchronize_directory(&ArtifactTreeDirectory::families())
                .map_err(|_| ())?;
        }
        *initialized = true;
        Ok(())
    }
}

pub(super) fn journal_directory() -> ArtifactTreeDirectory {
    ArtifactTreeDirectory::families()
        .child("physical-work")
        .expect("portable physical-work recovery path")
}

pub(super) fn encode_record(
    identity: PhysicalWorkIdentity,
    operation: PhysicalWorkOperationFamily,
    target: PhysicalWorkRecoveryTarget,
    payload_digest: Option<[u8; 32]>,
) -> [u8; PHYSICAL_WORK_OBLIGATION_V6_RECORD_BYTES] {
    let value = PhysicalWorkObligationV6::new(
        identity.store().bytes(),
        identity.runtime().get(),
        identity.generation().lifecycle().get(),
        identity.operation().get(),
        operation_to_format(operation),
        target_to_format(target),
        payload_digest,
    )
    .expect("Store physical-work identity and target satisfy v6 format");
    encode_physical_work_obligation_v6(value)
}
