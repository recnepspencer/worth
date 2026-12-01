//! Picking and reverting one commit of a branch that ran a workflow.
use super::*;
use worth_query_host::facade::branches::{CherryPickOptions, CherryPickParent, PatchOutcome};

impl Lane {
    fn pick(&self, into: Branch, from: &str) -> Result<PatchOutcome, BranchDenial> {
        self.on(self.main(), |session| {
            let branches = session.branches();
            let head = branches.observe(into).unwrap();
            branches.cherry_pick(
                into,
                head.revision(),
                &RefSpec::Branch(BranchName::new(from).unwrap()),
                CherryPickParent::Single,
                CherryPickOptions::default(),
            )
        })
    }

    fn revert(&self, on: Branch, of: &str) -> Result<PatchOutcome, BranchDenial> {
        self.on(self.main(), |session| {
            let branches = session.branches();
            let head = branches.observe(on).unwrap();
            branches.revert_commit(
                on,
                head.revision(),
                &RefSpec::Branch(BranchName::new(of).unwrap()),
                CherryPickParent::Single,
            )
        })
    }
}

#[test]
fn a_picked_enrollment_runs_on_the_target() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 5900);
        let picked = lane.pick(lane.main(), "eco/rev-b");
        assert!(
            matches!(picked, Ok(PatchOutcome::Applied { .. })),
            "{picked:?}"
        );
        drop(picked);
        let lane = lane.reopened();
        lane.propose(&lane.running_on(lane.main(), &enrolled), 5910);
        lane.close();
    });
}

#[test]
fn a_stage_picked_without_the_stages_before_it_diverges() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 6000);
        lane.propose(&enrolled, 6010);
        match lane.pick(lane.main(), "eco/rev-b") {
            Ok(PatchOutcome::Conflicted(preview)) => {
                let kinds = preview.conflicts().iter().map(|one| one.kind());
                assert_eq!(kinds.collect::<Vec<_>>(), [ConflictKind::WorkflowDiverged]);
            }
            other => panic!("the pick conflicts: {other:?}"),
        }
        lane.close();
    });
}

/// A target that ran the instance further holds none of the picked records, and
/// still has a history of its own.
#[test]
fn a_stage_picked_onto_another_run_of_the_stage_diverges() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 6100);
        lane.merged(lane.main(), eco);
        lane.propose(&lane.running_on(lane.main(), &enrolled), 6110);
        lane.propose(&enrolled, 6120);
        match lane.pick(lane.main(), "eco/rev-b") {
            Ok(PatchOutcome::Conflicted(preview)) => {
                let kinds = preview.conflicts().iter().map(|one| one.kind());
                assert_eq!(kinds.collect::<Vec<_>>(), [ConflictKind::WorkflowDiverged]);
            }
            other => panic!("the pick conflicts: {other:?}"),
        }
        lane.close();
    });
}

#[test]
fn what_a_workflow_recorded_is_not_reverted() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 6200);
        for _ in 0..2 {
            let refused = lane.revert(eco, "eco/rev-b");
            let Err(BranchDenial::Merge(MergeDenial::WorkflowHistoryCannotRewind {
                workflow,
                subject,
            })) = refused
            else {
                panic!("what a workflow recorded is immutable: {refused:?}");
            };
            assert_eq!(workflow, "reviewed-document");
            assert_eq!(subject.expect("the document").kind(), Some("Document"));
            let before = lane.frontier(eco, &enrolled.original);
            assert!(matches!(before.standing, Standing::Live(_)));
            if before.history == 0 {
                lane.propose(&enrolled, 6210);
            }
        }
        lane.close();
    });
}
