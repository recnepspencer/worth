//! A review applies typed graph choices before commit judgment.
use worth_foundational::facade::AspectValue;
use worth_query_host::facade::branches::{
    LifecycleResolution, MergeConflict, MergeDenial, RelationResolution, ResumedReview,
};

use super::reviewing::{approve, conflicted, digest, head, propose};
use super::*;

#[test]
fn a_reopened_payload_choice_is_bound_even_when_two_choices_make_the_same_change() {
    on_each_medium("edge-choice-digest", |room| {
        let main = room.main();
        let side = room.cut(main, "incoming");
        room.edit(main, "bolt", Edit::Pin("cold".into(), 10));
        room.edit(side, "bolt", Edit::Pin("cold".into(), 20));
        let selected = conflicted(propose(&room, main, side, "replacement"));
        let mut target = conflicted(propose(&room, main, side, "keep target"));
        let agent = room.session();
        let Some(MergeConflict::Relation(conflict)) = target.next_unresolved(&agent).unwrap()
        else {
            panic!("the two payloads conflict");
        };
        target
            .resolve_relation(&agent, conflict, RelationResolution::KeepTarget)
            .unwrap();
        let target = target.seal_and_submit(&agent).unwrap();
        let keep_digest = digest(&room, &target);

        let mut selected = selected;
        let Some(MergeConflict::Relation(conflict)) = selected.next_unresolved(&agent).unwrap()
        else {
            panic!("the two payloads conflict");
        };
        selected
            .resolve_relation(
                &agent,
                conflict,
                RelationResolution::KeepBothWithPayload(AspectValue::UInt64(10)),
            )
            .unwrap();
        let id = selected.id();
        let room = room.reopened();
        let agent = room.session();
        let ResumedReview::Open(selected) = agent.branches().resume_review(id).unwrap() else {
            panic!("the chosen payload reopens with the draft");
        };
        let proposal = selected.seal_and_submit(&agent).unwrap();
        let reviewed = digest(&room, &proposal);
        assert_ne!(
            reviewed, keep_digest,
            "the choice changes the digest even when the graph is identical"
        );
        let at = head(&room, room.main());
        assert!(matches!(
            approve(&room, &proposal, keep_digest, at, "different choice"),
            Err(BranchDenial::StaleReview)
        ));
        assert_eq!(head(&room, room.main()), at);
        approve(&room, &proposal, reviewed, at, "reviewed choice").unwrap();
        let values = room
            .session()
            .query(ReadPinPayloads { sku: "bolt".into() })
            .unwrap();
        assert_eq!(values[0].pins.len(), 1);
        assert_eq!(values[0].pins[0].weight, 10);
    });
}

#[test]
fn keeping_an_edited_link_refuses_the_cycle_created_with_the_other_side() {
    on_each_medium("resolution-cycle", |room| {
        let main = room.main();
        room.edit(main, "bolt", Edit::DependOn("nut".into(), 10));
        let side = room.cut(main, "incoming");
        room.edit(main, "bolt", Edit::ChangeDependency("nut".into(), 20));
        room.edit(side, "bolt", Edit::RemoveDependency("nut".into()));
        room.edit(side, "nut", Edit::DependOn("bolt".into(), 10));
        let at = head(&room, main);
        let agent = room.session();
        let mut draft = conflicted(propose(&room, main, side, "keep cycle"));
        let Some(MergeConflict::Relation(conflict)) = draft.next_unresolved(&agent).unwrap() else {
            panic!("the edit conflicts with the removal");
        };
        draft
            .resolve_relation(&agent, conflict, RelationResolution::KeepTarget)
            .unwrap();
        assert!(matches!(
            draft.seal(&agent),
            Err((_, BranchDenial::AcyclicityViolation))
        ));
        assert_eq!(head(&room, main), at);

        let mut draft = conflicted(propose(&room, main, side, "remove cycle"));
        let Some(MergeConflict::Relation(conflict)) = draft.next_unresolved(&agent).unwrap() else {
            panic!("the edit conflicts with the removal");
        };
        draft
            .resolve_relation(&agent, conflict, RelationResolution::KeepSource)
            .unwrap();
        let proposal = draft.seal_and_submit(&agent).unwrap();
        approve(
            &room,
            &proposal,
            digest(&room, &proposal),
            at,
            "acyclic choice",
        )
        .unwrap();
    });
}

