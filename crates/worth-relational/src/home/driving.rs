//! A reservation is durable before the sole provider call site consumes
//! it. Renewals and replies compare the current revision under the writer.
//! No writer, lifecycle or publication lock crosses provider I/O.
use super::{
    due,
    effects::{record, rewrite},
    lanes::LaneSet,
    Home,
};
use crate::commit::{DbRoot, RootDelta};
use crate::effects::{deadline, report};
use crate::lifecycle::{admit, DriveEffectsOp, GatePass, ReportEffectOp};
use crate::{
    DriverOutcome, EffectIntent, EffectPin, EffectPosture, EffectRecord, EffectRetry, EffectState,
    Error, IdempotencyKey, Inbound, ReconcileOutcome,
};
use std::cell::Cell;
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

/// Metadata for the authenticated provider channel only.
pub struct ProviderAttempt<'a> {
    pin: &'a EffectPin,
}
impl ProviderAttempt<'_> {
    pub fn generation(&self) -> u64 {
        self.pin.generation
    }
    pub fn fence(&self) -> Option<&ProviderFence> {
        None
    }
}

/// A synchronous, borrowed send. The lease revision is local to this call.
pub struct Dispatch<'a> {
    home: &'a Home,
    pin: EffectPin,
    revision: Cell<u64>,
}
impl Dispatch<'_> {
    pub fn key(&self) -> &IdempotencyKey {
        &self.pin.key
    }
    pub fn attempt(&self) -> ProviderAttempt<'_> {
        ProviderAttempt { pin: &self.pin }
    }
    pub fn pin(&self) -> EffectPin {
        EffectPin {
            revision: Some(self.revision.get()),
            ..self.pin
        }
    }
    pub fn renew(&self) -> Result<Timestamp, Error> {
        let home = self.home;
        let pass = admit::<DriveEffectsOp>(&home.shared.admission)?;
        let pin = self.pin();
        let mut renewed = None;
        home.publish_home(&pass, &LaneSet::none(), |root| {
            let mut row = record(root, pin.effect)?;
            let now = home.effect_time()?;
            let stale = || Error::StaleClaim { effect: pin.effect };
            if !current(root, &row, &pin, now, false)? {
                return Err(stale());
            }
            let policy = EffectRetry::load(&root.home_rows, row.policy_revision())?;
            let ceiling = deadline(row.progress.start, policy.max_runtime)?;
            let end = deadline(now, policy.lease.min(ceiling.saturating_sub(now)))?;
            if end <= row.progress.due {
                return Err(stale());
            }
            row.bump()?;
            row.progress.due = end;
            row.state = EffectState::InFlight {
                incarnation: root.incarnation,
                claim: row.claims,
                lease_until: end,
            };
            renewed = Some((EffectPin::new(root.home, &row), end));
            Ok(Some((rewrite(&row), None)))
        })?
        .into_result()?;
        let (pin, end) = renewed.ok_or(Error::Poisoned)?;
        if !home.may_dispatch(&pass, &pin, false)? {
            return Err(Error::StaleClaim { effect: pin.effect });
        }
        self.revision.set(pin.revision.ok_or(Error::Poisoned)?);
        due::timestamp(end)
    }
}

/// A status-only question. It has no send or renewal operation.
pub struct Probe<'a> {
    pin: &'a EffectPin,
}
impl Probe<'_> {
    pub fn key(&self) -> &IdempotencyKey {
        &self.pin.key
    }
    pub fn attempt(&self) -> ProviderAttempt<'_> {
        ProviderAttempt { pin: self.pin }
    }
    pub fn through_generation(&self) -> u64 {
        self.pin.generation
    }
    pub fn pin(&self) -> EffectPin {
        *self.pin
    }
}

