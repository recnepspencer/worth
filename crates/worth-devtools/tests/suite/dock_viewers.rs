//! The dock follows the session it is refreshed with: its purpose and its
//! branch as much as its principal.

use worth_devtools::{TapOutcome, TransactionTapConfig};
use worth_query_host::{Ability, GrantTarget, PurposeId, Session, MAIN};

use super::docked::{row_view, view, Docked};
use super::fixture::{insert_in, tapped_insert, task, Desk, HIDDEN, PUBLIC};

const AUDIT: PurposeId = PurposeId::new(2);
const SCOPE: GrantTarget = GrantTarget::Scope(PUBLIC);

/// A dock on a home where the contractor reads budgets only for an audit,
/// and a contractor's session acting for each purpose.
fn audited() -> (Docked, Session<Desk>, Session<Desk>) {
    let config = TransactionTapConfig::new().with_refusals();
    let docked = Docked::new(config);
    let who = docked.contractor.principal();
    let sensitive: &[Ability] = &[Ability::Read, Ability::ReadSensitive];
    docked.grant("audit", who, (sensitive, SCOPE), |grant| {
        grant.for_purpose(AUDIT)
    });
    let session = || docked.home.session(who).expect("a session");
    let (plain, auditing) = (session(), session().with_purpose(Some(AUDIT)));
    (docked, plain, auditing)
}

#[test]
fn a_purpose_change_either_way_drops_what_the_other_purpose_was_shown() {
    let (mut docked, plain, auditing) = audited();
    docked.dock.refresh(&auditing).expect("refreshes");
    let row = insert_in(&docked.owner, PUBLIC, "", task("salaries", 731));
    for (from, to) in [(&auditing, &plain), (&plain, &auditing)] {
        docked.dock.refresh(from).expect("refreshes");
        docked.dock.inspect(row_view(from, row));
        let before = docked.shown();
        assert_eq!(before.contains("731"), from.purpose() == Some(AUDIT));
        assert!(before.contains("salaries"));
        assert!(
            docked.dock.refresh(to).expect("refreshes"),
            "another purpose is another viewer"
        );
        let shown = docked.shown();
        assert!(!shown.contains("salaries") && !shown.contains("731"));
        let view = view(&docked.dock);
        assert_eq!(view.purpose, to.purpose());
        assert!(view.rows.is_empty() && view.changes.is_empty());
    }
    assert!(docked.shown().contains("\"purpose\":2"));
}

#[test]
fn after_a_purpose_change_no_commit_only_the_old_one_sees_wakes_the_dock() {
    let (mut docked, plain, auditing) = audited();
    let on_hidden = (&[Ability::Read][..], GrantTarget::Scope(HIDDEN));
    docked.grant("audit@hidden", plain.principal(), on_hidden, |grant| {
        grant.for_purpose(AUDIT)
    });
    docked.dock.refresh(&auditing).expect("refreshes");
    insert_in(&docked.owner, HIDDEN, "", task("audited", 1));
    assert_eq!(docked.woken(), 1, "the audit sees it");
    docked.dock.refresh(&plain).expect("refreshes");
    insert_in(&docked.owner, HIDDEN, "", task("audited", 2));
    assert_eq!(docked.woken(), 0, "the audit is no longer followed");
    assert!(!docked.dock.refresh(&plain).expect("refreshes"));
}

#[test]
fn a_refusal_is_shown_and_told_only_for_the_purpose_it_was_met_in() {
    let (mut docked, plain, auditing) = audited();
    docked.dock.refresh(&plain).expect("refreshes");
    let tap = docked.dock.tap().clone();
    tapped_insert(&tap, &auditing, "for the audit").expect_err("read-only");
    assert_eq!(docked.woken(), 0);
    assert_eq!(tap.disclosed(&plain).expect("discloses"), []);
    docked.dock.refresh(&auditing).expect("refreshes");
    let transactions = &view(&docked.dock).transactions;
    assert!(matches!(
        transactions.first().map(|tx| &tx.outcome),
        Some(TapOutcome::Refused { .. })
    ));
}

#[test]
fn a_session_that_switches_branch_takes_no_other_sessions_dock_with_it() {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let review = (docked.owner.branches().create("review")).expect("creates a branch");
    let roaming = (docked.home.session(docked.owner.principal())).expect("a session");
    docked.dock.refresh(&roaming).expect("refreshes");
    roaming.branches().switch(review).expect("switches");

    // The same principal on the same branch: the same viewer, another session.
    insert_in(&roaming, PUBLIC, "on review", task("on review", 1));
    let here = insert_in(&docked.owner, PUBLIC, "on main", task("on main", 2));
    docked.dock.refresh(&docked.owner).expect("refreshes");
    let shown = view(&docked.dock);
    assert_eq!(shown.branch, MAIN);
    let changed: Vec<_> = shown.changes.iter().map(|change| change.entity).collect();
    assert_eq!(changed, [here.id()], "main's change and no other");

    let generation = docked.dock.model().generation;
    insert_in(&roaming, PUBLIC, "more", task("more", 3));
    assert!(!docked.dock.refresh(&docked.owner).expect("refreshes"));
    assert_eq!(docked.dock.model().generation, generation);
}

#[test]
fn the_session_that_switched_is_followed_to_its_new_branch_afresh() {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let review = (docked.owner.branches().create("review")).expect("creates a branch");
    docked.dock.refresh(&docked.owner).expect("refreshes");
    let row = insert_in(&docked.owner, PUBLIC, "on main", task("on main", 2));
    docked.dock.refresh(&docked.owner).expect("refreshes");
    docked.dock.inspect(row_view(&docked.owner, row));
    docked.owner.branches().switch(review).expect("switches");
    assert!(docked.dock.refresh(&docked.owner).expect("refreshes"));
    let shown = view(&docked.dock);
    assert_eq!(shown.branch, review);
    assert!(shown.rows.is_empty() && shown.changes.is_empty());
    assert!(!docked.shown().contains("on main"));
}

#[test]
fn a_fresh_session_per_call_keeps_one_viewers_dock() {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let who = docked.contractor.principal();
    let session = || docked.home.session(who).expect("a session");
    let (first, second) = (session(), session());
    assert!(docked.dock.refresh(&first).expect("refreshes"));
    drop(first);
    insert_in(&docked.owner, PUBLIC, "", task("kept", 1));
    assert!(docked.dock.refresh(&second).expect("refreshes"));
    assert_eq!(view(&docked.dock).changes.len(), 1);
    assert!(!docked.dock.refresh(&second).expect("refreshes"));
}
