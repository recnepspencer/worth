//! Replacing a row preserves disclosed content without granting a digest probe.

use super::{editor_home, empty, principal, read_all, text, upload, vault_with, Edit, Run, Vault};
use worth_query_decl::Ability;
use worth_query_host::SnapshotRead;

#[test]
fn row_and_field_edits_keep_disclosed_blobs_but_cannot_copy_another() {
    let (home, editor) = editor_home();
    let vault = vault_with(&editor, upload(&editor, b"original"));
    let other = vault_with(&editor, upload(&editor, b"other"));
    let replace = |from: super::EntityRef<Vault>| {
        let worth_query_decl::Disclosed::Present(drawing) =
            editor.pin().unwrap().view(from).unwrap().drawing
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
    editor
        .act::<Edit, _>(Run::Fresh, other.id(), None, |draft| {
            draft.set(other, Vault::LABEL, text("renamed"))
        })
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(super::sweep(&home).objects_removed, 0);
    for id in [vault, other] {
        assert_eq!(
            editor.pin().unwrap().view(id).unwrap().label,
            text("renamed")
        );
    }
    assert_eq!(read_all(&editor, other), b"other");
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
        let worth_query_decl::Disclosed::Present(drawing) =
            editor.pin().unwrap().view(from).unwrap().drawing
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

#[test]
fn a_scope_move_keeps_blob_content_and_transfers_disclosure_without_another_upload() {
    use super::super::fixture::{entrant, grant, EDITOR};
    use worth_query_decl::ScopeKey;
    use worth_query_host::GrantTarget;
    let (home, editor) = editor_home();
    let scope = ScopeKey::__from_raw_storage(5);
    let destination = GrantTarget::Scope(scope);
    grant(&home, ("move", editor.principal()), EDITOR, destination);
    let reader = entrant(&home, "recipient");
    grant(&home, ("destination", reader), EDITOR, destination);
    let reader = home.session(reader).unwrap();
    let old = home.session(principal(&home, "original", EDITOR)).unwrap();
    let vault = vault_with(&editor, upload(&editor, b"retained"));
    assert_eq!(read_all(&old, vault), b"retained");
    assert!(!reader.pin().unwrap().exists(vault).unwrap());
    editor
        .act::<Edit, _>(Run::Fresh, vault.id(), None, |draft| {
            draft.move_scope(vault, scope)
        })
        .unwrap()
        .executed()
        .unwrap();
    super::sweep(&home);
    assert!(matches!(
        old.open_blob(vault, Vault::DRAWING),
        Err(super::Error::NotFound(_))
    ));
    assert_eq!(read_all(&reader, vault), b"retained");
}
