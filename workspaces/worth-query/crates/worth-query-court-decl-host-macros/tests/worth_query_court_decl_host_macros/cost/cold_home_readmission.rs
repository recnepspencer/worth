//! Allocation and time scaling of Directory Home readmission.
use std::path::Path;
use std::time::{Duration, Instant};

use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;

use crate::branch_merge_dx::naming::{
    cold_readmission::{archive_round_trip, observe_historical, observe_reopened, prepared},
    open,
};

fn reopen(path: &Path, clock: &WorthQueryAdmissionClock) -> (usize, usize, Duration) {
    let mut home = None;
    let start = Instant::now();
    let (calls, bytes) = super::measure(|| home = Some(open(Some(path), clock)));
    let elapsed = start.elapsed();
    observe_reopened(home.unwrap(), clock);
    (calls, bytes, elapsed)
}

#[test]
fn cold_readmission_allocations_and_time_follow_live_state_after_retired_churn() {
    let clock = WorthQueryAdmissionClock::system();
    let (small, small_revision) = prepared("cold-custody", 2, &clock);
    let (large, large_revision) = prepared("cold-custody-churned", 20, &clock);
    archive_round_trip(&small, &clock);
    archive_round_trip(&large, &clock);

    let mut low = Vec::new();
    let mut high = Vec::new();
    for _ in 0..7 {
        low.push(reopen(&small, &clock));
        high.push(reopen(&large, &clock));
    }
    let median = |mut counts: Vec<f64>| {
        counts.sort_by(f64::total_cmp);
        counts[counts.len() / 2]
    };
    let low_calls = median(low.iter().map(|row| row.0 as f64).collect());
    let high_calls = median(high.iter().map(|row| row.0 as f64).collect());
    let low_bytes = median(low.iter().map(|row| row.1 as f64).collect());
    let high_bytes = median(high.iter().map(|row| row.1 as f64).collect());
    let low_time = median(low.iter().map(|row| row.2.as_secs_f64()).collect());
    let high_time = median(high.iter().map(|row| row.2.as_secs_f64()).collect());
    eprintln!("2 to 20 retired forks/reviews: {low_calls} to {high_calls} allocations, {low_bytes} to {high_bytes} bytes, {low_time:.4} to {high_time:.4} seconds");
    observe_historical(&small, &clock, small_revision);
    observe_historical(&large, &clock, large_revision);
    assert!(high_calls <= 1.15 * low_calls);
    assert!(high_bytes <= 1.15 * low_bytes);
    assert!(high_time <= 1.15 * low_time);
}
