//! The account a front-door commit carries: the principal it was made for,
//! the home's clock and the summary its writes gave it, written into the
//! commit itself through [`Tx::note`], so it lands, syncs and rewinds with
//! the commit and two commits racing for one head never contend over it.
//! A commit the spine builds (a merge, pick, revert or adoption) has its
//! account noted here before it publishes; the spine decides its
//! invariants as it seals.

use worth_id::{BranchId, EntityId};
use worth_relational::{CommitMeta, Tx};

use crate::home::Core;
use crate::Error;

/// Notes the account of the commit `tx` makes for `actor`.
pub(crate) fn note(
    core: &Core,
    tx: &mut Tx,
    actor: EntityId,
    summary: Option<String>,
) -> Result<(), Error> {
    let meta = CommitMeta::new(actor, core.now()?, summary.unwrap_or_default());
    Ok(tx.note(meta)?)
}

/// Notes the account of the commit a spine operation makes, inside it and
/// before it publishes. A front-door refusal is kept in `refusal` for the
/// caller to answer as it is, and the spine is told only that the
/// operation was refused.
pub(crate) fn settle_movement(
    core: &Core,
    tx: &mut worth_relational::Tx,
    actor: EntityId,
    refusal: &mut Option<Error>,
) -> Result<(), worth_relational::Error> {
    note(core, tx, actor, None).map_err(|refused| {
        if let Error::Relational(spine) = refused {
            return *spine;
        }
        *refusal = Some(refused);
        worth_relational::Error::Schema("the movement's account could not be noted")
    })
}

impl Core {
    /// Announces a published movement of `branch` by `actor` to every
    /// transaction sink. A gesture's own commits land nowhere yet: its
    /// adoption is what is announced.
    pub(crate) fn announce(
        &self,
        (kind, actor): (crate::diagnostics::TransactionKind, EntityId),
        branch: BranchId,
        receipt: &worth_relational::Receipt,
    ) -> Result<(), Error> {
        // Called unlocked, so a sink may read the home.
        let sinks = self.transactions.lock()?.sinks();
        let speculative = || (self.rel.branch(branch)).is_ok_and(|b| b.gesture_of().is_some());
        if !sinks.is_empty() && !speculative() {
            let event = crate::diagnostics::TransactionEvent {
                kind,
                branch,
                commit: receipt.commit(),
                actor: Some(actor),
                lsn: receipt.lsn(),
                at: self.now().ok(),
            };
            sinks.iter().for_each(|sink| sink(&event));
        }
        if receipt.changed() {
            self.due.notify();
        }
        Ok(())
    }
}
