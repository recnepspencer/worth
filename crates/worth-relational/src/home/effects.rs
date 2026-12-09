//! The effect ledger: claims are written at power-loss durability before
//! any network call, settled only by the current claim of the live
//! incarnation, and reconciled by idempotency key when the outcome is
//! uncertain. An environment fork inherits the ledger non-dispatchable.

use std::sync::Arc;

use worth_store::Media;

use super::checkpoint::seed;
use super::open::OpenReport;
use super::publish::Receipt;
use super::{Home, HomeConfig};
use crate::commit::{DbRoot, RootDelta};
use crate::effects::{
    check_pin, claim, effect_key, inherit, ledger_range, reconcile, report, settle, DriverOutcome,
    EffectClaim, EffectDriver, EffectPin, EffectRecord, EffectState, Inbound, ReconcileOutcome,
};
use crate::rows::LoggedWrite;
use crate::Error;

/// What one drive pass did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DriveReport {
    pub dispatched: usize,
    pub reconciled: usize,
    pub uncertain: usize,
}

fn record(root: &DbRoot, id: u64) -> Result<EffectRecord, Error> {
    let row = root
        .home_rows
        .get(&effect_key(id))?
        .ok_or(Error::UnknownEffect(id))?;
    EffectRecord::decode(row.cell())
}

fn rewrite(record: &EffectRecord) -> RootDelta {
    RootDelta::Home {
        writes: vec![LoggedWrite::authored(
            effect_key(record.id),
            Some(record.cell()),
        )],
        effects: Vec::new(),
    }
}

/// Every effect record in `root`'s ledger.
pub(super) fn effects_in(root: &DbRoot) -> Result<Vec<EffectRecord>, Error> {
    let mut records = Vec::new();
    let mut failed = None;
    root.home_rows.scan(&ledger_range(), |_, row| {
        match EffectRecord::decode(row.cell()) {
            Ok(record) => records.push(record),
            Err(error) => failed = Some(error),
        }
    })?;
    failed.map_or(Ok(records), Err)
}

impl Home {
    pub fn effects(&self) -> Result<Vec<EffectRecord>, Error> {
        effects_in(&*self.root()?)
    }

    pub fn effect(&self, id: u64) -> Result<EffectRecord, Error> {
        record(&*self.root()?, id)
    }

    /// Claims effect `id` for this process. Returns only once the claim is
    /// power-loss durable.
    pub fn claim_effect(&self, id: u64) -> Result<EffectClaim, Error> {
        let now = self.now()?.unix_micros().max(0) as u64;
        let lease = now.saturating_add(self.shared.config.effect_lease_micros);
        let mut claimed = None;
        self.publish(|root| {
            let (next, granted) = claim(record(root, id)?, root.incarnation, now, lease)?;
            claimed = Some(granted);
            Ok(Some((rewrite(&next), None)))
        })
        .into_result()?;
        claimed.ok_or(Error::Poisoned)
    }

    /// Records the provider's outcome under `claim`.
    pub fn settle_effect(
        &self,
        claim: EffectClaim,
        outcome: DriverOutcome,
    ) -> Result<Receipt, Error> {
        self.publish_drain(|root| {
            Ok(Some((
                rewrite(&settle(
                    record(root, claim.effect)?,
                    claim,
                    root.incarnation,
                    outcome,
                )?),
                None,
            )))
        })
        .into_result()
    }

    pub fn reconcile_effect(&self, id: u64, outcome: DriverOutcome) -> Result<Receipt, Error> {
        self.publish_drain(|root| {
            Ok(Some((
                rewrite(&reconcile(record(root, id)?, outcome)?),
                None,
            )))
        })
        .into_result()
    }

    /// The pin a provider report about effect `id` must carry.
    pub fn effect_pin(&self, id: u64) -> Result<EffectPin, Error> {
        let root = self.root()?;
        let record = record(&root, id)?;
        Ok(EffectPin {
            home: root.home,
            branch: record.origin,
            incarnation: record.origin_incarnation,
            effect: id,
        })
    }

