//! One recovery obligation per Store checkpoint candidate stream.
//!
//! Recovery adjudicates a checkpoint obligation by its sequence alone: every
//! action of candidate `selected + 1` is settled by the removed residue, and
//! every action of the selected checkpoint but a removal by its durable
//! publication (`checkpoint_obligation` in the recovery runtime). The record
//! of the candidate's creation therefore stands for each later write of the
//! same stream. It stays durable from before the candidate exists until the
//! stream ends, and the appends, the candidate flush and the publication
//! write no record of their own. Before, every append journaled, flushed and
//! durably retired its own record: about seventy obligation files per close.
//!
//! The stream ends when its publication is namespace durable or its
//! candidate is removed; only then is the creation record retired. A removal
//! keeps its own record, since recovery retains a removal of the checkpoint
//! it selected.
use super::PhysicalCheckpointRecoveryAction;
use super::PhysicalWorkRecoveryTarget;

/// How one effect relates to the obligation of its checkpoint stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CheckpointStreamRole {
    /// Not a checkpoint action, or one whose stream is not open.
    Unrelated,
    /// The candidate's creation: its record opens stream `sequence`.
    Opens { sequence: u64 },
    /// A write of an open stream, covered by the stream's record.
    Covered { sequence: u64 },
    /// The stream's last action. The namespace flush is covered by the
    /// stream's record; a removal keeps its own.
    Closes { sequence: u64, own_record: bool },
}

impl CheckpointStreamRole {
    /// The role of `target`, given whether stream `sequence` is open.
    pub(super) fn of(target: PhysicalWorkRecoveryTarget, open: impl FnOnce(u64) -> bool) -> Self {
        use PhysicalCheckpointRecoveryAction as Action;
        let PhysicalWorkRecoveryTarget::Checkpoint { sequence, action } = target else {
            return Self::Unrelated;
        };
        // A creation for a stream already open journals for itself and never
        // replaces the open stream's record.
        match (action, open(sequence)) {
            (Action::CreateCandidate { .. }, false) => Self::Opens { sequence },
            (Action::CreateCandidate { .. }, true) | (_, false) => Self::Unrelated,
            (
                Action::AppendCandidate { .. }
                | Action::SynchronizeCandidate
                | Action::PublishCandidate,
                true,
            ) => Self::Covered { sequence },
            (Action::SynchronizeNamespace, true) => Self::Closes {
                sequence,
                own_record: false,
            },
            (Action::RemoveCandidate, true) => Self::Closes {
                sequence,
                own_record: true,
            },
        }
    }

    pub(super) const fn open_sequence(self) -> Option<u64> {
        match self {
            Self::Covered { sequence } | Self::Closes { sequence, .. } => Some(sequence),
            Self::Unrelated | Self::Opens { .. } => None,
        }
    }

    /// Whether the effect writes no record of its own.
    pub(super) const fn covered(self) -> bool {
        matches!(
            self,
            Self::Covered { .. }
                | Self::Closes {
                    own_record: false,
                    ..
                }
        )
    }
}
