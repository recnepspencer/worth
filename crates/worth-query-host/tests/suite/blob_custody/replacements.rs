//! Replacing a row preserves disclosed content without granting a digest probe.

use super::{editor_home, empty, principal, read_all, text, upload, vault_with, Edit, Run, Vault};
use worth_query_host::Ability;

#[test]
fn a_whole_row_replacement_can_keep_its_disclosed_blob_but_cannot_copy_another() {
    let (_home, editor) = editor_home();
    let vault = vault_with(&editor, upload(&editor, b"original"));
    let other = vault_with(&editor, upload(&editor, b"other"));
    let replace = |from: super::EntityRef<Vault>| {
        let worth_query_host::Disclosed::Present(drawing) =
            editor.pin().unwrap().row(from).unwrap().drawing
        else {
            panic!("the editor sees the drawing")
        };
        editor.act::<Edit, _>(Run::Fresh, vault.id(), None, |draft| {
            draft.put(
                vault,
                Vault {
                    label: text("renamed"),
                    drawing,
                    ..empty()
                },
            )
        })
    };
    replace(vault).unwrap().executed().unwrap();
    assert_eq!(
        editor.pin().unwrap().row(vault).unwrap().label,
        text("renamed")
    );
    assert_eq!(
        replace(other).unwrap_err().spec().code,
        "STORE_LEASE_MISSING"
    );
    assert_eq!(read_all(&editor, vault), b"original");
}

#[test]
fn replacing_a_withheld_blob_refuses_equal_and_unequal_guesses_identically() {
    let (home, editor) = editor_home();
    let blind = home
        .session(principal(&home, "blind", &[Ability::Read, Ability::Write]))
        .unwrap();
    let vault = vault_with(&editor, upload(&editor, b"one"));
    let other = vault_with(&editor, upload(&editor, b"two"));
    let refused = |from: super::EntityRef<Vault>| {
        let worth_query_host::Disclosed::Present(drawing) =
            editor.pin().unwrap().row(from).unwrap().drawing
        else {
            panic!("the editor sees the drawing")
        };
        let error = blind
            .act::<Edit, _>(Run::Fresh, vault.id(), None, |draft| {
                draft.put(vault, Vault { drawing, ..empty() })
            })
            .unwrap_err();
        assert_eq!(error.spec().code, "STORE_LEASE_MISSING");
        format!("{error:?}")
    };
    assert_eq!(refused(vault), refused(other));
    assert_eq!(read_all(&editor, vault), b"one");
}
