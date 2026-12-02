//! An approval whose evidence does not stand after a merge is never landed.
use super::*;
use worth_query_host::facade::branches::{
    AspectValue, EvidenceConflict, MergeSide, WorkflowEvidenceCause,
};

/// The merge is refused because of what the assessments read. `held_on` holds them.
fn stale(
    lane: &Lane,
    (into, from): (Branch, Branch),
    held_on: MergeSide,
    cause: WorkflowEvidenceCause,
) -> EvidenceConflict {
    let conflict = lane.conflict(into, from);
    assert_eq!(conflict.kind(), ConflictKind::WorkflowEvidenceStale);
    let ConflictSubject::WorkflowEvidence {
        workflow,
        subject,
        read,
        column,
    } = conflict.subject()
    else {
        panic!("the conflict is of evidence: {conflict:?}");
    };
    assert_eq!(workflow, "reviewed-document");
    let subject = subject.as_ref().expect("the document");
    assert_eq!(subject.kind(), Some("Document"));
    assert_eq!(read.kind(), Some("Document"));
    let column = column.as_ref().expect("a column");
    assert_eq!(column.field(), "DocumentRetentionField");
    let Some(ConflictValues::WorkflowEvidence(values)) = conflict.values() else {
        panic!("the conflict says what was read: {conflict:?}");
    };
    assert_eq!((values.held_on, values.cause), (held_on, cause));
    values.clone()
}

fn days(days: u64) -> Option<AspectValue> {
    Some(AspectValue::UInt64(days))
}

/// A document enrolled on both branches and approved on `eco`.
fn approved_on_the_branch(lane: &Lane, key: u64) -> (Branch, Enrolled) {
    let eco = lane.cut("eco/rev-b");
    let enrolled = lane.enroll(eco, key);
    lane.merged(lane.main(), eco);
    lane.approve(&enrolled, key + 10);
    (eco, enrolled)
}

#[test]
fn an_edit_of_what_an_approval_read_conflicts_with_the_approval_either_way() {
    on_each_medium(|lane| {
        let (eco, enrolled) = approved_on_the_branch(&lane, 5600);
        lane.set_retention(lane.main(), 9, 5690);
        let into_main = (lane.main(), eco);
        let changed = WorkflowEvidenceCause::ReadChanged;
        let values = stale(&lane, into_main, MergeSide::Source, changed);
        assert_eq!(values.bases, [days(7)]);
        assert_eq!((values.target, values.source), (days(9), days(7)));
        stale(&lane, (eco, lane.main()), MergeSide::Target, changed);

        // The approval still stands where it was given.
        let lane = lane.reopened();
        let eco = lane.branch("eco/rev-b");
        assert!(lane.authorizes(&lane.running_on(eco, &enrolled), 5691, 5610));
        let into_main = (lane.main(), eco);
        stale(&lane, into_main, MergeSide::Source, changed);
        lane.close();
    });
}

#[test]
fn an_approval_that_fell_on_its_own_branch_is_not_landed() {
    on_each_medium(|lane| {
        let (eco, enrolled) = approved_on_the_branch(&lane, 5700);
        // The branch holds again the very value the approval read, and `main`
        // never held another, but the approval had fallen.
        lane.set_retention(eco, 9, 5790);
        lane.set_retention(eco, 7, 5791);
        assert!(!lane.authorizes(&enrolled, 5792, 5710));
        let fell = WorkflowEvidenceCause::ReadFell;
        stale(&lane, (lane.main(), eco), MergeSide::Source, fell);
        lane.close();
    });
}

#[test]
fn an_approval_keeps_its_field_evidence_when_branches_choose_the_same_value() {
    on_each_medium(|lane| {
        let eco = lane.cut("eco/same-value");
        let enrolled = lane.enroll(eco, 5750);
        lane.merged(lane.main(), eco);
        lane.set_retention(eco, 9, 5751);
        lane.approve(&enrolled, 5760);
        lane.set_retention(lane.main(), 9, 5752);

        let lane = lane.reopened();
        let eco = lane.branch("eco/same-value");
        lane.merged(eco, lane.main());
        assert!(lane.authorizes(&lane.running_on(eco, &enrolled), 5753, 5760));
        lane.close();
    });
}

#[test]
fn an_edit_of_what_nothing_rests_on_any_more_merges() {
    on_each_medium(|lane| {
        let (eco, enrolled) = approved_on_the_branch(&lane, 5800);
        assert!(lane.performs(&enrolled, 5890, 5810));
        // The operation the approval was of has run, and set the same retention.
        lane.merged(lane.main(), eco);
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert!(main.paths.iter().any(|path| path == "apply"));
        lane.close();
    });
}
