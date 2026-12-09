//! Program transitions: one authorized, atomic migration commit on a
//! branch, made only by a principal holding the home's declared
//! transition ability on it, and never rebased.

use worth_id::{BranchId, EntityId};
use worth_relational::Receipt;

use super::Write;
use crate::diagnostics::TransactionKind;
use crate::home::Home;
use crate::journal;
use crate::Error;

impl<P> Home<P> {
    /// Runs `migrate` as one program-transition commit on `branch` as
    /// `principal`. Refused unless the home was configured with
    /// [`HomeConfig::program_transitions`](crate::HomeConfig::program_transitions)
    /// and `principal` holds that ability on `branch`.
    pub fn with_program_transition<R>(
        &self,
        principal: EntityId,
        branch: BranchId,
        migrate: impl FnOnce(&mut Write<'_, P>) -> Result<R, Error>,
    ) -> Result<(R, Receipt), Error> {
        let core = &self.core;
        core.admit()?;
        let actor = (TransactionKind::ProgramTransition, principal);
        let mut refused = None;
        let outcome = core.rel.with_program_transition(principal, branch, |tx| {
            let at = (branch, principal, tx.base_head());
            let written = super::write_in(core, tx, at, migrate).and_then(|(answer, summary)| {
                journal::note(core, tx, actor, summary.as_deref())?;
                Ok(answer)
            });
            written.map_err(|error| {
                refused = Some(error);
                worth_relational::Error::Schema("the program transition refused")
            })
        });
        let (answer, receipt) = super::settle(outcome, refused)?;
        journal::announce(core, actor, branch, &receipt)?;
        Ok((answer, receipt))
    }
}
