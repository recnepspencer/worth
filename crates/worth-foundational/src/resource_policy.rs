//! Portable declarations for built-in asynchronous resource policies.
use core::num::{NonZeroU32, NonZeroU64};

use serde::{Deserialize, Serialize};

/// Positive duration in nanoseconds on the application resource clock.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ResourcePolicyDuration(NonZeroU64);

impl ResourcePolicyDuration {
    pub const fn from_nanos(nanoseconds: NonZeroU64) -> Self {
        Self(nanoseconds)
    }

    pub const fn nanoseconds(self) -> u64 {
        self.0.get()
    }
}

impl TryFrom<core::time::Duration> for ResourcePolicyDuration {
    type Error = core::num::TryFromIntError;

    fn try_from(duration: core::time::Duration) -> Result<Self, Self::Error> {
        NonZeroU64::try_from(u64::try_from(duration.as_nanos())?).map(Self)
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AsyncResourcePolicies {
    pub lifecycle: ResourceLifecyclePolicy,
    pub retry: ResourceRetryPolicy,
    pub timeout: ResourceTimeoutPolicy,
    pub cancellation: ResourceCancellationPolicy,
    pub stale_after: ResourceStaleAfterPolicy,
    pub supersession: ResourceSupersessionPolicy,
    pub revalidation: ResourceRevalidationPolicy,
    pub observation: ResourceObservationPolicy,
    pub output_continuity: ResourceOutputContinuityPolicy,
    pub retention: ResourceRetentionPolicy,
    pub diagnostics: ResourceDiagnosticsPolicy,
    pub replay: ResourceReplayPolicy,
}

// The former constructor required all three timing values explicitly. The
// default profile chooses one attempt and positive one-millisecond timings.
impl Default for AsyncResourcePolicies {
    fn default() -> Self {
        let millisecond = ResourcePolicyDuration::from_nanos(
            NonZeroU64::new(1_000_000).expect("positive duration"),
        );
        Self::fixed_delay_request_response(NonZeroU32::MIN, millisecond, millisecond)
    }
}

impl AsyncResourcePolicies {
    /// The original Query request-response profile.
    pub fn fixed_delay_request_response(
        maximum_attempts: NonZeroU32,
        delay: ResourcePolicyDuration,
        timeout: ResourcePolicyDuration,
    ) -> Self {
        Self {
            lifecycle: ResourceLifecyclePolicy::Unrequested,
            retry: ResourceRetryPolicy {
                maximum_attempts,
                backoff: ResourceRetryBackoff::FixedDelay { delay },
                deterministic_jitter: None,
            },
            timeout: ResourceTimeoutPolicy::PerAttemptTimeout { timeout },
            cancellation: ResourceCancellationPolicy::default(),
            stale_after: ResourceStaleAfterPolicy::Disabled,
            supersession: ResourceSupersessionPolicy::NewGenerationSupersedesPrior,
            revalidation: ResourceRevalidationPolicy::ExplicitIntentOnly,
            observation: ResourceObservationPolicy::LifecycleOnly,
            output_continuity: ResourceOutputContinuityPolicy::KeepLastGood,
            retention: ResourceRetentionPolicy::TerminalSummariesOnly,
            diagnostics: ResourceDiagnosticsPolicy::BudgetedExpansion {
                max_replay_reconstruction_width: u32::MAX,
            },
            replay: ResourceReplayPolicy::CompatibleParameterExpansionAndRetentionNarrowingAndDiagnosticsRichnessChange,
        }
    }

    /// Returns the old profile only when every family has its implicit
    /// historical meaning and both durations fit its millisecond encoding.
    pub fn fixed_delay_archive_profile(&self) -> Option<(u32, u64, u64)> {
        let ResourceRetryBackoff::FixedDelay { delay } = self.retry.backoff else {
            return None;
        };
        let ResourceTimeoutPolicy::PerAttemptTimeout { timeout } = self.timeout else {
            return None;
        };
        let delay_ns = delay.nanoseconds();
        let timeout_ns = timeout.nanoseconds();
        if !delay_ns.is_multiple_of(1_000_000)
            || !timeout_ns.is_multiple_of(1_000_000)
            || *self
                != Self::fixed_delay_request_response(self.retry.maximum_attempts, delay, timeout)
        {
            return None;
        }
        Some((
            self.retry.maximum_attempts.get(),
            delay_ns / 1_000_000,
            timeout_ns / 1_000_000,
        ))
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum ResourceLifecyclePolicy {
    Unrequested,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceRetryPolicy {
    pub maximum_attempts: NonZeroU32,
    pub backoff: ResourceRetryBackoff,
    pub deterministic_jitter: Option<ResourcePolicyDuration>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceCancellationPolicy {
    pub disposition: ResourceCancellationDisposition,
    pub grace_period: Option<ResourcePolicyDuration>,
}

impl Default for ResourceCancellationPolicy {
    fn default() -> Self {
        Self {
            disposition: ResourceCancellationDisposition::BestEffortHostSignalAndRuntimeDenial,
            grace_period: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceRetryBackoff {
    Disabled,
    FixedDelay {
        delay: ResourcePolicyDuration,
    },
    ExponentialBackoff {
        initial_delay: ResourcePolicyDuration,
        multiplier: u32,
    },
    CappedExponentialBackoff {
        initial_delay: ResourcePolicyDuration,
        multiplier: u32,
        max_delay: ResourcePolicyDuration,
    },
    RuntimeBackoff {
        delay: ResourcePolicyDuration,
    },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceTimeoutPolicy {
    Disabled,
    TransactionInheritedDeadline,
    RuntimeInheritedDeadline,
    PerAttemptTimeout {
        timeout: ResourcePolicyDuration,
    },
    FixedTimeout {
        timeout: ResourcePolicyDuration,
    },
    TotalRequestLifetimeTimeout {
        timeout: ResourcePolicyDuration,
    },
    ProgressHeartbeatExtension {
        timeout: ResourcePolicyDuration,
        heartbeat_extension: ResourcePolicyDuration,
    },
    TerminalTimeout {
        timeout: ResourcePolicyDuration,
    },
    RevalidationEligibleTimeout {
        timeout: ResourcePolicyDuration,
    },
    RuntimeTimeout {
        timeout: ResourcePolicyDuration,
    },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceCancellationDisposition {
    RuntimeDenialOnly,
    BestEffortHostSignalAndRuntimeDenial,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceStaleAfterPolicy {
    Disabled,
    RuntimeStaleAfter { stale_after: ResourcePolicyDuration },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceSupersessionPolicy {
    NewGenerationSupersedesPrior,
    OverlappingGenerationRetainsOldHostWork,
    OverlappingGenerationCancelsOldHostWork,
    IntentEquivalentCoalescesToActive,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceRevalidationPolicy {
    ExplicitIntentOnly,
    ExplicitOrActiveHandleForced,
    ExplicitOrStaleAfterFulfilled,
    ExplicitOrStaleAfterFulfilledOrActiveHandleForced,
    ExplicitOrDependencyChange,
    ExplicitOrDependencyChangeOrActiveHandleForced,
    ExplicitOrObserverDemand,
    ExplicitOrObserverDemandOrActiveHandleForced,
    ExplicitOrDependencyChangeOrObserverDemand,
    ExplicitOrDependencyChangeOrObserverDemandOrActiveHandleForced,
    ExplicitOrTerminalState,
    ExplicitOrTerminalStateOrActiveHandleForced,
    ExplicitOrFulfilledLifecycle,
    ExplicitOrFulfilledLifecycleOrActiveHandleForced,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceObservationPolicy {
    LifecycleOnly,
    LifecycleAndOutput,
    LifecycleOutputAndDeniedCompletion,
    LifecycleOutputAndRetrySchedule,
    LifecycleOutputAndDeniedCompletionAndRetrySchedule,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceOutputContinuityPolicy {
    KeepLastGood,
    HideWhilePending,
    HideAfterRejection,
    HideAfterTimeout,
    HideAfterCancellation,
    HideAfterSupersession,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceRetentionPolicy {
    RetainAllTransitions,
    RetainOperationalLifecycleSummary,
    TerminalSummariesOnly,
    CompactSuperseded,
    CompactCancelled,
    CompactTimedOut,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceDiagnosticsPolicy {
    RetainedOnly,
    BudgetedExpansion {
        max_replay_reconstruction_width: u32,
    },
    ForensicExpansionBudget {
        max_replay_reconstruction_width: u32,
        max_forensic_reconstruction_width: u32,
    },
    DenyColdExpansion,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum ResourceReplayPolicy {
    IdenticalOnly,
    CompatibleParameterExpansion,
    CompatibleRetentionNarrowing,
    CompatibleDiagnosticsRichnessChange,
    CompatibleParameterExpansionAndRetentionNarrowing,
    CompatibleParameterExpansionAndDiagnosticsRichnessChange,
    CompatibleParameterExpansionAndRetentionNarrowingAndDiagnosticsRichnessChange,
    CompatibleRetentionNarrowingAndDiagnosticsRichnessChange,
    DenyOnUnknownOrMissing,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_fixed_delay_profile_and_submillisecond_duration_are_distinct() {
        let defaults = AsyncResourcePolicies::default();
        assert_eq!(defaults.fixed_delay_archive_profile(), Some((1, 1, 1)));

        let mut submillisecond = defaults;
        submillisecond.timeout = ResourceTimeoutPolicy::PerAttemptTimeout {
            timeout: ResourcePolicyDuration::from_nanos(NonZeroU64::MIN),
        };
        assert_eq!(submillisecond.fixed_delay_archive_profile(), None);
    }
}
