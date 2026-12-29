//! The effect ledger: claims are written at power-loss durability before
//! any network call, settled only by the current claim of the live
//! incarnation, and reconciled by idempotency key when the outcome is
//! uncertain. An environment fork inherits the ledger non-dispatchable.

use crate::ledger::{check_pin, record, rewrite};
use crate::{EffectPin, Error, ProbeResumption};
use std::sync::Arc;
use worth_relational::{
    admit, inherit, ledger_range, posture_key, report, revise_effect, schedule_effect, DbRoot,
    EffectPosture, EffectRecord, EffectRetry, EffectRevision, EffectSchedule, EffectState,
    EnvironmentForkOp, HomePosture, Inbound, LoggedWrite, ReconcileOutcome, ReportEffectOp,
    ResumeProbeOp, RootDelta, SchedulePosture, SetEffectPostureOp,
};
use worth_store::Media;
use worth_value::Timestamp;

use super::checkpoint::seed;
use super::lanes::LaneSet;
use super::open::OpenReport;
use super::publish::Receipt;
use super::{Home, HomeConfig};

/// Every effect record in `root`'s ledger.
pub(super) fn effects_in(root: &DbRoot) -> Result<Vec<EffectRecord>, Error> {
    let mut records = Vec::new();
    let mut failed = None;
    root.home_rows.scan(
        &ledger_range(),
        |_, row| match worth_relational::decode_effect(row.cell()) {
            Ok(record) => records.push(record),
            Err(error) => failed = Some(error),
        },
    )?;
    failed.map_or(Ok(records), Err)
}

/// A confirmation can race a newer question for the same generation.
/// Only an exact observation can release work on negative evidence.
fn adjudicate(
    found: &EffectRecord,
    home: worth_id::HomeId,
    pin: &EffectPin,
    outcome: ReconcileOutcome,
) -> Result<Inbound<EffectRecord>, Error> {
    check_pin(found, home, pin)?;
    if pin.revision.is_none() && outcome != ReconcileOutcome::Confirmed {
        return Err(Error::EffectPinMismatch { effect: pin.effect });
    }
    if outcome == ReconcileOutcome::ProvenNotExecuted && pin.generation < found.generation() {
        // A newer release already required closure through this generation.
        return Ok(Inbound::AlreadyRecorded);
    }
    let exact = pin.generation == found.generation() && pin.revision == Some(found.revision());
    let confirmed = outcome == ReconcileOutcome::Confirmed;
    let contradiction = confirmed
        && found.generation() > 0
        && (found.state() == EffectState::Pending
            || pin.generation != found.generation() && !found.state().is_terminal());
    if outcome == ReconcileOutcome::StillUncertain && found.state() == EffectState::Uncertain {
        return Ok(Inbound::AlreadyRecorded);
    }
    if !exact && !confirmed && !found.state().is_terminal() {
        return Err(Error::StaleClaim { effect: pin.effect });
    }
    Ok(
        if contradiction
            || found.disposition() == worth_relational::EffectDisposition::Contradictory
                && !found.state().is_terminal()
        {
            Inbound::ConflictingReport {
                recorded: found.state(),
            }
        } else {
            report(found.clone(), outcome)?
        },
    )
}

impl Home {
    pub fn effects(&self) -> Result<Vec<EffectRecord>, Error> {
        effects_in(&*self.root()?)
    }

    pub fn effect(&self, id: u64) -> Result<EffectRecord, Error> {
        record(&*self.root()?, id)
    }

    /// Only an owner can open a new question budget. Audit the exact
    /// generation and exhausted revision in the same durable publication.
    pub fn resume_probe(&self, id: u64, expected_generation: u64) -> Result<Receipt, Error> {
        let pass = admit::<ResumeProbeOp>(&self.shared.admission)?;
        self.publish_home(&pass, LaneSet::none(), |root, _| {
            let mut row = record(root, id)?;
            if !row.is_dispatchable()
                || row.generation() != expected_generation
                || row.disposition() != worth_relational::EffectDisposition::ProbeExhausted
                || row.state() != EffectState::Uncertain
            {
                return Err(Error::EffectState { effect: id });
            }
            let resumed = self.effect_time()?;
            let audit = ProbeResumption {
                effect: id,
                generation: expected_generation,
                revision: row.revision(),
                resumed: Timestamp::from_unix_micros(i64::try_from(resumed).unwrap_or(i64::MAX)),
            };
            revise_effect(&mut row, EffectRevision::ResumeProbe(resumed))?;
            let mut delta = rewrite(&row);
            if let RootDelta::Transaction { effects, .. } = &mut delta {
                effects.push(crate::AuditEffect::ProbeResumed(audit).intent()?);
            }
            Ok(Some((delta, None)))
        })?
        .into_result()
    }

