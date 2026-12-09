//! Keyed, exactly-once runs: a client retrying one request under one
//! idempotency key commits it at most once, and learns which of the six
//! outcomes its call met.

use worth_id::{BranchId, EntityId};
use worth_relational::{KeyedOutcome, KeyedRun};

use super::Write;
use crate::home::Core;
use crate::Error;

/// Runs `write` under `run`'s key as `principal` on `branch`, with the
/// program's invariants and the host's commit record.
pub(crate) fn run_with_key<P, R>(
    core: &Core,
    target: (BranchId, EntityId),
    run: KeyedRun,
    mut write: impl FnMut(&mut Write<'_, P>) -> Result<R, Error>,
) -> Result<KeyedOutcome<R>, Error> {
    core.admit()?;
    let (branch, principal) = target;
    let mut refused = None;
    let outcome = core.rel.run_with_key(run, |tx| {
        let parent = core.rel.branch(branch)?.head();
        super::write_in(core, tx, (branch, principal, parent), None, &mut write).map_err(|error| {
            refused = Some(error);
            worth_relational::Error::Schema("the keyed action refused")
        })
    });
    super::settle(outcome, refused)
}
