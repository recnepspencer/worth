//! The dock shows each row exactly as its session discloses it, is woken
//! only by commits its principal can observe, and never carries what one
//! principal saw over to another.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_devtools::{
    DevToolsDock, FieldCell, RowView, TapOutcome, TransactionTapConfig, REDACTED,
};
use worth_query_decl::EntityRef;
use worth_query_host::{Acted, Home, Run, Session, SnapshotRead};

use super::fixture::{
    contractor, insert_in, owner, ram_home, seal_pin, tapped_insert, task, Desk, Edit, Task,
    HIDDEN, PIN, PUBLIC,
};

mod refresh;

/// A dock whose wakes are counted.
fn counted_dock(home: &Home<Desk>) -> (DevToolsDock<Desk>, Arc<AtomicUsize>) {
    counted(home, TransactionTapConfig::new())
}

fn counted(
    home: &Home<Desk>,
    config: TransactionTapConfig,
) -> (DevToolsDock<Desk>, Arc<AtomicUsize>) {
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    let wake = move || {
        counter.fetch_add(1, Ordering::SeqCst);
    };
    (
        DevToolsDock::attach(home, config, wake).expect("docks"),
        wakes,
    )
}

/// The task as `session` reads it, field by field.
fn row_view(session: &Session<Desk>, task: EntityRef<Task>) -> RowView {
    let row = session
        .pin()
        .expect("pins")
        .view(task)
        .expect("the row is visible");
    RowView::new("desk.task", task.id())
        .field("title", FieldCell::open(&row.title))
        .field("notes", FieldCell::open(&row.notes))
        .field("budget", FieldCell::disclosed(&row.budget))
        .field("pin", FieldCell::sealed(&row.pin))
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
        .act::<Edit, _>(Run::Fresh, owner.principal(), None, |w| {
            w.set(first, Task::BUDGET, 5)
        })
        .and_then(Acted::executed)
        .expect("updates");
    owner
        .act::<Edit, _>(Run::Fresh, owner.principal(), None, |w| w.delete(second))
        .and_then(Acted::executed)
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

#[test]
fn an_own_refusal_wakes_the_dock_and_another_principals_does_not() {
    let home = ram_home();
    let (owner, contractor) = (owner(&home), contractor(&home));
    let (mut dock, wakes) = counted(&home, TransactionTapConfig::new().with_refusals());
    let tap = dock.tap().clone();
    dock.refresh(&contractor).expect("refreshes");

    tapped_insert(&tap, &owner, "").expect_err("the owner's untitled task is refused");
    assert_eq!(wakes.load(Ordering::SeqCst), 0, "not the viewer's refusal");
    assert!(!dock.refresh(&contractor).expect("refreshes"));

    tapped_insert(&tap, &contractor, "not mine").expect_err("read-only");
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        1,
        "no commit lands, yet the viewer's refusal wakes the dock"
    );
    assert!(dock.refresh(&contractor).expect("refreshes"));
    let view = dock.model().view.as_ref().expect("refreshed");
    let refused: Vec<&str> = (view.transactions.iter())
        .filter(|tx| matches!(tx.outcome, TapOutcome::Refused { .. }))
        .map(|tx| tx.summary.display())
        .collect();
    assert_eq!(refused, ["not mine"]);
}

/// The contractor's dock after two refusals of its own, with `hidden`
/// hidden commits and refusals of the owner's before and between them.
fn contractor_dock_json(hidden: i64) -> String {
    let home = ram_home();
    let (owner, contractor) = (owner(&home), contractor(&home));
    let (mut dock, _) = counted(&home, TransactionTapConfig::new().with_refusals());
    let tap = dock.tap().clone();
    for _ in 0..2 {
        for n in 0..hidden {
            insert_in(&owner, HIDDEN, "hidden plan", task("hidden plan", n));
            tapped_insert(&tap, &owner, "").expect_err("refused");
        }
        tapped_insert(&tap, &contractor, "not mine").expect_err("read-only");
    }
    dock.refresh(&contractor).expect("refreshes");
    let view = dock.model().view.as_ref().expect("refreshed");
    assert_eq!(view.transactions.len(), 2, "its own two refusals");
    view.to_json()
}

#[test]
fn hidden_work_between_disclosed_entries_leaves_the_dock_byte_identical() {
    assert_eq!(
        contractor_dock_json(0),
        contractor_dock_json(3),
        "no counter or position in the dock counts what it was not shown"
    );
}

