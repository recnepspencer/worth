//! The rows an application hands the dock: kept to a bound it states, and
//! stale, without their values, once a commit changes them.

use worth_devtools::{FieldCell, RowView, TransactionTapConfig};
use worth_query_decl::EntityRef;
use worth_query_host::{Ability, Acted, GrantTarget, Run};

use super::docked::{row_view, view, Docked};
use super::fixture::{insert_in, task, Edit, Task, HIDDEN, PUBLIC};

fn tasks(docked: &Docked, count: i64) -> Vec<EntityRef<Task>> {
    let owner = &docked.owner;
    owner
        .act::<Edit, _>(Run::Fresh, owner.principal(), None, |w| {
            (0..count)
                .map(|n| w.insert(task("one of many", n)))
                .collect()
        })
        .and_then(Acted::executed)
        .expect("inserts")
        .0
}

#[test]
fn rows_past_the_bound_are_counted_until_they_are_shown_or_deleted() {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let mut rows = tasks(&docked, 258);
    rows.sort_by_key(|row| row.id());
    docked.dock.refresh(&docked.owner).expect("refreshes");
    let bare = |row: &EntityRef<Task>| {
        RowView::new("desk.task", row.id()).field("title", FieldCell::Absent)
    };
    for row in &rows {
        docked.dock.inspect(bare(row));
    }
    let shown = view(&docked.dock);
    assert_eq!((shown.rows.len(), shown.rows_dropped), (256, 2));
    let text = docked.shown();
    assert!(text.contains("\"rows_dropped\":2"));
    assert!(text.contains("2 more inspected rows not shown"));

    // The lowest ids gave way. The same row again is not one more.
    let mut ids = rows.iter();
    let (first, second) = (
        ids.next().expect("a first row"),
        ids.next().expect("a second row"),
    );
    docked.dock.inspect(bare(first));
    assert_eq!(view(&docked.dock).rows_dropped, 2);
    let owner = &docked.owner;
    owner
        .act::<Edit, _>(Run::Fresh, owner.principal(), None, |w| {
            w.delete(*first)?;
            w.delete(*second)
        })
        .and_then(Acted::executed)
        .expect("deletes");
    docked.dock.refresh(owner).expect("refreshes");
    assert_eq!(view(&docked.dock).rows_dropped, 0);
    assert!(!docked.shown().contains("not shown"));
}

#[test]
fn a_row_moved_where_a_field_is_withheld_keeps_no_value_of_it() {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let who = docked.contractor.principal();
    let public = GrantTarget::Scope(PUBLIC);
    let sensitive: &[Ability] = &[Ability::Read, Ability::ReadSensitive];
    docked.grant("contractor+", who, (sensitive, public), |grant| grant);
    let hidden = (&[Ability::Read][..], GrantTarget::Scope(HIDDEN));
    docked.grant("contractor@hidden", who, hidden, |grant| grant);
    let row = insert_in(&docked.owner, PUBLIC, "", task("salaries", 731));
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    docked.dock.inspect(row_view(&docked.contractor, row));
    let owner = &docked.owner;
    owner
        .act::<Edit, _>(Run::Fresh, owner.principal(), None, |w| {
            w.set(row, Task::NOTES, None)?;
            w.move_scope(row, HIDDEN)
        })
        .and_then(Acted::executed)
        .expect("moves the row");
    docked.dock.refresh(&docked.contractor).expect("refreshes");
    let shown = docked.shown();
    assert!(!shown.contains("731"), "{shown}");
    docked.dock.inspect(row_view(&docked.contractor, row));
    assert!(docked.shown().contains("<withheld>"));
}

#[test]
fn a_changed_row_is_marked_stale_in_every_form_until_it_is_read_again() {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let row = insert_in(&docked.owner, PUBLIC, "", task("draft", 1));
    docked.dock.refresh(&docked.owner).expect("refreshes");
    docked.dock.inspect(row_view(&docked.owner, row));
    let owner = &docked.owner;
    owner
        .act::<Edit, _>(Run::Fresh, owner.principal(), None, |w| {
            w.set(row, Task::BUDGET, 5)
        })
        .and_then(Acted::executed)
        .expect("updates");
    docked.dock.refresh(owner).expect("refreshes");
    let titled = format!("desk.task {} (stale)", row.id());
    let panels = docked.dock.model().panels();
    assert!(panels.iter().any(|panel| panel.title == titled));
    let text = docked.shown();
    assert!(text.contains("\"stale\":true") && text.contains(&titled));
    docked.dock.inspect(row_view(&docked.owner, row));
    let text = docked.shown();
    assert!(!text.contains("(stale)") && text.contains("draft"));
}

#[test]
fn a_dock_with_no_view_takes_no_row() {
    let mut docked = Docked::new(TransactionTapConfig::new());
    let row = insert_in(&docked.owner, PUBLIC, "", task("early", 1));
    assert!(!docked.dock.inspect(row_view(&docked.owner, row)));
    docked.dock.refresh(&docked.owner).expect("refreshes");
    assert!(view(&docked.dock).rows.is_empty());
}
