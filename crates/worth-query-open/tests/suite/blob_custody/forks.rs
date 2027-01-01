//! A fork owns its blobs, including the ones only redo can reach.

use super::super::fixture::{clock, editor_home, issuer, open_on, Cad, Invoice};
use super::{read_all, upload, vault_with};
use worth_query_host::{HomeId, Session};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

#[test]
fn a_fork_keeps_committed_drawings_after_the_parent_closes_and_the_fork_reopens() {
    let (home, editor) = editor_home();
    let who = editor.principal();
    let mut drawings = Vec::new();
    for bytes in [b"bracket".repeat(30_000), Vec::new()] {
        let vault = vault_with(&editor, upload(&editor, &bytes));
        assert_eq!(read_all(&editor, vault), bytes);
        drawings.push((vault, bytes));
    }
    editor
        .history()
        .undo(&editor.branch_head().unwrap())
        .unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    let disk = RamDisk::new();
    let config = || {
        HomeConfig::new(
            HomeId::from_bytes([54; 16]),
            clock(),
            CursorKey::new([5; 32]),
        )
        .action_issuer::<Invoice, _>(issuer())
    };
    let (fork, _) = worth_query_ops::OpsHome::new(&home)
        .environment_fork(RamMedia::new(&disk), config())
        .unwrap();
    drop(editor);
    home.close().unwrap();
    drop(home);
    let check = |reader: Session<Cad>| {
        for (vault, bytes) in &drawings {
            assert_eq!(&read_all(&reader, *vault), bytes);
        }
    };
    let reader = fork.session(who).unwrap();
    assert_eq!(read_all(&reader, drawings[0].0), drawings[0].1);
    reader
        .history()
        .redo(&reader.branch_head().unwrap())
        .unwrap();
    check(reader);
    fork.close().unwrap();
    drop(fork);
    let reopened = open_on(RamMedia::new(&disk), config());
    check(reopened.session(who).unwrap());
}

#[test]
fn named_branch_spends_only_its_attachment_ticket() {
    attachment_on_fork(false);
}

#[test]
fn environment_preview_spends_only_its_attachment_ticket() {
    attachment_on_fork(true);
}

fn attachment_on_fork(preview: bool) {
    use super::super::fixture::{config, principal, OWNER};
    use super::attach;
    use worth_query_host::MAIN;
    use worth_query_ops::EffectPosture;

    let disk = RamDisk::new();
    let reopen = || open_on(RamMedia::new(&disk), config());
    let home = reopen();
    let owner = principal(&home, "owner", OWNER);
    let session = home.session(owner).unwrap();
    let record = vault_with(&session, upload(&session, b"original"));
    let branch = if preview {
        worth_query_ops::OpsHome::new(&home)
            .fork_environment(&session, "preview")
            .unwrap()
    } else {
        session.branches().create("draft").unwrap()
    };
    session.branches().switch(branch).unwrap();
    let ticket = upload(&session, b"revision");
    attach(&session, record, ticket, None)
        .unwrap()
        .executed()
        .unwrap();
    assert_eq!(read_all(&session, record), b"revision");
    assert_eq!(
        worth_query_ops::OpsSessionExt::branch_effect_posture(&session).unwrap(),
        EffectPosture::Inert
    );
    drop(session);
    drop(home);

    let home = reopen();
    let session = home.session(owner).unwrap();
    assert_eq!(session.current_branch().unwrap(), MAIN);
    assert_eq!(read_all(&session, record), b"original");
    assert!(attach(&session, record, ticket, None).is_err());
    session.branches().switch(branch).unwrap();
    assert_eq!(read_all(&session, record), b"revision");
    session
        .history()
        .undo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(read_all(&session, record), b"original");
    session
        .history()
        .redo(&session.branch_head().unwrap())
        .unwrap();
    assert_eq!(read_all(&session, record), b"revision");
}
