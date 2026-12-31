//! Opening after selection must keep the selected attachment.

use super::super::fixture::{grant, SCOPE};
use super::{
    attach, bytes, config, editor_home, open_on, principal, read_all, staged_bytes, sweep, text,
    upload, vault_with, Acted, AttachVaultBlob, Cad, CadOp, CadOps, EditCad, EntityRef, Run, Vault,
    EDITOR, VIEWER,
};
use worth_query_decl::Ability;
use worth_query_host::{GrantTarget, PinnedSnapshot, SnapshotRead};
use worth_query_open::FsMedia;
use worth_query_ops::OpsReadExt;
use worth_query_ops::PinnedSnapshotOpsExt;

fn drawing(pin: &PinnedSnapshot<Cad>, vault: EntityRef<Vault>) -> Vec<u8> {
    bytes(pin.open_blob(vault, Vault::DRAWING).unwrap().unwrap())
}

#[test]
fn pins_select_distinct_attachments_without_moving_the_head_or_losing_redo() {
    let (_home, owner) = editor_home();
    let vault = vault_with(&owner, upload(&owner, b"A"));
    let a = owner.pin().unwrap();
    let selected = a.view(vault).unwrap().drawing;
    for (content, adopt) in [(b"cancel".as_slice(), false), (b"B", true)] {
        let ticket = upload(&owner, content);
        let preview = owner.begin_gesture().unwrap();
        preview
            .act(Run::fresh(AttachVaultBlob {
                vault,
                staged: staged_bytes(ticket),
                pause: false,
            }))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(drawing(&preview.pin().unwrap(), vault), content);
        assert_eq!(read_all(&owner, vault), b"A");
        if adopt {
            preview.adopt(None).unwrap();
        } else {
            preview.cancel().unwrap();
            assert_eq!(owner.pin().unwrap().commit(), a.commit());
            assert!(attach(&owner, vault, ticket, None).is_err());
        }
    }
    let b = owner.pin().unwrap();
    assert_ne!(selected, b.view(vault).unwrap().drawing);
    assert_eq!(read_all(&owner, vault), b"B");
    let reader = a.open_blob(vault, Vault::DRAWING).unwrap().unwrap();
    attach(&owner, vault, upload(&owner, b"C"), None)
        .and_then(Acted::executed)
        .unwrap();
    let c = owner.pin().unwrap();
    let head = owner.branch_head().unwrap();
    assert_eq!(bytes(reader), b"A");
    assert_eq!(drawing(&a, vault), b"A");
    assert_eq!(drawing(&b, vault), b"B");
    assert_eq!(read_all(&owner, vault), b"C");
    assert_eq!(owner.branch_head().unwrap(), head);

    owner.history().undo(&owner.branch_head().unwrap()).unwrap();
    let undone = owner.branch_head().unwrap();
    assert_eq!(undone.head(), b.commit());
    assert_eq!(owner.history().futures(&undone).unwrap(), [b.branch()]);
    assert_eq!(drawing(&c, vault), b"C");
    assert_eq!(drawing(&a, vault), b"A");
    assert_eq!(read_all(&owner, vault), b"B");
    assert_eq!(owner.branch_head().unwrap(), undone);
    assert_eq!(owner.history().futures(&undone).unwrap(), [b.branch()]);
    owner.history().redo(&owner.branch_head().unwrap()).unwrap();
    assert_eq!(owner.pin().unwrap().commit(), c.commit());
    assert_eq!(drawing(&b, vault), b"B");
    assert_eq!(read_all(&owner, vault), b"C");
}

#[test]
fn a_retained_pin_cannot_open_a_new_reader_while_the_home_drains() {
    let (home, owner) = editor_home();
    let vault = vault_with(&owner, upload(&owner, b"held"));
    let pin = owner.pin().unwrap();
    drop(owner);
    assert!(home.close().is_err());
    assert!(matches!(
        pin.open_blob(vault, Vault::DRAWING),
        Err(error) if error.spec().code == "REL_HOME_CLOSED"
    ));
    drop(pin);
    home.close().unwrap();
}

#[test]
fn a_revocation_between_selection_and_open_withholds_the_field_then_hides_the_row() {
    let (home, editor) = editor_home();
    let viewer = principal(&home, "viewer", VIEWER);
    let target = GrantTarget::Scope(SCOPE);
    grant(
        &home,
        ("drawing", viewer),
        &[Ability::ReadSensitive],
        target,
    );
    let viewer = home.session(viewer).unwrap();
    let vault = vault_with(&editor, upload(&editor, b"private"));
    let pin = viewer.pin().unwrap();
    assert_eq!(drawing(&pin, vault), b"private");
    home.govern(|tx| tx.revoke(target, worth_query_host::grant_named(b"drawing")))
        .unwrap();
    assert!(matches!(
        pin.open_blob(vault, Vault::DRAWING),
        Err(ref __e) if __e.code() == "HOST_WITHHELD"));
    home.govern(|tx| tx.revoke(target, worth_query_host::grant_named(b"viewer")))
        .unwrap();
    assert!(matches!(
        pin.open_blob(vault, Vault::DRAWING),
        Err(ref __e) if __e.not_found() == Some(vault.id())
    ));
}

#[test]
fn an_empty_slot_stays_empty_after_attachment() {
    let (_home, editor) = editor_home();
    let vault = editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![CadOp::InsertVault {
                    scope: None,
                    label: text("v"),
                }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .vaults[0];
    let before = editor.pin().unwrap();
    attach(&editor, vault, upload(&editor, b"first"), None)
        .and_then(Acted::executed)
        .unwrap();
    assert!(before.open_blob(vault, Vault::DRAWING).unwrap().is_none());
    assert_eq!(read_all(&editor, vault), b"first");
}

#[test]
fn a_fresh_directory_process_can_select_an_earlier_attachment() {
    const CHILD: &str = "WORTH_PINNED_ATTACHMENT_HOME";
    if let Some(dir) = std::env::var_os(CHILD) {
        let home = open_on(FsMedia::open(dir).unwrap(), config());
        let (who, _) = worth_query_ops::OpsHome::new(&home)
            .governance()
            .find_principal(b"editor")
            .unwrap();
        let editor = home.session(who).unwrap();
        let now = editor.pin().unwrap();
        let vault = now.partition::<Vault>(SCOPE).unwrap()[0].id().unwrap();
        let revisions = now.why_changed(vault, Vault::DRAWING, 2).unwrap();
        let earlier = editor
            .pin_at(worth_query_host::PinTarget::Commit(revisions[1].commit))
            .unwrap();
        assert_ne!(earlier.commit(), now.commit());
        assert_eq!(drawing(&earlier, vault), b"before");
        assert_eq!(read_all(&editor, vault), b"after");
        std::process::exit(42);
    }
    let dir = std::env::temp_dir().join(format!("worth-pinned-attachment-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    {
        let home = open_on(FsMedia::open(&dir).unwrap(), config());
        let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
        let vault = vault_with(&editor, upload(&editor, b"before"));
        attach(&editor, vault, upload(&editor, b"after"), None)
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(sweep(&home).objects_removed, 0);
        drop(editor);
        home.close().unwrap();
    }
    // A filter that matches no test exits successfully, never with the witness code.
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "suite::blob_custody::pinned_reads::a_fresh_directory_process_can_select_an_earlier_attachment",
        ])
        .env(CHILD, &dir)
        .status()
        .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert_eq!(status.code(), Some(42));
}
