//! A commit refused only for what its settlement read settles once more, on
//! the head that refused it. The action does not run again: its author may
//! not see the rows that moved, so nothing may tell of them.
use super::{
    lanes::LaneSet,
    publish::group::{FenceCheck, Submission},
    publish::CommitOutcome,
    Home,
};
use crate::Error;
use worth_relational::{ConflictReason, GatePass, GatedOp, Tx};

impl Home {
    /// `refused`, or how `kept` fared on the newer head when everything the
    /// action itself read still holds there. It holds the branch's lane from
    /// before it settles, so no commit can cross its reads again.
    pub(super) fn settle_again<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        kept: Option<Tx>,
        refused: CommitOutcome,
    ) -> CommitOutcome {
        let (
            Some(kept),
            CommitOutcome::ProvenNoEffect(Error::Conflict(
                ConflictReason::ReadSetChanged | ConflictReason::WriteWrite,
            )),
        ) = (kept, &refused)
        else {
            return refused;
        };
        let Ok(lanes) = self.lanes(&[kept.branch()]) else {
            return refused;
        };
        let newer = (self.root()).and_then(|root| kept.on_newer_head(root, &self.shared.pins));
        let Ok(mut tx) = newer else {
            self.release_lanes(lanes, Vec::new());
            return refused;
        };
        if let Err(error) = self.check_seal(&mut tx, None) {
            self.release_lanes(lanes, Vec::new());
            return CommitOutcome::ProvenNoEffect(error);
        }
        self.seal_and_submit(pass, tx, (None, FenceCheck::Ordinary), Some(lanes))
    }

    /// Publishes `action` under `lanes`, and releases them once it is shown.
    pub(super) fn publish_under<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        lanes: LaneSet,
        action: Submission,
    ) -> CommitOutcome {
        let mut wakes = Vec::new();
        let outcome = self.publish_submission(pass, &lanes, action, &mut wakes);
        self.release_lanes(lanes, wakes);
        outcome
    }
}
