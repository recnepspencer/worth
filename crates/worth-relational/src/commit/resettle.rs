//! Settling an action's writes again on a newer head. Settlement reads rows
//! the author may not see, so a commit that crossed only those reads is no
//! conflict of the author's: the action never runs twice for it.
use std::sync::Arc;

use super::fence::{check_retirement_clock, validate};
use super::probes::probes_hold;
use super::{DbRoot, SnapshotPin, SnapshotPins, Tx};
use crate::git::BranchRef;
use crate::lifecycle::Transition;
use crate::Error;

impl Tx {
    /// The action's own reads and writes, kept before sealing adds what
    /// settlement read. `None` where no output settles rows across owners,
    /// or where the action may not land on another head than its own.
    pub fn keep_authored(&self) -> Result<Option<Self>, Error> {
        if !self.schema.has_witnessed_rows()
            || self.transition != Transition::Commit
            || self.head_fenced()
            || self.reconciles
        {
            return Ok(None);
        }
        let pin = self.held.1.clone();
        self.over(self.base.clone(), self.reference, pin).map(Some)
    }

    /// The kept action over the head `base` holds, ready to be sealed there.
    /// Refused unless everything the action itself read is as it read it.
    pub fn on_newer_head(
        &self,
        base: Arc<DbRoot>,
        pins: &Arc<SnapshotPins>,
    ) -> Result<Self, Error> {
        let reference = *base.reference(self.branch)?;
        let head = base.graph.get(reference.head)?;
        let rewound = reference.rewinds != self.reference.rewinds;
        validate(self.rows.reads(), &head.snapshot.rows, rewound)?;
        validate(self.home.reads(), &base.home_rows, false)?;
        self.catalog.hold(&base.branches)?;
        self.grant_reads.hold(&base)?;
        probes_hold(
            &self.schema,
            &self.probes.borrow(),
            &head.snapshot.indexes,
            &head.snapshot.rows,
            &base.home_rows,
            None,
        )?;
        if reference.clock != self.reference.clock {
            let changes = self.rows.changes()?;
            let writes = changes.iter().map(|c| (&c.key, c.after.as_ref()));
            check_retirement_clock(self.branch, writes, self.commit_clock()?)?;
        }
        let pin = pins.retain(Some(reference.head), Some(base.clone()))?;
        self.over(base, reference, pin)
    }

    fn over(
        &self,
        base: Arc<DbRoot>,
        reference: BranchRef,
        pin: Arc<SnapshotPin>,
    ) -> Result<Self, Error> {
        let mut tx = Self::start(
            self.schema.clone(),
            base,
            (self.branch, reference),
            self.authority,
            (self.transition, self.rehearsing.reopened()),
            (self.held.0.snapshot(), pin),
        )?;
        tx.carry(self)?;
        tx.rows = self.rows.onto(tx.rows.base().clone());
        tx.home = self.home.onto(tx.home.base().clone());
        tx.effects.clone_from(&self.effects);
        tx.blobs.inputs.clone_from(&self.blobs.inputs);
        tx.delegated.clone_from(&self.delegated);
        tx.undo_group = self.undo_group;
        tx.audits = self.audits;
        tx.stages = self.stages;
        (tx.observations.spends).clone_from(&self.observations.spends);
        Ok(tx)
    }
}
