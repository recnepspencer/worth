//! The dock shows each row exactly as its session discloses it, is woken
//! only by commits its principal can observe, and never carries what one
//! principal saw over to another.

use worth_devtools::{FieldCell, TapOutcome, TransactionTapConfig, REDACTED};
use worth_query_host::{Acted, Run};

use super::docked::{row_view, view, Docked};
use super::fixture::{insert_in, seal_pin, tapped_insert, task, Edit, Task, HIDDEN, PIN, PUBLIC};

fn docked() -> Docked {
    Docked::new(TransactionTapConfig::new())
}

#[test]
fn secret_fields_render_redacted_and_sensitive_fields_withheld() {
    let mut docked = docked();
    let pinned = insert_in(&docked.owner, PUBLIC, "pinned", task("pinned", 7));
    seal_pin(&docked.owner, pinned);

    let owners = row_view(&docked.owner, pinned);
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

    let contractors = row_view(&docked.contractor, pinned);
    assert_eq!(contractors.cell("budget"), Some(&FieldCell::Withheld));
    assert_eq!(contractors.cell("pin"), Some(&FieldCell::Withheld));

    docked.dock.refresh(&docked.owner).expect("refreshes");
    docked.dock.inspect(owners);
    let shown = docked.shown();
    assert!(
        shown.contains(REDACTED) && shown.contains("&lt;redacted&gt;"),
        "{shown}"
    );
    assert!(!shown.contains(PIN), "the plaintext never renders");
}

#[test]
fn wakes_fire_on_visible_commits_and_never_on_hidden_ones() {
    let mut docked = docked();
    assert!(
        docked.dock.refresh(&docked.contractor).expect("refreshes"),
        "the first refresh reads"
    );
    assert!(
        !docked.dock.refresh(&docked.contractor).expect("refreshes"),
        "no wake, no read"
    );

    let hidden = task("hidden plan", 99);
    let secret = insert_in(&docked.owner, HIDDEN, "hidden plan", hidden);
    assert_eq!(docked.woken(), 0, "a hidden-only commit wakes nothing");
    assert!(
        !docked.dock.refresh(&docked.contractor).expect("refreshes"),
        "and reads nothing"
    );
    docked.dock.invalidate();
    assert!(
        docked.dock.refresh(&docked.contractor).expect("refreshes"),
        "a reload reads unwoken"
    );

    let public = task("public note", 1);
    let shown = insert_in(&docked.owner, PUBLIC, "public note", public);
    assert_eq!(docked.woken(), 1, "a visible commit wakes the dock once");
    assert!(docked.dock.refresh(&docked.contractor).expect("refreshes"));
    let seen = view(&docked.dock);
    let changed: Vec<_> = seen.changes.iter().map(|change| change.entity).collect();
    assert_eq!(changed, [shown.id()]);
    let text = docked.shown();
    assert!(
        !text.contains(&secret.id().to_string()) && !text.contains("hidden plan"),
        "{text}"
    );
    assert!(
        seen.transactions.is_empty() && seen.history.is_empty(),
        "the branch journal is not the contractor's to read"
    );
}

#[test]
fn a_new_principal_sees_nothing_the_previous_one_was_shown() {
    let mut docked = docked();
    let pinned = insert_in(&docked.owner, PUBLIC, "pinned", task("pinned", 7));
    docked.dock.refresh(&docked.owner).expect("refreshes");
    docked.dock.inspect(row_view(&docked.owner, pinned));
    insert_in(&docked.owner, PUBLIC, "second", task("second", 3));
    docked.dock.refresh(&docked.owner).expect("refreshes");
    let shown = view(&docked.dock);
    assert_eq!((shown.rows.len(), shown.changes.len()), (1, 1));
    assert!(!shown.transactions.is_empty());

    docked.dock.refresh(&docked.contractor).expect("refreshes");
    let shown = view(&docked.dock);
    assert_eq!(shown.principal, docked.contractor.principal());
    assert!(shown.rows.is_empty() && shown.changes.is_empty());
    assert!(shown.transactions.is_empty());
    assert!(!docked.shown().contains("pinned"));
}

