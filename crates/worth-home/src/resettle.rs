//! A commit refused only for what its settlement read settles again, on the
//! head that refused it. The action does not run again: its author may not
//! see the rows that moved, so nothing may tell of them.
use std::sync::Arc;

use super::{publish::group::FenceCheck, publish::CommitOutcome, Home};
use crate::Error;
use worth_relational::{ConflictReason, GatePass, GatedOp, Tx};

impl Home {
    /// `outcome`, or how `kept` fared on a newer head when everything the
    /// action itself read still holds there. Each turn settles without a lane
    /// and is refused only where another commit landed meanwhile, so some
    /// writer always advances.
    pub(super) fn settle_again<Op: GatedOp>(
        &self,
        pass: &GatePass<Op>,
        kept: Option<Tx>,
        mut outcome: CommitOutcome,
    ) -> CommitOutcome {
        let Some(kept) = kept else {
            return outcome;
        };
        let mut settled_on = kept.opening_root().clone();
        while let CommitOutcome::ProvenNoEffect(Error::Conflict(
            ConflictReason::ReadSetChanged | ConflictReason::WriteWrite,
        )) = &outcome
        {
            let Ok(root) = self.root() else {
                break;
            };
            // Nothing landed since: settling again would be refused alike.
            if Arc::ptr_eq(&root, &settled_on) {
                break;
            }
            settled_on = root.clone();
            let Ok(mut tx) = kept.on_newer_head(root, &self.shared.pins) else {
                break;
            };
            if let Err(error) = self.check_seal(&mut tx, None) {
                return CommitOutcome::ProvenNoEffect(error);
            }
            outcome = self.seal_and_submit(pass, tx, (None, FenceCheck::Ordinary));
        }
        outcome
    }
}
