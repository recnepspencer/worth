//! Lowers portable application resource meaning onto the Bridge's Signal declaration.
use worth_foundational::resource_policy as portable;
use worth_signal::facade as native;

use super::BridgeOwnedAsyncResourcePolicies;

impl From<&portable::AsyncResourcePolicies> for BridgeOwnedAsyncResourcePolicies {
    fn from(policies: &portable::AsyncResourcePolicies) -> Self {
        Self {
            lifecycle: match policies.lifecycle {
                portable::ResourceLifecyclePolicy::Unrequested => {
                    native::ResourceLifecyclePolicyDeclaration::default()
                }
            },
            retry: retry(policies.retry.backoff),
            timeout: timeout(policies.timeout),
            cancellation: cancellation(policies.cancellation.disposition),
            stale_after: stale_after(policies.stale_after),
            supersession: supersession(policies.supersession),
            revalidation: revalidation(policies.revalidation),
            observation: observation(policies.observation),
            output_continuity: output_continuity(policies.output_continuity),
            retention: retention(policies.retention),
            diagnostics: diagnostics(policies.diagnostics),
            replay: replay(policies.replay),
            retry_max_attempts: Some(policies.retry.maximum_attempts.get()),
            retry_deterministic_jitter: policies.retry.deterministic_jitter.map(duration),
            cancellation_grace_period: policies.cancellation.grace_period.map(duration),
        }
    }
}

fn duration(value: portable::ResourcePolicyDuration) -> native::TemporalDuration {
    native::TemporalDuration::temporal_duration(value.nanoseconds())
        .expect("portable policy durations are positive")
}

fn retry(policy: portable::ResourceRetryBackoff) -> native::ResourceRetryPolicyDeclaration {
    use native::ResourceRetryPolicyDeclaration as Native;
    use portable::ResourceRetryBackoff as Portable;
    match policy {
        Portable::Disabled => Native::Disabled,
        Portable::FixedDelay { delay } => Native::FixedDelay {
            delay: duration(delay),
        },
        Portable::ExponentialBackoff {
            initial_delay,
            multiplier,
        } => Native::ExponentialBackoff {
            initial_delay: duration(initial_delay),
            multiplier,
        },
        Portable::CappedExponentialBackoff {
            initial_delay,
            multiplier,
            max_delay,
        } => Native::CappedExponentialBackoff {
            initial_delay: duration(initial_delay),
            multiplier,
            max_delay: duration(max_delay),
        },
        Portable::RuntimeBackoff { delay } => Native::RuntimeBackoff {
            delay: duration(delay),
        },
    }
}

fn timeout(policy: portable::ResourceTimeoutPolicy) -> native::ResourceTimeoutPolicyDeclaration {
    use native::ResourceTimeoutPolicyDeclaration as Native;
    use portable::ResourceTimeoutPolicy as Portable;
    match policy {
        Portable::Disabled => Native::Disabled,
        Portable::TransactionInheritedDeadline => Native::TransactionInheritedDeadline,
        Portable::RuntimeInheritedDeadline => Native::RuntimeInheritedDeadline,
        Portable::PerAttemptTimeout { timeout } => Native::PerAttemptTimeout {
            timeout: duration(timeout),
        },
        Portable::FixedTimeout { timeout } => Native::FixedTimeout {
            timeout: duration(timeout),
        },
        Portable::TotalRequestLifetimeTimeout { timeout } => Native::TotalRequestLifetimeTimeout {
            timeout: duration(timeout),
        },
        Portable::ProgressHeartbeatExtension {
            timeout,
            heartbeat_extension,
        } => Native::ProgressHeartbeatExtension {
            timeout: duration(timeout),
            heartbeat_extension: duration(heartbeat_extension),
        },
        Portable::TerminalTimeout { timeout } => Native::TerminalTimeout {
            timeout: duration(timeout),
        },
        Portable::RevalidationEligibleTimeout { timeout } => Native::RevalidationEligibleTimeout {
            timeout: duration(timeout),
        },
        Portable::RuntimeTimeout { timeout } => Native::RuntimeTimeout {
            timeout: duration(timeout),
        },
    }
}