#[test]
fn disclosed_text_is_escaped_in_json_and_html() {
    let home = ram_home();
    let contractor = contractor(&home);
    let (mut dock, _) = counted(&home, TransactionTapConfig::new().with_refusals());
    let label = "say \"hi\" \\ \u{0}\u{1f}\n\r\t é <b>&";
    let row = task("x", 1);
    let refused = dock.tap().run(&contractor, label, |s| {
        s.act::<Edit, _>(Run::Fresh, s.principal(), None, |w| w.insert(row.clone()))
            .and_then(Acted::executed)
            .map(|_| ())
    });
    refused.expect_err("read-only");
    dock.refresh(&contractor).expect("refreshes");
    let json = disclosed(&dock);
    assert!(
        json.contains(r#""summary":"say \"hi\" \\ \u0000\u001f\n\r\t é <b>&""#),
        "{json}"
    );
    assert!(
        dock.render_html().contains("say &quot;hi&quot; \\ ")
            && dock.render_html().contains("é &lt;b&gt;&amp;"),
        "{}",
        dock.render_html()
    );
}

#[test]
fn selecting_an_existing_branch_wakes_a_parked_dock_without_an_edit(
) -> Result<(), Box<dyn std::error::Error>> {
    let home = ram_home();
    let editor = owner(&home);
    let review = editor.branches().create("review")?;
    editor.branches().switch(review)?;
    insert_in(&editor, PUBLIC, "review only", task("review only", 7));
    editor.branches().switch(worth_query_host::MAIN)?;
    let (mut dock, wakes) = counted_dock(&home);
    assert!(dock.refresh(&editor)?);
    assert!(!disclosed(&dock).contains("review only"));
    editor.branches().switch(review)?;
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(dock.refresh(&editor)?);
    assert!(disclosed(&dock).contains("review only"));
    assert!(!dock.refresh(&editor)?);
    editor.branches().switch(worth_query_host::MAIN)?;
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    assert!(dock.refresh(&editor)?);
    assert!(!disclosed(&dock).contains("review only"));
    Ok(())
}

#[test]
fn access_expiry_at_equality_clears_parked_history() -> Result<(), Box<dyn std::error::Error>> {
    use worth_query_decl::{Ability, Rights, Timestamp};
    use worth_query_host::{
        CursorKey, Grant, GrantTarget, HomeConfig, ManualClock, RamDisk, RamMedia, MAIN,
    };
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(100)));
    let config = HomeConfig::new(super::fixture::HOME, clock.clone(), CursorKey::new([7; 32]));
    let home = Home::<Desk>::open(RamMedia::new(&RamDisk::new()), config)?.0;
    let editor = owner(&home);
    insert_in(&editor, PUBLIC, "private history", task("record", 3));
    let target = GrantTarget::Branch(MAIN);
    let until = Timestamp::from_unix_micros(110);
    let reader = home.govern(|tx| tx.set_principal(b"temporary", true))?.0;
    home.govern(|tx| {
        tx.grant(
            &Grant::allow(
                worth_query_host::grant_named(b"temporary access"),
                reader,
                Rights::of(&[Ability::Read, Ability::Enter]),
                target,
            )
            .expiring_at(until),
        )
    })?;
    let viewer = home.session(reader)?;
    let (mut dock, _) = counted_dock(&home);
    assert!(dock.refresh(&viewer)?);
    assert!(disclosed(&dock).contains("private history"));
    assert_eq!(dock.next_wake(), Some(until));
    clock.advance(std::time::Duration::from_micros(10))?;
    assert!(dock.refresh(&viewer).is_err());
    assert!(dock.model().view.is_none());
    assert_eq!(home.census()?.live_subscriptions, 0);
    assert!(!dock.render_html().contains("private history"));
    Ok(())
}

#[test]
fn dock_retention_bounds_each_view_independently_of_the_tap(
) -> Result<(), Box<dyn std::error::Error>> {
    use std::num::NonZeroUsize;
    let home = ram_home();
    let owner = owner(&home);
    let policy = worth_devtools::DockPolicy {
        history_depth: NonZeroUsize::MIN,
        changes: 2.try_into()?,
        inspected_rows: NonZeroUsize::MIN,
        ..Default::default()
    };
    let mut dock = DevToolsDock::attach(&home, policy, || {})?;
    dock.refresh(&owner)?;
    for name in ["first", "second", "third"] {
        let row = insert_in(&owner, PUBLIC, name, task(name, 1));
        dock.refresh(&owner)?;
        dock.inspect(row_view(&owner, row));
    }
    let view = dock.model().view.as_ref().ok_or("missing dock view")?;
    assert_eq!(view.history.len(), 1);
    assert_eq!(
        view.history
            .first()
            .ok_or("missing commit")?
            .summary
            .display(),
        "third"
    );
    assert_eq!(view.changes.len(), 2);
    assert_eq!(view.rows.len(), 1);
    assert_eq!(
        view.rows.first().ok_or("missing row")?.entity(),
        view.changes.last().ok_or("missing change")?.entity
    );
    assert_eq!(view.transactions.len(), 3);
    Ok(())
}