#[test]
fn a_child_cannot_be_restored_without_its_parent() {
    on_each_medium("review-owned-child", |room| {
        let main = room.main();
        room.edit(main, "bolt", Edit::AddComponent("wing".into()));
        let side = room.cut(main, "incoming");
        room.edit(
            side,
            "bolt",
            Edit::RetitleComponent("wing".into(), "wing nut".into()),
        );
        room.edit(main, "bolt", Edit::Discard);
        assert!(
            component(&room, main).is_none(),
            "deleting the owner cascades"
        );

        let at = head(&room, main);
        let agent = room.session();
        let mut draft = conflicted(propose(&room, main, side, "missing parent"));
        let Some(MergeConflict::Lifecycle(conflict)) = draft.next_unresolved(&agent).unwrap()
        else {
            panic!("the child's edit conflicts with the cascade");
        };
        draft
            .resolve_lifecycle(
                &agent,
                conflict,
                LifecycleResolution::KeepModifiedAndRestore,
            )
            .unwrap();
        assert!(matches!(
            draft.seal(&agent),
            Err((_, BranchDenial::Merge(MergeDenial::OwnedParentMissing)))
        ));
        assert_eq!(head(&room, main), at);

        let mut draft = conflicted(propose(&room, main, side, "restore parent"));
        let Some(MergeConflict::Lifecycle(conflict)) = draft.next_unresolved(&agent).unwrap()
        else {
            panic!("the child's edit conflicts with the cascade");
        };
        draft
            .resolve_lifecycle(
                &agent,
                conflict,
                LifecycleResolution::KeepModifiedAndRestoreAncestors,
            )
            .unwrap();
        let id = draft.id();
        let room = room.reopened();
        let agent = room.session();
        let ResumedReview::Open(draft) = agent.branches().resume_review(id).unwrap() else {
            panic!("the restoration choice survives reopen");
        };
        let proposal = draft.seal_and_submit(&agent).unwrap();
        approve(
            &room,
            &proposal,
            digest(&room, &proposal),
            at,
            "restore both",
        )
        .unwrap();
        let room = room.reopened();
        let main = room.main();
        assert_eq!(component(&room, main).unwrap().title, "wing nut");
        assert!(room.item(main, "bolt").is_some());
        room.edit(main, "bolt", Edit::Discard);
        assert!(
            component(&room, main).is_none(),
            "the restored ownership edge still cascades"
        );
    });
}

#[test]
fn a_child_deleted_under_a_live_parent_is_restored_with_its_ownership() {
    on_each_medium("review-restore-owned-child", |room| {
        let main = room.main();
        room.edit(main, "bolt", Edit::AddComponent("wing".into()));
        let side = room.cut(main, "incoming");
        room.edit(
            side,
            "bolt",
            Edit::RetitleComponent("wing".into(), "wing nut".into()),
        );
        room.edit(main, "bolt", Edit::DiscardComponent("wing".into()));
        assert!(component(&room, main).is_none());

        let at = head(&room, main);
        let agent = room.session();
        let mut draft = conflicted(propose(&room, main, side, "restore child"));
        let Some(MergeConflict::Lifecycle(conflict)) = draft.next_unresolved(&agent).unwrap()
        else {
            panic!("the child's edit conflicts with its deletion");
        };
        draft
            .resolve_lifecycle(
                &agent,
                conflict,
                LifecycleResolution::KeepModifiedAndRestore,
            )
            .unwrap();
        let id = draft.id();
        let room = room.reopened();
        let agent = room.session();
        let ResumedReview::Open(draft) = agent.branches().resume_review(id).unwrap() else {
            panic!("the restoration choice survives reopen");
        };
        let proposal = draft.seal_and_submit(&agent).unwrap();
        approve(&room, &proposal, digest(&room, &proposal), at, "restore").unwrap();
        let room = room.reopened();
        let main = room.main();
        assert_eq!(component(&room, main).unwrap().title, "wing nut");
        room.edit(main, "bolt", Edit::Discard);
        assert!(
            component(&room, main).is_none(),
            "the restored ownership edge still cascades"
        );
    });
}

