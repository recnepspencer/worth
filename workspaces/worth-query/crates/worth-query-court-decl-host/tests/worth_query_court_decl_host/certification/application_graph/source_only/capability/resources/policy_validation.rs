use super::definition::*;
use std::num::{NonZeroU32, NonZeroU64};

type Definition = ApplicationResourceDefinition<CapabilitySchema, Resource>;
use ApplicationResourceDefinitionDenial::InvalidTemporalPolicy;

fn duration_ms(value: u64) -> ResourcePolicyDuration {
    ResourcePolicyDuration::from_nanos(NonZeroU64::new(value * 1_000_000).unwrap())
}

fn resource() -> Definition {
    definition(ResourceOutputContinuityPolicy::KeepLastGood)
}

#[test]
fn public_retry_setters_refuse_invalid_backoff_and_disabled_retry_conflicts() {
    let initial_delay = duration_ms(2);
    let valid = ResourceRetryPolicy {
        maximum_attempts: NonZeroU32::MIN,
        backoff: ResourceRetryBackoff::Disabled,
        deterministic_jitter: None,
    };
    assert!(resource().with_retry(valid).is_ok());
    for retry in [
        ResourceRetryPolicy {
            backoff: ResourceRetryBackoff::CappedExponentialBackoff {
                initial_delay,
                multiplier: 2,
                max_delay: duration_ms(1),
            },
            ..valid
        },
        ResourceRetryPolicy {
            backoff: ResourceRetryBackoff::ExponentialBackoff {
                initial_delay,
                multiplier: 1,
            },
            ..valid
        },
        ResourceRetryPolicy {
            maximum_attempts: NonZeroU32::new(2).unwrap(),
            ..valid
        },
        ResourceRetryPolicy {
            deterministic_jitter: Some(duration_ms(1)),
            ..valid
        },
    ] {
        assert!(matches!(
            resource().with_retry(retry),
            Err(InvalidTemporalPolicy)
        ));
        let mut policies = resource().policies().clone();
        policies.retry = retry;
        assert!(matches!(
            resource().with_policies(policies),
            Err(InvalidTemporalPolicy)
        ));
    }
}

#[test]
fn stale_revalidation_requires_a_stale_after_duration() {
    for revalidation in [
        ResourceRevalidationPolicy::ExplicitOrStaleAfterFulfilled,
        ResourceRevalidationPolicy::ExplicitOrStaleAfterFulfilledOrActiveHandleForced,
    ] {
        assert!(matches!(
            resource()
                .with_revalidation(revalidation)
                .unwrap()
                .with_stale_after(ResourceStaleAfterPolicy::Disabled),
            Err(InvalidTemporalPolicy)
        ));
        let disabled = resource()
            .with_revalidation(ResourceRevalidationPolicy::ExplicitIntentOnly)
            .unwrap()
            .with_stale_after(ResourceStaleAfterPolicy::Disabled)
            .unwrap();
        let mut policies = disabled.policies().clone();
        policies.revalidation = revalidation;
        assert!(matches!(
            disabled.with_revalidation(revalidation),
            Err(InvalidTemporalPolicy)
        ));
        assert!(matches!(
            resource().with_policies(policies),
            Err(InvalidTemporalPolicy)
        ));
    }
}

#[test]
fn cancellation_grace_period_requires_a_host_signal() {
    let runtime_only = ResourceCancellationPolicy {
        disposition: ResourceCancellationDisposition::RuntimeDenialOnly,
        grace_period: None,
    };
    assert!(resource().with_cancellation(runtime_only).is_ok());
    let cancellation = ResourceCancellationPolicy {
        grace_period: Some(duration_ms(1)),
        ..runtime_only
    };
    assert!(matches!(
        resource().with_cancellation(cancellation),
        Err(InvalidTemporalPolicy)
    ));
    let mut policies = resource().policies().clone();
    policies.cancellation = cancellation;
    assert!(matches!(
        resource().with_policies(policies),
        Err(InvalidTemporalPolicy)
    ));
}
