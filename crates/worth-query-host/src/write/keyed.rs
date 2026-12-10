//! Keyed, exactly-once runs: a client retrying one request under one
//! idempotency key commits it at most once, and learns which of the six
//! outcomes its call met. An executed run is journaled like a batch.

use worth_id::{BranchId, EntityId};
use worth_relational::{KeyedOutcome, KeyedRun};

use super::Write;
use crate::diagnostics::TransactionKind;
use crate::home::Core;
use crate::journal;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// Runs `write` under `run`'s key as `principal` on `branch`, with the
/// program's invariants.
pub(crate) fn run_with_key<P, R>(
    core: &Core,
    target: (BranchId, EntityId),
    run: KeyedRun,
    mut write: impl FnMut(&mut Write<'_, P>) -> Result<R, Error>,
) -> Result<KeyedOutcome<R>, Error> {
    core.admit(FrontDoorOp::KeyedRun)?;
    let (branch, principal) = target;
    let actor = (TransactionKind::Batch, principal);
    let outcome = core.rel.run_with_key(run, |tx| {
        let at = (branch, principal, tx.base_head());
        let (answer, summary) = super::write_in(core, tx, at, &mut write)?;
        journal::note(core, tx, actor, summary.as_deref())?;
        Ok::<_, Error>(answer)
    })?;
    if let KeyedOutcome::Executed(_, receipt) = &outcome {
        journal::announce(core, actor, branch, receipt)?;
    }
    Ok(outcome)
}
