//! A branch merge is three-way per field: edits of different fields of one
//! row on two branches both land, and only one field both sides changed
//! differently conflicts.

use worth_query_host::{Ability, Acted, ConflictKind, Resolutions, Run, Session, MAIN};

use super::fixture::{editor_home, part, principal, Cad, Edit, Part, EDITOR};

fn merger_and_bolt() -> (
    worth_query_host::Home<Cad>,
    Session<Cad>,
    worth_query_decl::EntityRef<Part>,
) {
    let (home, _) = editor_home();
    let rights = [EDITOR, &[Ability::Merge]].concat();
    let merger = home.session(principal(&home, "merger", &rights)).unwrap();
    let (bolt, _) = merger
        .act::<Edit, _>(Run::Fresh, merger.principal(), None, |w| {
            w.insert(part("bolt", 0, 0))
        })
        .and_then(Acted::executed)
        .unwrap();
    (home, merger, bolt)
}

#[test]
fn edits_of_different_fields_of_one_row_merge_without_conflict() {
    let (_home, merger, bolt) = merger_and_bolt();
    let feature = merger.branches().create("feature").unwrap();
    merger.branches().switch(feature).unwrap();
    merger
        .act::<Edit, _>(Run::Fresh, merger.principal(), None, |w| {
            w.set(bolt, Part::X, 5)
        })
        .and_then(Acted::executed)
        .unwrap();
    merger.branches().switch(MAIN).unwrap();
    merger
        .act::<Edit, _>(Run::Fresh, merger.principal(), None, |w| {
            w.set(bolt, Part::Y, 6)
        })
        .and_then(Acted::executed)
        .unwrap();
    let review = merger
        .branches()
        .preview_merge(feature, &Resolutions::new())
        .unwrap();
    assert!(review.conflicts().is_empty(), "{:?}", review.conflicts());
    merger
        .branches()
        .merge_branch(feature, &Resolutions::new(), Some(review.digest()), None)
        .unwrap();
    let merged = merger.pin().unwrap().read(bolt).unwrap();
    assert_eq!(merged.value(Part::X).unwrap().present(), Some(5));
    assert_eq!(merged.value(Part::Y).unwrap().present(), Some(6));
}

#[test]
fn one_field_both_sides_changed_differently_still_conflicts() {
    let (_home, merger, bolt) = merger_and_bolt();
    let feature = merger.branches().create("feature").unwrap();
    merger.branches().switch(feature).unwrap();
    merger
        .act::<Edit, _>(Run::Fresh, merger.principal(), None, |w| {
            w.set(bolt, Part::X, 5)
        })
        .and_then(Acted::executed)
        .unwrap();
    merger.branches().switch(MAIN).unwrap();
    merger
        .act::<Edit, _>(Run::Fresh, merger.principal(), None, |w| {
            w.set(bolt, Part::X, 7)
        })
        .and_then(Acted::executed)
        .unwrap();
    let review = merger
        .branches()
        .preview_merge(feature, &Resolutions::new())
        .unwrap();
    assert_eq!(review.conflicts().len(), 1);
    assert_eq!(review.conflicts()[0].kind(), ConflictKind::BothModified);
}
