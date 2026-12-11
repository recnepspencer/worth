//! Driving effects to their providers through one admission point: only
//! an [`AdmittedDriver`] calls an [`EffectDriver`], and it asks the close
//! fence before every claim and every reconciliation, so a closing home
//! sends nothing new and asks no provider anything. A claim granted is
//! dispatched and settled at once, so it drains.

use super::Home;
use crate::effects::{
    DriverOutcome, EffectDriver, EffectIntent, EffectPosture, EffectRecord, EffectState,
};
use crate::lifecycle::{admit, DriveEffectsOp, GatePass};
use crate::Error;

/// What one drive pass did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DriveReport {
    pub dispatched: usize,
    pub reconciled: usize,
    pub uncertain: usize,
}

/// A driver this home admitted to call; its calls are the only ones.
struct AdmittedDriver<'a> {
    home: &'a Home,
    driver: &'a dyn EffectDriver,
    pass: GatePass<DriveEffectsOp>,
}

impl AdmittedDriver<'_> {
    /// Claims effect `id` and sends it under the claim, refused once the
    /// home began closing.
    fn dispatch(&self, id: u64, intent: &EffectIntent) -> Result<DriverOutcome, Error> {
        self.pass.recheck(&self.home.shared.admission)?;
        let granted = self.home.claim_effect(id)?;
        let outcome = self
            .driver
            .dispatch(&intent.key(self.home.root()?.home), intent);
        self.home.settle_effect(granted, outcome)?;
        Ok(outcome)
    }

    /// Asks the provider what became of effect `id`, refused once the
    /// home began closing, before the provider is asked.
    fn reconcile(&self, id: u64, intent: &EffectIntent) -> Result<(), Error> {
        self.pass.recheck(&self.home.shared.admission)?;
        let outcome = self.driver.reconcile(&intent.key(self.home.root()?.home));
        self.home.reconcile_effect(id, outcome).map(drop)
    }
}

fn due<'a>(
    ledger: &'a [EffectRecord],
    posture: &'a EffectPosture,
    limit: usize,
) -> impl Iterator<Item = &'a EffectRecord> {
    ledger
        .iter()
        .filter(|record| record.dispatchable && record.state == EffectState::Pending)
        .filter(|record| posture.admits(record.intent.destination))
        .take(limit)
}

impl Home {
    /// Pending, dispatchable effects admitted by the posture at the same root.
    pub fn due_effects(&self, limit: usize) -> Result<Vec<EffectRecord>, Error> {
        let (ledger, posture) = self.drive_snapshot()?;
        Ok(due(&ledger, &posture, limit).cloned().collect())
    }

    fn drive_snapshot(&self) -> Result<(Vec<EffectRecord>, EffectPosture), Error> {
        let root = self.root()?;
        Ok((
            super::effects::effects_in(&root)?,
            EffectPosture::of(&root.home_rows)?,
        ))
    }

    /// Dispatches every pending effect the home's effect posture admits
    /// through `driver` (the rest stay pending) and reconciles every
    /// uncertain one it admits, and every claim a dead incarnation left in
    /// flight, at most `limit` of each. A home that began closing refuses
    /// before the next claim or provider question.
    pub fn drive_effects(
        &self,
        driver: &dyn EffectDriver,
        limit: usize,
    ) -> Result<DriveReport, Error> {
        let pass = admit::<DriveEffectsOp>(&self.shared.admission)?;
        let admitted = AdmittedDriver {
            home: self,
            driver,
            pass,
        };
        let mut report = DriveReport::default();
        let (ledger, posture) = self.drive_snapshot()?;
        for pending in due(&ledger, &posture, limit) {
            let outcome = admitted.dispatch(pending.id, &pending.intent)?;
            report.dispatched += 1;
            report.uncertain += usize::from(outcome == DriverOutcome::Uncertain);
        }
        // A claim held by a dead incarnation may or may not have been sent:
        // it is reconciled by key, never dispatched again. A provider is
        // asked only about effects this home may send: never one an
        // environment fork inherited, nor one its posture holds back.
        let live = self.root()?.incarnation;
        let orphaned = |state: EffectState| matches!(state, EffectState::InFlight { incarnation, .. } if incarnation != live);
        for uncertain in ledger
            .iter()
            .filter(|record| record.dispatchable && posture.admits(record.intent.destination))
            .filter(|record| record.state == EffectState::Uncertain || orphaned(record.state))
            .take(limit)
        {
            admitted.reconcile(uncertain.id, &uncertain.intent)?;
            report.reconciled += 1;
        }
        Ok(report)
    }
}
