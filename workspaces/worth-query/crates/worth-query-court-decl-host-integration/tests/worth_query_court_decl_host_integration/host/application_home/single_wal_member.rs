//! A plain local mutation's World open, Relational commit and World
//! occurrence share one WAL member on a real Directory Home. These
//! courts hold that member to its contract: an abandoned Home recovers every
//! acknowledged mutation and nothing staged, a refused or contended mutation
//! leaves no phantom state and later succeeds, and the product head becomes
//! visible only after the member's flush.
use super::commit_cost_probe::MediaCost;
use super::pending_support::{balance, scope, set};
use super::*;
use fixture::{schema::HomeIdentitySchema, HomeProgram};
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationMutationOutcome, storage::StoreCommitDurability,
    WorthQueryApplicationHome,
};
mod differential;
mod managed_run_observation;
mod obligation_frames;

type Home = WorthQueryApplicationHome<HomeIdentitySchema, HomeProgram>;

pub(super) fn open_at(
    location: &std::path::Path,
    durability: StoreCommitDurability,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Home {
    let request = fixture::request(
        location.to_path_buf(),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    )
    .with_commit_durability(durability);
    with_bootstrap_advancement_from_request(execution, |phase| request.open_in_advancement(&phase))
        .expect("the real bootstrap execution opens")
        .unwrap_or_else(|refused| panic!("fresh Directory Home: {refused:?}"))
}

pub(super) fn reopen_at(
    location: &std::path::Path,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) -> Home {
    let request = fixture::request_with_initializer(
        location.to_path_buf(),
        ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap(),
        Arc::new(AtomicUsize::new(0)),
        |_, _, _| panic!("an existing Home never replays its initializer"),
    );
    with_bootstrap_advancement_from_request(execution, |phase| request.open_in_advancement(&phase))
        .expect("the real bootstrap execution opens")
        .unwrap_or_else(|refused| super::reopening::opening_failed("same Home reopen", &refused))
}

/// Commits `value` under `key`, answering the commit id the caller receives.
pub(super) fn commit(home: &Home, key: u64, value: u64) -> u64 {
    let (_, live) = scope();
    match set(home.runtime(), &live, key, value).expect("ordinary local mutation") {
        WorthQueryApplicationMutationOutcome::Committed { receipt, result } => {
            assert_eq!(result, value);
            receipt.commit_reference().commit_id.0
        }
        other => panic!("one genuine ordinary commit: {other:?}"),
    }
}

fn assert_no_recovery_custody(home: &Home) {
    #[allow(deprecated)]
    let rows = home
        .primary_graph()
        .product_publication_recovery_page(None, std::num::NonZeroUsize::MIN)
        .unwrap();
    assert!(rows.rows().is_empty(), "no orphaned World custody");
}

#[test]
fn abandoned_home_recovers_each_single_member_mutation_and_no_staged_phantom() {
    let location = fixture::location();
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_at(&location, StoreCommitDurability::StrictFullSync, execution);
    for (key, value) in [(0x6162_0001, 11), (0x6162_0002, 12), (0x6162_0003, 13)] {
        commit(&home, key, value);
    }
    // A request refused before any effect (an old key with new input)
    // leaves nothing staged behind it.
    let (_, live) = scope();
    let refused = set(home.runtime(), &live, 0x6162_0002, 99);
    assert!(
        !matches!(
            refused,
            Ok(WorthQueryApplicationMutationOutcome::Committed { .. })
        ),
        "a refused request commits nothing: {refused:?}"
    );
    let (_, live) = scope();
    assert_eq!(balance(home.runtime(), &live), 13);
    // Abandon without close: the last mutation's staged history retirement
    // and anything else staged is lost with the process.
    drop(home);
    let home = reopen_at(&location, execution);
    let (_, live) = scope();
    assert_eq!(balance(home.runtime(), &live), 13);
    assert_no_recovery_custody(&home);
    commit(&home, 0x6162_0004, 14);
    assert_eq!(balance(home.runtime(), &live), 14);
    drop(home);
    let home = reopen_at(&location, execution);
    assert_eq!(balance(home.runtime(), &live), 14);
    assert_no_recovery_custody(&home);
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("recovered Home closes: {refused:?}"))
        .reclaim();
}

#[test]
fn contended_plain_mutations_retry_to_success_without_revoking_home_health() {
    let lease = checkpoint_capture::lease(256 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_at(
        &fixture::location(),
        StoreCommitDurability::StrictFullSync,
        execution,
    );
    commit(&home, 0x6363_0000, 1);
    let finals = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|threads| {
        for writer in 0..2_u64 {
            let (home, finals) = (&home, &finals);
            threads.spawn(move || {
                for step in 0..4_u64 {
                    let value = 100 * (writer + 1) + step;
                    let mut attempts = 0;
                    loop {
                        attempts += 1;
                        assert!(
                            attempts < 500,
                            "writer {writer} step {step} never committed"
                        );
                        let (_, live) = scope();
                        let key = 0x6363_0000 + (writer << 16) + (step << 8) + attempts;
                        match set(home.runtime(), &live, key, value) {
                            Ok(WorthQueryApplicationMutationOutcome::Committed { .. }) => break,
                            // A contended head or busy publication refuses
                            // before any effect; the caller retries.
                            _ => std::thread::yield_now(),
                        }
                    }
                }
                finals.lock().unwrap().push(100 * (writer + 1) + 3);
            });
        }
    });
    let (_, live) = scope();
    let last = balance(home.runtime(), &live);
    assert!(
        finals.lock().unwrap().contains(&last),
        "a writer's last commit wins: {last}"
    );
    assert_no_recovery_custody(&home);
    commit(&home, 0x6363_ffff, 7);
    home.checkpoint(&execution)
        .unwrap_or_else(|refused| panic!("a contended Home still checkpoints: {refused:?}"));
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("a contended Home still closes: {refused:?}"))
        .reclaim();
}

#[test]
fn product_head_becomes_visible_only_after_the_single_member_flush() {
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    let home = open_at(
        &fixture::location(),
        StoreCommitDurability::StrictFullSync,
        execution,
    );
    let observer = home
        .storage()
        .media_counter_observer()
        .expect("a Directory Home serves Store media");
    commit(&home, 0x7669_0000, 1);
    let flushed_before = observer.snapshot().full_syncs();
    let committed = std::sync::atomic::AtomicBool::new(false);
    let observed_new_head = std::thread::scope(|threads| {
        let reader = threads.spawn(|| {
            let mut seen = false;
            while !committed.load(Ordering::Acquire) || !seen {
                let (_, live) = scope();
                let visible = balance(home.runtime(), &live);
                // Read the counter after the head: a visible head must
                // follow its member's flush.
                let flushed = observer.snapshot().full_syncs();
                if visible == 2 {
                    assert!(
                        flushed > flushed_before,
                        "head visible before its WAL flush"
                    );
                    seen = true;
                }
            }
            seen
        });
        let before = observer.snapshot();
        commit(&home, 0x7669_0001, 2);
        let cost = MediaCost::between(before, observer.snapshot());
        committed.store(true, Ordering::Release);
        // The receipt the caller holds was returned after the flush.
        assert!(cost.full_syncs >= 1 && cost.writes >= 1, "{cost:?}");
        reader.join().expect("reader")
    });
    assert!(observed_new_head);
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("Home closes: {refused:?}"))
        .reclaim();
}
