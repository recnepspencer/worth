//! Only a covered, installed reservation may cross into provider code.
use super::{Need, Released};
use crate::{
    due,
    lanes::LaneSet,
    publish::driving::{reserve, Reservation},
    EffectPin, Home, ProviderFence,
};
use std::cell::Cell;
use worth_id::BranchId;
use worth_relational::{
    DbRoot, DriveEffectsOp, EffectIntent, Error, GatePass, IdempotencyKey, ReportEffectOp,
    RootDelta,
};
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
    /// The branch that emitted this reserved effect.
    pub fn origin(&self) -> BranchId {
        self.pin.branch
    }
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
    pub(crate) fn home(&self) -> &Home {
        self.home
    }
    pub(crate) fn confirm_renewal(&self, pin: EffectPin) -> Result<(), Error> {
        self.revision.set(pin.revision.ok_or(Error::Poisoned)?);
        Ok(())
    }
}

/// A status-only question. It has no send or renewal operation.
pub struct Probe<'a> {
    pin: &'a EffectPin,
    intent: &'a EffectIntent,
    live: Cell<Option<Timestamp>>,
}
impl Probe<'_> {
    /// Report positive evidence of a lease through this generation. Only
    /// an exact, timely uncertain reply can defer the next question.
    pub fn live_until(&self, end: Timestamp) {
        self.live.set(Some(end));
    }

    pub(crate) fn observed_deadline(&self) -> Option<Timestamp> {
        self.live.get()
    }

    /// The branch that emitted the effect being reconciled.
    pub fn origin(&self) -> BranchId {
        self.pin.branch
    }
    /// The original intent from the same durable reservation as this pin.
    pub fn intent(&self) -> &EffectIntent {
        self.intent
    }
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

pub(crate) enum ProviderCall<'a> {
    Send(Dispatch<'a>, &'a EffectIntent),
    Probe(Probe<'a>),
}

/// Only a reply can have a different disposition at its deadline.
/// A late probe is already uncertain. A late flight must retire its claim.
#[derive(Default)]
pub(crate) struct ReplyExpiry {
    end: Option<Timestamp>,
    retire: Option<Box<dyn FnOnce() -> Result<RootDelta, Error>>>,
}
impl ReplyExpiry {
    pub(in crate::publish) fn has_deadline(&self) -> bool {
        self.end.is_some()
    }
    pub(crate) fn ignore_at(&mut self, end: Timestamp) {
        self.end = Some(end);
    }
    pub(crate) fn retire_at(
        &mut self,
        end: Timestamp,
        retire: impl FnOnce() -> Result<RootDelta, Error> + 'static,
    ) {
        self.end = Some(end);
        self.retire = Some(Box::new(retire));
    }
    pub(super) fn expired(&self, clock: i64) -> bool {
        self.end.is_some_and(|end| clock >= end.unix_micros())
    }
    pub(super) fn retirement(&mut self) -> Result<Option<RootDelta>, Error> {
        self.retire.take().map(|retire| retire()).transpose()
    }
}
impl Home {
    pub(crate) fn publish_reply(
        &self,
        pass: &GatePass<ReportEffectOp>,
        decide: impl FnOnce(&DbRoot, &mut ReplyExpiry) -> Result<Option<RootDelta>, Error>,
    ) -> Result<(), Error> {
        let released = self.release_home(pass, LaneSet::none(), |root, _, expiry| {
            let delta = decide(root, expiry)?;
            Ok::<_, Error>((delta.map(|d| (d, None)), ()))
        })?;
        crate::CommitOutcome::from(released).into_result().map(drop)
    }
    /// The adapter receives a single borrowed call only after installation
    /// and a fresh check of the claim and the published posture.
    pub(crate) fn with_provider_call(
        &self,
        pass: &GatePass<DriveEffectsOp>,
        invoke: impl FnOnce(ProviderCall<'_>) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let released = self.release_home(pass, LaneSet::none(), |root, _, _| {
            let now = self.effect_time()?;
            let page = due::lanes(root, self.incarnation(), true)?;
            for (index, &(dest, lane)) in page.lanes.iter().enumerate() {
                let Some((_, id)) = due::first(root, self.incarnation(), dest, lane, now)? else {
                    continue;
                };
                let additions = vec![page.turn(index, (dest, lane))];
                let (delta, job) = reserve(root, dest, lane, now, id, additions)?;
                return Ok::<_, Error>((Some((delta, None)), job));
            }
            Ok((None, None))
        })?;
        Dispatch::issue(self, pass, released, invoke)
    }
}
impl<'a> Dispatch<'a> {
    fn issue(
        home: &'a Home,
        pass: &GatePass<DriveEffectsOp>,
        released: Released<Option<Reservation>>,
        invoke: impl FnOnce(ProviderCall<'_>) -> Result<(), Error>,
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
        let allowed = home.may_dispatch(pass, &pin, probe);
        if !matches!(allowed, Ok(true)) {
            // A close during sync can refuse dispatch. Drain the unsent
            // claim through the report gate before returning that error.
            if !probe {
                home.finish_send(pin, None)?;
            }
            return allowed.map(|_| true);
        }
        if probe {
            invoke(ProviderCall::Probe(Probe {
                pin: &pin,
                intent: row.intent(),
                live: Cell::new(None),
            }))?;
        } else {
            invoke(ProviderCall::Send(
                Self {
                    home,
                    pin,
                    revision: Cell::new(row.revision()),
                },
                row.intent(),
            ))?;
        }
        Ok(true)
    }
}
