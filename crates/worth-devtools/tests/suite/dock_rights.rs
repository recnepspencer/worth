//! What the dock was shown is gone as soon as its viewer may no longer see
//! it: before the refusal or the fresh view, and through a detach.

use worth_devtools::TransactionTapConfig;
use worth_query_decl::EntityRef;
use worth_query_host::{Ability, Grant, GrantTarget, Timestamp, MAIN};

use super::docked::{row_view, view, Docked, START};
use super::fixture::{insert_in, task, Task, PUBLIC};

const SCOPE: GrantTarget = GrantTarget::Scope(PUBLIC);

/// The contractor's dock showing the task "salaries", whose budget it may
/// read while `contractor+` stands, and the change that task arrived by.
fn showing(shape: impl FnOnce(Grant) -> Grant) -> (Docked, EntityRef<Task>) {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let who = docked.contractor.principal();
    let sensitive: &[Ability] = &[Ability::Read, Ability::ReadSensitive];
    docked.grant("contractor+", who, (sensitive, SCOPE), shape);
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    let row = insert_in(&docked.owner, PUBLIC, "", task("salaries", 731));
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    assert!(docked.dock.inspect(row_view(&docked.contractor, row)));
    assert_eq!(view(&docked.dock).changes.len(), 1);
    let shown = docked.shown();
    assert!(
        shown.contains("salaries") && shown.contains("731"),
        "{shown}"
    );
    docked.woken();
    (docked, row)
}

fn assert_cleared(docked: &Docked, row: EntityRef<Task>) {
    let shown = docked.shown();
    let gone = ["salaries", "731", &row.id().to_string()];
    for text in gone {
        assert!(!shown.contains(text), "{text} is still in {shown}");
    }
}

/// Moves the contractor's rights on the scope by `lose`, and answers its
/// dock refreshed after the one wake that announced it.
fn after(lose: impl FnOnce(&Docked)) -> (Docked, EntityRef<Task>) {
    let (mut docked, row) = showing(|grant| grant);
    lose(&docked);
    assert_eq!(docked.woken(), 1, "a loss of rights wakes the dock");
    assert!(docked.dock.refresh(&docked.contractor).expect("refreshes"));
    assert_cleared(&docked, row);
    assert!(view(&docked.dock).changes.is_empty());
    (docked, row)
}

#[test]
fn a_revoked_field_right_drops_the_value_and_the_row_reads_again_without_it() {
    let (mut docked, row) = after(|docked| docked.revoke("contractor+", SCOPE));
    docked.dock.inspect(row_view(&docked.contractor, row));
    let shown = docked.shown();
    assert!(shown.contains("salaries") && shown.contains("<withheld>"));
    assert!(!shown.contains("731"), "{shown}");
}

#[test]
fn a_deny_drops_what_the_allowed_rights_disclosed() {
    let (docked, row) = after(|docked| {
        let governance = docked.home.governance();
        let deny = Grant::deny(
            governance.grant_id(b"denied"),
            docked.contractor.principal(),
            worth_query_host::Rights::of(&[Ability::Read]),
            SCOPE,
        );
        governance.grant(&deny).expect("denies");
    });
    let pin = docked.contractor.pin().expect("pins");
    assert!(pin.view(row).is_err(), "the row is hidden");
}

#[test]
fn revoked_grants_drop_every_row_and_change() {
    let (mut docked, row) = after(|docked| docked.revoke("contractor+", SCOPE));
    docked.revoke("contractor@public", SCOPE);
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    assert_cleared(&docked, row);
}

#[test]
fn lost_branch_entry_clears_the_dock_and_a_restored_one_wakes_it_empty() {
    let (mut docked, row) = showing(|grant| grant);
    let generation = docked.dock.model().generation;
    docked.revoke("contractor@main", GrantTarget::Branch(MAIN));
    assert_eq!(docked.woken(), 1);
    for _ in 0..2 {
        docked
            .dock
            .refresh(&docked.contractor)
            .expect_err("the branch may not be entered");
        assert_eq!(docked.dock.model().view, None);
        assert_cleared(&docked, row);
        assert!(!docked
            .dock
            .inspect(worth_devtools::RowView::new("x", row.id())));
    }
    assert_eq!(
        docked.dock.model().generation,
        generation + 1,
        "dropping the view is one new generation, for what the app keyed by it"
    );
    let enter = (&[Ability::Enter][..], GrantTarget::Branch(MAIN));
    docked.grant(
        "contractor@main",
        docked.contractor.principal(),
        enter,
        |grant| grant,
    );
    assert_eq!(docked.woken(), 1, "the stream outlived the refusal");
    assert!(docked.dock.refresh(&docked.contractor).expect("refreshes"));
    assert_cleared(&docked, row);
    assert!(view(&docked.dock).rows.is_empty());
}