fn cancellation(
    policy: portable::ResourceCancellationDisposition,
) -> native::ResourceCancellationPolicyDeclaration {
    use native::ResourceCancellationPolicyDeclaration as Native;
    use portable::ResourceCancellationDisposition as Portable;
    match policy {
        Portable::RuntimeDenialOnly => Native::RuntimeDenialOnly,
        Portable::BestEffortHostSignalAndRuntimeDenial => {
            Native::BestEffortHostSignalAndRuntimeDenial
        }
    }
}

fn stale_after(
    policy: portable::ResourceStaleAfterPolicy,
) -> native::ResourceStaleAfterPolicyDeclaration {
    use native::ResourceStaleAfterPolicyDeclaration as Native;
    use portable::ResourceStaleAfterPolicy as Portable;
    match policy {
        Portable::Disabled => Native::Disabled,
        Portable::RuntimeStaleAfter { stale_after } => Native::RuntimeStaleAfter {
            stale_after: duration(stale_after),
        },
    }
}

fn supersession(
    policy: portable::ResourceSupersessionPolicy,
) -> native::ResourceSupersessionPolicyDeclaration {
    use native::ResourceSupersessionPolicyDeclaration as Native;
    use portable::ResourceSupersessionPolicy as Portable;
    match policy {
        Portable::NewGenerationSupersedesPrior => Native::NewGenerationSupersedesPrior,
        Portable::OverlappingGenerationRetainsOldHostWork => {
            Native::OverlappingGenerationRetainsOldHostWork
        }
        Portable::OverlappingGenerationCancelsOldHostWork => {
            Native::OverlappingGenerationCancelsOldHostWork
        }
        Portable::IntentEquivalentCoalescesToActive => Native::IntentEquivalentCoalescesToActive,
    }
}

fn revalidation(
    policy: portable::ResourceRevalidationPolicy,
) -> native::ResourceRevalidationPolicyDeclaration {
    use native::ResourceRevalidationPolicyDeclaration as Native;
    use portable::ResourceRevalidationPolicy as Portable;
    match policy {
        Portable::ExplicitIntentOnly => Native::ExplicitIntentOnly,
        Portable::ExplicitOrActiveHandleForced => Native::ExplicitOrActiveHandleForced,
        Portable::ExplicitOrStaleAfterFulfilled => Native::ExplicitOrStaleAfterFulfilled,
        Portable::ExplicitOrStaleAfterFulfilledOrActiveHandleForced => {
            Native::ExplicitOrStaleAfterFulfilledOrActiveHandleForced
        }
        Portable::ExplicitOrDependencyChange => Native::ExplicitOrDependencyChange,
        Portable::ExplicitOrDependencyChangeOrActiveHandleForced => {
            Native::ExplicitOrDependencyChangeOrActiveHandleForced
        }
        Portable::ExplicitOrObserverDemand => Native::ExplicitOrObserverDemand,
        Portable::ExplicitOrObserverDemandOrActiveHandleForced => {
            Native::ExplicitOrObserverDemandOrActiveHandleForced
        }
        Portable::ExplicitOrDependencyChangeOrObserverDemand => {
            Native::ExplicitOrDependencyChangeOrObserverDemand
        }
        Portable::ExplicitOrDependencyChangeOrObserverDemandOrActiveHandleForced => {
            Native::ExplicitOrDependencyChangeOrObserverDemandOrActiveHandleForced
        }
        Portable::ExplicitOrTerminalState => Native::ExplicitOrTerminalState,
        Portable::ExplicitOrTerminalStateOrActiveHandleForced => {
            Native::ExplicitOrTerminalStateOrActiveHandleForced
        }
        Portable::ExplicitOrFulfilledLifecycle => Native::ExplicitOrFulfilledLifecycle,
        Portable::ExplicitOrFulfilledLifecycleOrActiveHandleForced => {
            Native::ExplicitOrFulfilledLifecycleOrActiveHandleForced
        }
    }
}

fn observation(
    policy: portable::ResourceObservationPolicy,
) -> native::ResourceObservationPolicyDeclaration {
    use native::ResourceObservationPolicyDeclaration as Native;
    use portable::ResourceObservationPolicy as Portable;
    match policy {
        Portable::LifecycleOnly => Native::LifecycleOnly,
        Portable::LifecycleAndOutput => Native::LifecycleAndOutput,
        Portable::LifecycleOutputAndDeniedCompletion => Native::LifecycleOutputAndDeniedCompletion,
        Portable::LifecycleOutputAndRetrySchedule => Native::LifecycleOutputAndRetrySchedule,
        Portable::LifecycleOutputAndDeniedCompletionAndRetrySchedule => {
            Native::LifecycleOutputAndDeniedCompletionAndRetrySchedule
        }
    }
}

