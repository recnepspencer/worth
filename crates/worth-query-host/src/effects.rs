//! The home effect ledger at the front door: effects a batch sent land as
//! pending rows in that batch's own commit, and a driver claims each due
//! one, sends it under its stable idempotency key, and records how it
//! ended. The ledger is the home's own state, for the trusted driver of
//! the home rather than a principal.

use worth_relational::{
    DriveReport, DriverOutcome, EffectClaim, EffectDriver, EffectPosture, EffectRecord, Inbound,
    Receipt, ReconcileOutcome,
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
    /// Sends pending effects under durable claims and reconciles uncertain
    /// and orphaned claims by key, at most `limit` of each per pass.
    pub fn drive_effects(
        &self,
        driver: &dyn EffectDriver,
        limit: usize,
    ) -> Result<DriveReport, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        Ok(self.core.rel.drive_effects(driver, limit)?)
    }

    /// Up to `limit` pending effects this home may dispatch, oldest first.
    pub fn due_effects(&self, limit: usize) -> Result<Vec<EffectRecord>, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        Ok(self.core.rel.due_effects(limit)?)
    }

    /// Dispatch or reconcile a bounded ledger slice. Return the next scan
    /// position, or None at the end. Never resend an ambiguous operation.
    pub fn drive(
        &self,
        driver: &dyn EffectDriver,
        start: u64,
        limit: usize,
    ) -> Result<Option<u64>, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        Ok(self.core.rel.drive_effect_batch(driver, start, limit)?)
    }

    /// Effect `id` as the ledger records it.
    pub fn effect(&self, id: u64) -> Result<EffectRecord, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        Ok(self.core.rel.effect(id)?)
    }

    /// Claims effect `id` for this process; returns once the claim is
    /// durable, so sending it may begin.
    pub fn claim_effect(&self, id: u64) -> Result<EffectClaim, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        Ok(self.core.rel.claim_effect(id)?)
    }

    /// Records that the effect `claim` sent completed.
    pub fn complete_effect(&self, claim: EffectClaim) -> Result<Receipt, Error> {
        self.settle_effect(claim, DriverOutcome::Completed)
    }

    /// Records the provider's `outcome` for the effect `claim` sent.
    pub fn settle_effect(
        &self,
        claim: EffectClaim,
        outcome: DriverOutcome,
    ) -> Result<Receipt, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        Ok(self.core.rel.settle_effect(claim, outcome)?)
    }

    /// Records what the provider answered when asked, by the effect's
    /// stable idempotency key, what became of effect `id`: `Confirmed`
    /// completes it, `ProvenNotExecuted` returns it to pending so it may be
    /// sent again, and `StillUncertain` keeps (or puts) it in `Uncertain`,
    /// so an ambiguous answer never resends it. A report contradicting a
    /// settled state is answered, never written.
    pub fn reconcile_effect(
        &self,
        id: u64,
        outcome: ReconcileOutcome,
    ) -> Result<Inbound<Receipt>, Error> {
        self.core.admit(FrontDoorOp::Effects)?;
        let pin = self.core.rel.effect_pin(id)?;
        let answer = self.core.rel.complete_effect(pin, outcome)?;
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
