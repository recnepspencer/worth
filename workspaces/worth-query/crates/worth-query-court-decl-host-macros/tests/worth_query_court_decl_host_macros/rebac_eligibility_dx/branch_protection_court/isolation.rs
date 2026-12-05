//! Branch policy through privileged operations and Directory recovery.
use worth_query_host::facade::branches::{
    BranchRequestKey, CherryPickOptions, CherryPickParent, MergeOutcome, PreviewOutcome,
    ProposeOutcome, RefSpec, TagName,
};
use worth_query_host::facade::forks::{ForkDenial, ForkOrigin, ForkSpec};

use super::*;

#[test]
fn branch_isolation_refuses_privileged_operations_after_reopen() {
    on_each_medium("branch-isolation", |world| {
        let draft = cut(&world, "isolated-draft");
        let fork_revision = draft.revision();
        let open = cut(&world, "open-draft");
        assert!(approves(
            &world.session("alice").on_branch(draft.branch()),
            "D1",
        ));
        assert!(approves(
            &world.session("alice").on_branch(open.branch()),
            "D1",
        ));
        let source_rules = BranchProtection::protected()
            .forbid_merge_as_source()
            .forbid_branch_from();
        let target_rules = BranchProtection::protected().forbid_merge_into();
        let admin = world.session("admin");
        let before = admin.branches();
        let root = admin.branch();
        let at = before.observe(root).unwrap().revision();
        let ProposeOutcome::Proposed(proposal) = before
            .propose_merge(
                root,
                at,
                open.branch(),
                BranchRequestKey::new("before-rule").unwrap(),
            )
            .unwrap()
        else {
            panic!("the unprotected merge was proposed");
        };
        let digest = before.review_packet(proposal.id()).unwrap().digest();
        let tag = TagName::try_new("before-isolation").unwrap();
        admin
            .clone()
            .on_branch(draft.branch())
            .branches()
            .tag_frontier(&tag)
            .unwrap();
        admin
            .branches()
            .set_protection(draft.branch(), source_rules)
            .unwrap();
        admin
            .branches()
            .set_protection(admin.branch(), target_rules)
            .unwrap();
        drop(admin);

        let world = world.reopened();
        let admin = world.session("admin");
        let branches = admin.branches();
        let target = admin.branch();
        let [draft, open] = ["isolated-draft", "open-draft"]
            .map(|name| branches.resolve_ref(&RefSpec::Branch(named(name))).unwrap());
        let revision = branches.observe(target).unwrap().revision();
        assert_eq!(
            branches.protection(draft.branch()).unwrap().rules,
            source_rules
        );
        assert_eq!(branches.protection(target).unwrap().rules, target_rules);
        let review = |source| {
            let PreviewOutcome::Preview(preview) = branches.preview_merge(target, source).unwrap()
            else {
                panic!("the draft has an approval to merge");
            };
            *preview.review().unwrap()
        };
        let request_key = || BranchRequestKey::new("submit-isolated").unwrap();
        let isolated = draft.branch();
        assert!(matches!(
            branches.fast_forward(isolated, draft.revision()),
            Err(BranchDenial::MergeSourceForbidden)
        ));
        let from_isolated = admin.clone().on_branch(isolated);
        for fork in [
            from_isolated
                .branches()
                .fork_environment(ForkSpec::sandbox("forbidden-live")),
            branches.fork_environment(
                ForkSpec::sandbox("forbidden-tag").origin(ForkOrigin::AtTag(tag)),
            ),
        ] {
            assert!(matches!(
                fork,
                Err(ForkDenial::Origin(BranchDenial::BranchFromForbidden))
            ));
        }
        assert!(matches!(
            branches.propose_merge(target, revision, isolated, request_key()),
            Err(BranchDenial::MergeSourceForbidden)
        ));
        assert!(matches!(
            branches.merge(target, isolated, &review(isolated)),
            Err(BranchDenial::MergeSourceForbidden)
        ));
        assert!(matches!(
            branches.cherry_pick(
                target,
                revision,
                &RefSpec::Head(isolated),
                CherryPickParent::Single,
                CherryPickOptions::default(),
            ),
            Err(BranchDenial::MergeSourceForbidden)
        ));
        for at in [draft.revision(), fork_revision] {
            assert!(matches!(
                branches.create_branch(isolated, &named("denied-copy"), at),
                Err(BranchDenial::BranchFromForbidden)
            ));
        }
        let legal_source = open.branch();
        assert!(matches!(
            branches.fast_forward(legal_source, open.revision()),
            Err(BranchDenial::MergeTargetForbidden)
        ));
        assert!(matches!(
            branches.approve_merge(
                target,
                &proposal,
                digest,
                revision,
                BranchRequestKey::new("approve-after-rule").unwrap(),
            ),
            Err(BranchDenial::MergeTargetForbidden)
        ));
        assert!(matches!(
            branches.propose_merge(target, revision, legal_source, request_key()),
            Err(BranchDenial::MergeTargetForbidden)
        ));
        assert!(matches!(
            branches.merge(target, legal_source, &review(legal_source)),
            Err(BranchDenial::MergeTargetForbidden)
        ));
        assert_eq!(branches.observe(target).unwrap().revision(), revision);
        assert!(!approved(&world.session("carol"), "D1"));
        branches
            .create_branch(legal_source, &named("allowed-copy"), open.revision())
            .unwrap();
        let _fork = admin
            .clone()
            .on_branch(legal_source)
            .branches()
            .fork_environment(ForkSpec::sandbox("allowed-fork"))
            .unwrap();
        branches
            .set_protection(target, BranchProtection::protected())
            .unwrap();
        assert!(matches!(
            branches.merge(target, legal_source, &review(legal_source)),
            Ok(MergeOutcome::Merged { .. })
        ));
        assert!(approved(&world.session("carol"), "D1"));
    });
}

#[test]
fn promotion_checks_the_targets_current_protection() {
    on_each_medium("promotion-isolation", |world| {
        let fork = world.fork("admin", ForkSpec::sandbox("promote")).unwrap();
        let inside = fork
            .session(&world.principal("admin"), &world.scope())
            .unwrap();
        assign(&inside, "carol-approves-d2", 4, "approver", "D2");
        drop(inside);

        let admin = world.session("admin");
        let target = admin.branch();
        let branches = admin.branches();
        let at = branches.observe(target).unwrap().revision();
        let key = branches.allocate_promotion_key(&fork, target, at).unwrap();
        branches
            .set_protection(target, BranchProtection::protected().forbid_merge_into())
            .unwrap();
        assert!(matches!(
            branches.promote_from_fork(&fork, target, at, key),
            Err(BranchDenial::MergeTargetForbidden)
        ));
        assert_eq!(branches.observe(target).unwrap().revision(), at);
        branches
            .set_protection(target, BranchProtection::protected())
            .unwrap();
        let settled = branches.promote_from_fork(&fork, target, at, key).unwrap();
        assert_eq!(settled.settled_revision().get(), at.get() + 1);
    });
}
