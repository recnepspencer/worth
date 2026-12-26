//! A reservation is durable before the sole provider call site consumes
//! it. Renewals and replies compare the current revision under the writer.
//! No writer, lifecycle or publication lock crosses provider I/O.
use crate::{
    due,
    lanes::LaneSet,
    ledger::rewrite_with,
    ledger::{record, rewrite},
    publish::ProviderCall,
    Dispatch, EffectPin, Home, Probe,
};
use worth_relational::{
    admit, deadline, report, reserve_effect, revise_effect, schedule_effect, DbRoot,
    DriveEffectsOp, DriverOutcome, EffectIntent, EffectPosture, EffectRecord, EffectRetry,
    EffectRevision, EffectSchedule, EffectState, Error, GatePass, Inbound, ReconcileOutcome,
    ReportEffectOp, RootDelta,
};
use worth_value::Timestamp;

/// What one bounded turn did.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DriveReport {
    pub dispatched: usize,
    pub reconciled: usize,
    pub uncertain: usize,
}

/// Clustered admission is unavailable until Recovery can issue this fence.
pub enum ProviderFence {}

// A durable parent remains active when it owns an open gesture. The
// gesture itself has no provider authority. Deleted origins retain only
// status questions for issued attempts. Branch ids never recycle.
fn eligible(root: &DbRoot, row: &EffectRecord, probe: bool) -> bool {
    row.is_dispatchable()
        && match root.branches.get(&row.origin()) {
            Some(branch) => {
                branch.dispatches()
                    && branch.gesture_of.is_none()
                    && branch.durability() == worth_relational::DurabilityPolicy::PowerLossDurable
            }
            None => probe && row.generation() > 0,
        }
}

fn current(
    root: &DbRoot,
    row: &EffectRecord,
    pin: &EffectPin,
    probe: bool,
) -> Result<Option<u64>, Error> {
    if !(eligible(root, row, probe)
        && row.disposition() == worth_relational::EffectDisposition::Waiting
        && EffectPin::new(root.home, row) == *pin
        && EffectPosture::of(&root.home_rows)?.admits(row.intent().destination))
    {
        return Ok(None);
    }
    if probe {
        return Ok((row.state() == EffectState::Uncertain).then_some(row.reserved_until_micros()));
    }
    if let EffectState::InFlight {
        incarnation,
        claim,
        lease_until,
    } = row.state()
        && incarnation == root.incarnation
        && claim == pin.generation
    {
        return Ok(Some(lease_until));
    }
    Ok(None)
}

pub(crate) struct Reservation {
    pub(crate) row: EffectRecord,
    pub(crate) pin: EffectPin,
    pub(crate) probe: bool,
}
/// Select under the same writer that advances the round-robin cursor.
/// A stale origin or exhausted budget still consumes this turn.
pub(crate) fn reserve(
    root: &DbRoot,
    dest: u64,
    lane: u32,
    now: u64,
    id: u64,
    mut writes: Vec<worth_relational::LoggedWrite>,
) -> Result<(RootDelta, Option<Reservation>), Error> {
    let mut row = record(root, id)?;
    let probe = lane == 1;
    let abandoned = matches!(
        row.state(),
        EffectState::InFlight { incarnation, .. } if incarnation != root.incarnation
    );
    if row.disposition().parked()
        || (row.due_micros() > now && !abandoned)
        || row.intent().destination != dest
        || probe == (row.state() == EffectState::Pending)
        || row.state().is_terminal()
    {
        return Err(Error::Corrupt("inconsistent effect index"));
    }
    if !eligible(root, &row, probe) {
        if probe {
            return Err(Error::Corrupt("inactive origin in effect probe index"));
        }
        if root.branches.contains_key(&row.origin())
            && row.generation() == 0
            && !crate::operation::owns_key(root, &row)?
        {
            revise_effect(&mut row, EffectRevision::Hold)?;
        } else {
            // A successor may already hold the key before its first claim.
            row = worth_relational::cancel(row)?;
            crate::operation::release(root, &row, &Default::default(), &mut writes)?;
        }
        return Ok((rewrite_with(&row, writes), None));
    }
    let generation = if probe {
        row.generation()
    } else if let Some(generation) = crate::operation::admit(root, &mut row, now, &mut writes)? {
        generation
    } else {
        return Ok((rewrite_with(&row, writes), None));
    };
    let policy = EffectRetry::load(&root.home_rows, row.policy_revision())?;
    let job =
        reserve_effect(&mut row, generation, root.incarnation, now, policy)?.then(|| Reservation {
            pin: EffectPin::new(root.home, &row),
            row: row.clone(),
            probe,
        });
    Ok((rewrite_with(&row, writes), job))
}
impl Home {
    pub(crate) fn may_dispatch(
        &self,
        pass: &GatePass<DriveEffectsOp>,
        pin: &EffectPin,
        probe: bool,
    ) -> Result<bool, Error> {
        let writer = self.enter_writer(pass)?;
        let root = &writer.root;
        let row = record(root, pin.effect)?;
        // The writer may already include a posture edit that still awaits
        // sync. Never release on an unshown enable, or past a pending hold.
        let shown = self.root()?;
        if !EffectPosture::of(&shown.home_rows)?.admits(row.intent().destination) {
            return Ok(false);
        }
        let end = current(root, &row, pin, probe)?;
        let now = self.effect_time()?;
        Ok(end.is_some_and(|end| now < end))
    }
    pub(crate) fn finish_send(
        &self,
        pin: EffectPin,
        outcome: Option<DriverOutcome>,
    ) -> Result<(), Error> {
        let pass = admit::<ReportEffectOp>(&self.shared.admission)?;
        self.publish_reply(&pass, |root, expiry| {
            let mut row = record(root, pin.effect)?;
            let EffectState::InFlight {
                incarnation,
                lease_until,
                claim,
            } = row.state()
            else {
                return Ok(None);
            };
            let now = self.effect_time()?;
            if incarnation != root.incarnation || claim != pin.generation {
                return Ok(None);
            }
            // A durable renewal can race close before its revision reaches
            // Dispatch. Retire only this flight, never a newer generation or
            // a probe. An expired or superseded worker cannot settle a fact.
            let mut flight = row.clone();
            let mut retire = move || {
                revise_effect(&mut flight, EffectRevision::RetireFlight)?;
                Ok::<_, Error>(rewrite(&flight))
            };
            if EffectPin::new(root.home, &row) != pin {
                return Ok(Some(retire()?));
            }
            if outcome.is_some() {
                expiry.retire_at(due::timestamp(lease_until)?, retire);
            }
            let policy = EffectRetry::load(&root.home_rows, row.policy_revision())?;
            schedule_effect(
                &mut row,
                EffectSchedule::Send(outcome),
                root.home,
                now,
                policy,
            )?;
            Ok(Some(rewrite(&row)))
        })
    }
    fn finish_probe(&self, probe: &Probe<'_>, outcome: ReconcileOutcome) -> Result<(), Error> {
        let pin = probe.pin();
        let pass = admit::<ReportEffectOp>(&self.shared.admission)?;
        self.publish_reply(&pass, |root, expiry| {
            let row = record(root, pin.effect)?;
            let now = self.effect_time()?;
            if EffectPin::new(root.home, &row) != pin {
                return Ok(None);
            }
            // The reservation already left the row uncertain.
            expiry.ignore_at(due::timestamp(row.reserved_until_micros())?);
            let mut next = match report(row.clone(), outcome)? {
                Inbound::Recorded(next) => next,
                Inbound::AlreadyRecorded => row,
                Inbound::RetryBeforeAcceptance | Inbound::ConflictingReport { .. } => {
                    return Err(Error::EffectState { effect: pin.effect })
                }
            };
            let policy = EffectRetry::load(&root.home_rows, next.policy_revision())?;
            schedule_effect(
                &mut next,
                match (outcome, probe.observed_deadline()) {
                    (ReconcileOutcome::StillUncertain, Some(end)) => {
                        EffectSchedule::LiveUntil(end.unix_micros().try_into().unwrap_or(0))
                    }
                    _ => EffectSchedule::Reconciled,
                },
                root.home,
                now,
                policy,
            )?;
            Ok(Some(rewrite(&next)))
        })
    }
}