#[test]
fn a_field_right_lapsing_with_no_commit_clears_the_dock_at_its_boundary() {
    let lapses = Timestamp::from_unix_micros(START + 500);
    let (mut docked, row) = showing(|grant| grant.expiring_at(lapses));
    assert_eq!(docked.dock.next_posture_boundary(), Some(lapses));
    docked.advance(499);
    assert!(!docked.dock.refresh(&docked.contractor).expect("refreshes"));
    assert!(docked.shown().contains("731"), "not before it lapses");
    docked.advance(1);
    assert_eq!(docked.woken(), 0, "time wakes nobody");
    assert!(docked.dock.refresh(&docked.contractor).expect("refreshes"));
    assert_cleared(&docked, row);
    assert_eq!(docked.dock.next_posture_boundary(), None);
}

#[test]
fn branch_entry_lapsing_with_no_commit_clears_the_dock_with_the_refusal() {
    let (mut docked, row) = showing(|grant| grant);
    let lapses = Timestamp::from_unix_micros(START + 500);
    let enter = (&[Ability::Enter][..], GrantTarget::Branch(MAIN));
    let who = docked.contractor.principal();
    docked.grant("contractor@main", who, enter, |grant| {
        grant.expiring_at(lapses)
    });
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    docked.dock.inspect(row_view(&docked.contractor, row));
    docked.advance(500);
    docked
        .dock
        .refresh(&docked.contractor)
        .expect_err("the branch may not be entered");
    assert_cleared(&docked, row);
    assert_eq!(docked.dock.next_posture_boundary(), None);
}

#[test]
fn a_detached_dock_keeps_nothing_to_show_before_or_after_it_reattaches() {
    let (mut docked, row) = showing(|grant| grant);
    docked.dock.detach();
    assert_cleared(&docked, row);
    docked.revoke("contractor+", SCOPE);
    docked.revoke("contractor@public", SCOPE);
    assert_eq!(docked.woken(), 0, "nobody is followed");
    assert!(docked.dock.refresh(&docked.contractor).expect("refreshes"));
    assert_cleared(&docked, row);
}

/// Which names of other branches the contractor's dock shows.
fn names(docked: &Docked) -> (Vec<String>, Vec<String>) {
    let view = view(&docked.dock);
    let marks = view.bookmarks.iter().filter_map(|mark| mark.name.clone());
    (
        (view.branches.iter())
            .filter(|branch| !branch.current)
            .map(|branch| branch.name.clone())
            .collect(),
        marks.collect(),
    )
}

#[test]
fn another_branchs_name_leaves_with_the_right_to_enter_it() {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let branches = docked.owner.branches();
    let layoffs = branches.create("layoffs").expect("creates a branch");
    let merger = branches.create("merger").expect("creates a branch");
    let who = docked.contractor.principal();
    // Each fork copied the contractor's right to enter main.
    let copied = |branch| {
        let target = GrantTarget::Branch(branch);
        let grants = (docked.home.governance().list_grants(target)).expect("lists grants");
        let id = (grants.iter())
            .find(|grant| grant.subject() == who)
            .expect("the contractor's")
            .id();
        (target, id)
    };
    let (lost, lapsing) = (copied(layoffs), copied(merger));
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    let both = ["layoffs".to_owned(), "merger".to_owned()];
    assert_eq!(names(&docked).0, both);

    let governance = docked.home.governance();
    governance.revoke(lost.0, lost.1).expect("revokes");
    assert_eq!(docked.woken(), 1, "the lost name wakes the dock");
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    assert_eq!(names(&docked).0, ["merger"]);

    let enter = worth_query_host::Rights::of(&[Ability::Enter]);
    let lapses = Timestamp::from_unix_micros(START + 9);
    let windowed = Grant::allow(lapsing.1, who, enter, lapsing.0).expiring_at(lapses);
    governance.grant(&windowed).expect("grants");
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    assert_eq!(docked.dock.next_posture_boundary(), Some(lapses));
    docked.advance(9);
    assert!(docked.dock.refresh(&docked.contractor).expect("refreshes"));
    assert!(names(&docked).0.is_empty());
    assert!(!docked.shown().contains("merger"), "{}", docked.shown());
}

#[test]
fn a_bookmarks_name_leaves_with_the_right_to_enter_its_pin() {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let history = docked.owner.history();
    history.bookmark("before layoffs").expect("bookmarks");
    let marks = history.bookmarks().expect("lists");
    let pin = GrantTarget::Branch(marks.first().expect("the bookmark").pin());
    let who = docked.contractor.principal();
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    assert_eq!(names(&docked).1, ["before layoffs"]);
    let governance = docked.home.governance();
    for grant in governance.list_grants(pin).expect("lists grants") {
        if grant.subject() == who {
            governance.revoke(pin, grant.id()).expect("revokes");
        }
    }
    assert_eq!(docked.woken(), 1);
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    assert!(names(&docked).1.is_empty());
}