    /// Which effects this home may dispatch (an environment fork starts inert).
    pub fn effect_posture(&self) -> Result<EffectPosture, Error> {
        EffectPosture::of(&self.root()?.home_rows)
    }

    /// Sets which effects this home may dispatch durably.
    pub fn set_effect_posture(&self, posture: EffectPosture) -> Result<Receipt, Error> {
        self.update_posture(|row| row.effects = posture)
    }

    /// The durable schedule control, independent of destination admission.
    pub fn schedule_posture(&self) -> Result<SchedulePosture, Error> {
        admit::<worth_relational::FireScheduleOp>(&self.shared.admission)?;
        Ok(HomePosture::of(&self.root()?.home_rows)?.schedules)
    }

    /// Pause or resume every live branch without moving its frontier.
    pub fn set_schedule_posture(&self, posture: SchedulePosture) -> Result<Receipt, Error> {
        self.update_posture(|row| row.schedules = posture)
    }

    fn update_posture(&self, edit: impl FnOnce(&mut HomePosture)) -> Result<Receipt, Error> {
        let pass = admit::<SetEffectPostureOp>(&self.shared.admission)?;
        self.publish_home(&pass, LaneSet::none(), |root, _| {
            let mut posture = HomePosture::of(&root.home_rows)?;
            edit(&mut posture);
            if let EffectPosture::Scoped(set) = &posture.effects
                && set.len() > worth_relational::MAX_DESTINATIONS
            {
                return Err(Error::Schema("too many enabled effect destinations"));
            }
            let row = posture.cell();
            Ok::<_, Error>(Some((
                RootDelta::transaction(
                    Vec::new(),
                    vec![LoggedWrite::authored(posture_key(), Some(row))],
                ),
                None,
            )))
        })?
        .into_result()
    }

    /// Correlate an authenticated completion only. A lookup cannot prove
    /// nonexecution. Capture Dispatch::pin or Probe::pin before provider I/O
    /// for generation-specific evidence.
    pub fn effect_pin(
        &self,
        id: u64,
        key: &worth_relational::IdempotencyKey,
    ) -> Result<EffectPin, Error> {
        let root = self.root()?;
        let row = record(&root, id)?;
        row.require_reportable()?;
        let pin = EffectPin::new(root.home, &row);
        if &pin.key != key {
            return Err(Error::EffectPinMismatch { effect: id });
        }
        Ok(EffectPin {
            revision: None,
            ..pin
        })
    }

    /// The trusted adapter authenticates the response on its provider
    /// channel and supplies the pin captured before sending the request.
    pub fn report(
        &self,
        pin: EffectPin,
        outcome: ReconcileOutcome,
    ) -> Result<Inbound<Receipt>, Error> {
        let pass = admit::<ReportEffectOp>(&self.shared.admission)?;
        let mut answer = None;
        let receipt = self
            .publish_home(&pass, LaneSet::none(), |root, _| {
                let mut found = record(root, pin.effect)?;
                let decision = adjudicate(&found, root.home, &pin, outcome)?;
                match decision {
                    Inbound::Recorded(mut next) => {
                        let policy = EffectRetry::load(&root.home_rows, found.policy_revision())?;
                        schedule_effect(
                            &mut next,
                            EffectSchedule::Reconciled,
                            root.home,
                            self.effect_time()?,
                            policy,
                        )?;
                        Ok::<_, Error>(Some((rewrite(&next), None)))
                    }
                    Inbound::ConflictingReport { recorded } => {
                        answer = Some(Inbound::ConflictingReport { recorded });
                        if found.disposition() == worth_relational::EffectDisposition::Contradictory
                        {
                            return Ok(None);
                        }
                        Ok(Some((
                            super::operation::quarantine(root, &mut found)?,
                            None,
                        )))
                    }
                    Inbound::AlreadyRecorded => {
                        answer = Some(Inbound::AlreadyRecorded);
                        Ok(None)
                    }
                    Inbound::RetryBeforeAcceptance => {
                        answer = Some(Inbound::RetryBeforeAcceptance);
                        Ok(None)
                    }
                }
            })?
            .into_result()?;
        Ok(answer.unwrap_or(Inbound::Recorded(receipt)))
    }