// A durable parent remains active when it owns an open gesture. The
// gesture itself has no provider authority. Deleted origins retain only
// status questions for issued attempts. Branch ids never recycle.
fn eligible(root: &DbRoot, row: &EffectRecord, probe: bool) -> bool {
    row.dispatchable
        && match root.branches.get(&row.origin) {
            Some(branch) => {
                branch.gesture_of.is_none()
                    && branch.durability() == crate::DurabilityPolicy::PowerLossDurable
            }
            None => probe && row.generation() > 0,
        }
}

fn current(
    root: &DbRoot,
    row: &EffectRecord,
    pin: &EffectPin,
    now: u64,
    probe: bool,
) -> Result<bool, Error> {
    Ok(eligible(root, row, probe)
        && row.progress.disposition == crate::EffectDisposition::Waiting
        && EffectPin::new(root.home, row) == *pin
        && EffectPosture::of(&root.home_rows)?.admits(row.intent.destination)
        && if probe {
            row.state == EffectState::Uncertain && now < row.progress.reserved
        } else {
            matches!(
                row.state,
                EffectState::InFlight { incarnation, claim, lease_until }
                if incarnation == root.incarnation && claim == pin.generation && now < lease_until
            )
        })
}

struct Reservation {
    row: EffectRecord,
    pin: EffectPin,
    probe: bool,
}
/// Select under the same writer that advances the round-robin cursor.
/// A stale origin or exhausted budget still consumes this turn.
fn reserve(
    root: &DbRoot,
    dest: u64,
    lane: u32,
    now: u64,
    id: u64,
) -> Result<(EffectRecord, Option<Reservation>), Error> {
    let mut row = record(root, id)?;
    let probe = lane == 1;
    let abandoned = matches!(
        row.state,
        EffectState::InFlight { incarnation, .. } if incarnation != root.incarnation
    );
    if row.progress.disposition.parked()
        || (row.progress.due > now && !abandoned)
        || row.intent.destination != dest
        || probe == (row.state == EffectState::Pending)
        || row.state.is_terminal()
    {
        return Err(Error::Corrupt("inconsistent effect index"));
    }
    if !eligible(root, &row, probe) {
        if probe {
            return Err(Error::Corrupt("inactive origin in effect probe index"));
        }
        if row.generation() == 0 {
            row.bump()?;
            row.dispatchable = false;
        } else {
            // The provider already closed every attempt. Deletion withdraws
            // the remaining unsent retry, just as undo would.
            row = crate::effects::cancel(row)?;
        }
        return Ok((row, None));
    }
    if !probe && !due::owns_operation(root, &row)? {
        row.bump()?;
        row.dispatchable = false;
        return Ok((row, None));
    }
    let policy = EffectRetry::load(&root.home_rows, row.policy_revision())?;
    let job = row
        .reserve(root.incarnation, now, policy)?
        .then(|| Reservation {
            pin: EffectPin::new(root.home, &row),
            row: row.clone(),
            probe,
        });
    Ok((row, job))
}

