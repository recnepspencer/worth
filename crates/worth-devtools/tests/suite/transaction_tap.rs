//! The tap shows the newest commits and, when asked, typed refusals, each
//! with the time its write took, and discloses every entry only through
//! the reading session.

use std::num::NonZeroUsize;

use worth_devtools::{refusal_code, TapOutcome, TapView, TransactionTap, TransactionTapConfig};
use worth_query_host::{Ability, Error as HostError, GrantTarget, Session, TransactionKind, MAIN};

use super::docked::Docked;
use super::fixture::{contractor, insert_in, owner, ram_home, tapped_insert, task, Desk, PUBLIC};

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
fn the_newest_commits_and_typed_refusals_are_shown_in_order() {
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
    assert_eq!(outcomes(&views), expected, "the oldest entry is not shown");
    for view in &views {
        assert_eq!(view.elapsed_micros, Some(0), "the clock stood still");
        match &view.outcome {
            TapOutcome::Committed { kind, .. } => {
                assert_eq!(*kind, TransactionKind::Action);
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
        views.first().and_then(|view| view.elapsed_micros),
        None,
        "only routed writes are timed"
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

/// Each shown entry's summary and the time it took.
fn timed(tap: &TransactionTap<Desk>, session: &Session<Desk>) -> Vec<(String, Option<u64>)> {
    (tap.disclosed(session).expect("discloses").iter())
        .map(|view| (view.summary.display().to_owned(), view.elapsed_micros))
        .collect()
}

#[test]
fn each_commit_and_refusal_of_one_write_takes_its_own_share_of_the_time() {
    let docked = Docked::new(TransactionTapConfig::new().with_refusals());
    let (tap, owner) = (docked.dock.tap(), &docked.owner);
    let insert = |session: &Session<Desk>, title: &str| {
        insert_in(session, PUBLIC, title, task(title, 1));
    };
    tap.run(owner, "two commits, then a refusal", |session| {
        docked.advance(5);
        insert(session, "first");
        docked.advance(7);
        insert(session, "second");
        docked.advance(11);
        tapped_insert(tap, session, "")
    })
    .expect_err("the untitled task is refused");
    let expected = [
        ("first", Some(5)),
        ("second", Some(7)),
        ("", Some(0)),
        ("two commits, then a refusal", Some(11)),
    ];
    assert_eq!(timed(tap, owner), expected.map(|(s, t)| (s.to_owned(), t)));
}

#[test]
fn only_the_routed_principals_commits_on_its_thread_are_timed() {
    let docked = Docked::new(TransactionTapConfig::new());
    let (tap, owner) = (docked.dock.tap(), &docked.owner);
    let who = docked.contractor.principal();
    let writes: &[Ability] = &[Ability::Read, Ability::Write];
    let on_public = (writes, GrantTarget::Scope(PUBLIC));
    docked.grant("contractor@public", who, on_public, |grant| grant);
    let commits: &[Ability] = &[Ability::Enter, Ability::Commit];
    let on_main = (commits, GrantTarget::Branch(MAIN));
    docked.grant("contractor@main", who, on_main, |grant| grant);
    let elsewhere = docked.home.session(owner.principal()).expect("a session");
    tap.run(owner, "owner work", |session| {
        docked.advance(3);
        insert_in(&docked.contractor, PUBLIC, "other", task("other", 1));
        std::thread::scope(|scope| {
            scope.spawn(|| insert_in(&elsewhere, PUBLIC, "elsewhere", task("elsewhere", 1)));
        });
        docked.advance(4);
        insert_in(session, PUBLIC, "routed", task("routed", 1));
        Ok(())
    })
    .expect("commits");
    let expected = [("other", None), ("elsewhere", None), ("routed", Some(7))];
    assert_eq!(timed(tap, owner), expected.map(|(s, t)| (s.to_owned(), t)));
}
