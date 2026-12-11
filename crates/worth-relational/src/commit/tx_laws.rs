//! What a transaction's transition decides for it: the registry row its
//! operation fixed when it began, read by every spine law the transaction
//! passes through, and the whole-branch reconcile that row may demand.

use super::tx::Tx;
use crate::constraints::reconcile_by_law;
use crate::lifecycle::Transition;
use crate::schema::InvariantSetDigest;
use crate::Error;

impl Tx {
    /// The transition this transaction makes.
    pub(crate) fn transition(&self) -> Transition {
        self.transition
    }

    /// Whether the commit checked every row rule over the whole branch, and
    /// so stamps the program's rule set even with no writes.
    pub(crate) fn reconciles(&self) -> bool {
        self.reconciles
    }

    /// Runs the whole-branch check this transaction's transition demands
    /// of rows carrying the rule-set stamp `carried` (a merge's source, or
    /// the branch's own), and stamps the commit reconciled when it ran.
    pub(crate) fn reconcile(&mut self, carried: InvariantSetDigest) -> Result<(), Error> {
        let schema = self.schema.clone();
        let rows = (&mut self.rows, &mut self.home);
        if reconcile_by_law(self.transition, carried, &schema, rows)? {
            self.reconciles = true;
        }
        Ok(())
    }
}
