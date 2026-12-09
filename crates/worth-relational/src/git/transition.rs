//! The explicit branch-reference transition table. Every way a reference
//! can change is one [`Movement`], and [`transition`] is the only place a
//! reference changes.
//!
//! | movement | head | movement generation | redo tip |
//! |---|---|---|---|
//! | `UserCommit`, `Merge`, `GestureAdopt` | advances | bumps | cleared |
//! | `Undo` | to the undone group's parent | bumps | kept, or set to the head undone |
//! | `Redo` | one step toward the redo tip | bumps | consumed when reached |
//! | `SetSharing` | unchanged (refused while a gesture is open) | bumps | cleared |
//! | `MemoWrite`, `EffectLedgerMaintenance`, `PinUpdate` | unchanged | unchanged | unchanged |

use worth_id::CommitId;

use super::branch_ref::{BranchRef, Sharing};
use crate::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Movement {
    UserCommit { head: CommitId, clock: u64 },
    Merge { head: CommitId, clock: u64 },
    GestureAdopt { head: CommitId, clock: u64 },
    Undo { to: CommitId },
    Redo { to: CommitId },
    SetSharing(Sharing),
    MemoWrite,
    EffectLedgerMaintenance,
    PinUpdate,
}

impl Movement {
    /// Whether the movement touches only home or memo slices.
    pub fn is_home_only(self) -> bool {
        matches!(
            self,
            Self::MemoWrite | Self::EffectLedgerMaintenance | Self::PinUpdate
        )
    }
}

/// The reference after `movement`, or why it may not happen.
pub fn transition(reference: &BranchRef, movement: Movement) -> Result<BranchRef, Error> {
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
        }
        Movement::Redo { to } => {
            let tip = reference.redo_tip.ok_or(Error::NothingToRedo)?;
            next.head = to;
            next.redo_tip = (to != tip).then_some(tip);
            next.movement_generation += 1;
            next.rewinds += 1;
        }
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
