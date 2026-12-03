//! Row 5 (modal groups): an open group refuses undo, an adopted group is one
//! undo step, and a cancelled group leaves the history as it was.
use worth_query_host::facade::undo::UndoRewindBarrier;

use super::*;

#[test]
fn an_adopted_group_is_one_step_and_a_cancelled_group_is_none() {
    on_each_medium("group", |desk| {
        let studio = desk.session().into_owned();
        desk.labelled("Add base", "bolt", Edit::Receive(1));
        let before = studio.undo().cursor().expect("the cursor reads");

        let sketch = studio.undo().begin_group("Edit Sketch").expect("a group");
        let open = studio.undo().cursor().expect("the cursor reads");
        assert_eq!(open.head, before.head, "an open group moves nothing");
        assert_eq!(
            open.undo_blocked,
            Some(UndoRewindBarrier::ActiveGroupInFlight)
        );
        sketch
            .run(stock_edit("bolt", Edit::Receive(10)))
            .expect("a sketch edit");
        sketch
            .run(stock_edit("bolt", Edit::Retitle("sketched".to_owned())))
            .expect("another sketch edit");
        assert!(matches!(
            studio.undo().undo(open.head),
            Err(UndoDenial::RewindBlocked(
                UndoRewindBarrier::ActiveGroupInFlight
            ))
        ));
        sketch
            .adopt()
            .map_err(|(_, denial)| denial)
            .expect("adopts");

        let adopted = studio.undo().cursor().expect("the cursor reads");
        assert_eq!(label(&adopted), Some("Edit Sketch"));
        assert_eq!(desk.on_hand("bolt"), 111);
        let undone = studio.undo().undo(adopted.head).expect("one undo");
        assert_eq!(desk.on_hand("bolt"), 101, "the whole group is undone");
        assert_eq!(label(&undone.cursor), Some("Add base"));
        assert_eq!(
            undone.cursor.next_redo_label.as_deref(),
            Some("Edit Sketch")
        );
        let redone = studio.undo().redo(undone.current_head).expect("one redo");
        assert_eq!(desk.on_hand("bolt"), 111);
        assert_eq!(label(&redone.cursor), Some("Edit Sketch"));
        assert!(!redone.cursor.can_redo);

        let escaped = studio.undo().begin_group("Escape").expect("a group");
        escaped
            .run(stock_edit("bolt", Edit::Receive(1000)))
            .expect("an abandoned edit");
        escaped
            .cancel()
            .map_err(|(_, denial)| denial)
            .expect("cancels");
        let after = studio.undo().cursor().expect("the cursor reads");
        assert_eq!(after, redone.cursor, "a cancelled group is no step");
        assert_eq!(desk.on_hand("bolt"), 111);
        drop(studio);
    });
}

#[test]
fn an_edit_from_another_session_does_not_split_the_adopted_group_on_reopen() {
    on_each_medium("group-followed-by-edit", |desk| {
        desk.labelled("Base", "bolt", Edit::Receive(1));
        let studio = desk.session().into_owned();
        let sketch = studio.undo().begin_group("Sketch").unwrap();
        sketch.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
        sketch.run(stock_edit("bolt", Edit::Receive(20))).unwrap();
        let mcp = desk.session().into_owned();
        let source = desk.home.active_branch();
        let (published, selected) = std::sync::mpsc::sync_channel(0);
        let (inspected, resume) = std::sync::mpsc::sync_channel(0);
        let graph = desk.home.runtime().runtime();
        graph
            .world_operation_control_for_test()
            .observe_root_installation_once_for_test(move |commit| {
                published.send(commit).unwrap();
                resume
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
            });
        let branches =
            worth_query_execution::facade::application_home_integration::home_world_ports(graph)
                .branch_port();
        std::thread::scope(|scope| {
            let adoption = scope.spawn(move || sketch.adopt().map_err(|(_, denial)| denial));
            let commit = selected
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap();
            let active = desk.home.active_branch();
            let group = branches.adopted_workspace_group(commit);
            inspected.send(()).unwrap();
            assert_ne!(active, source);
            assert_eq!(
                group.as_ref().and_then(|(_, label)| label.as_deref()),
                Some("Sketch")
            );
            adoption.join().unwrap().unwrap();
            mcp.with_session(|session| session.run(stock_edit("bolt", Edit::Receive(40))))
                .unwrap()
                .unwrap();
        });
        drop((studio, mcp));
        let desk = desk.reopened();
        assert_eq!(desk.on_hand("bolt"), 171);
        let group = desk.undone();
        assert_eq!(desk.on_hand("bolt"), 131);
        assert_eq!(label(&group.cursor), Some("Sketch"));
        desk.undo(group.current_head).unwrap();
        assert_eq!(desk.on_hand("bolt"), 101);
    });
}

#[test]
fn an_unlabelled_preview_keeps_its_whole_undo_boundary() {
    use worth_query_host::facade::PreviewMode;

    for reopen in [false, true] {
        let desk = Desk::open(Some(home_path(if reopen {
            "unlabelled-reopened"
        } else {
            "unlabelled-live"
        })));
        desk.labelled("Base", "bolt", Edit::Receive(1));
        let session = desk.session();
        let preview = session
            .fork_preview("", PreviewMode::RelationalOnly)
            .unwrap();
        let staged = session.clone().on_branch(preview.branch().unwrap());
        staged.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
        staged.run(stock_edit("bolt", Edit::Receive(20))).unwrap();
        let previous = desk.home.adopt_preview(preview).unwrap();
        drop((staged, session));
        desk.home.close_branch(previous).unwrap();
        let desk = if reopen { desk.reopened() } else { desk };
        assert_eq!(desk.on_hand("bolt"), 131);
        assert_eq!(label(&desk.cursor()), None);
        let undone = desk.undone();
        assert_eq!(desk.on_hand("bolt"), 101);
        assert_eq!(label(&undone.cursor), Some("Base"));
    }
}

#[test]
fn adopted_group_redoes_after_reopen_at_and_before_its_fork_point() {
    for rewind_to_zero in [false, true] {
        let name = if rewind_to_zero {
            "group-zero"
        } else {
            "group-base"
        };
        on_each_medium(name, |desk| {
            desk.labelled("Add base", "bolt", Edit::Receive(1));
            let studio = desk.session().into_owned();
            let sketch = studio.undo().begin_group("Edit Sketch").unwrap();
            sketch.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
            sketch.adopt().map_err(|(_, denial)| denial).unwrap();
            drop(studio);

            assert_eq!(desk.on_hand("bolt"), 111);
            assert_eq!(label(&desk.cursor()), Some("Edit Sketch"));
            desk.undone();
            if rewind_to_zero {
                desk.undone();
            }

            let desk = desk.reopened();
            if rewind_to_zero {
                assert_eq!(desk.on_hand("bolt"), 100);
                assert_eq!(label(&desk.cursor()), None);
                assert_eq!(desk.cursor().next_redo_label.as_deref(), Some("Add base"));
                desk.redone();
            }
            assert_eq!(desk.on_hand("bolt"), 101);
            assert_eq!(label(&desk.cursor()), Some("Add base"));
            assert_eq!(
                desk.cursor().next_redo_label.as_deref(),
                Some("Edit Sketch")
            );
            let redone = desk.redone();
            assert_eq!(desk.on_hand("bolt"), 111);
            assert_eq!(label(&redone.cursor), Some("Edit Sketch"));
            assert!(!redone.cursor.can_redo);
        });
    }
}