/// Synchronous adapter for a trusted standalone provider. Dispatch starts once. Report timeouts,
/// broken connections, cancellation and unknown errors after release as Uncertain. Failed
/// requires a terminal rejection. Accepted means the provider owns incomplete work.
pub trait EffectDriver: Send + Sync {
    fn dispatch(&self, send: &Dispatch<'_>, intent: &EffectIntent) -> DriverOutcome;

    /// ProvenNotExecuted requires atomic closure of every attempt through
    /// the indicated generation, including delayed sends and accepted queues.
    /// Without that fence an empty status lookup is StillUncertain.
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome;
}
impl Dispatch<'_> {
    pub fn renew(&self) -> Result<Timestamp, Error> {
        let home = self.home();
        let pass = admit::<DriveEffectsOp>(&home.shared.admission)?;
        let pin = self.pin();
        let (pin, end) = home.publish_change(&pass, LaneSet::none(), |root, limits| {
            let mut row = record(root, pin.effect)?;
            let stale = || Error::StaleClaim { effect: pin.effect };
            let policy = EffectRetry::load(&root.home_rows, row.policy_revision())?;
            let until = current(root, &row, &pin, false)?.ok_or_else(stale)?;
            limits.retain(Some(due::timestamp(until)?));
            let now = home.effect_time()?;
            if now >= until {
                return Err(stale());
            }
            let ceiling = deadline(row.claim_start_micros(), policy.max_runtime())?;
            let end = deadline(now, policy.lease().min(ceiling.saturating_sub(now)))?;
            if end <= row.due_micros() {
                return Err(stale());
            }
            revise_effect(
                &mut row,
                EffectRevision::RenewFlight {
                    owner: root.incarnation,
                    until: end,
                },
            )?;
            Ok((rewrite(&row), (EffectPin::new(root.home, &row), end)))
        })?;
        if !home.may_dispatch(&pass, &pin, false)? {
            return Err(Error::StaleClaim { effect: pin.effect });
        }
        self.confirm_renewal(pin)?;
        due::timestamp(end)
    }
}

struct AdmittedDriver<'a> {
    home: &'a Home,
    driver: &'a dyn EffectDriver,
    pass: GatePass<DriveEffectsOp>,
}
impl AdmittedDriver<'_> {
    fn run(&self, counts: &mut DriveReport) -> Result<bool, Error> {
        self.home.with_provider_call(&self.pass, |call| {
            match call {
                ProviderCall::Probe(probe) => {
                    let outcome = self.driver.reconcile(&probe);
                    self.home.finish_probe(&probe, outcome)?;
                    counts.reconciled += 1;
                }
                ProviderCall::Send(send, intent) => {
                    let outcome = self.driver.dispatch(&send, intent);
                    self.home.finish_send(send.pin(), Some(outcome))?;
                    counts.dispatched += 1;
                    counts.uncertain += usize::from(outcome == DriverOutcome::Uncertain);
                }
            }
            Ok(())
        })
    }
}
impl Home {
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
        let mut counts = DriveReport::default();
        for _ in 0..limit {
            if !admitted.run(&mut counts)? {
                break;
            }
        }
        Ok(counts)
    }
}
