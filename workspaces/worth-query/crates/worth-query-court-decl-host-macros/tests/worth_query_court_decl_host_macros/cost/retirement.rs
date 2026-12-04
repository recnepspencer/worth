//! A retirement denial that waiting cannot change returns directly.
use crate::workflow_birth_time_dx::home_lifecycle::open_bound_home;
use std::num::NonZeroUsize;
use std::time::Duration;
use worth_query_host::facade::runtime::{ExecutionBudget, ExecutionRequestPolicy};
use worth_query_host::facade::{WorthQueryHomeRetirementStop, DEFAULT_HOST_EXECUTION_POLICY};

#[test]
fn retirement_returns_a_permanent_admission_denial_without_backoff() {
    let home = open_bound_home();
    let default = DEFAULT_HOST_EXECUTION_POLICY;
    let refused_policy = ExecutionRequestPolicy::new(
        default.posture(),
        default.determinism(),
        ExecutionBudget::new(NonZeroUsize::MAX, default.charged_memory_bytes(), None),
    );
    let started = std::time::Instant::now();
    let refusal = home
        .retire_with_backoff(refused_policy, Duration::from_secs(2))
        .unwrap_err();
    assert!(matches!(
        refusal.cause(),
        WorthQueryHomeRetirementStop::Admission(_)
    ));
    assert!(started.elapsed() < Duration::from_millis(5));
    refusal
        .retry(default)
        .expect("the original owner remains available");
}
