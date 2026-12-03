//! Cold reopen preserves fork source generations and inherited workspace history.
use super::*;
use worth_query_host::facade::branches::BranchName;
use worth_query_host::facade::undo::UndoRewindBarrier;

#[test]
fn fork_source_survives_undo_to_the_same_commit_at_a_later_generation() {
    let desk = Desk::open(Some(home_path("fork-source-generation")));
    desk.labelled("First", "bolt", Edit::Receive(1));
    let side_name = BranchName::new("workshop").unwrap();
    {
        let session = desk.session();
        let branches = session.branches();
        let main = session.branch();
        let revision = branches.observe(main).unwrap().revision();
        branches.create_branch(main, &side_name, revision).unwrap();
    }
    desk.labelled("Second", "bolt", Edit::Receive(2));
    let at = desk.undone().current_head.generation();
    let desk = desk.reopened();
    assert_eq!(desk.cursor().head.generation(), at);
    assert_eq!(desk.on_hand("bolt"), 101);
    desk.redone();
    assert_eq!(desk.on_hand("bolt"), 103);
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
            assert!(matches!(
                desk.undo(desk.cursor().head),
                Err(UndoDenial::RewindBlocked(
                    UndoRewindBarrier::ActiveGroupInFlight
                ))
            ));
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

#[test]
fn principal_commits_after_directory_reopen_before_the_adopted_fork_point() {
    let desk = Desk::open(Some(home_path("principal-before-adopted-fork")));
    desk.labelled("Base", "bolt", Edit::Receive(1));
    let studio = desk.session().into_owned();
    let gesture = studio.undo().begin_group("Gesture").unwrap();
    gesture.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
    gesture.run(stock_edit("bolt", Edit::Receive(20))).unwrap();
    gesture.adopt().map_err(|(_, denial)| denial).unwrap();
    drop(studio);
    desk.labelled("Finish", "bolt", Edit::Receive(40));

    desk.undone();
    desk.undone();
    let initial = desk.undone().cursor;
    assert!(!initial.can_undo);
    assert_eq!(initial.next_redo_label.as_deref(), Some("Base"));

    let desk = desk.reopened();
    desk.labelled("Diverge", "bolt", Edit::Receive(2));
    assert_eq!(desk.on_hand("bolt"), 102);
    assert!(!desk.cursor().can_redo);
}
