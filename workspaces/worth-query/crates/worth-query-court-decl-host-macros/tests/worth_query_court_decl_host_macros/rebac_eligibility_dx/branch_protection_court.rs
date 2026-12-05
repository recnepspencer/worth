//! Branch protection through the Home, and across reopening.
use worth_query_host::facade::branches::{BranchAbility, BranchDenial, BranchProtection};

use super::branch_catalog_court::{approved, cut, named};
use super::forked_home::on_each_medium;
use super::*;

mod isolation;

/// M7a and M7b: no write and no deletion gets around the rules.
#[test]
fn a_protected_branch_refuses_direct_writes_and_every_deletion() {
    on_each_medium("protection-rules", |world| {
        let release = cut(&world, "release");
        let admin = world.session("admin");
        let rules = BranchProtection::protected()
            .forbid_direct_writes()
            .forbid_delete();
        let set = admin
            .branches()
            .set_protection(release.branch(), rules)
            .expect("an administrator protects a branch");
        assert_eq!((set.rules, set.epoch), (rules, 1));
        let refused = |world: &super::forked_home::ForkedHome| {
            let denied = world
                .session("alice")
                .on_branch(release_branch(world))
                .run(ApproveDocument {
                    document: "D1".to_owned(),
                    approved: true,
                })
                .expect_err("a direct write is refused");
            let shown = denied.to_string();
            assert!(!shown.contains("BranchProtectionDenial"), "{shown}");
            assert!(world
                .session("admin")
                .branches()
                .delete_branch(&named("release"))
                .is_err());
            assert!(world.home.close_branch(release_branch(world)).is_err());
        };
        refused(&world);
        drop(admin);

        let world = world.reopened();
        refused(&world);
        let admin = world.session("admin");
        let branch = release_branch(&world);
        assert_eq!(admin.branches().protection(branch).unwrap(), set);
        let lifted = admin
            .branches()
            .set_protection(branch, BranchProtection::protected())
            .expect("the rules are lifted");
        assert_eq!(lifted.epoch, 2, "each change is recorded");
        assert!(approves(&world.session("alice").on_branch(branch), "D1"));
        admin
            .branches()
            .delete_branch(&named("release"))
            .expect("an unprotected branch is deleted");
    });
}

fn release_branch(
    world: &super::forked_home::ForkedHome,
) -> worth_query_host::facade::product::WorthQueryProductBranch {
    world
        .session("admin")
        .branches()
        .resolve_ref(&worth_query_host::facade::branches::RefSpec::Branch(named(
            "release",
        )))
        .expect("the branch exists")
        .branch()
}

#[test]
fn only_an_administrator_changes_the_rules() {
    on_each_medium("protection-administer", |world| {
        let release = cut(&world, "release");
        for subject in ["alice", "bob", "carol"] {
            assert!(matches!(
                world
                    .session(subject)
                    .branches()
                    .set_protection(release.branch(), BranchProtection::protected()),
                Err(BranchDenial::AbilityDenied(
                    BranchAbility::AdministerBranchProtection
                ))
            ));
        }
        let admin = world.session("admin");
        assert_eq!(
            admin.branches().protection(release.branch()).unwrap().epoch,
            0
        );
    });
}

/// M7c: what an approver did outlives their ability to do it. Reopening replays
/// the recorded decisions and asks nobody again.
#[test]
fn a_protected_root_advances_by_merge_ability_and_stays_advanced_once_it_is_revoked() {
    on_each_medium("protection-forward", |world| {
        let rules = BranchProtection::protected()
            .forbid_delete()
            .require_merge_ability();
        let admin = world.session("admin");
        let root = admin.branch();
        admin.branches().set_protection(root, rules).unwrap();
        let draft = cut(&world, "draft");
        let aside = cut(&world, "aside");
        assert!(approves(
            &world.session("alice").on_branch(draft.branch()),
            "D1"
        ));
        assert!(!approved(&world.session("carol"), "D1"));
        let at = admin.branches().observe(draft.branch()).unwrap().revision();
        assert!(
            matches!(
                admin
                    .branches()
                    .fast_forward(draft.branch(), draft.revision()),
                Err(BranchDenial::Moved)
            ),
            "an advance is to the revision its caller saw"
        );

        assert!(
            world
                .session("bob")
                .branches()
                .fast_forward(draft.branch(), at)
                .is_err(),
            "bob cannot merge"
        );
        assert_eq!(world.session("admin").branch(), root, "nothing moved");
        let replaced = admin
            .branches()
            .fast_forward(draft.branch(), at)
            .expect("the merge ability admits the advance");
        assert_eq!(replaced, root);
        drop(admin);
        let admin = world.session("admin");
        assert_eq!(admin.branch(), draft.branch());
        assert!(approved(&world.session("carol"), "D1"));
        let handed = admin.branches().protection(draft.branch()).unwrap();
        assert_eq!(handed.rules, rules, "the protection follows the root");
        // Each protection change and advance, and the refused one, is audited.
        let trail = admin.branches().audit_log(None, 256).unwrap();
        let did = |operation, subject: &str, refused: bool| {
            trail.iter().any(|entry| {
                entry.operation() == Some(operation)
                    && entry.principal().1 == subject
                    && entry.refusal_code().is_some() == refused
            })
        };
        use worth_query_host::facade::audit::BranchAuditOperation as Audited;
        assert!(did(Audited::SetProtection, "admin", false));
        assert!(did(Audited::FastForward, "admin", false));
        assert!(did(Audited::FastForward, "bob", true));
        assert_eq!(handed.epoch, 2, "and every earlier decision is void");

        revoke(&admin, "admin-site");
        assert!(
            admin.branches().protection(draft.branch()).is_err(),
            "the administrator no longer governs"
        );
        assert!(
            admin
                .on_branch(aside.branch())
                .branches()
                .set_protection(aside.branch(), BranchProtection::protected())
                .is_err(),
            "nor from a branch that still holds the revoked grant"
        );
        let world = world.reopened();
        assert!(
            approved(&world.session("carol"), "D1"),
            "the advance is not judged again"
        );
        assert!(
            matches!(
                world.session("admin").branches().set_protection(
                    world.session("admin").branch(),
                    BranchProtection::protected()
                ),
                Err(BranchDenial::AbilityDenied(_))
            ),
            "and new moves are"
        );
    });
}

