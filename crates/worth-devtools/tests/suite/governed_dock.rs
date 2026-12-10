//! The dock shows each row exactly as its session discloses it, is woken
//! only by commits its principal can observe, and never carries what one
//! principal saw over to another.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_devtools::{DevToolsDock, FieldCell, RowView, TransactionTapConfig, REDACTED};
use worth_query_decl::EntityRef;
use worth_query_host::{Home, ReadAccess, Session};

use super::fixture::{
    contractor, insert_in, owner, ram_home, seal_pin, task, Desk, Task, HIDDEN, PIN, PUBLIC,
};

/// A dock whose wakes are counted.
fn counted_dock(home: &Home<Desk>) -> (DevToolsDock<Desk>, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    let wake = move || {
        counter.fetch_add(1, Ordering::SeqCst);
    };
    let dock = DevToolsDock::attach(home, TransactionTapConfig::new(), wake).expect("docks");
    (dock, wakes)
}

/// The task as `session` reads it, field by field.
fn row_view(session: &Session<Desk>, task: EntityRef<Task>) -> RowView {
    let row = session.read(task).expect("the row is visible");
    RowView::new("desk.task", task.id())
        .field("title", row.field(Task::TITLE))
        .field("notes", row.field(Task::NOTES))
        .field("budget", row.field(Task::BUDGET))
        .field("pin", row.field(Task::PIN))
}

fn disclosed(dock: &DevToolsDock<Desk>) -> String {
    dock.model()
        .view
        .as_ref()
        .expect("the dock refreshed")
        .to_json()
}

#[test]
fn secret_fields_render_redacted_and_sensitive_fields_withheld() {
    let home = ram_home();
    let (owner, contractor) = (owner(&home), contractor(&home));
    let pinned = insert_in(&owner, PUBLIC, "pinned", task("pinned", 7));
    seal_pin(&owner, pinned);

    let owners = row_view(&owner, pinned);
    assert_eq!(
        owners.cell("title"),
        Some(&FieldCell::Present("pinned".to_owned()))
    );
    assert_eq!(
        owners.cell("budget"),
        Some(&FieldCell::Present("7".to_owned()))
    );
    assert_eq!(owners.cell("notes"), Some(&FieldCell::Absent));
    assert_eq!(
        owners.cell("pin"),
        Some(&FieldCell::Redacted),
        "a revealable secret still renders redacted"
    );

    let contractors = row_view(&contractor, pinned);
    assert_eq!(contractors.cell("budget"), Some(&FieldCell::Withheld));
    assert_eq!(contractors.cell("pin"), Some(&FieldCell::Withheld));

    let (mut dock, _) = counted_dock(&home);
    dock.refresh(&owner).expect("refreshes");
    dock.inspect(owners);
    let (json, html) = (dock.model().to_json(), dock.render_html());
    assert!(
        json.contains(REDACTED) && html.contains("&lt;redacted&gt;"),
        "{json}"
    );
    assert!(
        !json.contains(PIN) && !html.contains(PIN),
        "the plaintext never renders"
    );
}

#[test]
fn wakes_fire_on_visible_commits_and_never_on_hidden_ones() {
    let home = ram_home();
    let (owner, contractor) = (owner(&home), contractor(&home));
    let (mut dock, wakes) = counted_dock(&home);
    assert!(
        dock.refresh(&contractor).expect("refreshes"),
        "the first refresh reads"
    );
    assert!(
        !dock.refresh(&contractor).expect("refreshes"),
        "no wake, no read"
    );
    let before = disclosed(&dock);

    let secret = insert_in(&owner, HIDDEN, "hidden plan", task("hidden plan", 99));
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        0,
        "a hidden-only commit wakes nothing"
    );
    assert!(
        !dock.refresh(&contractor).expect("refreshes"),
        "and reads nothing"
    );
    dock.invalidate();
    assert!(dock.refresh(&contractor).expect("refreshes"));
    assert_eq!(
        disclosed(&dock),
        before,
        "a forced re-read discloses not one bit of the hidden commit"
    );

    let shown = insert_in(&owner, PUBLIC, "public note", task("public note", 1));
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "a visible commit wakes the dock once"
    );
    assert!(dock.refresh(&contractor).expect("refreshes"));
    let view = dock.model().view.as_ref().expect("refreshed");
    let changed: Vec<_> = view.changes.iter().map(|change| change.entity).collect();
    assert_eq!(changed, [shown.id()]);
    let json = disclosed(&dock);
    assert!(
        !json.contains(&secret.id().to_string()) && !json.contains("hidden plan"),
        "{json}"
    );
    assert!(
        view.transactions.is_empty() && view.history.is_empty(),
        "the branch journal is not the contractor's to read"
    );
}

