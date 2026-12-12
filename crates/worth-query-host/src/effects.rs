//! The home effect ledger at the front door: effects a batch sent land as
//! pending rows in that batch's own commit, and a driver claims each due
//! one, sends it under its stable idempotency key, and records how it
//! ended. The ledger is the home's own state, for the trusted driver of
//! the home rather than a principal.

use worth_relational::{
    DriveReport, EffectDriver, EffectPin, EffectPosture, EffectRecord, Inbound, Receipt,
    ReconcileOutcome,
};

use crate::home::{Core, Home};
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// The home effect ledger.
pub struct HomeEffectLedger<'h> {
    core: &'h Core,
}

impl<P> Home<P> {
    /// The home effect ledger, for the home's trusted effect driver.
    pub fn effects(&self) -> HomeEffectLedger<'_> {
        HomeEffectLedger { core: &self.core }
    }
}

impl HomeEffectLedger<'_> {
    fn standalone(&self) -> Result<(), Error> {
        if self.core.rel.is_voter() {
            return Err(Error::ReplicaRole);
        }
        Ok(())
    }
    /// Sends pending effects under durable claims and reconciles uncertain
    /// and orphaned claims by key, at most `limit` total per pass.
    pub fn drive_effects(
        &self,
        driver: &dyn EffectDriver,
        limit: usize,
    ) -> Result<DriveReport, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        let report = self.core.rel.drive_effects(driver, limit)?;
        if report.dispatched != 0 || report.reconciled != 0 {
            self.core.due.notify();
        }
        Ok(report)
    }

    /// Up to `limit` pending effects this home may dispatch, in lane order.
    pub fn due_effects(&self, limit: usize) -> Result<Vec<EffectRecord>, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        self.standalone()?;
        Ok(self.core.rel.due_effects(limit)?)
    }

    /// Effect `id` as the ledger records it.
    pub fn effect(&self, id: u64) -> Result<EffectRecord, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        self.standalone()?;
        Ok(self.core.rel.effect(id)?)
    }

    /// Earliest authority-clock deadline across enabled lanes.
    pub fn next_due(&self) -> Result<Option<crate::Timestamp>, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        Ok(self.core.rel.next_due()?)
    }
    pub fn dead_letters(&self, after: Option<u64>, limit: u16) -> Result<Vec<EffectRecord>, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        self.standalone()?;
        Ok(self.core.rel.dead_letters(after, limit)?)
    }
    pub fn resume_probe(&self, id: u64, expected_generation: u64) -> Result<Receipt, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        let receipt = self.core.rel.resume_probe(id, expected_generation)?;
        self.core.due.notify();
        Ok(receipt)
    }
    /// Correlate a completion only. A lookup pin accepts only Confirmed.
    /// Capture Dispatch::pin or Probe::pin before I/O for negative evidence.
    pub fn effect_pin(&self, id: u64, key: &crate::IdempotencyKey) -> Result<EffectPin, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        Ok(self.core.rel.effect_pin(id, key)?)
    }

    /// Authenticate the provider reply before submitting the pin
    /// captured from Dispatch or Probe before I/O.
    pub fn report(
        &self,
        pin: EffectPin,
        outcome: ReconcileOutcome,
    ) -> Result<Inbound<Receipt>, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        let answer = self.core.rel.report(pin, outcome)?;
        self.core.due.notify();
        Ok(answer)
    }

    /// Which effects this home may dispatch: live unless set otherwise.
    /// An environment fork starts inert.
    pub fn effect_posture(&self) -> Result<EffectPosture, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        Ok(self.core.rel.effect_posture()?)
    }

    /// Sets which effects this home may dispatch, durably: opting a fork in
    /// to dispatch, or holding the home's effects back. An effect the
    /// posture does not admit is never due.
    pub fn set_effect_posture(&self, posture: EffectPosture) -> Result<Receipt, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        let receipt = self.core.rel.set_effect_posture(posture)?;
        self.core.due.notify();
        Ok(receipt)
    }
}
