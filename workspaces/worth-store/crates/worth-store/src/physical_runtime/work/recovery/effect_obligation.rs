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
pub(in crate::physical_runtime) struct PreparedPhysicalEffect<'journal> {
    artifact: ArtifactTreeFile,
    record: PreparedObligationRecord,
    stream: Option<PreparedCheckpointStream<'journal>>,
}

struct PreparedCheckpointStream<'journal> {
    streams: MutexGuard<'journal, BTreeMap<u64, ArtifactTreeFile>>,
    role: CheckpointStreamRole,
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
    ) -> Result<PreparedPhysicalEffect<'_>, ()> {
        let artifact = self
            .directory
            .file(&format!(
                "effect-{:016x}-{:016x}-{:016x}.pending",
                identity.runtime().get(),
                identity.generation().lifecycle().get(),
                identity.operation().get(),
            ))
            .map_err(|_| ())?;
        // Keep the stream record live from coverage admission through effect
        // settlement. Unrelated effects never acquire the checkpoint lock.
        let stream = matches!(target, PhysicalWorkRecoveryTarget::Checkpoint { .. }).then(|| {
            let streams = self.streams();
            let role = CheckpointStreamRole::of(target, |sequence| streams.contains_key(&sequence));
            PreparedCheckpointStream { streams, role }
        });
        let record = encode_record(identity, operation, target, payload_digest);
        let record = match journaling(operation, target, exposure) {
            _ if stream.as_ref().is_some_and(|stream| stream.role.covered()) => {
                PreparedObligationRecord::Covered
            }
            PhysicalEffectJournaling::OnlyIfRetained => PreparedObligationRecord::Deferred(record),
            PhysicalEffectJournaling::BeforeEffect => {
                self.persist(media, &artifact, &record)?;
                PreparedObligationRecord::Durable
            }
        };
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
        mut prepared: PreparedPhysicalEffect<'_>,
    ) -> Result<(), ()> {
        let role = prepared.stream.as_ref().map(|stream| stream.role);
        if let Some(CheckpointStreamRole::Opens { sequence }) = role {
            let stream = prepared
                .stream
                .as_mut()
                .expect("stream opening holds its lock");
            stream.streams.insert(sequence, prepared.artifact);
            return Ok(());
        }
        let retired = self.retire_own(media, &prepared);
        if let Some(CheckpointStreamRole::Closes { sequence, .. }) = role {
            let stream = prepared
                .stream
                .as_mut()
                .expect("stream closure holds its lock");
            if let Some(record) = stream.streams.remove(&sequence) {
                retired?;
                self.retire(media, &record)?;
            }
        }
        retired
    }

    /// A refused creation never opened a stream. Other denied steps leave
    /// their stream available to retry or remove.
    pub(in crate::physical_runtime) fn abandon(
        &self,
        media: &QualifiedFilesystemMedia,
        prepared: PreparedPhysicalEffect<'_>,
    ) -> Result<(), ()> {
        self.retire_own(media, &prepared)
    }

    /// Ends live coverage on an indeterminate step while preserving the
    /// stream's durable creation record for recovery inspection.
    pub(in crate::physical_runtime) fn retain(
        &self,
        media: &QualifiedFilesystemMedia,
        mut prepared: PreparedPhysicalEffect<'_>,
    ) -> Result<(), ()> {
        if let Some(stream) = &mut prepared.stream {
            if let Some(sequence) = stream.role.open_sequence() {
                stream.streams.remove(&sequence);
            }
        }
        match prepared.record {
            PreparedObligationRecord::Deferred(record) => {
                self.persist(media, &prepared.artifact, &record)
            }
            PreparedObligationRecord::Durable | PreparedObligationRecord::Covered => Ok(()),
        }
    }

    fn retire_own(
        &self,
        media: &QualifiedFilesystemMedia,
        prepared: &PreparedPhysicalEffect<'_>,
    ) -> Result<(), ()> {
        let PreparedObligationRecord::Durable = prepared.record else {
            return Ok(());
        };
        self.retire(media, &prepared.artifact)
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

    #[cfg(test)]
    pub(super) fn live_stream_count(&self) -> usize {
        self.streams().len()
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
