//! S8 for writers: a precondition never confirms what its writer may not
//! observe. A guess at a withheld field refuses as withheld whether it is
//! right or wrong, a stamp check or an unrelate on a row the writer may
//! not see refuses exactly as on an absent row.

use worth_query_decl::{Ability, EntityId, EntityRef, ScopeKey};
use worth_query_host::{Acted, GrantTarget, Home, Run, SnapshotRead, MAIN};
use worth_query_ops::OpsDraftAdvancedExt;

use super::fixture::{editor_home, grant, part, Attached, Cad, Edit, Part, SCOPE};

const OTHER: ScopeKey = ScopeKey::__from_raw_storage(1);

/// A writer of the shared scope's rows who may not see sensitive fields
/// nor any other scope.
fn scoped_writer(home: &Home<Cad>) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(b"writer", true))
        .unwrap()
        .0;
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
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.in_scope(OTHER).insert(part("hidden", 5, 5))
        })
        .and_then(Acted::executed)
        .unwrap();
    hidden
}

#[test]
fn a_guess_at_a_withheld_field_refuses_as_withheld_whether_right_or_wrong() {
    let (home, editor) = editor_home();
    let (bracket, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("bracket", 3, 4))
        })
        .and_then(Acted::executed)
        .unwrap();
    let writer = home.session(scoped_writer(&home)).unwrap();
    for guess in [30, 31] {
        let inline = writer
            .act(Run::fresh(writer.principal(), Edit {}), |w, _| {
                w.expect_field(bracket, Part::COST, Some(guess)).map(|_| ())
            })
            .and_then(Acted::executed)
            .map(|_| ());
        assert!(
            matches!(inline, Err(ref __e) if __e.code() == "HOST_WITHHELD"),
            "{inline:?}"
        );
        let stored = writer
            .act(Run::fresh(bracket, Edit {}), |w, _| {
                w.expect_field(bracket, Part::COST, Some(guess))?;
                w.set(bracket, Part::X, 9)
            })
            .and_then(Acted::executed)
            .map(|_| ());
        assert!(
            matches!(stored, Err(ref __e) if __e.code() == "HOST_WITHHELD"),
            "{stored:?}"
        );
    }
    editor
        .act(Run::fresh(bracket, Edit {}), |w, _| {
            w.expect_field(bracket, Part::COST, Some(30))?;
            w.set(bracket, Part::X, 9)
        })
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn a_stamp_check_on_a_hidden_row_refuses_as_on_an_absent_one() {
    let (home, editor) = editor_home();
    let hidden = hidden_part(&editor);
    let stamp = editor.pin().unwrap().stamp(hidden).unwrap();
    let (gone, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("gone", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.delete(gone)
        })
        .and_then(Acted::executed)
        .unwrap();
    let writer = home.session(scoped_writer(&home)).unwrap();
    for (row, stamp) in [(hidden, stamp), (gone, None)] {
        let checked = writer
            .act(Run::fresh(writer.principal(), Edit {}), |w, _| {
                w.require(worth_query_host::Precondition::Stamp {
                    entity: row.id(),
                    stamp,
                })
                .map(|_| ())
            })
            .and_then(Acted::executed)
            .map(|_| ());
        assert!(
            matches!(checked, Err(ref __e) if __e.not_found() == Some(row.id())),
            "{checked:?}"
        );
    }
}

#[test]
fn unrelating_from_a_hidden_row_refuses_as_from_an_absent_one() {
    let (home, editor) = editor_home();
    let hidden = hidden_part(&editor);
    let (gone, _) = editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.insert(part("gone", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    editor
        .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
            w.delete(gone)
        })
        .and_then(Acted::executed)
        .unwrap();
    let writer = home.session(scoped_writer(&home)).unwrap();
    let (mine, _) = writer
        .act(Run::fresh(writer.principal(), Edit {}), |w, _| {
            w.insert(part("mine", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    for to in [hidden, gone] {
        let unrelated = writer
            .act(Run::fresh(writer.principal(), Edit {}), |w, _| {
                w.unrelate::<Attached>(mine, to)
            })
            .and_then(Acted::executed)
            .map(|_| ());
        assert!(
            matches!(unrelated, Err(ref __e) if __e.not_found() == Some(to.id())),
            "{unrelated:?}"
        );
    }
}
