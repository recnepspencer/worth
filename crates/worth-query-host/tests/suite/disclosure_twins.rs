//! S8: a row the reader may not see answers exactly as a row that does
//! not exist, and fields the reader may not see are withheld.

use worth_query_host::{DisclosedField, Error, ReadAccess};

use super::fixture::{editor_home, part, principal, Part, VIEWER};

#[test]
fn sensitive_fields_are_withheld_from_a_plain_reader() {
    let (home, editor) = editor_home();
    let (bracket, _) = editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bracket", 3, 4)))
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let seen = viewer.read(bracket).unwrap();
    assert_eq!(seen.value(Part::X).unwrap(), Some(3));
    assert_eq!(seen.field(Part::COST), Some(&DisclosedField::Withheld));
    assert!(matches!(
        viewer.get(bracket),
        Err(Error::Withheld { field: "cost" })
    ));
    assert_eq!(
        editor.read(bracket).unwrap().value(Part::COST).unwrap(),
        Some(30)
    );
}

#[test]
fn an_ungranted_reader_cannot_tell_a_hidden_row_from_an_absent_one() {
    let (home, editor) = editor_home();
    let (bracket, _) = editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("bracket", 3, 4)))
        .unwrap();
    let (gone, _) = editor
        .batch()
        .unwrap()
        .run(|w| w.insert(part("gone", 1, 1)))
        .unwrap();
    editor.batch().unwrap().run(|w| w.delete(gone)).unwrap();
    let stranger = home
        .session(home.governance().register_principal(b"stranger").unwrap())
        .unwrap();
    let hidden = stranger.read(bracket).map(|_| ()).unwrap_err();
    let absent = stranger.read(gone).map(|_| ()).unwrap_err();
    assert!(matches!(hidden, Error::NotFound(id) if id == bracket.id()));
    assert!(matches!(absent, Error::NotFound(id) if id == gone.id()));
    assert!(!stranger.exists(bracket).unwrap());
    assert!(!stranger.exists(gone).unwrap());
    let write = stranger
        .batch()
        .unwrap()
        .run(|w| w.set(bracket, Part::X, 9))
        .map(|_| ())
        .unwrap_err();
    assert!(matches!(write, Error::NotFound(_)));
}
