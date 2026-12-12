//! The tap keeps a bounded ring of commits and, when asked, typed
//! refusals, each with the work its write took, and discloses every entry
//! only through the reading session.

use std::num::NonZeroUsize;

use worth_devtools::{refusal_code, TapOutcome, TapView, TransactionTap, TransactionTapConfig};
use worth_query_host::{Error as HostError, TransactionKind, MAIN};

use super::fixture::{contractor, insert_in, owner, ram_home, tapped_insert, task, PUBLIC};

fn outcomes(views: &[TapView]) -> Vec<(String, &'static str)> {
    let outcome = |view: &TapView| match &view.outcome {
        TapOutcome::Committed { .. } => "committed",
        TapOutcome::Refused { code, .. } => code,
    };
    views
        .iter()
        .map(|view| (view.summary.display().to_owned(), outcome(view)))
        .collect()
}

#[test]
fn a_hidden_creation_has_one_code_distinct_from_a_name_collision() {
    let code = refusal_code(&HostError::CreationNoLongerVisible);
    assert_eq!(code, "worth.creation_no_longer_visible");
    assert_ne!(code, refusal_code(&HostError::BranchName { exists: true }));
}

#[test]
fn backup_refusals_have_distinct_stable_codes() {
    let id = worth_query_host::BackupId::from_bytes([1; 64]);
    let error = HostError::from(worth_store::Error::BackupIndeterminate { id });
    assert_eq!(refusal_code(&error), "worth.backup_indeterminate");
    assert!(matches!(error, HostError::BackupIndeterminate { id: actual } if *actual == id));
    assert_eq!(
        refusal_code(&HostError::SpeculativeBranches),
        "worth.speculative_branches"
    );
}

#[test]
fn observation_refusals_have_distinct_stable_codes() {
    assert_eq!(
        refusal_code(&HostError::ObservationUnavailable),
        "worth.observation_unavailable"
    );
    assert_eq!(
        refusal_code(&HostError::InvalidReport),
        "worth.invalid_report"
    );
    assert_eq!(
        refusal_code(&HostError::ObservationCapacity),
        "worth.observation_capacity"
    );
}

#[test]
fn commits_and_typed_refusals_fill_a_bounded_ring() {
    let home = ram_home();
    let owner = owner(&home);
    let capacity = NonZeroUsize::new(3).expect("non-zero");
    let config = TransactionTapConfig::new()
        .with_capacity(capacity)
        .with_refusals();
    let tap = TransactionTap::open(&home, config).expect("taps");
    tapped_insert(&tap, &owner, "one").expect("commits");
    let refused = tapped_insert(&tap, &owner, "").expect_err("an untitled task is refused");
    assert_eq!(refusal_code(&refused), "worth.invariant");
    tapped_insert(&tap, &owner, "two").expect("commits");
    tapped_insert(&tap, &owner, "three").expect("commits");

    let views = tap.disclosed(&owner).expect("discloses");
    let expected = [
        ("", "worth.invariant"),
        ("two", "committed"),
        ("three", "committed"),
    ];
    let expected: Vec<(String, &str)> = expected
        .iter()
        .map(|(s, o)| ((*s).to_owned(), *o))
        .collect();
    assert_eq!(outcomes(&views), expected, "the oldest entry left the ring");
    for view in &views {
        let work = view.work.expect("routed writes carry their work");
        match &view.outcome {
            TapOutcome::Committed { kind, .. } => {
                assert_eq!(*kind, TransactionKind::Action);
                assert!(work.media.writes > 0, "a commit writes the WAL: {view:?}");
            }
            TapOutcome::Refused { message, .. } => {
                assert!(message.contains("a task needs a title"), "{message}");
            }
        }
    }
}

#[test]
fn a_tap_without_refusals_records_commits_from_every_writer() {
    let home = ram_home();
    let owner = owner(&home);
    let tap = TransactionTap::open(&home, TransactionTapConfig::new()).expect("taps");
    assert!(!tap.config().expect("config").records_refusals());
    tapped_insert(&tap, &owner, "").expect_err("refused");
    insert_in(
        &owner,
        PUBLIC,
        "untapped writer",
        task("untapped writer", 4),
    );
    let views = tap.disclosed(&owner).expect("discloses");
    assert_eq!(
        outcomes(&views),
        [("untapped writer".to_owned(), "committed")]
    );
    assert_eq!(
        views.first().and_then(|view| view.work),
        None,
        "only routed writes are measured"
    );
}

#[test]
fn a_refusal_is_disclosed_only_to_the_principal_it_refused() {
    let home = ram_home();
    let (owner, contractor) = (owner(&home), contractor(&home));
    let tap =
        TransactionTap::open(&home, TransactionTapConfig::new().with_refusals()).expect("taps");
    let refused = tapped_insert(&tap, &contractor, "not mine to write").expect_err("read-only");
    assert_eq!(refusal_code(&refused), "worth.authorization");
    tapped_insert(&tap, &owner, "owner work").expect("commits");

    let theirs = tap.disclosed(&contractor).expect("discloses");
    assert_eq!(
        outcomes(&theirs),
        [("not mine to write".to_owned(), "worth.authorization")]
    );
    let owners = tap.disclosed(&owner).expect("discloses");
    assert_eq!(outcomes(&owners), [("owner work".to_owned(), "committed")]);
}

#[test]
fn a_refusal_is_disclosed_only_on_the_branch_it_was_met() {
    let home = ram_home();
    let owner = owner(&home);
    let tap =
        TransactionTap::open(&home, TransactionTapConfig::new().with_refusals()).expect("taps");
    tapped_insert(&tap, &owner, "").expect_err("an untitled task is refused");
    let review = owner.branches().create("review").expect("creates a branch");

    owner.branches().switch(review).expect("switches");
    assert_eq!(
        outcomes(&tap.disclosed(&owner).expect("discloses")),
        [],
        "a refusal met on main is not shown on review"
    );
    owner.branches().switch(MAIN).expect("switches back");
    assert_eq!(
        outcomes(&tap.disclosed(&owner).expect("discloses")),
        [(String::new(), "worth.invariant")]
    );
}
