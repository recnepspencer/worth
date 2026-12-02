//! A workspace step selects the workflow instance at the recorded commit.
use super::*;

#[test]
fn workspace_navigation_restores_a_local_workflow_stage_and_its_history() {
    on_each_medium(|lane| {
        let enrolled = lane.enroll(lane.main(), 8600);
        let proposal = lane.propose(&enrolled, 8610);
        lane.assess(&enrolled, 8620);
        lane.assess(&enrolled, 8630);
        lane.completes(&enrolled, 8640);
        let required = match lane.advance(&enrolled, 8641) {
            WorkflowProgressOutcome::AwaitingApproval(required) => required,
            other => panic!("the local workflow awaits its approval: {other:?}"),
        };
        let before = lane.frontier(lane.main(), &enrolled.original);
        let (_, reviewer) = principals(&lane.home);
        let approval = session_requests::decide(
            &lane.home,
            (&lane.home.session(&reviewer), &lane.authentication),
            enrolled.instance.clone(),
            (&required, &proposal),
            WorkflowApprovalDecision::Approve,
            8642,
        );
        assert!(matches!(approval, WorkflowProgressOutcome::Completed(_)));
        drop(approval);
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
        same_recorded_stage(&lane.frontier(lane.main(), &enrolled.original), &before);
        lane.on(lane.main(), |session| {
            let steps = session.undo();
            steps.redo(steps.cursor().unwrap().head).unwrap();
        });
        same_recorded_stage(&lane.frontier(lane.main(), &enrolled.original), &after);
        lane.close();
    });
}

fn same_recorded_stage(actual: &Frontier, expected: &Frontier) {
    assert_eq!(actual.commit.ordinal(), expected.commit.ordinal());
    assert_eq!(actual.state, expected.state);
    assert_eq!(actual.paths, expected.paths);
    assert_eq!(actual.history, expected.history);
}
