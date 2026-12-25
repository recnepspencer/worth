//! Commit accounts use the same trusted Home clock for actions and movements.
use worth_id::{BranchId, EntityId};
use worth_relational::{CommitMeta, Tx};

use crate::home::Core;
/// Notes the account of the commit `tx` makes for `actor`.
pub(crate) fn note(
    core: &Core,
    tx: &mut Tx,
    actor: EntityId,
    summary: Option<String>,
) -> Result<(), worth_relational::Error> {
    tx.note(CommitMeta::new(
        actor,
        core.rel.clock()?,
        summary.unwrap_or_default(),
    ))
}

impl Core {
    /// Announces a published movement of `branch` by `actor` on the
    /// transaction feed.
    pub(crate) fn announce(
        &self,
        (kind, actor): (crate::diagnostics::TransactionKind, EntityId),
        branch: BranchId,
        receipt: &worth_home::Receipt,
    ) {
        use std::panic::{catch_unwind, AssertUnwindSafe};
        let event = crate::diagnostics::TransactionEvent {
            kind,
            branch,
            commit: receipt.commit(),
            actor: Some(actor),
            lsn: receipt.lsn(),
        };
        // Diagnostics cannot revoke a published receipt.
        drop(catch_unwind(AssertUnwindSafe(|| {
            if let Ok(mut log) = self.transactions.lock() {
                log.publish(event);
            }
        })));
    }
}
