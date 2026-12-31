//! Issuance windows and provider key caching for one identity service.
use crate::Error;
use std::{num::NonZeroU32, time::Duration};
use worth_query_host::TickSpan;
use worth_signal::{Backoff, FlightPolicy, RetryLimit, RetryPolicy};

/// Shorter credential windows apply at issuance. Retention only determines
/// how long an expired, unspent grant can still be recognized.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug)]
pub struct SsoLifetimePolicy {
    pub code_exchange: TickSpan,
    pub code_retention: TickSpan,
    pub transaction: TickSpan,
    pub ceremony: TickSpan,
    pub provider_keys: FlightPolicy,
    pub provider_wait: Duration,
}

impl Default for SsoLifetimePolicy {
    fn default() -> Self {
        let secs = |n| TickSpan::from_secs(n).unwrap_or(TickSpan::ONE);
        Self {
            code_exchange: secs(60),
            code_retention: secs(300),
            transaction: secs(600),
            ceremony: secs(300),
            provider_keys: FlightPolicy {
                retry: RetryPolicy {
                    limit: RetryLimit::Attempts(NonZeroU32::MIN.saturating_add(2)),
                    backoff: Backoff::Exponential {
                        initial: secs(1),
                        cap: secs(30),
                    },
                },
                max_age: secs(3600),
                stale: secs(3600),
                cooldown: secs(60),
            },
            provider_wait: Duration::from_secs(30),
        }
    }
}

impl SsoLifetimePolicy {
    pub(super) fn validate(self) -> Result<(), Error> {
        let max = Self::default();
        if self.code_exchange > max.code_exchange
            || self.code_retention < self.code_exchange
            || self.transaction > max.transaction
            || self.ceremony > max.ceremony
            || self.provider_keys.max_age > max.provider_keys.max_age
            || self.provider_keys.stale > max.provider_keys.stale
            || self.provider_wait.is_zero()
            || matches!(self.provider_keys.retry.limit, RetryLimit::WhileDemanded)
            || matches!(self.provider_keys.retry.backoff, Backoff::Exponential { initial, cap } if initial > cap)
        {
            return Err(Error::InvalidConfig);
        }
        Ok(())
    }
}
