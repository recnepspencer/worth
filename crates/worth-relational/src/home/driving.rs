//! Driving effects to their providers through one admission point: only
//! an [`AdmittedDriver`] calls an [`EffectDriver`], and it asks the close
//! fence before every claim and every reconciliation, so a closing home
//! sends nothing new and asks no provider anything. A granted claim
//! drains by settlement or, when held before dispatch, by release.

use super::Home;
use crate::effects::{DriverOutcome, EffectDriver, EffectPosture, EffectRecord, EffectState};
use crate::lifecycle::{admit, DriveEffectsOp, GatePass, ReconcileEffectOp};
use crate::Error;

/// What one drive pass did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DriveReport {
    pub dispatched: usize,
    /// Provider questions, including answers superseded during the call.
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
    /// Claiming checks posture under the writer fence. Check again after
    /// the durability wait, before sending anything to the provider.
    fn dispatch(&self, pending: &EffectRecord, report: &mut DriveReport) -> Result<(), Error> {
        self.pass.recheck(&self.home.shared.admission)?;
        let granted = match self.home.claim_effect(pending.id) {
            Err(Error::EffectDispatchHeld { .. }) => return Ok(()),
            other => other?,
        };
        let allowed = self.home.may_dispatch(granted);
        if !matches!(allowed, Ok(true)) {
            self.home.finish_claim(granted, None)?;
            return allowed.map(drop);
        }
        let intent = &pending.intent;
        let key = intent.key(granted.home_id());
        let outcome = self.driver.dispatch(&key, intent);
        self.home.settle_effect(granted, outcome)?;
        report.dispatched += 1;
        report.uncertain += usize::from(outcome == DriverOutcome::Uncertain);
        Ok(())
    }

    /// Check current authority and the observed attempt before the call.
    /// No writer lock crosses the provider boundary.
    fn reconcile(&self, observed: &EffectRecord, report: &mut DriveReport) -> Result<(), Error> {
        self.pass.recheck(&self.home.shared.admission)?;
        let pass = admit::<ReconcileEffectOp>(&self.home.shared.admission)?;
        let intent = &observed.intent;
        let key = {
            let root = self.home.root()?;
            if &super::effects::record(&root, observed.id)? != observed
                || !EffectPosture::of(&root.home_rows)?.admits(intent.destination)
            {
                return Ok(());
            }
            intent.key(root.home)
        };
        let outcome = self.driver.reconcile(&key);
        self.home.apply_reconciliation(&pass, observed, outcome)?;
        report.reconciled += 1;
        Ok(())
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
            admitted.dispatch(pending, &mut report)?;
            if self.effect_posture()? == EffectPosture::Inert {
                return Ok(report);
            }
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
            admitted.reconcile(uncertain, &mut report)?;
            if self.effect_posture()? == EffectPosture::Inert {
                break;
            }
        }
        Ok(report)
    }
}
