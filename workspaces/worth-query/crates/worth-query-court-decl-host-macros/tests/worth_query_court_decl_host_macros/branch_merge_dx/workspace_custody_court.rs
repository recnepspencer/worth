//! The branch-native workspace keeps immutable bookmarks while advancing its head.
use worth_query_host::facade::branches::{BranchAuditOperation, TagName};
use worth_query_host::facade::WorthQueryUserFacingRefusal;

use super::reviewing::retitle;
use super::*;

#[test]
fn active_gesture_fences_merge_and_fast_forward_until_cancelled() {
    on_each_medium("active-gesture", |room| {
        assert!(matches!(
            BranchName::new("query-gesture-.1.ff"),
            Err(BranchDenial::ReservedName)
        ));
        let main = room.main();
        let side = room.cut(main, "side");
        room.edit(side, "bolt", retitle("side bolt"));
        let session = room.session();
        let workspace = session.workspace();
        let gesture = workspace.begin_gesture("unsettled edit").unwrap();
        let branches = session.branches();
        let expected = room.revision(main);

        for denial in [
            room.merge(main, side).unwrap_err(),
            branches
                .fast_forward(side, room.revision(side))
                .unwrap_err(),
        ] {
            assert!(
                denial
                    .user_summary()
                    .code()
                    .is_some_and(|code| code.ends_with("workspace_gesture_unsettled")),
                "{denial:?}",
            );
        }
        assert_eq!(room.revision(main), expected);
        assert_eq!(room.main(), main);
        let audit = branches.audit_log(None, 64).unwrap();
        for operation in [
            BranchAuditOperation::Merge,
            BranchAuditOperation::FastForward,
        ] {
            assert!(audit.iter().any(|entry| {
                entry.operation() == Some(operation)
                    && entry
                        .refusal_code()
                        .is_some_and(|code| code.ends_with("workspace_gesture_unsettled"))
            }));
        }
        gesture
            .cancel()
            .map_err(|failure| failure.into_parts().1)
            .unwrap();
        room.merged(main, side);
    });
}

#[test]
fn workspace_bookmarks_and_history_continue_after_merge_and_fast_forward() {
    on_each_medium("workspace-bookmark", |room| {
        let main = room.main();
        let session = room.session();
        let tag_name = TagName::try_new("workspace/bookmark").unwrap();
        let tag = session.branches().tag_frontier(&tag_name).unwrap();
        let bookmark = tag.tag().clone();
        drop(session);
        let side = room.cut(main, "side");
        room.edit(side, "bolt", retitle("side bolt"));
        room.merged(main, side);
        let candidate = room.cut(main, "next");
        room.edit(candidate, "nut", retitle("next nut"));
        room.session()
            .branches()
            .fast_forward(candidate, room.revision(candidate))
            .unwrap();

        let room = room.reopened();
        assert_eq!(room.main(), room.branch("next"));
        let session = room.session();
        let branches = session.branches();
        let resolved = branches
            .resolve_ref(&RefSpec::Tag(tag_name.clone()))
            .unwrap();
        assert_eq!(resolved.tag(), Some(&bookmark));
        let diff = branches
            .diff(&RefSpec::Tag(tag_name), &RefSpec::Head(room.main()))
            .unwrap();
        assert_eq!(diff.changes().len(), 2, "{:?}", diff.changes());
        assert_eq!(room.item(room.main(), "bolt").unwrap().title, "side bolt");
        assert_eq!(room.item(room.main(), "nut").unwrap().title, "next nut");

        let inventory = room
            .home
            .branches()
            .observe_installed_product_branches(&session)
            .unwrap();
        let head = inventory
            .branches()
            .iter()
            .find(|branch| branch.branch_identity().name().as_str() == "next")
            .unwrap();
        let history = room.home.branches();
        let cursor = history.open_exact_history(&session, head).unwrap();
        let (_, fork) = history.exact_history_page(&session, &cursor).unwrap();
        let (_, merge) = history.exact_history_page(&session, &fork).unwrap();
        let (page, _) = history.exact_history_page(&session, &merge).unwrap();
        assert!(page.commit().unwrap().parent().merged_source().is_some());
    });
}
