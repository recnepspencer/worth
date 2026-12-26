//! The explicit branch-reference transition table. Every way a reference
//! can change is one [`Movement`], and [`transition`] is the only place a
//! reference changes.
//!
//! | movement | head | movement generation | redo tip |
//! |---|---|---|---|
//! | `UserCommit`, `Merge`, `GestureAdopt` | advances | bumps | cleared |
//! | `Undo` | to the undone group's parent | bumps | kept, or set to the head undone |
//! | `Redo` | one step toward the redo tip | bumps | consumed when reached |
//! | `UpdateGestureLink` | unchanged | unchanged | unchanged |
//! | `SetSharing` | unchanged (refused while a gesture is open) | bumps | cleared |
//! | `MemoWrite`, `EffectLedgerMaintenance`, `PinUpdate` | unchanged | unchanged | unchanged |
//!
//! A pinned reference never moves its head: every movement that would, and
//! opening a gesture that could only land by moving it, is refused. Its
//! sharing is policy over the pin, not what it holds, and still changes.

use worth_id::{BranchId, CommitId};

use super::branch_ref::{BranchRef, Sharing};
use crate::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Movement {
    UserCommit { head: CommitId, clock: u64 },
    Merge { head: CommitId, clock: u64 },
    GestureAdopt { head: CommitId, clock: u64 },
    Undo { to: CommitId },
    Redo { to: CommitId },
    UpdateGestureLink(Option<BranchId>),
    SetSharing(Sharing),
    MemoWrite,
    EffectLedgerMaintenance,
    PinUpdate,
}

impl Movement {
    /// Whether the movement changes the history a reference holds, now or
    /// by the gesture it opens.
    fn changes_history(self) -> bool {
        match self {
            Self::UserCommit { .. }
            | Self::Merge { .. }
            | Self::GestureAdopt { .. }
            | Self::Undo { .. }
            | Self::Redo { .. }
            | Self::UpdateGestureLink(Some(_)) => true,
            Self::UpdateGestureLink(None) => false,
            Self::SetSharing(_)
            | Self::MemoWrite
            | Self::EffectLedgerMaintenance
            | Self::PinUpdate => false,
        }
    }
}

/// The reference after `movement`, or why it may not happen.
pub fn transition(reference: &BranchRef, movement: Movement) -> Result<BranchRef, Error> {
    // Movement can change the head, never the execution authority of a ref.
    if super::Execution::checked(reference.id, reference.dispatches())? != reference.execution {
        return Err(Error::Corrupt("branch execution class"));
    }
    if reference.pinned && movement.changes_history() {
        return Err(Error::BranchPinned(reference.id));
    }
    let mut next = *reference;
    match movement {
        Movement::UserCommit { head, clock }
        | Movement::Merge { head, clock }
        | Movement::GestureAdopt { head, clock } => {
            next.head = head;
            next.clock = clock;
            next.movement_generation += 1;
            next.redo_tip = None;
        }
        Movement::Undo { to } => {
            next.redo_tip = Some(reference.redo_tip.unwrap_or(reference.head));
            next.head = to;
            next.movement_generation += 1;
            next.rewinds += 1;
            next.undo_rewinds += 1;
        }
        Movement::Redo { to } => {
            let tip = reference.redo_tip.ok_or(Error::NothingToRedo)?;
            next.head = to;
            next.redo_tip = (to != tip).then_some(tip);
            next.movement_generation += 1;
            next.rewinds += 1;
            next.undo_rewinds += 1;
        }
        Movement::UpdateGestureLink(gesture) => next.gesture = gesture,
        Movement::SetSharing(sharing) => {
            if let Some(gesture) = reference.gesture {
                return Err(Error::GestureActive(gesture));
            }
            next.sharing = sharing;
            next.movement_generation += 1;
            next.redo_tip = None;
        }
        Movement::MemoWrite | Movement::EffectLedgerMaintenance | Movement::PinUpdate => {}
    }
    Ok(next)
}
