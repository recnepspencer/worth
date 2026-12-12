//! Only a covered, installed reservation may cross into provider code.
use super::{Need, Released};
use crate::effects::deadline;
use crate::home::{
    driving::{current, reserve, Reservation},
    due,
    effects::{record, rewrite, rewrite_with},
    lanes::LaneSet,
    DriveReport, EffectDriver, Home, ProviderFence,
};
use crate::lifecycle::{admit, DriveEffectsOp, GatePass};
use crate::{DriverOutcome, EffectPin, EffectRetry, EffectState, Error, IdempotencyKey};
use std::cell::Cell;
use worth_value::Timestamp;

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
        let (pin, end) = home.publish_change(&pass, LaneSet::none(), |root| {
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
            Ok((rewrite(&row), (EffectPin::new(root.home, &row), end)))
        })?;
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

struct AdmittedDriver<'a> {
    home: &'a Home,
    driver: &'a dyn EffectDriver,
    pass: GatePass<DriveEffectsOp>,
}
impl AdmittedDriver<'_> {
    fn run(
        &self,
        released: Released<Option<Reservation>>,
        counts: &mut DriveReport,
    ) -> Result<bool, Error> {
        let job = match released {
            Released::Applied(receipt, job) if receipt.need == Some(Need::Covered) => job,
            Released::Unchanged(_, None) => return Ok(false),
            Released::Applied(..) | Released::Unchanged(..) => return Err(Error::Poisoned),
            Released::ProvenNoEffect(error) => return Err(error),
            Released::Indeterminate(error) => return Err(Error::OutcomeUnknown(Box::new(error))),
        };
        let Some(job) = job else {
            return Ok(true);
        };
        let Reservation { row, pin, probe } = job;
        let allowed = self.home.may_dispatch(&self.pass, &pin, probe);
        if !matches!(allowed, Ok(true)) {
            if !probe {
                self.home.finish_send(pin, None)?;
            }
            return allowed.map(|_| true);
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
        Ok(true)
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
            let released = self.release_home(&admitted.pass, LaneSet::none(), |root| {
                let now = self.effect_time()?;
                let page = due::lanes(root)?;
                for (index, &(dest, lane)) in page.lanes.iter().enumerate() {
                    let Some((_, id)) = due::first(root, dest, lane, now)? else {
                        continue;
                    };
                    let mut additions = vec![page.turn(index, (dest, lane))];
                    let (row, job) = reserve(root, dest, lane, now, id, &mut additions)?;
                    let delta = rewrite_with(&row, additions);
                    return Ok::<_, Error>((Some((delta, None)), job));
                }
                Ok((None, None))
            })?;
            if !admitted.run(released, &mut counts)? {
                break;
            }
        }
        Ok(counts)
    }
}
