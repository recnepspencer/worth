//! A workspace step selects the workflow instance at the recorded commit.
use super::*;

#[test]
fn workspace_navigation_restores_a_local_workflow_stage_and_its_history() {
    on_each_medium(|lane| {
        let enrolled = lane.enroll(lane.main(), 8600);
        let before = lane.frontier(lane.main(), &enrolled.original);
        lane.propose(&enrolled, 8610);
        let after = lane.frontier(lane.main(), &enrolled.original);
        assert_ne!(before.commit, after.commit);
        assert_ne!(before.paths, after.paths);
        assert!(after.history > before.history);

        lane.on(lane.main(), |session| {
            let steps = session.undo();
            steps.undo(steps.cursor().unwrap().head).unwrap();
        });
        let restored = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(restored.observed(), before.observed());

        let lane = lane.reopened();
        assert_eq!(lane.frontier(lane.main(), &enrolled.original).observed(), before.observed());
        lane.on(lane.main(), |session| {
            let steps = session.undo();
            steps.redo(steps.cursor().unwrap().head).unwrap();
        });
        assert_eq!(lane.frontier(lane.main(), &enrolled.original).observed(), after.observed());
        lane.close();
    });
}
