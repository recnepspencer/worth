//! Serving-branch Merge revocation invalidates a side-branch step in flight.
use super::branch_catalog_court::{approved, cut};
use super::forked_home::on_each_medium;
use super::*;
use worth_query_host::facade::undo::UndoDenial;

#[test]
fn a_serving_merge_revocation_invalidates_a_pinned_side_branch_undo() {
    on_each_medium("workspace-merge-revocation", |world| {
        let draft = cut(&world, "side-workspace");
        let side = draft.branch();
        assert!(approves(&world.session("alice").on_branch(side), "D1"));
        let admin = world.session("admin").into_owned();
        let hugo = world.session("hugo").on_branch(side);
        let steps = hugo.undo();
        let initial = steps.cursor().unwrap().head;
        let back = steps
            .undo(initial)
            .expect("the serving grant permits a side-branch undo");
        let restored = steps.redo(back.current_head).unwrap();
        let refused = steps.inspect_pinned_tip_for_test(restored.current_head, || {
            std::thread::scope(|scope| {
                scope
                    .spawn(|| {
                        admin
                            .with_session(|session| revoke(session, "hugo-merges-site"))
                            .unwrap();
                    })
                    .join()
                    .unwrap();
            });
        });
        assert!(
            matches!(refused, Err(UndoDenial::Unauthorized)),
            "{refused:?}"
        );
        let current = steps.cursor().unwrap();
        assert_eq!(current.head, restored.current_head);
        assert!(!current.can_redo);
        assert!(approved(&world.session("carol").on_branch(side), "D1"));
    });
}
