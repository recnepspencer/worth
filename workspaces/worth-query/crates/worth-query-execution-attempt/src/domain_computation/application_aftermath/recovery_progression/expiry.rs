//! Runtime-clock recovery expiry evaluation (R8.31 / Gate 8.7).

use std::{convert::Infallible, sync::Arc, time::Duration};

use crate::domain_computation::runtime_time::WorthQueryRuntimeClock;
use worth_execution::MonotonicClock;
use worth_foundational::time::MonotonicInstant;
use worth_proof::{
    evaluate_freshness, AuthorityRevalidationRequired, CurrentValidity, EvaluatedFreshness,
    FreshnessEvaluation, FreshnessPolicy, FreshnessScopedBasis, FreshnessSource, FreshnessVerdict,
};

use super::super::recovery_handle::{
    WorthQueryRecoveryHandle, WorthQueryRecoveryHandleAuthorityIdentity,
};
use worth_query_execution_runtime::facade::{
    WorthQueryRecoveryHandleDenial, WorthQueryRecoveryHandleDenialKind,
};

#[derive(Debug)]
struct WorthQueryRecoveryExpiryBasis {
    expiry: RecoveryCustodyExpiry,
    handle: WorthQueryRecoveryHandleAuthorityIdentity,
}

#[derive(Clone, Debug)]
pub(crate) enum RecoveryCustodyExpiry {
    Unbounded,
    Bound(MonotonicInstant),
    Unavailable,
}

impl RecoveryCustodyExpiry {
    pub(crate) fn bind(clock: &WorthQueryRuntimeClock, unix_ms: Option<u64>) -> Self {
        let Some(unix_ms) = unix_ms else {
            return Self::Unbounded;
        };
        let clock = MonotonicClock::from_sampler(Arc::clone(clock.sampler()));
        match clock
            .deadline_at_unix_time(Duration::from_millis(unix_ms))
            .and_then(|deadline| deadline.coordinate_on(&clock))
        {
            Some(at) => Self::Bound(at),
            None => Self::Unavailable,
        }
    }

    fn is_current(&self, observed: MonotonicInstant) -> bool {
        match self {
            Self::Unbounded => true,
            Self::Bound(at) => observed
                .cmp_same_epoch(*at)
                .ok()
                .is_some_and(std::cmp::Ordering::is_lt),
            Self::Unavailable => false,
        }
    }
}

struct RecoveryCustodyClock(Arc<worth_execution::time::TimeSampler>);

impl FreshnessSource for RecoveryCustodyClock {
    type Sample = MonotonicInstant;
    type Error = Infallible;

    fn sample(&self) -> Result<Self::Sample, Self::Error> {
        Ok(self.0.monotonic())
    }
}

struct WorthQueryRecoveryExpiryPolicy;

type WorthQueryRecoveryFreshnessEvaluation = FreshnessEvaluation<
    RecoveryCustodyClock,
    WorthQueryRecoveryExpiryPolicy,
    WorthQueryRecoveryExpiryBasis,
>;

/// Runtime-clock evidence that this exact handle remains current.
#[derive(Debug)]
pub struct WorthQueryRecoveryCurrentDecision {
    scoped: FreshnessScopedBasis<CurrentValidity, WorthQueryRecoveryFreshnessEvaluation>,
}

/// Runtime-clock evidence that this exact handle crossed its expiry deadline.
#[derive(Debug)]
pub struct WorthQueryRecoveryExpiryDecision {
    scoped:
        FreshnessScopedBasis<AuthorityRevalidationRequired, WorthQueryRecoveryFreshnessEvaluation>,
}

/// Typed result of sampling the runtime clock for one exact recovery handle.
#[derive(Debug)]
pub enum WorthQueryRecoveryExpiryEvaluation {
    Current(WorthQueryRecoveryCurrentDecision),
    Expired(WorthQueryRecoveryExpiryDecision),
}

