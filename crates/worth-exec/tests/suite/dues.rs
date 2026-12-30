use worth_exec::{
    issue_root_work, unbounded_budget, uncancellable_token, BatchRun, ChargedBytes, Dues,
    ExecutionRequestPolicy,
};

fn reading(n: u64) -> [u8; 32] {
    let mut key = [0; 32];
    key[..8].copy_from_slice(&n.to_be_bytes());
    key
}

#[test]
fn wide_independent_publications_settle_exactly_once() {
    let dues = Dues::default();
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        uncancellable_token(),
    );
    let runs: Vec<_> = (0..5000u64)
        .map(|n| {
            let run = BatchRun::default();
            let piece = dues.start(&run);
            work.charge(1, ChargedBytes::ZERO).unwrap();
            piece.published((reading(n), n), None);
            run.spent(&work);
            run
        })
        .collect();
    let mut settle = dues.settling(runs.clone());
    for run in &runs {
        assert!(settle(run));
        assert!(!settle(run));
    }
    assert!((0..5000).all(|n| dues.collect(reading(n)).is_none()));
    assert_eq!(work.ledger().work_units(), 5000);
}

#[test]
fn unpaid_dependencies_propagate_backwards_through_free_runs() {
    let dues = Dues::default();
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        uncancellable_token(),
    );
    let runs: Vec<_> = (0..5000u64)
        .map(|n| {
            let run = BatchRun::default();
            let piece = dues.start(&run);
            if n == 4999 {
                work.charge(1, ChargedBytes::ZERO).unwrap();
            } else {
                piece.found([0; 32], Some(n + 1));
            }
            piece.published(([0; 32], n), None);
            run.spent(&work);
            run
        })
        .collect();
    let mut settle = dues.settling(runs.clone());
    assert!(!settle(&runs[0]));
    assert!(settle(&runs[4999]));
    assert!(dues.collect([0; 32]).is_none());
}
