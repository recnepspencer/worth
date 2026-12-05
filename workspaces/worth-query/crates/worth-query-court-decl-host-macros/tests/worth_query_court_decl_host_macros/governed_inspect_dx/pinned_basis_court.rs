//! An inspection reads the session's branch, and a snapshot's exactly the
//! commit it pins, however the branch moves after.
use worth_foundational::facade::DurableCompositeCommitIdentity;
use worth_query_host::facade::audit::{
    RecordedCommitIdentity, WorthQuerySessionHistoricalSnapshotDenial,
};
use worth_query_host::facade::branches::BranchName;

use super::*;

/// The label column of the aspect that also holds a task's key.
fn facts_label(board: &Board) -> (String, String) {
    let (facts, _) = board.column("Task", "TaskId");
    let labels = board.columns("Task", "Label");
    labels
        .into_iter()
        .find(|(aspect, _)| *aspect == facts)
        .expect("a key and label aspect")
}

/// What `task` holds in `column` in `page`, where the page shows it.
fn held(
    page: &DynamicEntityPage,
    task: &str,
    column: &(String, String),
) -> Option<DynamicFieldValue> {
    let row = page.rows.iter().find(|row| row.key == task)?;
    row.fields.get(column).cloned()
}

#[test]
fn a_snapshot_inspects_its_pinned_commit_while_its_branch_moves_and_the_serving_branch_never_sees_it(
) {
    assert_historical_snapshot(Board::open_directory("pinned"), true);
}

#[test]
fn a_memory_snapshot_pins_an_ancestor_by_its_commit_identity() {
    assert_historical_snapshot(Board::open(0), false);
}

fn assert_historical_snapshot(board: Board, directory: bool) {
    let label = facts_label(&board);
    let owner = board.owner();
    let branches = owner.branches();
    let head = branches.observe(owner.branch()).unwrap();
    let name = BranchName::new("b1").unwrap();
    let b1 = branches
        .create_branch(owner.branch(), &name, head.revision())
        .unwrap()
        .branch();
    board.open_task(b1, PUBLIC_SPRINT, "T1", 1);

    let on_b1 = board.owner().on_branch(b1);
    let snapshot = on_b1.pin_snapshot().unwrap();
    let pinned = snapshot
        .inspect()
        .entities("Task", None, limit(256))
        .unwrap();
    assert_eq!(pinned.branch_name, "b1");
    assert_eq!(held(&pinned, "T1", &label), Some(text("opened-T1")));
    let commit = *snapshot.selected_commit();

    board.relabel(b1, "T1", "moved");
    board.open_task(b1, PUBLIC_SPRINT, "T2", 2);
    let again = snapshot
        .inspect()
        .entities("Task", None, limit(256))
        .unwrap();
    assert_eq!(again, pinned, "the snapshot does not tear");
    let hood = snapshot
        .inspect()
        .neighborhood("Sprint", PUBLIC_SPRINT, limit(16));
    let planned: Vec<_> = hood
        .unwrap()
        .outgoing
        .into_iter()
        .map(|edge| edge.target_key)
        .collect();
    assert!(planned.contains(&"T1".to_owned()) && !planned.contains(&"T2".to_owned()));

    let fresh = on_b1.inspect().entities("Task", None, limit(256)).unwrap();
    assert_eq!(held(&fresh, "T1", &label), Some(text("moved")));
    assert!(held(&fresh, "T2", &label).is_some());

    let then = on_b1
        .snapshot_at_recorded_commit(commit, limit(64))
        .unwrap();
    assert_eq!(then.selected_commit(), &commit);
    let travelled = then.inspect().entities("Task", None, limit(256)).unwrap();
    assert_eq!(travelled, pinned, "time travel reads the recorded commit");
    assert!(matches!(
        on_b1.snapshot_at_recorded_commit(commit, limit(1)),
        Err(WorthQuerySessionHistoricalSnapshotDenial::History(_)),
    ));

    let durable = commit.owner_identity().durable();
    assert_eq!(durable.is_some(), directory);
    if let Some(owner) = durable {
        let recorded = DurableCompositeCommitIdentity::from_recorded(owner, commit.ordinal());
        let then = on_b1
            .snapshot_at_recorded_commit(recorded, limit(64))
            .unwrap();
        assert_eq!(then.selected_commit(), &commit);
        assert_eq!(
            then.inspect().entities("Task", None, limit(256)).unwrap(),
            pinned,
        );
        let transient = RecordedCommitIdentity::Memory {
            owner: commit.owner_identity().get(),
            ordinal: commit.ordinal(),
        };
        assert!(matches!(
            on_b1.snapshot_at_recorded_commit(transient, limit(64)),
            Err(WorthQuerySessionHistoricalSnapshotDenial::History(_)),
        ));
    } else {
        let foreign = Board::open(0);
        let foreign_session = foreign.owner();
        let foreign_snapshot = foreign_session.pin_snapshot().unwrap();
        let other_owner = RecordedCommitIdentity::Memory {
            owner: foreign_snapshot.selected_commit().owner_identity().get(),
            ordinal: commit.ordinal(),
        };
        assert!(matches!(
            on_b1.snapshot_at_recorded_commit(other_owner, limit(64)),
            Err(WorthQuerySessionHistoricalSnapshotDenial::History(_)),
        ));
    }

    let primary = owner.inspect().entities("Task", None, limit(256)).unwrap();
    assert_ne!(primary.branch_name, "b1");
    assert_eq!(held(&primary, "T1", &label), None);
    assert_eq!(held(&primary, "T2", &label), None);
}
