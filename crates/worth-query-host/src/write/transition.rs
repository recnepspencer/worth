//! Program transitions: one authorized, atomic migration commit on a
//! branch, made only by a principal holding the home's declared
//! transition ability on it, and never rebased.

use worth_id::{BranchId, EntityId};
use worth_relational::Receipt;

use super::Write;
use crate::diagnostics::{TransactionEvent, TransactionKind};
use crate::home::{Core, Home};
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
        let parent = core.rel.branch(branch)?.head();
        let mut refused = None;
        let outcome = core.rel.with_program_transition(principal, branch, |tx| {
            super::write_in(core, tx, (branch, principal, parent), None, migrate).map_err(|error| {
                refused = Some(error);
                worth_relational::Error::Schema("the program transition refused")
            })
        });
        let (answer, receipt) = super::settle(outcome, refused)?;
        published(core, branch, principal, &receipt)?;
        Ok((answer, receipt))
    }
}

fn published(
    core: &Core,
    branch: BranchId,
    principal: EntityId,
    receipt: &Receipt,
) -> Result<(), Error> {
    let event = TransactionEvent {
        kind: TransactionKind::ProgramTransition,
        branch,
        commit: receipt.commit(),
        actor: Some(principal),
        lsn: receipt.lsn(),
    };
    core.transactions.lock()?.publish(event);
    Ok(())
}
