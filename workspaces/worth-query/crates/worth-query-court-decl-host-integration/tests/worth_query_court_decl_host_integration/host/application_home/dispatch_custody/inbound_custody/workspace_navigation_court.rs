//! Workspace navigation refuses both a sent effect and an outstanding callback.
#[path = "../../../../../../../../../../specs/quint/semantic_git/trace_rows.rs"]
mod trace_rows;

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
        let trace_name = match &location {
            WorthQueryApplicationHomeLocation::MemoryOnly => "workspace_effect_memory",
            _ => "workspace_effect_directory",
        };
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

        let generation = session.undo().cursor().unwrap().head.generation();
        super::super::notify_in(&home, &scope, 8700, 19);
        assert_eq!(rail.contacts().len(), 1);
        refused(&session.undo(), UndoRewindBarrier::ExternalEffectCommitted);
        emit_effect_trace(
            trace_name,
            generation,
            session.undo().cursor().unwrap().head.generation(),
        );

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

fn emit_effect_trace(name: &str, before: u64, after: u64) {
    use trace_rows::{only, row, settled, write, Held, Took};

    let mut rows = vec![row(only("init"), &Held::default())];
    let mut committed = Held::reply("Committed");
    committed.b.insert("ws", (after - before) as i64);
    settled(&mut rows, only("WorkspaceEffect"), 0, &committed);
    let mut denied = Held::reply("ExternalEffectCannotRewind");
    denied.b.insert("ws", (after - before) as i64);
    settled(
        &mut rows,
        Took {
            id: after - before,
            change: "undo",
            ..only("NavigateWorkspaceUndo")
        },
        0,
        &denied,
    );
    write(name, &rows.iter().map(String::as_str).collect::<Vec<_>>());
}