impl FreshnessPolicy<RecoveryCustodyClock, WorthQueryRecoveryExpiryBasis>
    for WorthQueryRecoveryExpiryPolicy
{
    fn classify(
        &self,
        basis: &WorthQueryRecoveryExpiryBasis,
        observed_at: &MonotonicInstant,
    ) -> FreshnessVerdict {
        if basis.expiry.is_current(*observed_at) {
            FreshnessVerdict::Current
        } else {
            FreshnessVerdict::AuthorityRevalidationRequired
        }
    }
}

impl WorthQueryRecoveryExpiryDecision {
    pub fn sample(&self) -> &MonotonicInstant {
        self.scoped.basis().observed_at().value()
    }

    pub(crate) fn handle_authority(&self) -> WorthQueryRecoveryHandleAuthorityIdentity {
        self.scoped.basis().basis().handle
    }
}

impl WorthQueryRecoveryCurrentDecision {
    pub fn sample(&self) -> &MonotonicInstant {
        self.scoped.basis().observed_at().value()
    }
}

/// Evaluate expiry from the runtime clock. Callers cannot supply the sample.
pub fn evaluate_expiry(
    handle: &WorthQueryRecoveryHandle,
    clock: &WorthQueryRuntimeClock,
) -> Result<WorthQueryRecoveryExpiryEvaluation, WorthQueryRecoveryHandleDenial> {
    if !Arc::ptr_eq(handle.registry_clock().sampler(), clock.sampler()) {
        return Err(WorthQueryRecoveryHandleDenial::new(
            WorthQueryRecoveryHandleDenialKind::ForeignRuntime,
        ));
    }
    let source = RecoveryCustodyClock(Arc::clone(clock.sampler()));
    let evaluated = evaluate_freshness(
        WorthQueryRecoveryExpiryBasis {
            expiry: handle.custody_expiry().clone(),
            handle: handle.authority_identity(),
        },
        &source,
        &WorthQueryRecoveryExpiryPolicy,
    )
    .map_err(|_| {
        WorthQueryRecoveryHandleDenial::new(WorthQueryRecoveryHandleDenialKind::Expired)
    })?;
    match evaluated {
        EvaluatedFreshness::Current(scoped) => Ok(WorthQueryRecoveryExpiryEvaluation::Current(
            WorthQueryRecoveryCurrentDecision { scoped },
        )),
        EvaluatedFreshness::AuthorityRevalidationRequired(scoped) => {
            Ok(WorthQueryRecoveryExpiryEvaluation::Expired(
                WorthQueryRecoveryExpiryDecision { scoped },
            ))
        }
        EvaluatedFreshness::StaleReadable(_) | EvaluatedFreshness::RebindRequired(_) => Err(
            WorthQueryRecoveryHandleDenial::new(WorthQueryRecoveryHandleDenialKind::Expired),
        ),
    }
}

pub fn deny_if_expired(
    handle: &WorthQueryRecoveryHandle,
    clock: &WorthQueryRuntimeClock,
) -> Result<(), WorthQueryRecoveryHandleDenial> {
    if matches!(
        evaluate_expiry(handle, clock)?,
        WorthQueryRecoveryExpiryEvaluation::Expired(_)
    ) {
        Err(WorthQueryRecoveryHandleDenial::new(
            WorthQueryRecoveryHandleDenialKind::Expired,
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_execution::time::ControlledTime;

    #[test]
    fn wall_steps_do_not_extend_or_reopen_recovery_custody() {
        let time = Arc::new(ControlledTime::at_unix_secs(10));
        let clock = WorthQueryRuntimeClock::from(time.clone());
        let expiry = RecoveryCustodyExpiry::bind(&clock, Some(12_000));
        time.step_wall_back(Duration::from_secs(5));
        time.advance(Duration::from_secs(1));
        assert!(expiry.is_current(clock.sampler().monotonic()));
        time.advance(Duration::from_secs(1));
        assert!(!expiry.is_current(clock.sampler().monotonic()));
        time.step_wall_back(Duration::from_secs(3));
        assert!(!expiry.is_current(clock.sampler().monotonic()));
    }
}
