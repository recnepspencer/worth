//! Workspace navigation refuses both a sent effect and an outstanding callback.
use super::branch_custody::{emit_on, owner};
use super::*;
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;
use worth_query_host::facade::undo::{UndoDenial, UndoRewindBarrier};
use worth_query_host::facade::{WorthQueryApplicationHomeLocation, WorthQueryUserFacingRefusal};

#[test]
fn workspace_navigation_refuses_sent_effects_and_unsettled_aftermath() {
    let owners = Owners::new();
    let lease = checkpoint_capture::lease(128 << 20);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    for location in [
        WorthQueryApplicationHomeLocation::MemoryOnly,
        WorthQueryApplicationHomeLocation::Directory(owners.location.clone()),
    ] {
        let (home, rail) = owners.open_at(
            location,
            execution,
            true,
            &[Outcome::Completed, Outcome::Acknowledged],
            WorthQueryAdmissionClock::system(),
        );
        let (_, scope) = pending_support::scope();
        let session = owner(&home, &scope);
        let branch = session.branch();
        let at = session.branches().observe(branch).unwrap().revision();
        let twin_name = worth_query_host::facade::branches::BranchName::new("lawful").unwrap();
        let twin = session
            .branches()
            .create_branch(branch, &twin_name, at)
            .unwrap()
            .branch();

        super::super::notify_in(&home, &scope, 8700, 19);
        assert_eq!(rail.contacts().len(), 1);
        refused(&session.undo(), UndoRewindBarrier::ExternalEffectCommitted);

        let route = Route::install(&home, "workspace-navigation");
        let effect = emit_on(&home, branch, 8701, &scope);
        assert_eq!(rail.contacts().len(), 2);
        refused(&session.undo(), UndoRewindBarrier::AftermathUnsettled);

        let twin = owner(&home, &scope).on_branch(twin);
        let steps = twin.undo();
        let head = steps.cursor().unwrap().head;
        let moved = steps.undo(head).unwrap();
        assert_eq!(moved.current_head.generation(), head.generation() + 1);
        steps.redo(moved.current_head).unwrap();
        assert_eq!(rail.contacts().len(), 2, "navigation contacts no provider");
        drop(twin);
        session.branches().delete_branch(&twin_name).unwrap();
        drop(session);
        assert_eq!(
            receive(&home, &route, &route.message(&owners, &effect, 87)),
            Ok(Posture::Performed)
        );
        close(home, &execution);
    }
}

fn refused(
    steps: &worth_query_host::facade::undo::SessionUndo<'_, '_, DispatchHomeProgram>,
    barrier: UndoRewindBarrier,
) {
    let before = steps.cursor().unwrap();
    assert_eq!(before.undo_blocked, Some(barrier.clone()));
    let denied = steps.undo(before.head).unwrap_err();
    assert!(matches!(&denied, UndoDenial::RewindBlocked(actual) if actual == &barrier));
    assert!(denied.user_summary().code().is_some());
    assert!(!denied.user_message().is_empty());
    assert_eq!(steps.cursor().unwrap().head, before.head);
}
