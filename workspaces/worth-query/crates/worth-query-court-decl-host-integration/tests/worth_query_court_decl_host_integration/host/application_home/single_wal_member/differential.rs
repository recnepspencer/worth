//! Coalesced and per-owner WAL members commit the same Home.
//!
//! Two Directory Homes run the same creates and updates; one coalesces each
//! plain mutation's owner entries into one WAL member, the other publishes one
//! member per entry. Their callers observe the same results and commit ids,
//! their journals hold the same entries at the same positions, and both
//! reopen to the same state answering old keys with the original commits.
use super::super::commit_cost_probe::MediaCost;
use super::super::pending_support::{balance, scope, set};
use super::*;

const STEPS: [(u64, u64); 4] = [
    (0x6466_0001, 21),
    (0x6466_0002, 22),
    (0x6466_0003, 23),
    (0x6466_0004, 24),
];

struct Observed {
    commits: Vec<u64>,
    writes: Vec<u64>,
    journals: Vec<(u64, u64)>,
}

fn run(location: &std::path::Path, coalesce: bool) -> Observed {
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_at(location, StoreCommitDurability::StrictFullSync, execution);
    home.storage().set_journal_coalescing(coalesce);
    let observer = home
        .storage()
        .media_counter_observer()
        .expect("Directory Home");
    let mut observed = Observed {
        commits: Vec::new(),
        writes: Vec::new(),
        journals: Vec::new(),
    };
    for (key, value) in STEPS {
        let before = observer.snapshot();
        let started = Instant::now();
        observed.commits.push(commit(&home, key, value));
        let elapsed_ms = started.elapsed().as_secs_f64() * 1e3;
        let cost = MediaCost::between(before, observer.snapshot());
        println!(
            "coalesce={coalesce} StrictFullSync mutation: {cost:?} elapsed_ms={elapsed_ms:.2}"
        );
        observed.writes.push(cost.writes);
        let (_, live) = scope();
        assert_eq!(balance(home.runtime(), &live), value);
    }
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("Home closes: {refused:?}"))
        .reclaim();
    let home = reopen_at(location, execution);
    let (_, live) = scope();
    assert_eq!(balance(home.runtime(), &live), STEPS[3].1);
    let (key, value) = STEPS[1];
    match set(home.runtime(), &live, key, value).expect("old key replays") {
        WorthQueryApplicationMutationOutcome::RecoveredCommitted(original) => {
            assert_eq!(original.commit_reference().commit_id.0, observed.commits[1]);
        }
        other => panic!("an old key answers its original commit: {other:?}"),
    }
    observed.journals = home
        .inspect_checkpoint(&execution)
        .unwrap()
        .journals
        .iter()
        .map(|journal| (journal.covered, journal.head))
        .collect();
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("reopened Home closes: {refused:?}"))
        .reclaim();
    observed
}

#[test]
fn coalesced_and_per_owner_members_commit_identical_homes_across_reopen() {
    let coalesced = run(&fixture::location(), true);
    let per_owner = run(&fixture::location(), false);
    assert_eq!(coalesced.commits, per_owner.commits, "same commits");
    assert_eq!(
        coalesced.journals, per_owner.journals,
        "same journal entries"
    );
    // Past the first mutation, coalescing is the only difference: one member
    // against one per owner entry.
    assert!(
        coalesced.writes[1..].iter().all(|writes| *writes == 1),
        "{:?}",
        coalesced.writes
    );
    assert!(
        per_owner.writes[1..].iter().all(|writes| *writes > 1),
        "{:?}",
        per_owner.writes
    );
}
