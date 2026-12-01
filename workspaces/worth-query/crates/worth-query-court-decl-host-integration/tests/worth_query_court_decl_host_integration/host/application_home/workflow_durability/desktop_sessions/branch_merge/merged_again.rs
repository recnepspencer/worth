//! A merge writes what it carries at revisions of its own, which are no edits.
use super::*;

/// A document `eco` edited and enrolled, carried to `main` by a first merge. Nothing
/// edits `main` after it.
fn carried(lane: &Lane, key: u64) -> (Branch, Enrolled) {
    let eco = lane.cut("eco/rev-b");
    lane.set_retention(eco, 9, key);
    let enrolled = lane.enroll(eco, key + 1);
    lane.merged(lane.main(), eco);
    (eco, enrolled)
}

#[test]
fn an_operation_approved_and_run_after_a_first_merge_lands_by_a_second() {
    on_each_medium(|lane| {
        let (_, enrolled) = carried(&lane, 7000);
        lane.approve(&enrolled, 7010);
        assert!(lane.performs(&enrolled, 7090, 7010));
        let lane = lane.reopened();
        lane.merged(lane.main(), lane.branch("eco/rev-b"));
        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert!(main.paths.iter().any(|path| path == "apply"));
        lane.close();
    });
}

#[test]
fn an_assessment_made_after_a_first_merge_lands_by_a_second() {
    on_each_medium(|lane| {
        let (eco, enrolled) = carried(&lane, 7100);
        lane.propose(&enrolled, 7110);
        lane.assess(&enrolled, 7120);
        let ran = lane.frontier(eco, &enrolled.original);
        let lane = lane.reopened();
        lane.merged(lane.main(), lane.branch("eco/rev-b"));
        let lane = lane.reopened();
        let main = lane.frontier(lane.main(), &enrolled.original);
        assert_eq!(project(&main), project(&ran));
        // What it read has a revision of its own here, so the next stage is run anew.
        assert!(matches!(main.standing, Standing::Live(_)));
        lane.close();
    });
}

#[test]
fn an_approval_is_brought_up_to_date_with_an_untouched_main() {
    on_each_medium(|lane| {
        let (_, enrolled) = carried(&lane, 7200);
        lane.approve(&enrolled, 7210);
        let lane = lane.reopened();
        let eco = lane.branch("eco/rev-b");
        lane.merged(eco, lane.main());
        assert!(lane.performs(&lane.running_on(eco, &enrolled), 7290, 7210));
        lane.close();
    });
}

#[test]
fn an_edit_after_a_first_merge_is_still_one() {
    on_each_medium(|lane| {
        let (eco, enrolled) = carried(&lane, 7300);
        lane.propose(&enrolled, 7310);
        lane.assess(&enrolled, 7320);
        lane.set_retention(lane.main(), 6, 7390);
        for (into, from) in [(lane.main(), eco), (eco, lane.main())] {
            let conflict = lane.conflict(into, from);
            assert_eq!(conflict.kind(), ConflictKind::WorkflowEvidenceStale);
        }
        lane.close();
    });
}