#[test]
fn an_updated_row_turns_stale_and_a_deleted_row_leaves_the_dock() {
    let mut docked = docked();
    let first = insert_in(&docked.owner, PUBLIC, "first", task("first", 1));
    let second = insert_in(&docked.owner, PUBLIC, "second", task("second", 2));
    docked.dock.refresh(&docked.owner).expect("refreshes");
    for row in [first, second] {
        docked.dock.inspect(row_view(&docked.owner, row));
    }
    let owner = &docked.owner;
    owner
        .act::<Edit, _>(Run::Fresh, owner.principal(), None, |w| {
            w.set(first, Task::BUDGET, 5)
        })
        .and_then(Acted::executed)
        .expect("updates");
    owner
        .act::<Edit, _>(Run::Fresh, owner.principal(), None, |w| w.delete(second))
        .and_then(Acted::executed)
        .expect("deletes");
    docked.dock.refresh(owner).expect("refreshes");
    let rows = &view(&docked.dock).rows;
    assert_eq!(rows.len(), 1);
    assert!(rows
        .iter()
        .all(|row| row.entity() == first.id() && row.is_stale()));
}

#[test]
fn the_dock_walks_branch_history_and_holds_the_home_only_while_attached() {
    let mut docked = docked();
    insert_in(&docked.owner, PUBLIC, "first", task("first", 1));
    insert_in(&docked.owner, PUBLIC, "second", task("second", 2));
    let review = (docked.owner.branches().create("review/second")).expect("creates a branch");
    docked.dock.refresh(&docked.owner).expect("refreshes");
    let shown = view(&docked.dock);
    let summaries: Vec<&str> = (shown.history.iter())
        .map(|commit| commit.summary.display())
        .collect();
    assert_eq!(summaries, ["second", "first"]);
    assert!(shown
        .branches
        .iter()
        .any(|branch| branch.name == "review/second" && branch.branch == review));
    let Docked {
        home,
        owner,
        contractor,
        mut dock,
        ..
    } = docked;
    drop((owner, contractor));
    home.close().expect_err("the dock follows a session's view");
    dock.detach();
    home.close().expect("a detached dock holds nothing open");
}

#[test]
fn an_own_refusal_wakes_the_dock_and_another_principals_does_not() {
    let mut docked = Docked::new(TransactionTapConfig::new().with_refusals());
    let tap = docked.dock.tap().clone();
    docked.dock.refresh(&docked.contractor).expect("refreshes");

    tapped_insert(&tap, &docked.owner, "").expect_err("the owner's untitled task is refused");
    assert_eq!(docked.woken(), 0, "not the viewer's refusal");
    assert!(!docked.dock.refresh(&docked.contractor).expect("refreshes"));

    tapped_insert(&tap, &docked.contractor, "not mine").expect_err("read-only");
    assert_eq!(
        docked.woken(),
        1,
        "no commit lands, yet the viewer's refusal wakes the dock"
    );
    assert!(docked.dock.refresh(&docked.contractor).expect("refreshes"));
    let refused: Vec<&str> = (view(&docked.dock).transactions.iter())
        .filter(|tx| matches!(tx.outcome, TapOutcome::Refused { .. }))
        .map(|tx| tx.summary.display())
        .collect();
    assert_eq!(refused, ["not mine"]);
}

#[test]
fn disclosed_text_is_escaped_in_json_and_html() {
    let mut docked = Docked::new(TransactionTapConfig::new().with_refusals());
    let label = "say \"hi\" \\ \u{0}\u{1f}\n\r\t é <b>&";
    tapped_insert(docked.dock.tap(), &docked.contractor, label).expect_err("read-only");
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    let json = docked.dock.model().to_json();
    assert!(
        json.contains(r#""summary":"say \"hi\" \\ \u0000\u001f\n\r\t é <b>&""#),
        "{json}"
    );
    let html = docked.dock.render_html();
    assert!(
        html.contains("say &quot;hi&quot; \\ ") && html.contains("é &lt;b&gt;&amp;"),
        "{html}"
    );
}