#[test]
fn a_new_principal_sees_nothing_the_previous_one_was_shown() {
    let home = ram_home();
    let (owner, contractor) = (owner(&home), contractor(&home));
    let pinned = insert_in(&owner, PUBLIC, "pinned", task("pinned", 7));
    let (mut dock, _) = counted_dock(&home);
    dock.refresh(&owner).expect("refreshes");
    dock.inspect(row_view(&owner, pinned));
    insert_in(&owner, PUBLIC, "second", task("second", 3));
    dock.refresh(&owner).expect("refreshes");
    let shown = dock.model().view.as_ref().expect("refreshed");
    assert_eq!((shown.rows.len(), shown.changes.len()), (1, 1));
    assert!(!shown.transactions.is_empty());

    dock.refresh(&contractor).expect("refreshes");
    let view = dock.model().view.as_ref().expect("refreshed");
    assert_eq!(view.principal, contractor.principal());
    assert!(view.rows.is_empty() && view.changes.is_empty() && view.transactions.is_empty());
    assert!(
        !dock.model().to_json().contains("\"7\""),
        "the owner's budget is gone"
    );
}

#[test]
fn an_updated_row_turns_stale_and_a_deleted_row_leaves_the_dock() {
    let home = ram_home();
    let owner = owner(&home);
    let first = insert_in(&owner, PUBLIC, "first", task("first", 1));
    let second = insert_in(&owner, PUBLIC, "second", task("second", 2));
    let (mut dock, _) = counted_dock(&home);
    dock.refresh(&owner).expect("refreshes");
    dock.inspect(row_view(&owner, first));
    dock.inspect(row_view(&owner, second));
    owner
        .batch()
        .expect("a batch")
        .run(|w| w.set(first, Task::BUDGET, 5))
        .expect("updates");
    owner
        .batch()
        .expect("a batch")
        .run(|w| w.delete(second))
        .expect("deletes");
    dock.refresh(&owner).expect("refreshes");
    let rows = &dock.model().view.as_ref().expect("refreshed").rows;
    assert_eq!(rows.len(), 1);
    assert!(rows
        .iter()
        .all(|row| row.entity() == first.id() && row.is_stale()));
}

#[test]
fn the_dock_walks_branch_history_and_counts_live_holders() {
    let home = ram_home();
    let owner = owner(&home);
    insert_in(&owner, PUBLIC, "first", task("first", 1));
    insert_in(&owner, PUBLIC, "second", task("second", 2));
    let review = owner
        .branches()
        .create("review/second")
        .expect("creates a branch");
    let (mut dock, _) = counted_dock(&home);
    dock.refresh(&owner).expect("refreshes");
    let view = dock.model().view.as_ref().expect("refreshed");
    let summaries: Vec<&str> = view
        .history
        .iter()
        .map(|commit| commit.summary.display())
        .collect();
    assert_eq!(summaries, ["second", "first"]);
    assert!(view
        .branches
        .iter()
        .any(|branch| branch.name == "review/second" && branch.branch == review));
    let health = dock.model().health.expect("refreshed");
    assert_eq!(
        (health.census.sessions, health.census.live_subscriptions),
        (1, 1)
    );

    dock.detach();
    drop(owner);
    home.close().expect("a detached dock holds nothing open");
}
