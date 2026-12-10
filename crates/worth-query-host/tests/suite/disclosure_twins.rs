//! S8: a row the reader may not see answers exactly as a row that does
//! not exist, and fields the reader may not see are withheld.

use worth_query_host::{Acted, Disclosed, DisclosedField, Error, Run};

use super::fixture::{editor_home, entrant, part, principal, text, Edit, Part, Vault, VIEWER};

#[test]
fn sensitive_fields_are_withheld_from_a_plain_reader() {
    let (home, editor) = editor_home();
    let (bracket, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bracket", 3, 4))
        })
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let seen = viewer.pin().unwrap().read(bracket).unwrap();
    assert_eq!(seen.value(Part::X).unwrap(), Disclosed::Present(3));
    assert_eq!(seen.field(Part::COST), Some(&DisclosedField::Withheld));
    assert_eq!(seen.value(Part::COST).unwrap(), Disclosed::Withheld);
    assert!(matches!(
        viewer.pin().unwrap().get(bracket),
        Err(Error::Withheld { field: "cost" })
    ));
    assert_eq!(
        editor
            .pin()
            .unwrap()
            .read(bracket)
            .unwrap()
            .value(Part::COST)
            .unwrap()
            .present(),
        Some(30)
    );
}

#[test]
fn an_ungranted_reader_cannot_tell_a_hidden_row_from_an_absent_one() {
    let (home, editor) = editor_home();
    let (bracket, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bracket", 3, 4))
        })
        .and_then(Acted::executed)
        .unwrap();
    let (gone, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("gone", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| w.delete(gone))
        .and_then(Acted::executed)
        .unwrap();
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let hidden = stranger
        .pin()
        .unwrap()
        .read(bracket)
        .map(|_| ())
        .unwrap_err();
    let absent = stranger.pin().unwrap().read(gone).map(|_| ()).unwrap_err();
    assert!(matches!(hidden, Error::NotFound(id) if id == bracket.id()));
    assert!(matches!(absent, Error::NotFound(id) if id == gone.id()));
    assert!(!stranger.pin().unwrap().exists(bracket).unwrap());
    assert!(!stranger.pin().unwrap().exists(gone).unwrap());
    let write = stranger
        .act::<Edit, _>(Run::Fresh, stranger.principal(), None, |w| {
            w.set(bracket, Part::X, 9)
        })
        .and_then(Acted::executed)
        .map(|_| ())
        .unwrap_err();
    assert!(matches!(write, Error::NotFound(_)));
}

#[test]
fn an_absent_field_and_a_withheld_one_answer_apart() {
    let (home, editor) = editor_home();
    let vault = |drawing| Vault {
        label: text("v"),
        pin: None,
        drawing,
    };
    let (empty, _) = editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(vault(None))
        })
        .and_then(Acted::executed)
        .unwrap();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    // The editor reads sensitive fields: an unset one is absent.
    let seen = editor.pin().unwrap().read(empty).unwrap();
    assert_eq!(seen.value(Vault::DRAWING).unwrap(), Disclosed::Absent);
    // The viewer may not: unset or not, it is withheld.
    let seen = viewer.pin().unwrap().read(empty).unwrap();
    assert_eq!(seen.value(Vault::DRAWING).unwrap(), Disclosed::Withheld);
    assert_eq!(
        seen.value(Vault::LABEL).unwrap(),
        Disclosed::Present(text("v"))
    );
}
