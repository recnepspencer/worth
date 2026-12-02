//! Reopening a fork requires its exact original source generation.
use super::*;
use worth_query_host::facade::branches::BranchName;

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
