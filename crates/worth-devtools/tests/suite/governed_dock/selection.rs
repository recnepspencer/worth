use super::*;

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
    use worth_query_host::{Grant, GrantTarget, MAIN};
    use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(100)));
    let config = HomeConfig::new(
        super::super::fixture::HOME,
        clock.clone(),
        CursorKey::new([7; 32]),
    );
    let home = worth_query_open::HomeBuilder::<Desk>::new(RamMedia::new(&RamDisk::new()), config)
        .open()?
        .0;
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
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .census()?
            .live_subscriptions,
        0
    );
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
