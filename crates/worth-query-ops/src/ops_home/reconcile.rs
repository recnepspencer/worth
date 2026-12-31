//! Invariant rollout and branch reconciliation on `OpsHome`.

use worth_home::{Receipt, Reconciled, ReconciliationStatus};
use worth_id::BranchId;
use worth_query_decl::WorthProgram;
use worth_query_host::Error;

use super::OpsHome;

impl<P: worth_query_decl::lowering::ProgramScope> OpsHome<'_, P> {
    /// Where this home's branches stand against its program's row rules.
    #[inline]
    pub fn reconciliation_status(&self) -> Result<ReconciliationStatus, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.reconciliation_status()?)
    }

    /// A [`Reconciled`] edge each time the fleet's last pending branch is reconciled or deleted.
    #[inline]
    pub fn watch_reconciliation(&self) -> Result<worth_signal::DeliveryCursor<Reconciled>, Error> {
        self.core().require_open()?;
        Ok(self.core().rel.watch_reconciliation()?)
    }

    /// Checks every row rule of the program over `branch`'s head and records it reconciled.
    #[inline]
    pub fn reconcile_branch(&self, branch: BranchId) -> Result<Receipt, Error>
    where
        P: WorthProgram,
    {
        self.core().require_open()?;
        Ok(self.core().rel.reconcile_branch(branch)?)
    }
}
