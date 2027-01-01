//! A cherry-pick or revert is the principal's own commit: it lands only
//! rows the principal may write, and it refuses a commit the principal may
//! not read exactly as one that is not there.

use worth_query_decl::{Ability, EntityId, Rights};
use worth_query_host::{
    BranchId, CommitId, Error, Grant, GrantTarget, Home, Receipt, Session, MAIN,
};

use super::fixture::{editor_home, grant, Cad, SCOPE};

/// A part made on main, then moved on a fork `feature`: the commit that
/// made it on main and the one that moved it on the fork. The editor's
/// session ends back on main.
fn part_moved_on_a_fork(editor: &Session<Cad>) -> (BranchId, CommitId, CommitId) {
    let (bolt, made) = editor
        .observe_publication(|session| {
            session.act(crate::suite::fixture::InsertPart {
                scope: None,
                name: crate::suite::fixture::text("bolt"),
                x: 1,
                y: 1,
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    let feature = editor.branches().create("feature").unwrap();
    editor.branches().switch(feature).unwrap();
    let (_, moved) = editor
        .observe_publication(|session| {
            session.act(crate::suite::fixture::SetPartX { part: bolt, x: 5 })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    editor.branches().switch(MAIN).unwrap();
    (feature, made.commit().unwrap(), moved.commit().unwrap())
}

fn register(home: &Home<Cad>, name: &str) -> EntityId {
    home.govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0
}

fn refused(result: Result<Receipt, Error>) {
    assert!(
        matches!(result, Err(ref e) if e.category() == worth_query_host::ErrorKind::Unauthorized),
        "{result:?}"
    );
}

#[test]
fn a_replay_is_refused_on_a_row_the_principal_may_not_write() {
    let (home, editor) = editor_home();
    let (feature, made, moved) = part_moved_on_a_fork(&editor);
    let writer = register(&home, "branch writer");
    let reading = [Ability::Read, Ability::Write];
    grant(
        &home,
        ("writer on main", writer),
        &reading,
        GrantTarget::Branch(MAIN),
    );
    grant(
        &home,
        ("writer on feature", writer),
        &[Ability::Read],
        GrantTarget::Branch(feature),
    );
    grant(
        &home,
        ("writer in scope", writer),
        &[Ability::Read],
        GrantTarget::Scope(SCOPE),
    );
    // Write on main reaches every row on it, so a deny takes it from the
    // part's scope.
    let id = worth_query_host::grant_named(b"no write in scope");
    let denied = Rights::of(&[Ability::Write]);
    let no_write = Grant::deny(id, writer, denied, GrantTarget::Scope(SCOPE));
    home.govern(|tx| tx.grant(&no_write)).unwrap();
    let session = home.session(writer).unwrap();
    let head = editor.pin().unwrap().commit();

    refused(session.branches().cherry_pick(moved));
    refused(session.branches().revert_commit(made));

    assert_eq!(editor.pin().unwrap().commit(), head);
}

#[test]
fn a_replay_of_an_unreadable_commit_refuses_as_an_unknown_one() {
    let (home, editor) = editor_home();
    let (_, made, moved) = part_moved_on_a_fork(&editor);
    // `blind` may commit to main but not enter it, so read none of it.
    let blind = register(&home, "blind writer");
    let commit_only = Rights::of(&[Ability::Commit]);
    let id = worth_query_host::grant_named(b"blind on main");
    let grant_blind = Grant::allow(id, blind, commit_only, GrantTarget::Branch(MAIN));
    home.govern(|tx| tx.grant(&grant_blind)).unwrap();
    let reader = register(&home, "reading writer");
    let reading = [Ability::Read, Ability::Write];
    grant(
        &home,
        ("reader on main", reader),
        &reading,
        GrantTarget::Branch(MAIN),
    );
    let (blind, reader) = (home.session(blind).unwrap(), home.session(reader).unwrap());
    let unknown = |result: &Result<Receipt, Error>, commit: CommitId| {
        assert!(
            matches!(result.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Relational(spine))
                if matches!(**spine, worth_relational::Error::UnknownCommit(c) if c == commit)),
            "{result:?}"
        );
    };

    // `made` is on main, which `blind` may not read; `moved` is on no
    // history main holds, which `reader` may read.
    unknown(&blind.branches().revert_commit(made), made);
    let unreadable = blind.branches().revert_commit(moved);
    let absent = reader.branches().revert_commit(moved);
    unknown(&absent, moved);
    assert_eq!(format!("{unreadable:?}"), format!("{absent:?}"));
}
