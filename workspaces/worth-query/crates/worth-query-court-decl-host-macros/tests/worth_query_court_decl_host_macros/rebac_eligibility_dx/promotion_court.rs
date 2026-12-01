//! S13b, M5 and M11: a fork's changes are promoted into the Home under a key
//! the destination allocated, the fork is discarded, and the destination alone
//! recovers the promotion's fate, once, with no dangling parent.
use worth_query_host::facade::branches::{BranchDenial, CherryPickParent, PromotionFate, RefSpec};
use worth_query_host::facade::forks::ForkSpec;

use super::branch_catalog_court::cut;
use super::forked_home::{on_each_medium, ForkedHome, SandboxFork};
use super::*;

/// A sandbox in which the site's administrator made carol an approver of D2.
fn assigned_in_fork(world: &ForkedHome) -> SandboxFork {
    let fork = world
        .fork("admin", ForkSpec::sandbox("staging/import"))
        .expect("a fork");
    let inside = fork
        .session(&world.principal("admin"), &world.scope())
        .expect("the creator acts in its fork");
    assign(&inside, "carol-approves-d2", 4, "approver", "D2");
    drop(inside);
    fork
}

/// Whether carol may approve D2 in the Home. Asking commits nothing.
fn carol_approves_d2(world: &ForkedHome) -> bool {
    verdict(&world.session("carol"), "D2") == WorthQueryAbilityEligibility::Eligible
}

fn serving_revision(world: &ForkedHome) -> worth_query_host::facade::branches::ProductRevision {
    let admin = world.session("admin");
    admin.branches().observe(admin.branch()).unwrap().revision()
}

#[test]
fn a_promotion_settles_once_and_its_fate_outlives_the_discarded_fork() {
    on_each_medium("promotion-recovered", |world| {
        let fork = assigned_in_fork(&world);
        assert!(!carol_approves_d2(&world), "the Home is untouched");
        let at = serving_revision(&world);
        let merger = world.session("hugo");
        let main = merger.branch();
        let key = merger
            .branches()
            .allocate_promotion_key(&fork, main, at)
            .expect("the destination allocates a key");
        let settled = merger
            .branches()
            .promote_from_fork(&fork, main, at, key)
            .expect("the promotion settles");
        assert_eq!(settled.settled_revision().get(), at.get() + 1);
        // Promoting again under the key settles nothing more.
        let replayed = merger
            .branches()
            .promote_from_fork(&fork, main, at, key)
            .unwrap();
        assert_eq!(replayed, settled);
        drop(merger);
        fork.discard(&world.auth("admin"))
            .map_err(|(_, denial)| denial)
            .unwrap();
        world
            .session("admin")
            .branches()
            .maintain_forks()
            .expect("forks are maintained");

        let world = world.reopened();
        let merger = world.session("hugo");
        let recovered = merger
            .branches()
            .recover_promotion(key)
            .expect("the fate is recorded");
        assert_eq!(
            recovered,
            PromotionFate::Settled(settled.settled_revision())
        );
        assert_eq!(merger.branches().recover_promotion(key).unwrap(), recovered);
        assert_eq!(
            serving_revision(&world),
            settled.settled_revision(),
            "settled once"
        );
        assert!(carol_approves_d2(&world), "the import is the Home's own");
        // The merge's second parent was the fork's head: history through it still reads.
        let draft = cut(&world, "after-promotion");
        let bases = merger
            .branches()
            .merge_bases(
                &RefSpec::Head(merger.branch()),
                &RefSpec::Head(draft.branch()),
            )
            .expect("no parent of the promotion dangles");
        assert_eq!(bases.len(), 1);
        let previous = RefSpec::Commit(bases[0]);
        merger
            .branches()
            .diff(&previous, &RefSpec::Head(merger.branch()))
            .expect("a diff across the promotion reads");
    });
}

#[test]
fn an_unused_key_recovers_pending_and_only_an_explicit_cancel_ends_it() {
    on_each_medium("promotion-unused", |world| {
        let fork = assigned_in_fork(&world);
        let at = serving_revision(&world);
        let merger = world.session("hugo");
        let main = merger.branch();
        let key = merger
            .branches()
            .allocate_promotion_key(&fork, main, at)
            .unwrap();
        // Asking is not deciding: the key stays allocated.
        for _ in 0..2 {
            assert_eq!(
                merger.branches().recover_promotion(key).unwrap(),
                PromotionFate::Pending
            );
        }
        let denied = world
            .session("carol")
            .branches()
            .cancel_promotion(key)
            .unwrap_err();
        assert!(
            matches!(denied, BranchDenial::AbilityDenied(_)),
            "{denied:?}"
        );
        merger
            .branches()
            .cancel_promotion(key)
            .expect("the merger withdraws it");
        assert_eq!(
            merger.branches().recover_promotion(key).unwrap(),
            PromotionFate::NotCommitted
        );
        let refused = merger
            .branches()
            .promote_from_fork(&fork, main, at, key)
            .unwrap_err();
        assert!(
            matches!(refused, BranchDenial::PromotionSettled),
            "{refused:?}"
        );
        assert_eq!(serving_revision(&world), at, "nothing moved");
        assert!(!carol_approves_d2(&world));
    });
}

