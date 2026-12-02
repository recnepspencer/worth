//! S4: a commit whose history was reclaimed is refused as unavailable history,
//! never patched from what survives around it, on each medium and after reopen.
use worth_query_execution::facade::application_home_integration::WorthQueryBranchCatalogDenial;
use worth_query_host::facade::branches::{BranchDenial, CherryPickParent, RefSpec};

use super::retained_merge_court::reclaim;
use super::*;

#[test]
fn a_pick_of_a_reclaimed_commit_is_refused_as_unavailable_history() {
    on_each_medium("pruned-pick", |room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", Edit::Receive(1));
        room.edit(side, "bolt", Edit::Receive(2));
        let session = room.session().on_branch(side);
        let interior = session.branches().disclose_head(side).unwrap();
        drop(session);
        // While its history is held the same commit picks.
        let control = room.cut(room.main(), "control");
        let control_at = room.revision(control);
        let picked = room.session().on_branch(side).branches().cherry_pick(
            control,
            control_at,
            &RefSpec::History(interior.clone()),
            CherryPickParent::Single,
            Default::default(),
        );
        assert!(picked.is_ok(), "{picked:?}");
        room.session()
            .branches()
            .delete_branch(&named("control"))
            .unwrap();
        // World retains up to 128 first-parent commits for workspace undo.
        // Move both ends of the old patch outside that window before reclaiming.
        for _ in 0..129 {
            room.edit(side, "nut", Edit::Receive(1));
        }
        reclaim(&room);
        let room = room.reopened();
        reclaim(&room);

        let side = room.branch("side");
        let main = room.main();
        let at = room.revision(main);
        let before = room.on_hand(main, "bolt");
        let refused = room.session().on_branch(side).branches().cherry_pick(
            main,
            at,
            &RefSpec::History(interior),
            CherryPickParent::Single,
            Default::default(),
        );
        assert!(
            matches!(
                refused,
                Err(BranchDenial::Catalog(
                    WorthQueryBranchCatalogDenial::HistoryUnavailable
                ))
            ),
            "directory {}: {refused:?}",
            room.home.is_directory()
        );
        assert_eq!(room.revision(main), at, "nothing moved");
        assert_eq!(room.on_hand(main, "bolt"), before);
    });
}
