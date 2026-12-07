//! How a queued member's entries reach their positions: a bundle names
//! every position itself, while a tail append receives its position from
//! the leader planning its cohort under the held Home journal writer.
//!
//! Each cohort assigns afresh: a tail append deferred to the next cohort
//! gives its assignment back and is assigned against that cohort's heads,
//! so a deferral never turns into a position conflict.
use super::super::bundle::plan::BatchPlanner;
use super::*;

type Entries = Vec<(OrderedJournalName, OrderedJournalPublication)>;

/// A queued member's entries before its cohort positions them.
pub(in crate::physical_runtime::ordered_journal) enum QueuedEntries {
    /// Entries at the positions their caller named.
    Positioned(Entries),
    /// One entry appended at its journal's tail.
    AtTail(OrderedJournalName, OrderedJournalTailAppend),
}

/// Who chose the positions of a member's entries in this cohort.
pub(super) enum EntryPositioning {
    Caller,
    Leader,
}

impl Default for QueuedEntries {
    fn default() -> Self {
        Self::Positioned(Vec::new())
    }
}

impl QueuedEntries {
    /// Every journal the member touches, for per-journal FIFO deferral.
    pub(super) fn journals(&self) -> Vec<OrderedJournalName> {
        match self {
            Self::Positioned(entries) => entries.iter().map(|(journal, _)| *journal).collect(),
            Self::AtTail(journal, _) => vec![*journal],
        }
    }

    /// Positions the member's entries against the batch the members before
    /// it built. A tail append that cannot read its journal's head is
    /// refused before any effect.
    #[expect(
        clippy::result_large_err,
        reason = "Preserves journal failures for member settlement"
    )]
    pub(super) fn position_in(
        self,
        planner: &BatchPlanner<'_>,
    ) -> Result<(EntryPositioning, Entries), Failure> {
        match self {
            Self::Positioned(entries) => Ok((EntryPositioning::Caller, entries)),
            Self::AtTail(journal, append) => {
                let unreadable = |failure| Failure::Journal {
                    journal,
                    failure: OrderedJournalPublicationFailure::Read(failure),
                };
                let position = planner.tail_position(journal).map_err(unreadable)?;
                let entry = (journal, append.at_position(position));
                Ok((EntryPositioning::Leader, vec![entry]))
            }
        }
    }
}

impl EntryPositioning {
    /// The member's entries as they return to the queue for the next cohort:
    /// a leader-assigned position is withdrawn, a caller's is kept.
    pub(super) fn restore_queued(self, mut entries: Entries) -> QueuedEntries {
        match self {
            Self::Caller => QueuedEntries::Positioned(entries),
            Self::Leader => {
                let (journal, publication) = entries
                    .pop()
                    .expect("a leader positions exactly one tail entry");
                QueuedEntries::AtTail(journal, publication.into_tail_append())
            }
        }
    }
}
