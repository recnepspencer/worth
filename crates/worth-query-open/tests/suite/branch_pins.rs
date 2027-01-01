//! `Session::pin_branch` reads another branch's head without moving the
//! session: the snapshot never moves with edits on the session's own
//! branch, the session keeps committing where it stands, and a branch the
//! principal may not enter refuses exactly as one the home does not hold.

use worth_query_decl::EntityRef;
use worth_query_host::{Acted, BranchId, Error, Home, Run, Session, SnapshotRead, MAIN};

use super::fixture::{editor_home, entrant, Cad, Part};

/// Renames `part` on `session`'s branch.
fn rename(session: &Session<Cad>, part: EntityRef<Part>, name: &str) {
    session
        .act(Run::fresh(crate::suite::fixture::EditCad {
            batch: crate::suite::fixture::CadOps {
                ops: vec![crate::suite::fixture::CadOp::SetPartName {
                    part,
                    name: super::fixture::text(name),
                }],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
}

fn name_on(session: &Session<Cad>, branch: BranchId, part: EntityRef<Part>) -> String {
    let pin = session
        .pin_at(worth_query_host::PinTarget::Branch(branch))
        .unwrap();
    pin.view(part).unwrap().name.as_str().to_owned()
}

#[test]
fn a_pinned_branch_reads_apart_from_the_branch_the_session_stands_on() {
    let (home, editor) = editor_home();
    let (bolt, _) = editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("bolt"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let explore = editor.branches().create("explore").unwrap();
    let pinned = editor
        .pin_at(worth_query_host::PinTarget::Branch(explore))
        .unwrap();
    assert_eq!(
        (pinned.branch(), editor.current_branch().unwrap()),
        (explore, MAIN)
    );
    // An edit on the session's own branch reaches neither the pinned
    // snapshot nor a fresh pin of the other branch.
    rename(&editor, bolt, "nut");
    assert_eq!(pinned.view(bolt).unwrap().name.as_str(), "bolt");
    assert_eq!(name_on(&editor, explore, bolt), "bolt");
    assert_eq!(
        editor.pin().unwrap().view(bolt).unwrap().name.as_str(),
        "nut"
    );
    // An edit on the pinned branch reaches a fresh pin of it, never the
    // snapshot taken before, and leaves the session where it stood.
    let explorer = home.session(editor.principal()).unwrap();
    explorer.branches().switch(explore).unwrap();
    rename(&explorer, bolt, "washer");
    assert_eq!(pinned.view(bolt).unwrap().name.as_str(), "bolt");
    assert_eq!(name_on(&editor, explore, bolt), "washer");
    assert_eq!(editor.current_branch().unwrap(), MAIN);
    assert_eq!(name_on(&editor, MAIN, bolt), "nut");
}

/// A home whose editor forked `explore` before `stranger` was registered,
/// when `forked`, or forked nothing; and the stranger's session there.
fn world(forked: bool) -> (Home<Cad>, Session<Cad>, Option<BranchId>) {
    let (home, editor) = editor_home();
    let fork = forked.then(|| editor.branches().create("explore").unwrap());
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    (home, stranger, fork)
}

/// Everything a refusal shows its caller.
fn shown<T>(refused: Result<T, Error>) -> (String, String, String) {
    let Err(error) = refused else {
        panic!("the pin was not refused");
    };
    (
        format!("{error:?}"),
        format!("{:?}", error.kind()),
        error.spec().code.to_owned(),
    )
}

#[test]
fn a_hidden_branch_and_an_absent_one_refuse_a_pin_alike() {
    let (_hidden_home, in_hidden, fork) = world(true);
    let (_absent_home, in_absent, _) = world(false);
    let fork = fork.unwrap();
    // The same branch id: held but out of reach in one world, never held
    // in its twin. Every channel of the refusal matches.
    let hidden = shown(in_hidden.pin_at(worth_query_host::PinTarget::Branch(fork)));
    let absent = shown(in_absent.pin_at(worth_query_host::PinTarget::Branch(fork)));
    assert_eq!(hidden, absent);
    // Pinning refuses exactly as switching onto the branch refuses.
    assert_eq!(hidden, shown(in_hidden.branches().switch(fork)));
    assert_eq!(in_hidden.principal(), in_absent.principal());
    // And neither refusal moved either session.
    assert_eq!(in_hidden.current_branch().unwrap(), MAIN);
    assert_eq!(in_absent.current_branch().unwrap(), MAIN);
}
