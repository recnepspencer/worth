//! Blob uploads stream, resume, abort and read back. A staging lease is
//! held by the principal that started it; a resumed upload's digest is the
//! store's own over the persisted bytes; a blob reads back only through a
//! field its reader observes.

use std::io::{Read, Seek, SeekFrom};

use worth_query_decl::{BlobField, EntityRef};
use worth_query_host::{Acted, BlobRef, Error, Run, Session};

use super::fixture::{editor_home, entrant, principal, text, Cad, Edit, Vault, EDITOR, VIEWER};

fn vault_with(session: &Session<Cad>, drawing: BlobRef) -> EntityRef<Vault> {
    let (vault, _) = session
        .act::<Edit, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(Vault {
                label: text("v"),
                pin: None,
                drawing: Some(BlobField::new(drawing)),
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    vault
}

fn read_all(session: &Session<Cad>, vault: EntityRef<Vault>) -> String {
    let mut read = String::new();
    (session.blobs().open(vault, Vault::DRAWING).unwrap())
        .expect("the vault holds a drawing")
        .read_to_string(&mut read)
        .unwrap();
    read
}

#[test]
fn a_committed_upload_reads_back_through_its_field_by_seek() {
    let (_home, session) = editor_home();
    let mut upload = session.blobs().writer().unwrap();
    upload.push(b"outline ").unwrap();
    upload.push(b"of the bracket").unwrap();
    let drawing = upload.commit().unwrap();
    assert_eq!(drawing.length(), 22);
    let vault = vault_with(&session, drawing);
    let mut reader = (session.blobs().open(vault, Vault::DRAWING).unwrap()).unwrap();
    reader.seek(SeekFrom::Start(11)).unwrap();
    let mut tail = String::new();
    reader.read_to_string(&mut tail).unwrap();
    assert_eq!(tail, "the bracket");
}

#[test]
fn a_resumed_upload_is_digested_from_the_persisted_bytes() {
    let (_home, session) = editor_home();
    let blobs = session.blobs();
    let mut staged = blobs.writer().unwrap();
    staged.push(b"half").unwrap();
    let lease = staged.lease();
    drop(staged);
    let whole_text = b"half done";
    let mut resumed = blobs.resume(lease).unwrap();
    let durable = resumed.len() as usize;
    resumed.push(&whole_text[durable..]).unwrap();
    let whole = resumed.commit().unwrap();
    let mut direct = blobs.writer().unwrap();
    direct.push(whole_text).unwrap();
    assert_eq!(
        direct.commit().unwrap(),
        whole,
        "a resumed upload names the same content as a direct one"
    );
    assert_eq!(read_all(&session, vault_with(&session, whole)), "half done");
}

#[test]
fn another_principal_can_neither_resume_nor_abort_a_staged_upload() {
    let (home, owner) = editor_home();
    let other = home.session(principal(&home, "other", EDITOR)).unwrap();
    let mut staged = owner.blobs().writer().unwrap();
    staged.push(b"private").unwrap();
    let lease = staged.lease();
    drop(staged);
    let resumed = other.blobs().resume(lease).map(|_| ());
    assert!(matches!(resumed, Err(Error::Store(_))), "{resumed:?}");
    assert!(other.blobs().abort_staged(lease).is_err());
    assert_eq!(home.census().unwrap().blob_staging_leases, 1);
    owner.blobs().abort_staged(lease).unwrap();
    assert_eq!(home.census().unwrap().blob_staging_leases, 0);
}

#[test]
fn a_blob_opens_only_through_a_field_its_reader_observes() {
    let (home, editor) = editor_home();
    let mut upload = editor.blobs().writer().unwrap();
    upload.push(b"confidential drawing").unwrap();
    let vault = vault_with(&editor, upload.commit().unwrap());
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    let withheld = viewer.blobs().open(vault, Vault::DRAWING).map(|_| ());
    assert!(
        matches!(withheld, Err(Error::Withheld { field: "drawing" })),
        "{withheld:?}"
    );
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    let hidden = stranger.blobs().open(vault, Vault::DRAWING).map(|_| ());
    assert!(matches!(hidden, Err(Error::NotFound(_))), "{hidden:?}");
    assert_eq!(read_all(&editor, vault), "confidential drawing");
}
