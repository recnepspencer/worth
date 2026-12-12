//! The effect ledger: claims are written at power-loss durability before
//! any network call, settled only by the current claim of the live
//! incarnation, and reconciled by idempotency key when the outcome is
//! uncertain. An environment fork inherits the ledger non-dispatchable.

use std::sync::Arc;

use worth_store::Media;

use super::checkpoint::seed;
use super::lanes::LaneSet;
use super::open::OpenReport;
use super::receipt::Receipt;
use super::{Home, HomeConfig};
use crate::commit::{DbRoot, RootDelta};
use crate::effects::{
    check_pin, claim, effect_key, inherit, ledger_range, posture_key, reconcile, report, settle,
    DriverOutcome, EffectClaim, EffectPin, EffectPosture, EffectRecord, Inbound, ReconcileOutcome,
};
use crate::lifecycle::{
    admit, ClaimEffectOp, CompleteEffectOp, EnvironmentForkOp, ReconcileEffectOp,
    SetEffectPostureOp, SettleEffectOp,
};
use crate::rows::LoggedWrite;
use crate::Error;

pub(super) fn record(root: &DbRoot, id: u64) -> Result<EffectRecord, Error> {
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

    /// Oldest pending, dispatchable intents. Stop reading when the requested
    /// number is found, including when the requested window is empty.
    pub fn due_effects(&self, limit: usize) -> Result<Vec<EffectRecord>, Error> {
        Ok(self.effect_batch(0, usize::MAX, limit, 0)?.0)
    }

    /// Bound materialization independently from the number of ledger rows
    /// visited. A resumable pump limits both, including terminal rows.
    pub(super) fn effect_batch(
        &self,
        start: u64,
        mut visits: usize,
        mut pending: usize,
        mut reconcile: usize,
    ) -> Result<(Vec<EffectRecord>, Option<u64>), Error> {
        use crate::EffectState;
        let root = self.root()?;
        let posture = EffectPosture::of(&root.home_rows)?;
        let mut records = Vec::new();
        if visits == 0 || (pending == 0 && reconcile == 0) {
            return Ok((records, None));
        }
        let mut next = None;
        let range = effect_key(start)..=*ledger_range().end();
        root.home_rows.scan_while(&range, |_, row| {
            let record = EffectRecord::decode(row.cell())?;
            visits -= 1;
            if visits == 0 {
                next = record.id.checked_add(1);
            }
            if record.is_dispatchable() && posture.admits(record.intent.destination) {
                let orphaned = matches!(
                    record.state,
                    EffectState::InFlight { incarnation, .. } if incarnation != root.incarnation
                );
                if pending > 0 && record.state == EffectState::Pending {
                    pending -= 1;
                    records.push(record);
                } else if reconcile > 0 && (record.state == EffectState::Uncertain || orphaned) {
                    reconcile -= 1;
                    records.push(record);
                }
            }
            Ok(visits != 0 && (pending != 0 || reconcile != 0))
        })?;
        Ok((records, next))
    }

    pub fn effect(&self, id: u64) -> Result<EffectRecord, Error> {
        record(&*self.root()?, id)
    }

    fn effect_time(&self) -> Result<u64, Error> {
        // A clock reading before the epoch counts as time zero.
        Ok(u64::try_from(self.now()?.unix_micros()).unwrap_or(0))
    }

    /// Claims effect `id` for this process. Returns only once the claim is
    /// power-loss durable. Refused with [`Error::EffectDispatchHeld`] while
    /// the home's effect posture holds the effect back.
    pub fn claim_effect(&self, id: u64) -> Result<EffectClaim, Error> {
        let pass = admit::<ClaimEffectOp>(&self.shared.admission)?;
        let now = self.effect_time()?;
        let lease = now.saturating_add(self.shared.config.effect_lease_micros);
        let mut claimed = None;
        self.publish_home(&pass, &LaneSet::none(), |root| {
            let found = record(root, id)?;
            if !EffectPosture::of(&root.home_rows)?.admits(found.intent.destination) {
                return Err(Error::EffectDispatchHeld { effect: id });
            }
            let (next, granted) = claim(found, (root.home, root.incarnation), now, lease)?;
            claimed = Some(granted);
            Ok::<_, Error>(Some((rewrite(&next), None)))
        })?
        .into_result()?;
        claimed.ok_or(Error::Poisoned)
    }

    /// Sync can outlast the lease. Check the attempt and posture together
    /// at the root published after sampling the authority clock.
    pub(super) fn may_dispatch(&self, claim: EffectClaim) -> Result<bool, Error> {
        let now = self.effect_time()?;
        let root = self.root()?;
        let current = record(&root, claim.effect)?;
        Ok(claim
            .lease_until(current.state)
            .is_some_and(|end| now < end)
            && EffectPosture::of(&root.home_rows)?.admits(current.intent.destination))
    }

    /// Records the provider's outcome under `claim`.
    pub fn settle_effect(
        &self,
        claim: EffectClaim,
        outcome: DriverOutcome,
    ) -> Result<Receipt, Error> {
        self.finish_claim(claim, Some(outcome))
    }

    /// A held dispatch can withdraw only its own still-unsent claim.
    pub(super) fn finish_claim(
        &self,
        claim: EffectClaim,
        outcome: Option<DriverOutcome>,
    ) -> Result<Receipt, Error> {
        let pass = admit::<SettleEffectOp>(&self.shared.admission)?;
        self.publish_home(&pass, &LaneSet::none(), |root| {
            Ok::<_, Error>(Some((
                rewrite(&settle(
                    record(root, claim.effect)?,
                    claim,
                    (root.home, root.incarnation),
                    outcome,
                )?),
                None,
            )))
        })?
        .into_result()
    }

    pub fn reconcile_effect(&self, id: u64, outcome: DriverOutcome) -> Result<Receipt, Error> {
        let pass = admit::<ReconcileEffectOp>(&self.shared.admission)?;
        self.apply_reconciliation(&pass, &self.effect(id)?, outcome)
    }

    /// A poll answers only the state and generation it observed. A new
    /// claim may even have returned to Uncertain while the call ran.
    pub(super) fn apply_reconciliation(
        &self,
        pass: &crate::lifecycle::GatePass<ReconcileEffectOp>,
        observed: &EffectRecord,
        outcome: DriverOutcome,
    ) -> Result<Receipt, Error> {
        self.publish_home(pass, &LaneSet::none(), |root| {
            let current = record(root, observed.id)?;
            if &current != observed {
                return Ok(None);
            }
            Ok::<_, Error>(Some((rewrite(&reconcile(current, outcome)?), None)))
        })?
        .into_result()
    }

    /// Which effects this home may dispatch: live unless set otherwise; an
    /// environment fork starts inert.
    pub fn effect_posture(&self) -> Result<EffectPosture, Error> {
        EffectPosture::of(&self.root()?.home_rows)
    }

    /// Sets which effects this home may dispatch, durably: opting an
    /// environment fork in to dispatch, or holding a home's effects back.
    pub fn set_effect_posture(&self, posture: EffectPosture) -> Result<Receipt, Error> {
        let pass = admit::<SetEffectPostureOp>(&self.shared.admission)?;
        let row = posture.cell();
        self.publish_home(&pass, &LaneSet::none(), |_| {
            Ok::<_, Error>(Some((
                RootDelta::Home {
                    writes: vec![LoggedWrite::authored(posture_key(), Some(row))],
                    effects: Vec::new(),
                },
                None,
            )))
        })?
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
        let pass = admit::<CompleteEffectOp>(&self.shared.admission)?;
        let mut answer = None;
        let receipt = self
            .publish_home(&pass, &LaneSet::none(), |root| {
                let found = record(root, pin.effect)?;
                check_pin(&found, root.home, &pin)?;
                Ok::<_, Error>(match report(found, outcome)? {
                    Inbound::Recorded(next) => Some((rewrite(&next), None)),
                    other @ (Inbound::AlreadyRecorded
                    | Inbound::RetryBeforeAcceptance
                    | Inbound::ConflictingReport { .. }) => {
                        answer = Some(other);
                        None
                    }
                })
            })?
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

    /// A new environment seeded with the root readers see now, in which
    /// every unfinished inherited effect is kept for inspection but can
    /// never be dispatched, and whose effect posture starts inert: nothing
    /// it enqueues later is dispatched until it is opted in. The copy runs
    /// on no lane: every branch keeps committing meanwhile.
    pub fn environment_fork(
        &self,
        media: Arc<dyn Media>,
        config: HomeConfig,
    ) -> Result<(Home, OpenReport), Error> {
        admit::<EnvironmentForkOp>(&self.shared.admission)?;
        if config.home == self.shared.config.home {
            return Err(Error::EnvironmentForkSharesHome { home: config.home });
        }
        // No checkpoint reclaims a page while the fork copies it: the root
        // it copies is the published one, pinned by its handle.
        let clock = self.now()?.unix_micros();
        self.with_pages_kept(|kept| {
            let mut root = kept.clone();
            // Read after the root was taken, so it covers every stamp, LSN
            // and effect id the root holds.
            let store = &self.shared.store;
            let floor = worth_id::Stamp::new(
                store.epoch(),
                worth_id::CommitSeq::new(store.last_lsn().get()),
            );
            self.forked(&media, &config, &mut root, (clock, floor))
        })?;
        Home::open_shared(media, self.shared.schema.clone(), config)
    }

    /// Seeds `media` with `root`, its effect ledger inherited, its effect
    /// posture inert, its authority clock at `clock` and its log resuming
    /// above `floor`, so no effect it enqueues takes an inherited id.
    fn forked(
        &self,
        media: &Arc<dyn Media>,
        config: &HomeConfig,
        root: &mut DbRoot,
        (clock, floor): (i64, worth_id::Stamp),
    ) -> Result<(), Error> {
        let mut changes = Vec::new();
        let custody = crate::rows::RowKey::cluster_range(
            crate::rows::Scope::Home,
            crate::rows::SystemCluster::BlobCustody.id(),
        );
        root.home_rows.scan(&custody, |key, row| {
            changes.push(crate::rows::RowChange {
                key: *key,
                before: Some(row.clone()),
                after: None,
                phase: crate::rows::AUTHORED,
            });
        })?;
        let mut undecodable = Ok(());
        let mut newest = 0;
        root.home_rows.scan(&ledger_range(), |key, row| {
            match EffectRecord::decode(row.cell()) {
                Ok(record) => {
                    newest = newest.max(record.id() >> 16);
                    changes.push(crate::rows::RowChange {
                        key: *key,
                        before: Some(row.clone()),
                        after: Some(inherit(record).cell()),
                        phase: crate::rows::AUTHORED,
                    });
                }
                Err(error) => undecodable = Err(error),
            }
        })?;
        undecodable?;
        // The fork's first commit takes the LSN after the floor; every id
        // it numbers lies above every inherited one.
        if newest > floor.seq().get() {
            return Err(Error::Schema(
                "an inherited effect is newer than the fork's log floor",
            ));
        }
        changes.push(crate::rows::RowChange {
            key: posture_key(),
            before: root.home_rows.get(&posture_key())?,
            after: Some(EffectPosture::Inert.cell()),
            phase: crate::rows::AUTHORED,
        });
        let stamp = root
            .home_rows
            .tree()
            .summary()
            .max_stamp()
            .unwrap_or(worth_id::Stamp::ZERO);
        root.home_rows.apply(&changes, stamp)?;
        root.home = config.home;
        seed(
            Arc::clone(media),
            config,
            (root, clock),
            floor,
            self.store().blobs(),
            self.shared.declarations,
        )
    }
}
