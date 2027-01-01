//! A query inside a write attempt answers under the authority the attempt
//! began with, and only to a writer that may enter the branch: an
//! authority change landing mid-attempt never mixes into its answer, and
//! instead runs the attempt again under the authority that now stands.

use worth_query_decl::{Ability, Rights};
use worth_query_host::{Grant, GrantTarget, Home, Session, MAIN};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{
    cad_with_hooks, config, grant, principal, text, Cad, CadHooks, CadOp, CadOps, EditCad,
    QueryPartsAtX, EDITED_ELSEWHERE, EDITOR,
};

/// A home holding one part at `x = 1` in the shared scope and one in
/// another scope, and a writer granted the shared scope alone.
fn two_scopes() -> (Home<Cad>, Session<Cad>, CadHooks) {
    let hooks = CadHooks::default();
    let home = cad_with_hooks(
        worth_query_open::HomeBuilder::<Cad>::new(RamMedia::new(&RamDisk::new()), config()),
        hooks.clone(),
    )
    .open()
    .unwrap()
    .0;
    let editor = principal(&home, "editor", EDITOR);
    for scope in EDITED_ELSEWHERE {
        let label = format!("editor@{}", scope.get());
        grant(&home, (&label, editor), EDITOR, GrantTarget::Scope(scope));
    }
    let editor = home.session(editor).unwrap();
    editor
        .act(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("bolt"),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    },
                    CadOp::InsertPart {
                        scope: Some(EDITED_ELSEWHERE[0].get()),
                        name: text("nut"),
                        x: 1,
                        y: 2,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        })
        .unwrap();
    let writer = home.session(principal(&home, "writer", EDITOR)).unwrap();
    (home, writer, hooks)
}

/// The rows each attempt's query found, while `change` runs inside the
/// first attempt before it queries, and how many attempts landed it.
fn queried_while(
    writer: &Session<Cad>,
    hooks: &CadHooks,
    change: impl FnOnce(),
) -> (Vec<usize>, u8) {
    let (_, committed) = hooks.query_pause.during(
        || {
            writer
                .observe_publication(|session| {
                    session.act(QueryPartsAtX {
                        x: 1,
                        pause_first: true,
                        mark: true,
                    })
                })
                .map(|(made, receipt)| (made, receipt.unwrap()))
                .unwrap()
        },
        change,
    );
    let found = hooks.query_counts.lock().unwrap().clone();
    (found, committed.attempts())
}

#[test]
fn a_grant_landing_mid_attempt_reruns_it_under_the_widened_authority() {
    let (home, writer, hooks) = two_scopes();
    let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
    let widen = || {
        grant(
            &home,
            ("writer@elsewhere", writer.principal()),
            EDITOR,
            elsewhere,
        )
    };
    assert_eq!(queried_while(&writer, &hooks, widen), (vec![1, 2], 2));
}

#[test]
fn a_revocation_landing_mid_attempt_reruns_it_under_the_narrowed_authority() {
    let (home, writer, hooks) = two_scopes();
    let elsewhere = GrantTarget::Scope(EDITED_ELSEWHERE[0]);
    grant(
        &home,
        ("writer@elsewhere", writer.principal()),
        EDITOR,
        elsewhere,
    );
    let narrow = || {
        let id = worth_query_host::grant_named(b"writer@elsewhere");
        home.govern(|tx| tx.revoke(elsewhere, id)).unwrap();
    };
    assert_eq!(queried_while(&writer, &hooks, narrow), (vec![2, 1], 2));
}

#[test]
fn an_attempt_may_not_query_a_branch_its_writer_may_not_enter() {
    let (home, writer, hooks) = two_scopes();
    let no_entry = Grant::deny(
        worth_query_host::grant_named(b"writer-kept-out"),
        writer.principal(),
        Rights::of(&[Ability::Enter]),
        GrantTarget::Branch(MAIN),
    );
    home.govern(|tx| tx.grant(&no_entry)).unwrap();
    let refused = writer
        .act(QueryPartsAtX {
            x: 1,
            pause_first: false,
            mark: false,
        })
        .unwrap_err();
    assert!(
        hooks.query_counts.lock().unwrap().is_empty(),
        "the query answered a writer kept out of the branch"
    );
    let Err(kept_out) = writer.pin() else {
        panic!("a writer kept out of the branch pinned it");
    };
    assert_eq!(
        format!("{:?}", worth_query_host::Error::from(refused)),
        format!("{kept_out:?}")
    );
}

#[test]
fn inserting_into_an_empty_recorded_range_retries_the_write() {
    let (home, writer, hooks) = two_scopes();
    let other = home
        .session(principal(&home, "concurrent", EDITOR))
        .unwrap();
    let ((), committed) = hooks.query_pause.during(
        || {
            writer
                .observe_publication(|s| {
                    s.act(QueryPartsAtX {
                        x: 42,
                        pause_first: true,
                        mark: true,
                    })
                })
                .unwrap()
        },
        || {
            other
                .act(super::fixture::InsertPart {
                    scope: None,
                    name: text("new"),
                    x: 42,
                    y: 0,
                })
                .unwrap();
        },
    );
    assert_eq!(committed.unwrap().attempts(), 2);
    assert_eq!(*hooks.query_counts.lock().unwrap(), [0, 1]);
}
