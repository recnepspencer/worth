//! Two histories of one workflow are never put together.
use super::*;
use worth_query_host::facade::branches::WorkflowDivergence;

/// Every merge of `one` and `other` diverges, about the enrolled document.
fn diverges(lane: &Lane, one: Branch, other: Branch, cause: WorkflowDivergence) {
    for (into, from) in [(one, other), (other, one)] {
        let conflict = lane.conflict(into, from);
        assert_eq!(conflict.kind(), ConflictKind::WorkflowDiverged);
        let ConflictSubject::Workflow { workflow, subject } = conflict.subject() else {
            panic!("the conflict is of a workflow: {conflict:?}");
        };
        assert_eq!(workflow, "reviewed-document");
        let subject = subject.as_ref().expect("the document");
        assert_eq!(subject.to_string(), "Document");
        let values = conflict.values().cloned();
        assert_eq!(values, Some(ConflictValues::WorkflowDiverged(cause)));
    }
}

#[test]
fn a_stage_run_on_each_branch_diverges() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        let enrolled = lane.enroll(eco, 5300);
        lane.merged(lane.main(), eco);
        let main = lane.running_on(lane.main(), &enrolled);
        lane.propose(&enrolled, 5310);
        lane.propose(&main, 5320);
        diverges(&lane, lane.main(), eco, WorkflowDivergence::BothProgressed);
        lane.close();
    });
}

#[test]
fn a_stage_run_on_main_and_a_copy_continued_on_a_branch_diverge() {
    on_each_medium(|lane| {
        let enrolled = lane.enroll(lane.main(), 5400);
        let eco = lane.cut("eco/rev-b");
        lane.continue_copy(eco, &enrolled, 5401);
        lane.propose(&enrolled, 5410);
        diverges(&lane, lane.main(), eco, WorkflowDivergence::BothProgressed);
        lane.close();
    });
}

#[test]
fn a_document_enrolled_on_each_branch_diverges() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/rev-b");
        lane.enroll(eco, 5500);
        lane.enroll(lane.main(), 5501);
        diverges(&lane, lane.main(), eco, WorkflowDivergence::PlaceTaken);
        lane.close();
    });
}