    /// Records a provider's report about the effect `pin` names: a
    /// completion callback or the answer to a reconciliation poll, decided
    /// against the ledger under the writer fence.
    pub fn complete_effect(
        &self,
        pin: EffectPin,
        outcome: ReconcileOutcome,
    ) -> Result<Inbound<Receipt>, Error> {
        let mut answer = None;
        let receipt = self
            .publish_drain(|root| {
                let found = record(root, pin.effect)?;
                check_pin(&found, root.home, &pin)?;
                Ok(match report(found, outcome)? {
                    Inbound::Recorded(next) => Some((rewrite(&next), None)),
                    other => {
                        answer = Some(other);
                        None
                    }
                })
            })
            .into_result()?;
        Ok(match answer {
            Some(Inbound::AlreadyRecorded) => Inbound::AlreadyRecorded,
            Some(Inbound::RetryBeforeAcceptance) => Inbound::RetryBeforeAcceptance,
            Some(Inbound::ConflictingReport { recorded }) => {
                Inbound::ConflictingReport { recorded }
            }
            Some(Inbound::Recorded(_)) | None => Inbound::Recorded(receipt),
        })
    }

    /// Dispatches every pending effect through `driver` and reconciles
    /// every uncertain one, and every claim a dead incarnation left in
    /// flight, at most `limit` of each.
    pub fn drive_effects(
        &self,
        driver: &dyn EffectDriver,
        limit: usize,
    ) -> Result<DriveReport, Error> {
        // A closing home sends nothing and asks no provider anything; a
        // claim already in flight drains through its own report.
        self.admit()?;
        let mut report = DriveReport::default();
        let ledger = self.effects()?;
        for pending in ledger
            .iter()
            .filter(|record| record.dispatchable && record.state == EffectState::Pending)
            .take(limit)
        {
            let granted = self.claim_effect(pending.id)?;
            let outcome = driver.dispatch(&pending.intent.key(), &pending.intent);
            self.settle_effect(granted, outcome)?;
            report.dispatched += 1;
            report.uncertain += usize::from(outcome == DriverOutcome::Uncertain);
        }
        // A claim held by a dead incarnation may or may not have been sent:
        // it is reconciled by key, never dispatched again.
        let live = self.root()?.incarnation;
        let orphaned = |state: EffectState| matches!(state, EffectState::InFlight { incarnation, .. } if incarnation != live);
        for uncertain in ledger
            .iter()
            .filter(|record| {
                record.state == EffectState::Uncertain
                    || (record.dispatchable && orphaned(record.state))
            })
            .take(limit)
        {
            self.reconcile_effect(uncertain.id, driver.reconcile(&uncertain.intent.key()))?;
            report.reconciled += 1;
        }
        Ok(report)
    }

    /// A new environment seeded with this home's current root, in which
    /// every unfinished inherited effect is kept for inspection but can
    /// never be dispatched.
    pub fn environment_fork(
        &self,
        media: Arc<dyn Media>,
        config: HomeConfig,
    ) -> Result<(Home, OpenReport), Error> {
        // The writer lock keeps a checkpoint from reclaiming pages while
        // the fork copies them.
        let writer = self.writer()?;
        let mut root = (*writer.root).clone();
        let mut changes = Vec::new();
        let mut undecodable = Ok(());
        root.home_rows.scan(&ledger_range(), |key, row| {
            match EffectRecord::decode(row.cell()) {
                Ok(record) => changes.push(crate::rows::RowChange {
                    key: *key,
                    before: Some(row.clone()),
                    after: Some(inherit(record).cell()),
                    phase: crate::rows::AUTHORED,
                }),
                Err(error) => undecodable = Err(error),
            }
        })?;
        undecodable?;
        let stamp = root
            .home_rows
            .tree()
            .summary()
            .max_stamp()
            .unwrap_or(worth_id::Stamp::ZERO);
        root.home_rows.apply(&changes, stamp)?;
        root.home = config.home;
        seed(media.clone(), &config, &root)?;
        drop(writer);
        Home::open_shared(media, self.shared.schema.clone(), config)
    }
}
