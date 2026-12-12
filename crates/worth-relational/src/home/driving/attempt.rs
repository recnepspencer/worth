use super::{
    admit, current, deadline, due, record, rewrite, Cell, DriveEffectsOp, EffectPin, EffectRetry,
    EffectState, Error, Home, IdempotencyKey, LaneSet, ProviderAttempt, ProviderFence, Timestamp,
};
/// A synchronous, borrowed send. The lease revision is local to this call.
pub struct Dispatch<'a> {
    pub(super) home: &'a Home,
    pub(super) pin: EffectPin,
    pub(super) revision: Cell<u64>,
    pub(super) fence: Option<&'a ProviderFence>,
}
impl Dispatch<'_> {
    pub fn key(&self) -> &IdempotencyKey {
        &self.pin.key
    }
    pub fn attempt(&self) -> ProviderAttempt<'_> {
        ProviderAttempt {
            pin: &self.pin,
            fence: self.fence,
        }
    }
    pub fn pin(&self) -> EffectPin {
        EffectPin {
            fence: self.fence.map(ProviderFence::term),
            ..self.local_pin()
        }
    }
    pub(super) fn local_pin(&self) -> EffectPin {
        EffectPin {
            revision: Some(self.revision.get()),
            ..self.pin
        }
    }
    pub fn renew(&self) -> Result<Timestamp, Error> {
        let home = self.home;
        let pass = admit::<DriveEffectsOp>(&home.shared.admission)?;
        let pin = self.local_pin();
        let mut renewed = None;
        home.publish_home(&pass, LaneSet::none(), |root| {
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
    pub(super) pin: &'a EffectPin,
    pub(super) fence: Option<&'a ProviderFence>,
}
impl Probe<'_> {
    pub fn key(&self) -> &IdempotencyKey {
        &self.pin.key
    }
    pub fn attempt(&self) -> ProviderAttempt<'_> {
        ProviderAttempt {
            pin: self.pin,
            fence: self.fence,
        }
    }
    pub fn through_generation(&self) -> u64 {
        self.pin.generation
    }
    pub fn pin(&self) -> EffectPin {
        EffectPin {
            fence: self.fence.map(ProviderFence::term),
            ..*self.pin
        }
    }
}
