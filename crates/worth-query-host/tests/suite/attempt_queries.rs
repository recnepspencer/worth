//! A query inside a write attempt answers under the authority the attempt
//! began with, and only to a writer that may enter the branch: an
//! authority change landing mid-attempt never mixes into its answer, and
//! instead runs the attempt again under the authority that now stands.

use worth_query_decl::{Ability, Rights};
use worth_query_host::{Acted, Grant, GrantTarget, Home, Run, Session, MAIN};

use super::fixture::{
    editor_home, grant, part, principal, Cad, Edit, PartsAtX, EDITED_ELSEWHERE, EDITOR,
};

/// A home holding one part at `x = 1` in the shared scope and one in
/// another scope, and a writer granted the shared scope alone.
fn two_scopes() -> (Home<Cad>, Session<Cad>) {
    let (home, editor) = editor_home();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("bolt", 1, 1))?;
            w.in_scope(EDITED_ELSEWHERE[0]).insert(part("nut", 1, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    let writer = home.session(principal(&home, "writer", EDITOR)).unwrap();
    (home, writer)
}

/// The rows each attempt's query found, while `change` runs inside the
/// first attempt before it queries, and how many attempts landed it.
fn queried_while(writer: &Session<Cad>, mut change: impl FnMut()) -> (Vec<usize>, u8) {
    let mut found = Vec::new();
    let (_, committed) = writer
        .act::<Edit, _>(Run::Fresh, writer.principal(), None, |w| {
            if found.is_empty() {
                change();
            }
            found.push(w.query(PartsAtX { x: 1 })?.rows().len());
            w.insert(part("mark", 99, 0)).map(drop)
        })
        .and_then(Acted::executed)
        .unwrap();
    (found, committed.attempts())
}

#[test]
fn a_grant_landing_mid_attempt_reruns_it_under_the_widened_authority() {
    let (home, writer) = two_scopes();
    let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
    let widen = || {
        grant(
            &home,
            ("writer@elsewhere", writer.principal()),
            EDITOR,
            elsewhere,
        )
    };
    assert_eq!(queried_while(&writer, widen), (vec![1, 2], 2));
}

#[test]
fn a_revocation_landing_mid_attempt_reruns_it_under_the_narrowed_authority() {
    let (home, writer) = two_scopes();
    let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
    grant(
        &home,
        ("writer@elsewhere", writer.principal()),
        EDITOR,
        elsewhere,
    );
    let governance = home.governance();
    let narrow = || {
        let id = governance.grant_id(b"writer@elsewhere");
        governance.revoke(elsewhere, id).unwrap();
    };
    assert_eq!(queried_while(&writer, narrow), (vec![2, 1], 2));
}

#[test]
fn an_attempt_may_not_query_a_branch_its_writer_may_not_enter() {
    let (home, writer) = two_scopes();
    let governance = home.governance();
    let no_entry = Grant::deny(
        governance.grant_id(b"writer-kept-out"),
        writer.principal(),
        Rights::of(&[Ability::Enter]),
        GrantTarget::Branch(MAIN),
    );
    governance.grant(&no_entry).unwrap();
    let mut answered = false;
    let refused = writer
        .act::<Edit, _>(Run::Fresh, writer.principal(), None, |w| {
            let page = w.query(PartsAtX { x: 1 })?;
            answered = true;
            Ok(page.rows().len())
        })
        .unwrap_err();
    assert!(
        !answered,
        "the query answered a writer kept out of the branch"
    );
    let Err(kept_out) = writer.pin() else {
        panic!("a writer kept out of the branch pinned it");
    };
    assert_eq!(format!("{refused:?}"), format!("{kept_out:?}"));
}
