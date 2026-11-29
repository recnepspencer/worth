use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use worth_execution::time::TimeSampler;
use worth_foundational::time::{MonotonicElapsedError, MonotonicInstant};
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;

use super::WorthQueryAuthenticationEventDenial;

pub(super) struct RetainedAuthenticationEvent {
    pub(super) principal: WorthQueryExternalPrincipalIdentity,
    pub(super) expires_at_nanoseconds: u64,
    pub(super) remaining_uses: u32,
    pub(super) revoked: Arc<AtomicBool>,
}

pub(super) struct AuthenticationEventState {
    sampler: Arc<TimeSampler>,
    origin: MonotonicInstant,
    last_reading: u64,
    next_identity: u64,
    pub(super) events: HashMap<u64, RetainedAuthenticationEvent>,
    pub(super) pending: HashMap<u64, WorthQueryExternalPrincipalIdentity>,
    pub(super) invalidated_pending: HashSet<u64>,
    pub(super) expiry_order: BTreeSet<(u64, u64)>,
}

impl AuthenticationEventState {
    pub(super) fn new(sampler: Arc<TimeSampler>) -> Self {
        Self {
            origin: sampler.monotonic(),
            sampler,
            last_reading: 0,
            next_identity: 1,
            events: HashMap::new(),
            pending: HashMap::new(),
            invalidated_pending: HashSet::new(),
            expiry_order: BTreeSet::new(),
        }
    }

    pub(super) fn observe_time(&mut self) -> Result<u64, WorthQueryAuthenticationEventDenial> {
        use WorthQueryAuthenticationEventDenial as Denial;
        let elapsed = self
            .sampler
            .monotonic()
            .checked_duration_since(self.origin)
            .map_err(|cause| match cause {
                MonotonicElapsedError::BootEpochMismatch(_) => Denial::ClockIdentityChanged,
                MonotonicElapsedError::EarlierIsLater => Denial::ClockRegressed,
            })?;
        let now = u64::try_from(elapsed.as_nanos()).map_err(|_| Denial::ClockRangeExceeded)?;
        if now < self.last_reading {
            return Err(Denial::ClockRegressed);
        }
        self.last_reading = now;
        Ok(now)
    }

    pub(super) fn next_identity(&mut self) -> Result<u64, WorthQueryAuthenticationEventDenial> {
        let identity = self.next_identity;
        self.next_identity = identity
            .checked_add(1)
            .ok_or(WorthQueryAuthenticationEventDenial::IdentityExhausted)?;
        Ok(identity)
    }

    pub(super) fn remove_event(&mut self, identity: u64) -> Option<RetainedAuthenticationEvent> {
        let retained = self.events.remove(&identity)?;
        self.expiry_order
            .remove(&(retained.expires_at_nanoseconds, identity));
        Some(retained)
    }

    pub(super) fn discard_expired(&mut self, now: u64) {
        while let Some(&(expires_at, identity)) = self.expiry_order.first() {
            if expires_at > now {
                break;
            }
            self.remove_event(identity);
        }
    }
}