/// A reverted promotion leaves the fork's head in the target's history:
/// promoting it again is refused, and its key settles nothing.
#[test]
fn promoting_a_fork_whose_promotion_was_reverted_is_refused() {
    on_each_medium("promotion-reverted", |world| {
        let fork = assigned_in_fork(&world);
        let merger = world.session("hugo");
        let main = merger.branch();
        let at = serving_revision(&world);
        let key = merger
            .branches()
            .allocate_promotion_key(&fork, main, at)
            .unwrap();
        merger
            .branches()
            .promote_from_fork(&fork, main, at, key)
            .unwrap();
        let promoted = merger
            .branches()
            .merge_bases(&RefSpec::Head(main), &RefSpec::Head(main))
            .unwrap()[0];
        let at = serving_revision(&world);
        merger
            .branches()
            .revert_commit(
                main,
                at,
                &RefSpec::Commit(promoted),
                CherryPickParent::Mainline(0),
            )
            .expect("the promotion reverts");
        assert!(
            !carol_approves_d2(&world),
            "the revert took the import away"
        );
        let at = serving_revision(&world);
        let again = merger
            .branches()
            .allocate_promotion_key(&fork, main, at)
            .unwrap();
        let refused = merger
            .branches()
            .promote_from_fork(&fork, main, at, again)
            .unwrap_err();
        assert!(
            matches!(refused, BranchDenial::PreviouslyUndoneMerge { .. }),
            "{refused:?}"
        );
        assert_eq!(
            merger.branches().recover_promotion(again).unwrap(),
            PromotionFate::Pending
        );
        assert_eq!(serving_revision(&world), at, "nothing settled silently");
        assert!(!carol_approves_d2(&world));
    });
}

#[test]
fn a_promotion_key_needs_a_branch_reader_and_promotes_only_the_fork_head_it_named() {
    on_each_medium("promotion-admission", |world| {
        let fork = assigned_in_fork(&world);
        let at = serving_revision(&world);
        let carol = world.session("carol");
        let main = carol.branch();
        let denied = carol
            .branches()
            .allocate_promotion_key(&fork, main, at)
            .unwrap_err();
        assert!(
            matches!(denied, BranchDenial::AbilityDenied(_)),
            "{denied:?}"
        );
        let merger = world.session("hugo");
        let key = merger
            .branches()
            .allocate_promotion_key(&fork, main, at)
            .unwrap();
        // The fork moves on after the key was allocated: the key promotes
        // only the head it was allocated at.
        let inside = fork
            .session(&world.principal("admin"), &world.scope())
            .unwrap();
        assign(&inside, "carol-approves-d3", 4, "approver", "D3");
        drop(inside);
        let moved = merger
            .branches()
            .promote_from_fork(&fork, main, at, key)
            .unwrap_err();
        assert!(
            matches!(moved, BranchDenial::PromotedForkMoved),
            "{moved:?}"
        );
        assert_eq!(serving_revision(&world), at, "nothing moved");
    });
}

/// A promotion that conflicts lands nothing and keeps its key allocated.
#[test]
fn a_conflicted_promotion_keeps_its_key() {
    on_each_medium("promotion-conflicted", |world| {
        let fork = assigned_in_fork(&world);
        // The Home gives the same assignment another role.
        assign(
            &world.session("admin"),
            "carol-approves-d2",
            4,
            "reader",
            "D2",
        );
        let merger = world.session("hugo");
        let main = merger.branch();
        let at = serving_revision(&world);
        let key = merger
            .branches()
            .allocate_promotion_key(&fork, main, at)
            .unwrap();
        let refused = merger
            .branches()
            .promote_from_fork(&fork, main, at, key)
            .unwrap_err();
        assert!(
            matches!(refused, BranchDenial::ConflictsRemain),
            "{refused:?}"
        );
        assert_eq!(
            merger.branches().recover_promotion(key).unwrap(),
            PromotionFate::Pending
        );
        assert_eq!(serving_revision(&world), at, "nothing moved");
    });
}
