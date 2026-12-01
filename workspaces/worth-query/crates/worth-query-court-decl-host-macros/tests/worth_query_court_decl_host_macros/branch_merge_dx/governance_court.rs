//! Host governance of branches: every operation and refusal is audited under
//! its principal, every refusal explains itself with a code of its own, and a
//! watcher learns of catalog changes without polling.
use std::collections::BTreeSet;
use std::time::Duration;

use worth_query_host::facade::audit::BranchAuditOperation;
use worth_query_host::facade::branches::{BranchCatalogEvent, ReviewDigest};
use worth_query_host::facade::{WorthQueryRefusalCategory, WorthQueryUserFacingRefusal};

use super::reviewing::*;
use super::*;

#[test]
fn every_branch_operation_and_refusal_leaves_a_principal_attributed_audit_entry() {
    on_each_medium("branch-audit", |room| {
        let earlier = room.session().branches().audit_log(None, 256).unwrap();
        let start = earlier.last().map(|entry| entry.sequence());
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", retitle("side bolt"));
        let proposal = proposed(propose(&room, room.main(), side, "audited"));
        let at = head(&room, room.main());
        let stale = ReviewDigest::from_bytes([7; 32]);
        approve(&room, &proposal, stale, at, "stale").unwrap_err();
        let reviewed = digest(&room, &proposal);
        let landed = approve(&room, &proposal, reviewed, at, "settle").unwrap();
        let counsel = room.session_of("counsel");
        counsel
            .branches()
            .delete_branch(&named("side"))
            .unwrap_err();
        let room = room.reopened();
        let trail = room.session().branches().audit_log(start, 256).unwrap();
        if let (Some(first), Some(start)) = (trail.first(), start) {
            assert_eq!(first.sequence(), start + 1, "`after` is exclusive");
        }
        let seen: Vec<_> = trail
            .iter()
            .map(|entry| {
                (
                    entry.operation(),
                    entry.principal().1.to_owned(),
                    entry.refusal_code(),
                )
            })
            .collect();
        use BranchAuditOperation as Operation;
        assert_eq!(
            seen,
            [
                (Some(Operation::CreateBranch), "owner".to_owned(), None),
                (Some(Operation::ProposeMerge), "owner".to_owned(), None),
                (
                    Some(Operation::ApproveMerge),
                    "owner".to_owned(),
                    Some("query.host.branch.stale_review")
                ),
                (Some(Operation::ApproveMerge), "owner".to_owned(), None),
                (
                    Some(Operation::DeleteBranch),
                    "counsel".to_owned(),
                    Some("query.host.branch.ability_denied")
                ),
            ]
        );
        assert_eq!(trail[3].revision(), Some(landed.get()));
        let serving = room.session().branches().observe(room.main()).unwrap();
        assert_eq!(trail[3].branch(), serving.name());
    });
}

#[test]
fn branch_and_merge_refusals_explain_themselves_with_codes_of_their_own() {
    in_memory(|room| {
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", retitle("side bolt"));
        let proposal = proposed(propose(&room, room.main(), side, "explained"));
        let at = head(&room, room.main());
        let stale =
            approve(&room, &proposal, ReviewDigest::from_bytes([1; 32]), at, "a").unwrap_err();
        let reviewed = digest(&room, &proposal);
        room.edit(room.main(), "nut", retitle("wing nut"));
        let moved = approve(&room, &proposal, reviewed, at, "b").unwrap_err();
        let exists = room
            .session()
            .branches()
            .create_branch(room.main(), &named("side"), head(&room, room.main()))
            .unwrap_err();
        let denied = room
            .session_of("counsel")
            .branches()
            .delete_branch(&named("side"))
            .unwrap_err();
        let summaries: Vec<_> = [&stale, &moved, &exists, &denied]
            .into_iter()
            .map(|denial| denial.user_summary())
            .collect();
        let codes: BTreeSet<_> = summaries
            .iter()
            .map(|summary| summary.code().expect("a code"))
            .collect();
        assert_eq!(codes.len(), 4, "each refusal has its own code: {codes:?}");
        assert!(codes.contains("query.host.branch.reviewed_target_moved"));
        let categories: Vec<_> = summaries.iter().map(|summary| summary.category()).collect();
        assert_eq!(
            categories,
            [
                WorthQueryRefusalCategory::Conflict,
                WorthQueryRefusalCategory::Conflict,
                WorthQueryRefusalCategory::Conflict,
                WorthQueryRefusalCategory::PermissionDenied,
            ]
        );
        for summary in &summaries {
            let message = summary.user_message();
            assert!(
                !message.contains("::") && !message.contains('{'),
                "{message}"
            );
        }
    });
}

#[test]
fn a_catalog_watcher_learns_of_each_settled_change_in_order() {
    on_each_medium("branch-watch", |room| {
        let mut watch = room.session().branches().watch_catalog().expect("a watch");
        let wait = Duration::from_secs(5);
        let side = room.cut(room.main(), "side");
        room.edit(side, "bolt", retitle("side bolt"));
        room.merged(room.main(), side);
        room.session_of("counsel")
            .branches()
            .delete_branch(&named("side"))
            .unwrap_err();
        room.session()
            .branches()
            .delete_branch(&named("side"))
            .unwrap();
        let mut events = Vec::new();
        while let Some(event) = watch.next_event(wait).unwrap() {
            events.push(event);
            if events.len() == 3 {
                break;
            }
        }
        let [created, merged, deleted] = &events[..] else {
            panic!("three changes: {events:?}");
        };
        assert!(
            matches!(created, BranchCatalogEvent::BranchCreated { branch, .. } if branch == "side")
        );
        let serving = room.session().branches().observe(room.main()).unwrap();
        assert!(
            matches!(merged, BranchCatalogEvent::MergeLanded { branch, .. } if branch == serving.name())
        );
        assert!(
            matches!(deleted, BranchCatalogEvent::BranchDeleted { branch } if branch == "side")
        );
        // A refused operation changed nothing, so no event is waiting.
        assert_eq!(watch.next_event(Duration::from_millis(50)).unwrap(), None);
    });
}
