//! S8 for writers: a precondition never confirms what its writer may not
//! observe. A guess at a withheld field refuses as withheld whether it is
//! right or wrong, a stamp check or an unrelate on a row the writer may
//! not see refuses exactly as on an absent row.

use worth_query_decl::EntityRef;
use worth_query_host::{Ability, EntityId, Error, GrantTarget, Home, ReadAccess, ScopeKey, MAIN};

use super::fixture::{editor_home, grant, part, Attached, Cad, Part, SCOPE};

const OTHER: ScopeKey = ScopeKey::new(1);

/// A writer of the shared scope's rows who may not see sensitive fields
/// nor any other scope.
fn scoped_writer(home: &Home<Cad>) -> EntityId {
    let who = home.governance().register_principal(b"writer").unwrap();
    let rows = [Ability::Read, Ability::Write];
    grant(home, ("writer", who), &rows, GrantTarget::Scope(SCOPE));
    grant(
        home,
        ("writer@main", who),
        &[Ability::Write],
        GrantTarget::Branch(MAIN),
    );
    who
}

fn hidden_part(editor: &worth_query_host::Session<Cad>) -> EntityRef<Part> {
    let (hidden, _) = editor
        .batch()
        .unwrap()
        .run(|w| w.in_scope(OTHER).insert(part("hidden", 5, 5)))
        .unwrap();
    hidden
}

#[test]
fn a_guess_at_a_withheld_field_refuses_as_withheld_whether_right_or_wrong() {
    let (home, editor) = editor_home();
    let (bracket, _) = editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bracket", 3, 4)))
        .unwrap();
    let writer = home.session(scoped_writer(&home)).unwrap();
    for guess in [30, 31] {
        let inline = (writer.batch().unwrap())
            .run(|w| w.expect_field(bracket, Part::COST, Some(guess)).map(|_| ()))
            .map(|_| ());
        assert!(
            matches!(inline, Err(Error::Withheld { field: "cost" })),
            "{inline:?}"
        );
        let stored = (writer.batch().unwrap())
            .expect_field(bracket, Part::COST, Some(guess))
            .unwrap()
            .run(|w| w.set(bracket, Part::X, 9))
            .map(|_| ());
        assert!(
            matches!(stored, Err(Error::Withheld { field: "cost" })),
            "{stored:?}"
        );
    }
    (editor.batch().unwrap())
        .expect_field(bracket, Part::COST, Some(30))
        .unwrap()
        .run(|w| w.set(bracket, Part::X, 9))
        .unwrap();
}

#[test]
fn a_stamp_check_on_a_hidden_row_refuses_as_on_an_absent_one() {
    let (home, editor) = editor_home();
    let hidden = hidden_part(&editor);
    let stamp = editor.stamp(hidden).unwrap();
    let (gone, _) = editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("gone", 1, 1)))
        .unwrap();
    editor.batch().unwrap().run(|w| w.delete(gone)).unwrap();
    let writer = home.session(scoped_writer(&home)).unwrap();
    for (row, stamp) in [(hidden, stamp), (gone, None)] {
        let checked = (writer.batch().unwrap())
            .run(|w| w.expect_stamp(row, stamp).map(|_| ()))
            .map(|_| ());
        assert!(
            matches!(checked, Err(Error::NotFound(id)) if id == row.id()),
            "{checked:?}"
        );
    }
}

#[test]
fn unrelating_from_a_hidden_row_refuses_as_from_an_absent_one() {
    let (home, editor) = editor_home();
    let hidden = hidden_part(&editor);
    let (gone, _) = editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("gone", 1, 1)))
        .unwrap();
    editor.batch().unwrap().run(|w| w.delete(gone)).unwrap();
    let writer = home.session(scoped_writer(&home)).unwrap();
    let (mine, _) = writer
        .batch()
        .unwrap()
        .run(|w| w.insert(part("mine", 1, 1)))
        .unwrap();
    for to in [hidden, gone] {
        let unrelated = (writer.batch().unwrap())
            .run(|w| w.unrelate::<Attached>(mine, to))
            .map(|_| ());
        assert!(
            matches!(unrelated, Err(Error::NotFound(id)) if id == to.id()),
            "{unrelated:?}"
        );
    }
}
