//! A fork owns its blobs, including the ones only redo can reach.

use super::super::fixture::{clock, editor_home, issuer, open_on, Cad, Invoice};
use super::{read_all, upload, vault_with};
use worth_query_host::{CursorKey, HomeConfig, HomeId, RamDisk, RamMedia, Session};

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
    editor.history().undo().unwrap();
    home.checkpoint().unwrap();
    let disk = RamDisk::new();
    let config = || {
        HomeConfig::new(
            HomeId::from_bytes([54; 16]),
            clock(),
            CursorKey::new([5; 32]),
        )
        .action_issuer::<Invoice, _>(issuer())
    };
    let (fork, _) = home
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
    reader.history().redo().unwrap();
    check(reader);
    fork.close().unwrap();
    drop(fork);
    let reopened = open_on(RamMedia::new(&disk), config());
    check(reopened.session(who).unwrap());
}
