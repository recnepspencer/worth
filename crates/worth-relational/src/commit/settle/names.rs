//! Settling the names a stage boundary, or the settlement's end, leaves
//! pending. Names settle first with every row that left still held: they
//! may wake the very producer that claims or splits one. Only the boundary
//! those wakes leave sweeps the rows no producer may still claim, and
//! retires their names.

use super::wakes::Wakes;
use super::{OrderedReady, Stages, Tx};
use crate::commit::emissions::{witnessed, Boundary, Pending};
use crate::derived::wave::Visible;
use crate::kernel::{after_close, CloseStep};
use crate::schema::Schema;
use crate::Error;

impl Stages<'_> {
    /// Finish closed groups before selecting another wave. Provisional
    /// names can wake donors, so ingest those changes before sweeping.
    pub(super) fn settle_boundary(
        &mut self,
        tx: &mut Tx,
        (schema, preview): (&Schema, Option<&Visible<'_>>),
        names: &mut Pending,
        wakes: &mut Wakes,
        ready: &mut OrderedReady,
        published: bool,
    ) -> Result<(), Error> {
        let Some(boundary) = names.boundary(
            (tx, self.work),
            &self.state,
            &self.materialized.1,
            (&ready.busy, &ready.writers),
            &mut ready.visits,
        )?
        else {
            if !published {
                wakes.before(false);
                wakes.pass(false)?;
            }
            return Ok(());
        };
        wakes.before(names.settles(&boundary));
        self.advance(tx, |tx, s| names.close(tx, &boundary.provisional(), s.work))?;
        wakes.observe(self);
        self.ingest_ready(ready, schema, preview)?;
        if let Some(boundary) = names.boundary(
            (tx, self.work),
            &self.state,
            &self.materialized.1,
            (&ready.busy, &ready.writers),
            &mut ready.visits,
        )? {
            // An imported link can precede the group that places its endpoint.
            self.advance(tx, |tx, _| names.sweep(tx, &boundary))?;
            self.advance(tx, |tx, s| names.close(tx, &boundary, s.work))?;
            wakes.observe(self);
            self.ingest_ready(ready, schema, preview)?;
        }
        wakes.pass(published)
    }

    /// Settles every name left once nothing is pending. Answers `None` once
    /// all have settled and nothing is pending again, otherwise whether the
    /// names settled woke a reader.
    pub(super) fn settle_last(
        &mut self,
        tx: &mut Tx,
        names: &mut Pending,
        wakes: &mut Wakes,
    ) -> Result<Option<bool>, Error> {
        if std::mem::take(&mut self.state.unowned_rows)
            && self.advance(tx, |tx, s| s.reconcile_ownership(tx, names))?
        {
            return Ok(Some(false));
        }
        let last = Boundary::default();
        wakes.before(names.settles(&last));
        self.advance(tx, |tx, s| {
            names.close(tx, &Boundary::default().provisional(), s.work)
        })?;
        if after_close(true, self.pending(tx)?, names.has_unclaimed()) == CloseStep::Resume {
            return Ok(Some(true));
        }
        let sweep = |tx: &mut Tx, names: &mut Pending| {
            names.sweep(tx, &last)?;
            tx.detach_unplaced()
        };
        self.advance(tx, |tx, _| sweep(tx, names))?;
        if self.pending(tx)? {
            return Ok(Some(false));
        }
        self.advance(tx, |tx, s| names.close(tx, &last, s.work))?;
        // A frozen set waiting for a ranked claim can first withdraw
        // rows in this close. Sweep those links before declaring idle.
        match after_close(false, self.pending(tx)?, names.has_unclaimed()) {
            CloseStep::Done => Ok(None),
            CloseStep::Resume => Ok(Some(true)),
            CloseStep::Sweep => {
                self.advance(tx, |tx, _| sweep(tx, names))?;
                Ok(self.pending(tx)?.then_some(true))
            }
        }
    }

    /// Compares what rebuilt keyed children emit with the rows their
    /// subjects own, once every one of them has settled.
    fn reconcile_ownership(&self, tx: &mut Tx, names: &mut Pending) -> Result<(), Error> {
        let schema = tx.schema.clone();
        for (target, _) in self.state.all_targets() {
            let decl = schema.numbered(target.0)?;
            if !target.is_child()
                && decl.has_children()
                && let Some(rows) = self.state.child_rows(target)?
            {
                witnessed::retire_unowned(tx, decl, target.1, &rows, names)?;
            }
        }
        Ok(())
    }
}