#[test]
fn fast_forward_requires_read_and_merge_on_an_unprotected_root() {
    on_each_medium("unprotected-forward", |world| {
        let draft = cut(&world, "draft");
        let admin = world.session("admin");
        let root = admin.branch();
        let unprotected = admin.branches().protection(root).unwrap();
        assert_eq!(unprotected.rules, BranchProtection::protected());
        assert!(matches!(
            world
                .session("jade")
                .branches()
                .fast_forward(draft.branch(), draft.revision()),
            Err(BranchDenial::AbilityDenied(BranchAbility::Merge))
        ));
        assert!(matches!(
            world
                .session("ines")
                .branches()
                .fast_forward(draft.branch(), draft.revision()),
            Err(BranchDenial::AbilityDenied(BranchAbility::ReadBranches))
        ));
        let stale = admin.branches().observe(root).unwrap().revision();
        assert!(
            matches!(
                world.session("jade").branches().fast_forward(root, stale),
                Err(BranchDenial::AbilityDenied(BranchAbility::Merge))
            ),
            "the ability is asked before anything about the candidate"
        );
        assert_eq!(world.session("admin").branch(), root);
        assert_eq!(
            admin
                .branches()
                .fast_forward(draft.branch(), draft.revision())
                .unwrap(),
            root
        );
        assert_eq!(world.session("admin").branch(), draft.branch());
    });
}

#[test]
fn fast_forward_keeps_active_protection_when_the_old_root_has_lifted_its_rules() {
    on_each_medium("protection-union", |world| {
        let release = cut(&world, "release");
        let admin = world.session("admin");
        let rules = BranchProtection::protected()
            .forbid_direct_writes()
            .forbid_delete();
        admin
            .branches()
            .set_protection(release.branch(), rules)
            .unwrap();
        let root = admin.branch();
        admin
            .branches()
            .set_protection(root, BranchProtection::protected().forbid_delete())
            .unwrap();
        admin
            .branches()
            .set_protection(root, BranchProtection::protected())
            .unwrap();
        admin
            .branches()
            .fast_forward(release.branch(), release.revision())
            .unwrap();

        let check = |world: &super::forked_home::ForkedHome| {
            let admin = world.session("admin");
            let branch = release_branch(world);
            assert_eq!(admin.branch(), branch);
            let protection = admin.branches().protection(branch).unwrap();
            assert_eq!((protection.rules, protection.epoch), (rules, 3));
            assert!(!approves(&world.session("alice"), "D1"));
        };
        check(&world);
        drop(admin);
        check(&world.reopened());
    });
}

#[test]
fn fast_forward_uses_the_new_serving_roots_grants_after_a_revocation() {
    on_each_medium("forward-revocation", |world| {
        let draft = cut(&world, "draft");
        let other = cut(&world, "other");
        let admin = world.session("admin");
        revoke(
            &world.session("admin").on_branch(draft.branch()),
            "admin-site",
        );
        let at = admin.branches().observe(draft.branch()).unwrap().revision();
        admin
            .branches()
            .fast_forward(draft.branch(), at)
            .expect("the administrator still holds Merge on the old serving root");
        let admin = world.session("admin");
        assert_eq!(admin.branch(), draft.branch());
        assert!(matches!(
            admin.on_branch(other.branch()).branches().set_protection(
                other.branch(),
                BranchProtection::protected().forbid_delete()
            ),
            Err(BranchDenial::AbilityDenied(
                BranchAbility::AdministerBranchProtection
            ))
        ));
    });
}