struct AdmittedDriver<'a> {
    home: &'a Home,
    driver: &'a dyn EffectDriver,
    pass: GatePass<DriveEffectsOp>,
}
impl AdmittedDriver<'_> {
    fn run(&self, job: Reservation, counts: &mut DriveReport) -> Result<(), Error> {
        let Reservation { row, pin, probe } = job;
        let allowed = self.home.may_dispatch(&self.pass, &pin, probe);
        if !matches!(allowed, Ok(true)) {
            if !probe {
                self.home.finish_send(pin, None)?;
            }
            return allowed.map(drop);
        }
        if probe {
            let outcome = self.driver.reconcile(&Probe { pin: &pin });
            self.home.finish_probe(pin, outcome)?;
            counts.reconciled += 1;
        } else {
            let send = Dispatch {
                home: self.home,
                pin,
                revision: Cell::new(row.revision()),
            };
            let outcome = self.driver.dispatch(&send, &row.intent);
            self.home.finish_send(send.pin(), Some(outcome))?;
            counts.dispatched += 1;
            counts.uncertain += usize::from(outcome == DriverOutcome::Uncertain);
        }
        Ok(())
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
            let mut candidate = false;
            let mut job = None;

            self.publish_home(&admitted.pass, &LaneSet::none(), |root| {
                let now = self.effect_time()?;
                for (dest, lane) in due::lanes(root)? {
                    let Some((_, id)) = due::first(root, dest, lane, now)? else {
                        continue;
                    };
                    candidate = true;
                    let (row, reserved) = reserve(root, dest, lane, now, id)?;
                    job = reserved;
                    let mut delta = rewrite(&row);
                    if let RootDelta::Home { writes, .. } = &mut delta {
                        writes.push(due::turn(dest, lane));
                        if job.as_ref().is_some_and(|job| !job.probe) && row.generation() == 1 {
                            writes.push(due::bind_operation(root.home, &row));
                        }
                    }
                    return Ok::<_, Error>(Some((delta, None)));
                }
                Ok(None)
            })?
            .into_result()?;
            if !candidate {
                break;
            }
            if let Some(job) = job {
                admitted.run(job, &mut counts)?
            }
        }
        Ok(counts)
    }

    fn may_dispatch(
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
        if !EffectPosture::of(&shown.home_rows)?.admits(row.intent.destination) {
            return Ok(false);
        }
        current(root, &row, pin, self.effect_time()?, probe)
    }

    fn finish_send(&self, pin: EffectPin, outcome: Option<DriverOutcome>) -> Result<(), Error> {
        let pass = admit::<ReportEffectOp>(&self.shared.admission)?;
        self.publish_home(&pass, &LaneSet::none(), |root| {
            let mut row = record(root, pin.effect)?;
            let EffectState::InFlight {
                incarnation,
                lease_until,
                claim,
            } = row.state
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
            if EffectPin::new(root.home, &row) != pin || (outcome.is_some() && now >= lease_until) {
                row.bump()?;
                row.state = EffectState::Uncertain;
                // Keep the last proven deadline. Expired work is due now.
                return Ok(Some((rewrite(&row), None)));
            }
            row.state = outcome.map_or(EffectState::Pending, DriverOutcome::state);
            let policy = EffectRetry::load(&root.home_rows, row.policy_revision())?;
            row.schedule(root.home, now, policy)?;
            Ok::<_, Error>(Some((rewrite(&row), None)))
        })?
        .into_result()
        .map(drop)
    }

    fn finish_probe(&self, pin: EffectPin, outcome: ReconcileOutcome) -> Result<(), Error> {
        let pass = admit::<ReportEffectOp>(&self.shared.admission)?;
        self.publish_home(&pass, &LaneSet::none(), |root| {
            let row = record(root, pin.effect)?;
            let now = self.effect_time()?;
            if EffectPin::new(root.home, &row) != pin || now >= row.progress.reserved {
                return Ok(None);
            }
            let mut next = match report(row.clone(), outcome)? {
                Inbound::Recorded(next) => next,
                Inbound::AlreadyRecorded => row,
                Inbound::RetryBeforeAcceptance | Inbound::ConflictingReport { .. } => {
                    return Err(Error::EffectState { effect: pin.effect })
                }
            };
            next.schedule(
                root.home,
                now,
                EffectRetry::load(&root.home_rows, next.policy_revision())?,
            )?;
            Ok(Some((rewrite(&next), None)))
        })?
        .into_result()
        .map(drop)
    }
}

/// Synchronous adapter for a trusted standalone provider. Dispatch starts
/// once. Report timeouts, broken connections, cancellation and unknown
/// errors after release as Uncertain. Failed requires a terminal rejection.
/// Accepted means the provider owns incomplete work.
pub trait EffectDriver: Send + Sync {
    fn dispatch(&self, send: &Dispatch<'_>, intent: &EffectIntent) -> DriverOutcome;

    /// ProvenNotExecuted requires atomic closure of every attempt through
    /// the indicated generation, including delayed sends and accepted queues.
    /// Without that fence an empty status lookup is StillUncertain.
    fn reconcile(&self, probe: &Probe<'_>) -> ReconcileOutcome;
}
