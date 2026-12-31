//! A branch's head token is branch metadata, disclosed to whoever may
//! enter the branch: a commit there moves it even when every row it wrote
//! is one the reader may not see, while the reader's rows stay exactly as
//! they were. A reader that must not learn of such commits must not be
//! able to enter the branch; one that cannot enter gets no token at all.

use worth_query_decl::{Ability, EntityId};
use worth_query_host::{Acted, GrantTarget, RefusalKind, Run, Session, SnapshotRead};

use super::fixture::{
    editor_home, grant, principal, text, ApplyBatch, Cad, InsertPart, PartsByName,
    EDITED_ELSEWHERE, VIEWER,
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
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: None,
            name: crate::suite::fixture::text("shared"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let before = viewer.branch_head().unwrap();
    let rows_before = seen(&viewer);

    editor
        .act(Run::fresh(InsertPart {
            scope: Some(EDITED_ELSEWHERE[0].get()),
            name: text("unshared"),
            x: 2,
            y: 2,
        }))
        .and_then(Acted::executed)
        .unwrap();
    let after = viewer.branch_head().unwrap();
    let rows_after = seen(&viewer);
    assert_eq!(rows_after, rows_before, "the viewer's rows are untouched");
    assert_ne!(after, before, "the head token moves with the branch");
    assert_eq!(after, editor.branch_head().unwrap(), "one head for all");
}

#[test]
fn a_principal_that_cannot_enter_the_branch_gets_no_head_token() {
    let (home, _) = editor_home();
    let outsider = home
        .govern(|tx| tx.set_principal(b"outsider", true))
        .unwrap()
        .0;
    let scope = GrantTarget::Scope(super::fixture::SCOPE);
    grant(&home, ("outsider rows", outsider), &[Ability::Read], scope);
    let outsider = home.session(outsider).unwrap();
    let refused = outsider.branch_head().unwrap_err();
    assert_eq!(refused.kind(), RefusalKind::Authz);
}

fn commit_hidden_part(editor: &Session<Cad>) {
    editor
        .act(Run::fresh(crate::suite::fixture::InsertPart {
            scope: Some((EDITED_ELSEWHERE[0]).get()),
            name: crate::suite::fixture::text("hidden"),
            x: 1,
            y: 1,
        }))
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn a_refused_conditional_action_can_renew_a_silently_moved_token() {
    use super::live_frames::{install, offered};
    use worth_query_host::{Accepted, DisplayFrame};
    let (home, editor) = editor_home();
    let s = home
        .session(principal(&home, "writer", super::fixture::EDITOR))
        .unwrap();
    let mut d = s.live_display().unwrap();
    install(&mut d);
    let token = *d.shown().unwrap().head();
    commit_hidden_part(&editor);
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
    assert!(matches!(
        s.act(worth_query_host::Run::reviewed(
            &token,
            worth_query_host::RunKey::unbounded([1; 32]),
            ApplyBatch {
                insert_name: Some(text("mine")),
                insert_x: Some(2),
                ..ApplyBatch::empty()
            }
        )),
        Err(ref __e) if __e.code() == "REL_HEAD_MOVED"
    ));
    d.renew();
    let next = offered(&mut d);
    assert_eq!(*next.shown().head().position(), s.branch_head().unwrap());
    assert_eq!(d.accept(next).unwrap(), Accepted::Shown);
    assert!(matches!(d.poll().unwrap(), DisplayFrame::Quiet));
}

#[test]
fn undo_at_a_silently_moved_head_refuses_until_the_display_renews() {
    use super::live_frames::{install, offered};
    use worth_query_host::{Accepted, DisplayFrame};
    let (home, editor) = editor_home();
    let writer = home
        .session(principal(&home, "writer", super::fixture::EDITOR))
        .unwrap();
    let mut display = writer.live_display().unwrap();
    install(&mut display);
    let shown = *display.shown().unwrap().head();
    commit_hidden_part(&editor);
    let moved = editor.branch_head().unwrap();
    assert_ne!(*shown.position(), moved);
    assert!(matches!(display.poll().unwrap(), DisplayFrame::Quiet));
    assert!(matches!(
        writer.history().undo(shown.position()),
        Err(ref e) if e.code() == "REL_HEAD_MOVED"));
    assert_eq!(editor.branch_head().unwrap(), moved);
    assert_eq!(*display.shown().unwrap().head(), shown);
    display.renew();
    let next = offered(&mut display);
    assert_eq!(*next.shown().head().position(), moved);
    assert_eq!(display.accept(next).unwrap(), Accepted::Shown);
    assert_eq!(*display.shown().unwrap().head().position(), moved);
}
