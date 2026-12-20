//! Keyed parameters use the same field and deletion conflicts as authored rows.
use super::*;
use worth_query_host::ConflictKind;

fn insert(
    s: &Session<Parts>,
    owner: EntityRef<Definition>,
    key: &[u8],
    value: u64,
) -> Result<EntityRef<Parameter>, Error> {
    edit(s, |d| {
        d.in_scope(catalog()).insert_class_child_keyed(
            owner,
            key,
            Parameter {
                owner,
                value: Some(value),
            },
        )
    })
}

#[test]
fn equal_births_converge_and_distinct_keys_land_independently() -> Test {
    let home = open(&RamDisk::new())?;
    let s = member(&home, true)?;
    let owner = definition(&s)?;
    let branches = s.branches();
    let fork = branches.create("params")?;
    branches.switch(fork)?;
    let width = insert(&s, owner, b"param/w", 4)?;
    let height = insert(&s, owner, b"param/h", 3)?;
    branches.switch(MAIN)?;
    assert_eq!(insert(&s, owner, b"param/w", 4)?, width);
    let depth = insert(&s, owner, b"param/d", 9)?;
    let review = branches.preview_merge(fork, None)?;
    assert!(review.conflicts().is_empty());
    branches.merge_branch(fork, None, None, None)?;
    let reader = member(&home, false)?;
    assert!(insert(&reader, owner, b"param/unauthorized", 1).is_err());
    for (id, expected) in [(width, 4), (height, 3), (depth, 9)] {
        let row = reader.pin()?.row(id)?;
        assert_eq!((row.owner, row.value), (owner, Some(expected)));
    }
    assert!(insert(&s, owner, b"param/w", 4).is_err());
    Ok(())
}

#[test]
fn different_first_values_and_a_clear_racing_an_edit_conflict_only_on_value() -> Test {
    let home = open(&RamDisk::new())?;
    let s = member(&home, true)?;
    let owner = definition(&s)?;
    let branches = s.branches();
    let fork = branches.create("first")?;
    branches.switch(fork)?;
    let width = insert(&s, owner, b"param/w", 4)?;
    branches.switch(MAIN)?;
    assert_eq!(insert(&s, owner, b"param/w", 9)?, width);
    let choose = |fork| -> Test {
        let review = branches.preview_merge(fork, None)?;
        assert_eq!(review.conflicts().len(), 1);
        let [conflict] = review.field_conflicts() else {
            return Err("expected one parameter conflict".into());
        };
        assert_eq!(conflict.is(Parameter::VALUE), Some(width));
        let mut choices = review.resolutions();
        review.choose(&mut choices, conflict, Side::Source)?;
        branches.merge_branch(fork, Some(&choices), None, None)?;
        Ok(())
    };
    choose(fork)?;
    assert_eq!(s.pin()?.row(width)?.value, Some(4));
    let clear = branches.create("clear")?;
    branches.switch(clear)?;
    edit(&s, |d| d.set(width, Parameter::VALUE, None))?;
    branches.switch(MAIN)?;
    edit(&s, |d| d.set(width, Parameter::VALUE, Some(10)))?;
    choose(clear)?;
    assert_eq!(s.pin()?.row(width)?.value, None);
    Ok(())
}

#[test]
fn deleting_a_parameter_conflicts_with_recreating_it_under_the_same_owner() -> Test {
    let home = open(&RamDisk::new())?;
    let s = member(&home, true)?;
    let owner = definition(&s)?;
    let old = insert(&s, owner, b"param/w", 3)?;
    let branches = s.branches();
    let fork = branches.create("remove")?;
    branches.switch(fork)?;
    edit(&s, |d| d.delete(old))?;
    branches.switch(MAIN)?;
    edit(&s, |d| d.delete(old))?;
    let new = insert(&s, owner, b"param/w", 8)?;
    assert_eq!(new, old);
    let review = branches.preview_merge(fork, None)?;
    assert!(review
        .conflicts()
        .iter()
        .any(|c| c.kind() == ConflictKind::ModifyDelete));
    assert!(branches.merge_branch(fork, None, None, None).is_err());
    assert_eq!(s.pin()?.row(new)?.value, Some(8));
    Ok(())
}

#[test]
fn a_replacement_owner_cannot_inherit_an_old_slugs_child() -> Test {
    let home = open(&RamDisk::new())?;
    let s = member(&home, true)?;
    let first = definition(&s)?;
    let old = insert(&s, first, b"param/w", 4)?;
    let fork = s.branches().create("stale")?;
    s.branches().switch(fork)?;
    edit(&s, |d| d.set(old, Parameter::VALUE, Some(13)))?;
    s.branches().switch(MAIN)?;
    edit(&s, |d| d.delete(first))?;
    let second = definition(&s)?;
    assert_ne!(first, second);
    let new = insert(&s, second, b"param/w", 8)?;
    assert_ne!(new, old);
    assert!(edit(&s, |d| d.insert_class_child_keyed(
        second,
        b"param/h",
        Parameter {
            owner: first,
            value: None
        }
    ))
    .is_err());
    assert!(s.branches().merge_branch(fork, None, None, None).is_err());
    assert!(s.pin()?.row(old).is_err());
    assert_eq!(s.pin()?.row(new)?.owner, second);
    assert_eq!(s.pin()?.row(new)?.value, Some(8));
    Ok(())
}