fn output_continuity(
    policy: portable::ResourceOutputContinuityPolicy,
) -> native::ResourceOutputContinuityPolicyDeclaration {
    use native::ResourceOutputContinuityPolicyDeclaration as Native;
    use portable::ResourceOutputContinuityPolicy as Portable;
    match policy {
        Portable::KeepLastGood => Native::PreserveLifecycleOutputSeparation,
        Portable::HideWhilePending => Native::HideWhilePending,
        Portable::HideAfterRejection => Native::HideAfterRejection,
        Portable::HideAfterTimeout => Native::HideAfterTimeout,
        Portable::HideAfterCancellation => Native::HideAfterCancellation,
        Portable::HideAfterSupersession => Native::HideAfterSupersession,
    }
}

fn retention(
    policy: portable::ResourceRetentionPolicy,
) -> native::ResourceRetentionPolicyDeclaration {
    use native::ResourceRetentionPolicyDeclaration as Native;
    use portable::ResourceRetentionPolicy as Portable;
    match policy {
        Portable::RetainAllTransitions => Native::RetainAllTransitions,
        Portable::RetainOperationalLifecycleSummary => Native::RetainOperationalLifecycleSummary,
        Portable::TerminalSummariesOnly => Native::TerminalSummariesOnly,
        Portable::CompactSuperseded => Native::CompactSuperseded,
        Portable::CompactCancelled => Native::CompactCancelled,
        Portable::CompactTimedOut => Native::CompactTimedOut,
    }
}

fn diagnostics(
    policy: portable::ResourceDiagnosticsPolicy,
) -> native::ResourceDiagnosticsPolicyDeclaration {
    use native::ResourceDiagnosticsPolicyDeclaration as Native;
    use portable::ResourceDiagnosticsPolicy as Portable;
    match policy {
        Portable::RetainedOnly => Native::RetainedOnly,
        Portable::BudgetedExpansion {
            max_replay_reconstruction_width,
        } => Native::BudgetedExpansion {
            max_replay_reconstruction_width,
        },
        Portable::ForensicExpansionBudget {
            max_replay_reconstruction_width,
            max_forensic_reconstruction_width,
        } => Native::ForensicExpansionBudget {
            max_replay_reconstruction_width,
            max_forensic_reconstruction_width,
        },
        Portable::DenyColdExpansion => Native::DenyColdExpansion,
    }
}

fn replay(policy: portable::ResourceReplayPolicy) -> native::ResourceReplayPolicyDeclaration {
    use native::ResourceReplayPolicyDeclaration as Native;
    use portable::ResourceReplayPolicy as Portable;
    match policy {
        Portable::IdenticalOnly => Native::IdenticalOnly,
        Portable::CompatibleParameterExpansion => Native::CompatibleParameterExpansion,
        Portable::CompatibleRetentionNarrowing => Native::CompatibleRetentionNarrowing,
        Portable::CompatibleDiagnosticsRichnessChange => {
            Native::CompatibleDiagnosticsRichnessChange
        }
        Portable::CompatibleParameterExpansionAndRetentionNarrowing => {
            Native::CompatibleParameterExpansionAndRetentionNarrowing
        }
        Portable::CompatibleParameterExpansionAndDiagnosticsRichnessChange => {
            Native::CompatibleParameterExpansionAndDiagnosticsRichnessChange
        }
        Portable::CompatibleParameterExpansionAndRetentionNarrowingAndDiagnosticsRichnessChange => {
            Native::CompatibleParameterExpansionAndRetentionNarrowingAndDiagnosticsRichnessChange
        }
        Portable::CompatibleRetentionNarrowingAndDiagnosticsRichnessChange => {
            Native::CompatibleRetentionNarrowingAndDiagnosticsRichnessChange
        }
        Portable::DenyOnUnknownOrMissing => Native::DenyOnUnknownOrMissing,
    }
}
