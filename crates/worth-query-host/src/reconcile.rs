//! Invariant rollout at the front door: where the home's branches stand
//! against its program's row rules, a watch told when the last pending one
//! is reconciled, and reconciling one branch. A branch is pending when its
//! head was last checked against another program's rules; the home's
//! [`RolloutPosture`](crate::RolloutPosture) decides how it is treated
//! meanwhile. All of it is the trusted fleet operator's, not a principal's.

use worth_home::{Receipt, Reconciled, ReconciliationStatus};
use worth_id::BranchId;

use crate::home::Home;
use crate::Error;

impl<P> Home<P> {
    /// Where this home's branches stand against its program's row rules.
    #[inline]
    pub fn reconciliation_status(&self) -> Result<ReconciliationStatus, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.reconciliation_status()?)
    }

    /// A [`Reconciled`] edge each time the fleet's last pending
    /// branch is reconciled or deleted.
    #[inline]
    pub fn watch_reconciliation(&self) -> Result<worth_signal::DeliveryCursor<Reconciled>, Error> {
        self.core.require_open()?;
        Ok(self.core.rel.watch_reconciliation()?)
    }

    /// Checks every row rule of the program over `branch`'s head and, when
    /// all hold, records the branch reconciled as one commit; refused with
    /// the first broken rule. A reconciled branch publishes nothing.
    #[inline]
    pub fn reconcile_branch(&self, branch: BranchId) -> Result<Receipt, Error>
    where
        P: worth_query_decl::WorthProgram,
    {
        self.core.require_open()?;
        Ok(self.core.rel.reconcile_branch(branch)?)
    }
}
