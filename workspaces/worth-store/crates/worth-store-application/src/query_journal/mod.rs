//! Store-owned publication and readmission of opaque application records.
use worth_store_ordered_journal::facade::OrderedJournalName;
#[cfg(test)]
mod admission_contention;
#[cfg(test)]
mod admission_visibility;
mod checkpoint;
#[cfg(test)]
mod native_contention;
mod output_blobs;
pub use checkpoint::ApplicationJournalCheckpoints;
mod publication;
pub use output_blobs::{HomeOutputBlobs, OutputBlobDenial, StoreOutputBlob};
mod staging;
use publication::{QueryJournalNativeProgress, QueryJournalPublication};
use std::sync::{Arc, Mutex, Weak};
use worth_execution::ExecutionRequest;
use worth_store::physical_runtime::*;

mod stream;
pub use stream::QueryJournalStreamId;

/// Refusal from the Store journal, independent of the record's meaning.
#[derive(Debug)]
pub enum QueryJournalDenial {
    PrefixMismatch,
    IdentityExhausted,
    FrameTooLarge { bytes: u64, maximum: u64 },
    OwnerUnavailable,
    Unavailable,
    AdmissionRequired,
    PublicationPending,
    PublicationUnresolved,
    Execution(worth_execution::WorkCeilingDenial),
    Storage(String),
}
/// Fate of the original publication identified by its position and payload digest.
#[derive(Debug)]
pub enum QueryJournalPublicationOutcome {
    Pending,
    Committed { position: u64, digest: [u8; 32] },
    ProvenNoEffect { position: u64, digest: [u8; 32] },
    Refused(QueryJournalDenial),
    Unresolved,
}
/// One Home-issued endpoint over the original publication for an opaque stream.
///
/// Handles share the original publication and staged tickets. The endpoint
/// holds weak physical custody, so retaining it cannot keep the Home open.
pub struct ApplicationQueryJournal {
    serving: Weak<ServingPhysicalRuntime>,
    stream: QueryJournalStreamId,
    checkpoint_source: Mutex<checkpoint::CheckpointSource>,
    admitted: std::sync::atomic::AtomicBool,
    publication: Mutex<Option<Box<QueryJournalPublication>>>,
    staged: Mutex<Vec<staging::StagedFrame>>,
    stop_next_prepared: std::sync::atomic::AtomicBool,
}
impl ApplicationQueryJournal {
    pub(crate) fn new(serving: &Arc<ServingPhysicalRuntime>, stream: QueryJournalStreamId) -> Self {
        Self {
            serving: Arc::downgrade(serving),
            stream,
            checkpoint_source: Mutex::new(checkpoint::CheckpointSource::Empty),
            admitted: std::sync::atomic::AtomicBool::new(false),
            publication: Mutex::new(None),
            staged: Mutex::new(Vec::new()),
            stop_next_prepared: std::sync::atomic::AtomicBool::new(false),
        }
    }
    pub(crate) fn with_checkpoint_source(
        mut self,
        source: crate::checkpoint::SelectedHomeSource,
    ) -> Self {
        self.checkpoint_source = Mutex::new(checkpoint::CheckpointSource::Selected(source));
        self
    }

