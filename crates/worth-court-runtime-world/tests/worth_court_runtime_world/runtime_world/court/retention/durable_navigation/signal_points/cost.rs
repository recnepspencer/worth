//! Reconcile published Signal effects across an uncheckpointed World journal.
use super::*;
use std::time::Instant;

#[test]
fn journal_reopen_retains_the_signal_tip_across_tail_sizes() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    for commits in [32, 320] {
        let mut fixture = Fixture::journal(&request);
        let mut tip = root(&mut fixture, &request);
        let base_generation = tip.basis().signal_basis().observation().generation().get();
        for _ in 0..commits {
            tip = publish_signal_on(&fixture, &request, &tip);
        }
        let expected = at(&tip);
        drop(tip);
        let started = Instant::now();
        let fixture = fixture.reopen(&request);
        eprintln!(
            "{commits} published Signal effects reopened in {:?}",
            started.elapsed()
        );
        let recovered = head(&fixture);
        assert_eq!(at(&recovered), expected);
        assert_eq!(
            recovered
                .basis()
                .signal_basis()
                .observation()
                .generation()
                .get(),
            base_generation + commits,
        );
        owners_agree(&fixture, &recovered);
        drop(recovered);
        fixture.finish(&request);
    }
}
