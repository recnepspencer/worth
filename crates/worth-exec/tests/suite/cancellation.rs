//! Cancellation stops work at its next checkpoint, under every policy.
use worth_exec::{issue_root_work, unbounded_budget};
use worth_exec::{CancellationSource, ChargedBytes, Error};

use crate::policies;

#[test]
fn work_cancelled_before_it_starts_runs_nothing() {
    let source = CancellationSource::new();
    source.cancel();
    for policy in policies() {
        let work = issue_root_work(policy, unbounded_budget(), source.token());
        let answer = work.map_ordered(&[1, 2, 3], |_, &item| Ok::<_, Error>(item));
        assert_eq!(answer, Err(Error::Cancelled));
        assert_eq!(work.ledger().work_units(), 0);
        assert_eq!(work.charge(1, ChargedBytes::ZERO), Err(Error::Cancelled));
    }
}

#[test]
fn work_cancelled_by_an_item_refuses_with_cancelled() {
    let items: Vec<usize> = (0..200).collect();
    for policy in policies() {
        let source = CancellationSource::new();
        let work = issue_root_work(policy, unbounded_budget(), source.token());
        let answer = work.map_ordered(&items, |work, &item| {
            if item == 20 {
                source.cancel();
            }
            work.charge(1, ChargedBytes::ZERO)?;
            Ok::<_, Error>(item)
        });
        assert_eq!(answer, Err(Error::Cancelled), "{policy:?}");
        assert!(
            work.ledger().work_units() <= 20,
            "nothing after the cancelling item counts"
        );
        assert!(source.is_cancelled() && work.is_cancelled());
    }
}

#[test]
fn a_token_without_a_source_is_never_cancelled() {
    let token = worth_exec::uncancellable_token();
    assert!(!token.is_cancelled());
}
