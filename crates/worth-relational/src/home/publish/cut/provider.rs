//! Only a covered, installed reservation may cross into provider code.
use super::{Need, Released};
use crate::home::{
    driving::{reserve, Reservation},
    due,
    effects::rewrite_with,
    lanes::LaneSet,
    Home, ProviderFence,
};
use crate::lifecycle::{DriveEffectsOp, GatePass};
use crate::{EffectIntent, EffectPin, Error, IdempotencyKey};
use std::cell::Cell;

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
    pub(in crate::home) fn home(&self) -> &Home {
        self.home
    }
    pub(in crate::home) fn confirm_renewal(&self, pin: EffectPin) -> Result<(), Error> {
        self.revision.set(pin.revision.ok_or(Error::Poisoned)?);
        Ok(())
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

pub(in crate::home) enum ProviderCall<'a> {
    Send(Dispatch<'a>, &'a EffectIntent),
    Probe(Probe<'a>),
}

impl Home {
    /// The adapter receives a single borrowed call only after installation
    /// and a fresh check of the claim and the published posture.
    pub(in crate::home) fn with_provider_call(
        &self,
        pass: &GatePass<DriveEffectsOp>,
        invoke: impl FnOnce(ProviderCall<'_>) -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let released = self.release_home(pass, LaneSet::none(), |root| {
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
            if !probe {
                home.finish_send(pin, None)?;
            }
            return allowed.map(|_| true);
        }
        if probe {
            invoke(ProviderCall::Probe(Probe { pin: &pin }))?;
        } else {
            invoke(ProviderCall::Send(
                Self {
                    home,
                    pin,
                    revision: Cell::new(row.revision()),
                },
                &row.intent,
            ))?;
        }
        Ok(true)
    }
}
