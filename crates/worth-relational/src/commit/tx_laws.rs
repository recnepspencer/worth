//! What a transaction's transition decides for it: the registry row its
//! operation fixed when it began, read by every spine law the transaction
//! passes through, and the whole-branch reconcile that row may demand.

use super::tx::Tx;
use crate::constraints::{check_stage, reconcile_by_law, FloorCheck};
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

    /// Rebuild from the current authored prefix on every checked stage.
    pub(crate) fn check(&mut self) -> Result<(), Error> {
        self.follow_written_edges()?;
        let changes = self.rows.changes()?;
        let edits = self.floor_edits()?;
        let preview = match &self.previewer {
            Some(observes) if !edits.is_empty() => Some((observes, self.candidate_rows(&changes)?)),
            _ => None,
        };
        let floors = FloorCheck::Draft {
            base: &self.indexes,
            edits,
            probes: self.probes.get_mut(),
            preview,
        };
        check_stage(
            &self.schema,
            &mut self.rows,
            &changes,
            self.transition.laws(),
            floors,
            self.previewer.as_ref(),
        )
    }

    /// Runs the whole-branch check this transaction's transition demands
    /// of rows carrying the rule-set stamp `carried` (a merge's source, or
    /// the branch's own), and stamps the commit reconciled when it ran.
    pub(crate) fn reconcile(&mut self, carried: InvariantSetDigest) -> Result<(), Error> {
        let schema = self.schema.clone();
        if !self
            .transition
            .laws()
            .reconcile
            .required(carried.covers(schema.invariant_digest()))
        {
            return Ok(());
        }
        let edits = self.floor_edits()?;
        let floors = FloorCheck::Draft {
            base: &self.indexes,
            edits,
            probes: self.probes.get_mut(),
            preview: None,
        };
        let rows = (&mut self.rows, &mut self.home);
        if reconcile_by_law(self.transition, carried, &schema, rows, floors)? {
            self.reconciles = true;
        }
        Ok(())
    }
}
