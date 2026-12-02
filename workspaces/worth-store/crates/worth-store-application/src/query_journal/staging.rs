//! Query journal frames staged to ride in the Home's next WAL member.
//!
//! A staged frame keeps its Store ticket. Observing the same frame answers
//! the ticket's real fate, publishing the Home's stage first when the ticket
//! still waits; a frame proven to have had no effect stays until Query
//! acknowledges that proof.
use super::*;
use sha2::{Digest, Sha256};

pub(super) struct StagedFrame {
    position: u64,
    digest: [u8; 32],
    ticket: OrderedJournalStagedTicket,
}

impl ApplicationQueryJournal {
    fn staged(&self) -> std::sync::MutexGuard<'_, Vec<StagedFrame>> {
        self.staged
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Stages the frame at `position`. `false` when the journal cannot stage
    /// it now; the caller publishes it instead.
    pub(crate) fn stage(
        &self,
        request: &ExecutionRequest<'_, '_>,
        position: u64,
        bytes: &[u8],
    ) -> bool {
        self.try_stage(request, position, bytes).is_some()
    }

    fn try_stage(
        &self,
        request: &ExecutionRequest<'_, '_>,
        position: u64,
        bytes: &[u8],
    ) -> Option<()> {
        let serving = self.serving.upgrade()?;
        // A frame already published or retained by the ordinary task keeps it.
        if self
            .publication
            .try_lock()
            .ok()?
            .as_ref()
            .is_some_and(|task| !task.committed())
        {
            return None;
        }
        let milliseconds = crate::deadline::milliseconds(request, 120_000).ok()?;
        let publication = OrderedJournalPublication::new(
            position,
            bytes.to_vec(),
            crate::open::physical_admission::placement(),
            PhysicalMutationDeadline::after_milliseconds(milliseconds)?,
        );
        let ticket = journal(&serving, self.name).ok()?.stage(publication).ok()?;
        self.staged().push(StagedFrame {
            position,
            digest: Sha256::digest(bytes).into(),
            ticket,
        });
        Some(())
    }

    /// `false` only while the frame at `position` waits in the Home's stage.
    pub(crate) fn staged_settled(&self, position: u64, bytes: &[u8]) -> bool {
        let digest: [u8; 32] = Sha256::digest(bytes).into();
        !self.staged().iter().any(|frame| {
            frame.position == position
                && frame.digest == digest
                && frame.ticket.fate() == OrderedJournalStagedFate::Staged
        })
    }

    /// `true` only when the frame at `position` was staged and its ticket
    /// holds the real receipt of that exact entry.
    pub(crate) fn staged_committed(&self, position: u64, bytes: &[u8]) -> bool {
        let digest: [u8; 32] = Sha256::digest(bytes).into();
        self.staged().iter().any(|frame| {
            frame.position == position
                && frame.digest == digest
                && matches!(
                    frame.ticket.fate(),
                    OrderedJournalStagedFate::Committed(entry)
                        if entry.position() == position && entry.payload_sha256() == digest
                )
        })
    }

    /// The real fate of a staged frame; `None` for a frame never staged.
    pub(super) fn observe_staged(
        &self,
        position: u64,
        bytes: &[u8],
    ) -> Option<QueryJournalPublicationOutcome> {
        use QueryJournalPublicationOutcome as Outcome;
        let digest: [u8; 32] = Sha256::digest(bytes).into();
        let ticket = self
            .staged()
            .iter()
            .find(|frame| frame.position == position && frame.digest == digest)
            .map(|frame| frame.ticket.clone())?;
        let fate = match self.serving.upgrade() {
            Some(serving) => ticket.settle(&serving),
            None => ticket.fate(),
        };
        let retire = |staged: &mut Vec<StagedFrame>| {
            staged.retain(|frame| !(frame.position == position && frame.digest == digest));
        };
        Some(match fate {
            OrderedJournalStagedFate::Staged => Outcome::Pending,
            OrderedJournalStagedFate::Committed(entry)
                if entry.position() == position && entry.payload_sha256() == digest =>
            {
                retire(&mut self.staged());
                Outcome::Committed { position, digest }
            }
            OrderedJournalStagedFate::ProvenNoEffect | OrderedJournalStagedFate::Withdrawn => {
                Outcome::ProvenNoEffect { position, digest }
            }
            _ => {
                retire(&mut self.staged());
                Outcome::Unresolved
            }
        })
    }

    /// Releases a staged frame Query acknowledged as having had no effect.
    pub(super) fn acknowledge_staged_no_effect(&self, position: u64, digest: [u8; 32]) -> bool {
        let mut staged = self.staged();
        let before = staged.len();
        staged.retain(|frame| {
            !(frame.position == position
                && frame.digest == digest
                && matches!(
                    frame.ticket.fate(),
                    OrderedJournalStagedFate::ProvenNoEffect | OrderedJournalStagedFate::Withdrawn
                ))
        });
        staged.len() != before
    }

    /// Publishes every staged entry of the Home now.
    pub(crate) fn publish_staged(&self) {
        if let Some(serving) = self.serving.upgrade() {
            serving.flush_staged_journal_entries(None);
        }
    }

    /// Whether a staged frame still waits for publication.
    pub(super) fn staged_pending(&self) -> bool {
        self.staged()
            .iter()
            .any(|frame| frame.ticket.fate() == OrderedJournalStagedFate::Staged)
    }
}
