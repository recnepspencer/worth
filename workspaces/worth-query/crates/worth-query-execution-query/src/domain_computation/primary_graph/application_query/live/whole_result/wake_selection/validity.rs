//! A governed wake can use result addresses only while its admission is live.
use std::sync::Arc;
use std::time::Instant;

use worth_execution::{time::system_time_sampler, MonotonicDeadline};
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_capability::ApplicationCapabilityValidityTimeline;

use super::{
    WorthQueryAdmissionClock, WorthQueryApplicationQueryGovernance, WorthQueryRuntimeClock,
};

pub(super) struct WakeValidity {
    principal: MonotonicDeadline,
    capability: Option<CapabilityValidity>,
}

struct CapabilityValidity {
    clock: Arc<WorthQueryRuntimeClock>,
    timeline: ApplicationCapabilityValidityTimeline,
    admitted_at: AspectValue,
    expires: AspectValue,
}

impl WakeValidity {
    pub(super) fn capture(
        clock: &Arc<WorthQueryRuntimeClock>,
        principal_clock: &WorthQueryAdmissionClock,
        principal_valid_until: Instant,
        governance: &WorthQueryApplicationQueryGovernance,
    ) -> Option<Self> {
        // Publication runs under owner locks. Only the system sampler can
        // be called here without invoking an application clock or calendar.
        if !Arc::ptr_eq(principal_clock.sampler(), system_time_sampler()) {
            return None;
        }
        let capability = if let Some(authorization) = governance.authorization() {
            let timeline = authorization.timeline();
            if !Arc::ptr_eq(clock.sampler(), system_time_sampler())
                || timeline == ApplicationCapabilityValidityTimeline::LocalDate
                || authorization.supporting().is_some()
            {
                return None;
            }
            Some(CapabilityValidity {
                clock: Arc::clone(clock),
                timeline,
                admitted_at: authorization.sampled_value().clone(),
                expires: authorization.expiry().clone(),
            })
        } else {
            None
        };
        Some(Self {
            principal: principal_clock.deadline_at(principal_valid_until),
            capability,
        })
    }

    pub(super) fn is_current(&self) -> bool {
        !self.principal.is_elapsed()
            && self.capability.as_ref().is_none_or(|validity| {
                validity.clock.sample(validity.timeline).is_ok_and(|now| {
                    validity.admitted_at <= *now.value() && *now.value() <= validity.expires
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn expired_principal_or_grant_disables_scoped_wakes() {
        let principal_clock = WorthQueryAdmissionClock::system();
        let now = principal_clock.now();
        let future = principal_clock.deadline_at(now + Duration::from_secs(60));
        let past = principal_clock.deadline_at(now);
        let active = WakeValidity {
            principal: future.clone(),
            capability: None,
        };
        assert!(active.is_current());
        let expired_principal = WakeValidity {
            principal: past,
            capability: None,
        };
        assert!(!expired_principal.is_current());
        let expired_grant = WakeValidity {
            principal: future,
            capability: Some(CapabilityValidity {
                clock: Arc::new(WorthQueryRuntimeClock::system()),
                timeline: ApplicationCapabilityValidityTimeline::UnixEpochSeconds,
                admitted_at: AspectValue::UInt64(0),
                expires: AspectValue::UInt64(0),
            }),
        };
        assert!(!expired_grant.is_current());
    }
}
