//! A branch's head token is branch metadata, disclosed to whoever may
//! enter the branch: a commit there moves it even when every row it wrote
//! is one the reader may not see, while the reader's rows stay exactly as
//! they were. A reader that must not learn of such commits must not be
//! able to enter the branch; one that cannot enter gets no token at all.

use worth_query_host::{Ability, Acted, EntityId, GrantTarget, RefusalKind, Run, Session};

use super::fixture::{
    editor_home, grant, part, principal, Cad, Edit, PartsByName, EDITED_ELSEWHERE, VIEWER,
};

/// The rows `reader` is disclosed, by entity.
fn seen(reader: &Session<Cad>) -> Vec<EntityId> {
    let answer = reader.pin().unwrap().query(PartsByName).unwrap();
    answer.rows().iter().map(|row| row.entity()).collect()
}

#[test]
fn an_unshared_commit_moves_the_head_token_and_no_disclosed_row() {
    let (home, editor) = editor_home();
    let viewer = home.session(principal(&home, "viewer", VIEWER)).unwrap();
    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(part("shared", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    let before = viewer.expected_head().unwrap();
    let rows_before = seen(&viewer);

    editor
        .act::<Edit, _>(Run::Fresh, editor.principal(), None, |w| {
            (w.in_scope(EDITED_ELSEWHERE[0])).insert(part("unshared", 2, 2))
        })
        .and_then(Acted::executed)
        .unwrap();
    let after = viewer.expected_head().unwrap();
    let rows_after = seen(&viewer);
    assert_eq!(rows_after, rows_before, "the viewer's rows are untouched");
    assert_ne!(after, before, "the head token moves with the branch");
    assert_eq!(after, editor.expected_head().unwrap(), "one head for all");
}

#[test]
fn a_principal_that_cannot_enter_the_branch_gets_no_head_token() {
    let (home, _) = editor_home();
    let outsider = home.governance().register_principal(b"outsider").unwrap();
    let scope = GrantTarget::Scope(super::fixture::SCOPE);
    grant(&home, ("outsider rows", outsider), &[Ability::Read], scope);
    let outsider = home.session(outsider).unwrap();
    let refused = outsider.expected_head().unwrap_err();
    assert_eq!(refused.kind(), RefusalKind::Authz);
}
