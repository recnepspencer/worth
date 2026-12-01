//! An approval whose evidence does not stand after a merge is never landed.
use super::*;

/// The merge is refused because of what the assessments read.
fn stale(lane: &Lane, into: Branch, from: Branch) {
    let (kind, subject) = lane.conflict(into, from);
    assert_eq!(kind, ConflictKind::WorkflowEvidenceStale);
    let ConflictSubject::WorkflowEvidence {
        workflow,
        subject,
        read,
        column,
    } = subject
    else {
        panic!("the conflict is of evidence: {subject:?}");
    };
    assert_eq!(workflow, "reviewed-document");
    assert_eq!(subject.expect("the document").kind(), "Document");
    assert_eq!(read.kind(), "Document");
    assert_eq!(column.expect("a column").field(), "DocumentRetentionField");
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
        stale(&lane, lane.main(), eco);
        stale(&lane, eco, lane.main());

        // The approval still stands where it was given.
        let lane = lane.reopened();
        let eco = lane.branch("eco/rev-b");
        assert!(lane.authorizes(&lane.running_on(eco, &enrolled), 5691, 5610));
        stale(&lane, lane.main(), eco);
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
        stale(&lane, lane.main(), eco);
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