#[test]
fn accepting_the_deletion_cascades_on_the_review_target() {
    on_each_medium("review-accept-delete", |room| {
        let main = room.main();
        room.edit(main, "bolt", Edit::AddComponent("wing".into()));
        let side = room.cut(main, "incoming");
        room.edit(
            main,
            "bolt",
            Edit::RetitleComponent("wing".into(), "wing nut".into()),
        );
        room.edit(side, "bolt", Edit::Discard);
        let agent = room.session();
        let mut draft = conflicted(propose(&room, main, side, "accept deletion"));
        let Some(MergeConflict::Lifecycle(conflict)) = draft.next_unresolved(&agent).unwrap()
        else {
            panic!("the child's edit conflicts with the cascade");
        };
        draft
            .resolve_lifecycle(&agent, conflict, LifecycleResolution::AcceptDelete)
            .unwrap();
        let proposal = draft.seal_and_submit(&agent).unwrap();
        approve(
            &room,
            &proposal,
            digest(&room, &proposal),
            head(&room, main),
            "cascade",
        )
        .unwrap();
        assert!(room.item(main, "bolt").is_none());
        assert!(component(&room, main).is_none());
    });
}

fn component(room: &Stockroom, branch: Branch) -> Option<ComponentView> {
    use worth_query_host::facade::{
        application_entry::WorthQueryApplicationRequestQueryDenial as QueryDenial,
        primary_graph::{
            WorthQueryEntityResolutionDenialKind as EntityDenial,
            WorthQueryEntityResolutionRefusalKind,
        },
    };
    match room.session().on_branch(branch).query(ReadComponent {
        component_key: "wing".into(),
    }) {
        Ok(rows) => rows.into_iter().next(),
        Err(QueryDenial::ScopeResolution(cause))
            if cause.kind()
                == EntityDenial::Refused(WorthQueryEntityResolutionRefusalKind::UnknownEntity) =>
        {
            None
        }
        Err(cause) => panic!("the component is read or specifically absent: {cause:?}"),
    }
}

#[test]
fn a_payload_resolver_cannot_approve_after_directory_reopen() {
    use worth_query_host::facade::branches::{BranchProtection, BranchProtectionDenial};
    let room = Stockroom::open(Some(home_path("review-resolver-dual-control")), 0);
    let main = room.main();
    room.session()
        .branches()
        .set_protection(
            main,
            BranchProtection::protected().require_distinct_approver(),
        )
        .unwrap();
    let side = room.cut(main, "incoming");
    room.edit(main, "bolt", Edit::Pin("cold".into(), 10));
    room.edit(side, "bolt", Edit::Pin("cold".into(), 20));
    let mut draft = conflicted(propose(&room, main, side, "dual control"));
    let resolver = room.session_of("reviewer");
    let Some(MergeConflict::Relation(conflict)) = draft.next_unresolved(&resolver).unwrap() else {
        panic!("there is a payload conflict");
    };
    draft
        .resolve_relation(&resolver, conflict, RelationResolution::KeepSource)
        .unwrap();
    let id = draft.id();
    let room = room.reopened();
    let agent = room.session();
    let ResumedReview::Open(draft) = agent.branches().resume_review(id).unwrap() else {
        panic!("the draft reopens");
    };
    let proposal = draft.seal_and_submit(&agent).unwrap();
    let at = head(&room, room.main());
    let refused = room.session_of("reviewer").branches().approve_merge(
        room.main(),
        &proposal,
        digest(&room, &proposal),
        at,
        super::reviewing::key("self approval"),
    );
    assert!(
        matches!(
            refused,
            Err(BranchDenial::Merge(MergeDenial::Protected(
                BranchProtectionDenial::DistinctApproverRequired
            )))
        ),
        "{refused:?}"
    );
    assert_eq!(head(&room, room.main()), at);
}

#[test]
fn paired_scoped_previews_do_not_disclose_a_hidden_payload_conflict() {
    super::disclosure_court::on_each_medium_worlds(
        "hidden-payload-conflict",
        |room| {
            room.edit(
                room.branch("source"),
                "nut",
                Edit::Retitle("visible".into()),
            )
        },
        |room| {
            for (branch, weight) in [("target", 10), ("source", 20)] {
                if room.pins(room.branch(branch), "bolt").is_empty() {
                    room.edit(
                        room.branch(branch),
                        "bolt",
                        Edit::Pin("cold".into(), weight),
                    );
                }
            }
        },
        |[visible, hidden]| {
            let [left, right] = [visible, hidden].map(|room| {
                let PreviewOutcome::Preview(preview) =
                    super::disclosure_court::preview(room, "target", "source")
                else {
                    panic!("the visible edit is present in both rooms");
                };
                assert!(preview.conflicts().is_empty());
                serde_json::to_value(preview.changes()).unwrap()
            });
            assert_eq!(left, right);
            assert!(hidden
                .conflicts(hidden.branch("target"), hidden.branch("source"))
                .iter()
                .any(|conflict| conflict.kind()
                    == worth_query_host::facade::branches::ConflictKind::ValueConflict));
        },
    );
}