    /// Confirms an unsettled effect directly by id and idempotency key
    /// (for out-of-band webhook replies and job completion commits).
    pub fn confirm_effect(
        &self,
        id: u64,
        key: &worth_relational::IdempotencyKey,
    ) -> Result<Inbound<Receipt>, Error> {
        let pass = admit::<ReportEffectOp>(&self.shared.admission)?;
        let mut answer = None;
        let receipt = self
            .publish_home(&pass, LaneSet::none(), |root, _| {
                let mut found = record(root, id)?;
                found.require_reportable()?;
                let pin = EffectPin {
                    revision: None,
                    ..EffectPin::new(root.home, &found)
                };
                if &pin.key != key {
                    return Err(Error::EffectPinMismatch { effect: id });
                }
                match adjudicate(&found, root.home, &pin, ReconcileOutcome::Confirmed)? {
                    Inbound::Recorded(mut next) => {
                        schedule_effect(
                            &mut next,
                            EffectSchedule::Reconciled,
                            root.home,
                            self.effect_time()?,
                            Default::default(),
                        )?;
                        Ok::<_, Error>(Some((rewrite(&next), None)))
                    }
                    Inbound::ConflictingReport { recorded } => {
                        answer = Some(Inbound::ConflictingReport { recorded });
                        if found.disposition() == worth_relational::EffectDisposition::Contradictory
                        {
                            return Ok(None);
                        }
                        Ok(Some((
                            super::operation::quarantine(root, &mut found)?,
                            None,
                        )))
                    }
                    Inbound::AlreadyRecorded => {
                        answer = Some(Inbound::AlreadyRecorded);
                        Ok(None)
                    }
                    Inbound::RetryBeforeAcceptance => {
                        answer = Some(Inbound::RetryBeforeAcceptance);
                        Ok(None)
                    }
                }
            })?
            .into_result()?;
        Ok(answer.unwrap_or(Inbound::Recorded(receipt)))
    }

    /// A new environment seeded with the root readers see now, in which
    /// every unfinished inherited effect is kept for inspection but can
    /// never be dispatched. Timers start paused and newly enqueued effects
    /// stay held until a separate dispatch opt-in. The copy runs
    /// on no lane: every branch keeps committing meanwhile.
    pub fn environment_fork(
        &self,
        media: Arc<dyn Media>,
        config: HomeConfig,
    ) -> Result<(Home, OpenReport), Error> {
        admit::<EnvironmentForkOp>(&self.shared.admission)?;
        if config.id() == self.shared.config.id() {
            return Err(Error::EnvironmentForkSharesHome { home: config.id() });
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
        let mut undecodable = Ok(());
        let mut newest = 0;
        root.home_rows.scan(
            &ledger_range(),
            |key, row| match worth_relational::decode_effect(row.cell()) {
                Ok(record) => {
                    newest = newest.max(record.id() >> 16);
                    changes.push(worth_relational::RowChange {
                        key: *key,
                        before: Some(row.clone()),
                        after: Some(worth_relational::encode_effect(&inherit(record))),
                        phase: worth_relational::AUTHORED,
                    });
                }
                Err(error) => undecodable = Err(error),
            },
        )?;
        undecodable?;
        if newest > floor.seq().get() {
            return Err(Error::Schema("inherited effect is newer than fork floor"));
        }
        prepare_child(root, config, floor, changes)?;
        let store = worth_store::Store::open_above(
            worth_store::StoreSource::Shared(media.clone()),
            config.storage.clone(),
            floor,
        )?
        .0;
        seed(
            &store,
            None,
            (root, clock),
            self.store().blobs(),
            &self.shared.declarations,
        )
        .map(drop)
    }
}

/// Upload tickets never cross media; keep the ledger untouched.
/// Writes `changes` at `floor` so inherited branch grants stay distinct.
pub(super) fn prepare_child(
    root: &mut DbRoot,
    config: &HomeConfig,
    floor: worth_id::Stamp,
    mut changes: Vec<worth_relational::RowChange>,
) -> Result<(), Error> {
    use worth_relational::{RowChange, RowKey, Scope, SystemCluster, AUTHORED};
    let custody = RowKey::cluster_range(Scope::Home, SystemCluster::BlobCustody.id());
    root.home_rows.scan(&custody, |key, row| {
        changes.push(RowChange {
            key: *key,
            before: Some(row.clone()),
            after: None,
            phase: AUTHORED,
        });
    })?;
    changes.push(RowChange {
        key: posture_key(),
        before: root.home_rows.get(&posture_key())?,
        after: Some(HomePosture::FORK.cell()),
        phase: AUTHORED,
    });
    root.home_rows.apply(&changes, floor)?;
    root.home = config.id();
    Ok(())
}