    /// Compare the owner's reconstructed prefix with the current durable head.
    pub fn admit_prefix(
        &self,
        position: u64,
        digest: [u8; 32],
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryJournalDenial> {
        let head = self.read_journal(request, |journal| journal.head().map_err(storage))?;
        if head.map_or(0, |entry| entry.position()) != position
            || head.is_some_and(|entry| entry.payload_sha256() != digest)
        {
            return Err(QueryJournalDenial::PrefixMismatch);
        }
        Ok(())
    }
    /// Verify and record the prefix reconstructed by the stream's owner.
    pub fn readmit_prefix(
        &self,
        position: u64,
        digest: [u8; 32],
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryJournalDenial> {
        self.admit_prefix(position, digest, request)?;
        self.admitted
            .store(true, std::sync::atomic::Ordering::Release);
        self.release_checkpoint_source();
        Ok(())
    }

    pub(crate) fn require_readmitted(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryJournalDenial> {
        self.require_admitted(
            self.admitted.load(std::sync::atomic::Ordering::Acquire),
            request,
        )
    }

    pub(crate) fn require_admitted(
        &self,
        admitted: bool,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<(), QueryJournalDenial> {
        request.consult().map_err(QueryJournalDenial::Execution)?;
        // Admission reads the durable head: what is staged publishes first.
        if self.staged_pending() {
            if let Some(serving) = self.serving.upgrade() {
                serving.flush_staged_journal_entries(None);
            }
            if self.staged_pending() {
                return Err(QueryJournalDenial::PublicationPending);
            }
        }
        if self
            .publication
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|task| !task.committed())
        {
            return Err(QueryJournalDenial::PublicationPending);
        }
        let head = self.read_journal(request, |journal| {
            let head = journal.head().map_err(storage)?;
            let position = head.map_or(0, |entry| entry.position());
            let next = position
                .checked_add(1)
                .ok_or(QueryJournalDenial::IdentityExhausted)?;
            match journal.resolve(next, [0; 32]).map_err(storage)? {
                OrderedJournalResolution::NotCommitted { head: actual } if actual == position => {
                    Ok(head)
                }
                OrderedJournalResolution::Unresolved => {
                    Err(QueryJournalDenial::PublicationUnresolved)
                }
                OrderedJournalResolution::NotCommitted { .. }
                | OrderedJournalResolution::Committed(_)
                | OrderedJournalResolution::Conflict(_) => Err(QueryJournalDenial::PrefixMismatch),
            }
        })?;
        if !admitted && head.is_some() {
            return Err(QueryJournalDenial::AdmissionRequired);
        }
        Ok(())
    }
    /// Read one bounded frame. Absence proves the unwritten successor of the durable head.
    pub fn read_frame(
        &self,
        request: &ExecutionRequest<'_, '_>,
        position: u64,
        maximum: u64,
    ) -> Result<Option<Vec<u8>>, QueryJournalDenial> {
        request.consult().map_err(QueryJournalDenial::Execution)?;
        self.read_journal(request, |journal| {
            let head = journal
                .head()
                .map_err(storage)?
                .map_or(0, |row| row.position());
            if position > head {
                // `None` proves only the unwritten successor of the durable head.
                if position.checked_sub(1) != Some(head) {
                    return Err(QueryJournalDenial::PrefixMismatch);
                }
                return match journal.resolve(position, [0; 32]).map_err(storage)? {
                    OrderedJournalResolution::NotCommitted { head: actual } if actual == head => {
                        Ok(None)
                    }
                    OrderedJournalResolution::Unresolved => {
                        Err(QueryJournalDenial::PublicationUnresolved)
                    }
                    OrderedJournalResolution::NotCommitted { .. }
                    | OrderedJournalResolution::Committed(_)
                    | OrderedJournalResolution::Conflict(_) => {
                        Err(QueryJournalDenial::PrefixMismatch)
                    }
                };
            }
            journal
                .read(position, maximum)
                .map(|payload| Some(payload.into_bytes()))
                .map_err(|cause| match cause {
                    OrderedJournalReadFailure::LimitExceeded { payload_bytes } => {
                        QueryJournalDenial::FrameTooLarge {
                            bytes: payload_bytes,
                            maximum,
                        }
                    }
                    cause => storage(cause),
                })
        })
    }
    fn read_journal<T>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        read: impl FnOnce(&OrderedJournal<'_>) -> Result<T, QueryJournalDenial>,
    ) -> Result<T, QueryJournalDenial> {
        let serving = self
            .serving
            .upgrade()
            .ok_or(QueryJournalDenial::OwnerUnavailable)?;
        let journal = journal(&serving, self.stream.durable_name())?;
        let mut read = Some(read);
        let mut run = |_: Option<&worth_execution::ExecutionResourceLease<'_>>| {
            request
                .run_native_with_checkpoint(|_| {
                    read.take().expect("one original read invocation")(&journal)
                })
                .map(|(result, _)| result)
                .map_err(QueryJournalDenial::Execution)?
        };
        if request.is_leased() {
            request
                .in_scope(&mut run)
                .map_err(QueryJournalDenial::Execution)?
        } else {
            run(None)
        }
    }
    /// Drive or observe the original publication of these bytes at this position.
    pub fn advance(
        &self,
        request: &ExecutionRequest<'_, '_>,
        position: u64,
        bytes: &[u8],
    ) -> QueryJournalPublicationOutcome {
        use QueryJournalPublicationOutcome as Outcome;
        if let Some(staged) = self.observe_staged(position, bytes) {
            return staged;
        }
        let Some(serving) = self.serving.upgrade() else {
            return Outcome::Refused(QueryJournalDenial::OwnerUnavailable);
        };
        let mut slot = match self.publication.try_lock() {
            Ok(slot) => slot,
            Err(std::sync::TryLockError::Poisoned(cause)) => cause.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Outcome::Pending,
        };
        if slot
            .as_ref()
            .is_some_and(|task| !task.matches_payload(position, bytes))
        {
            if !slot.as_ref().is_some_and(|task| task.committed()) {
                return Outcome::Refused(QueryJournalDenial::PublicationPending);
            }
            *slot = None;
        }
        if slot.is_none() {
            match QueryJournalPublication::prepare(
                &serving,
                self.stream.durable_name(),
                position,
                bytes,
                request,
            ) {
                Ok(task) => *slot = Some(Box::new(task)),
                Err(cause) => return Outcome::Refused(cause),
            }
            if self
                .stop_next_prepared
                .swap(false, std::sync::atomic::Ordering::AcqRel)
            {
                slot.as_mut()
                    .expect("actual original task was prepared")
                    .stop_before_start_for_test();
            }
        }
        match slot
            .as_mut()
            .expect("same original task retained")
            .advance(&serving, request)
        {
            QueryJournalNativeProgress::Pending => Outcome::Pending,
            QueryJournalNativeProgress::Committed { position, digest } => {
                Outcome::Committed { position, digest }
            }
            QueryJournalNativeProgress::ProvenNoEffect { position, digest } => {
                Outcome::ProvenNoEffect { position, digest }
            }
            QueryJournalNativeProgress::Refused(cause) => Outcome::Refused(cause),
            QueryJournalNativeProgress::Unresolved => Outcome::Unresolved,
        }
    }
    /// Release the original publication after observing its exact no-effect outcome.
    pub fn acknowledge_no_effect(
        &self,
        position: u64,
        digest: [u8; 32],
    ) -> Result<(), QueryJournalDenial> {
        if self.acknowledge_staged_no_effect(position, digest) {
            return Ok(());
        }
        let mut slot = match self.publication.try_lock() {
            Ok(slot) => slot,
            Err(std::sync::TryLockError::Poisoned(cause)) => cause.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                return Err(QueryJournalDenial::PublicationPending)
            }
        };
        let task = slot.as_ref().ok_or(QueryJournalDenial::PrefixMismatch)?;
        if !task.matches_subject(position, digest) {
            return Err(QueryJournalDenial::PrefixMismatch);
        }
        if !task.no_effect() {
            return Err(QueryJournalDenial::PublicationPending);
        }
        *slot = None;
        Ok(())
    }
    #[doc(hidden)]
    pub fn stop_next_prepared_publication_for_test(&self) {
        self.stop_next_prepared
            .store(true, std::sync::atomic::Ordering::Release);
    }
}
fn journal<'a>(
    serving: &'a ServingPhysicalRuntime,
    name: &str,
) -> Result<OrderedJournal<'a>, QueryJournalDenial> {
    serving
        .ordered_journal(
            OrderedJournalName::new(name).expect("closed Store-owned Query journal name"),
        )
        .map_err(storage)
}
fn storage(cause: impl std::fmt::Debug) -> QueryJournalDenial {
    QueryJournalDenial::Storage(format!("{cause:?}"))
}
