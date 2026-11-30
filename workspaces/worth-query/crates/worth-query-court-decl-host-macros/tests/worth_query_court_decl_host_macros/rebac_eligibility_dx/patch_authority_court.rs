//! M7a: who may pick and revert a commit, and that the branch's protection is
//! judged where the branch moves.
use worth_query_host::facade::branches::{
    BranchAbility, BranchDenial, BranchProtection, BranchProtectionDenial, CherryPickOptions,
    CherryPickParent, MergeDenial, PatchOutcome, ProductRevision, RefSpec,
};
use worth_query_host::facade::product::WorthQueryProductBranch as Branch;

use super::branch_catalog_court::{approved, cut, named};
use super::forked_home::{on_each_medium, ForkedHome};
use super::*;

type Patched = Result<PatchOutcome, BranchDenial>;

/// A commit that approves `D1` on the branch it is named by.
fn approval(world: &ForkedHome, on: Branch) -> RefSpec {
    assert!(approves(&world.session("alice").on_branch(on), "D1"));
    let admin = world.session("admin").on_branch(on);
    let head = admin.branches().disclose_head(on);
    RefSpec::History(head.expect("the approval is disclosed"))
}

fn revision(world: &ForkedHome, branch: Branch) -> ProductRevision {
    let admin = world.session("admin");
    admin.branches().observe(branch).unwrap().revision()
}

fn branch(world: &ForkedHome, name: &str) -> Branch {
    let admin = world.session("admin");
    let found = admin.branches().resolve_ref(&RefSpec::Branch(named(name)));
    found.expect("the branch exists").branch()
}

/// Pick, as `subject`, a commit of `from` onto `into`.
fn pick(
    world: &ForkedHome,
    subject: &str,
    into: Branch,
    commit: &RefSpec,
    from: Branch,
) -> Patched {
    let at = revision(world, into);
    let session = world.session(subject).on_branch(from);
    session.branches().cherry_pick(
        into,
        at,
        commit,
        CherryPickParent::Single,
        CherryPickOptions::default(),
    )
}

/// Revert, as `subject`, a commit of `on`.
fn revert(world: &ForkedHome, subject: &str, on: Branch, commit: &RefSpec) -> Patched {
    let at = revision(world, on);
    let session = world.session(subject).on_branch(on);
    session
        .branches()
        .revert_commit(on, at, commit, CherryPickParent::Single)
}

fn protect(world: &ForkedHome, branch: Branch, rules: BranchProtection) {
    let admin = world.session("admin");
    admin.branches().set_protection(branch, rules).unwrap();
}

fn denied_ability(outcome: Patched) -> BranchAbility {
    match outcome {
        Err(BranchDenial::AbilityDenied(ability)) => ability,
        other => panic!("the principal may not: {other:?}"),
    }
}

/// One release branch, one draft with an approval to pick, and one approval
/// already on the release to revert.
fn released(world: &ForkedHome) -> (Branch, Branch, RefSpec, RefSpec) {
    let release = cut(world, "release").branch();
    let draft = cut(world, "draft").branch();
    let [picked, held] = [draft, release].map(|on| {
        // Branches cut on either side keep both ends of the approval's edge.
        keep(world, on);
        let approval = approval(world, on);
        keep(world, on);
        approval
    });
    (release, draft, picked, held)
}

fn keep(world: &ForkedHome, from: Branch) {
    static KEEPER: AtomicUsize = AtomicUsize::new(0);
    let name = format!("keeper-{}", KEEPER.fetch_add(1, Ordering::Relaxed));
    let at = revision(world, from);
    let admin = world.session("admin");
    admin
        .branches()
        .create_branch(from, &named(&name), at)
        .expect("a branch at the head");
}

/// M7a-cherry-pick and M7a-revert, on a branch that protects nothing: the abilities
/// to read and to merge are asked whatever its rules.
#[test]
fn a_pick_and_a_revert_need_the_read_and_merge_abilities_of_an_unprotected_branch() {
    on_each_medium("patch-abilities", |world| {
        let (release, draft, picked, held) = released(&world);
        let serving = world.session("admin").branch();
        let before = [release, serving].map(|branch| revision(&world, branch));
        for subject in ["alice", "carol"] {
            for outcome in [
                pick(&world, subject, serving, &picked, draft),
                revert(&world, subject, release, &held),
            ] {
                assert_eq!(denied_ability(outcome), BranchAbility::ReadBranches);
            }
        }
        for outcome in [
            pick(&world, "ines", serving, &picked, draft),
            revert(&world, "ines", release, &held),
        ] {
            assert_eq!(
                denied_ability(outcome),
                BranchAbility::ReadBranches,
                "ines merges and may not read"
            );
        }
        revoke(&world.session("admin"), "hugo-merges-site");
        for outcome in [
            pick(&world, "hugo", serving, &picked, draft),
            revert(&world, "hugo", release, &held),
        ] {
            assert_eq!(
                denied_ability(outcome),
                BranchAbility::Merge,
                "hugo reads and may no longer merge"
            );
        }
        assert_eq!(revision(&world, release), before[0], "nothing moved");
        assert!(!approved(&world.session("carol"), "D1"));
    });
}

/// M7a-cherry-pick and M7a-revert, on a branch that forbids direct writes: each is
/// admitted as the decided move it is, and never as a write around it.
#[test]
fn a_protected_branch_moves_by_a_decided_pick_or_revert_and_by_no_write() {
    on_each_medium("patch-protected", |world| {
        let (release, _, picked, held) = released(&world);
        let rules = BranchProtection::protected()
            .forbid_direct_writes()
            .require_merge_ability();
        protect(&world, release, rules);
        let world = world.reopened();
        let (release, draft) = (branch(&world, "release"), branch(&world, "draft"));
        let alice = world.session("alice").on_branch(release);
        assert!(!approves(&alice, "D2"), "a direct write is refused");
        drop(alice);

        let reverted = revert(&world, "hugo", release, &held);
        assert!(
            matches!(reverted, Ok(PatchOutcome::Applied { .. })),
            "{reverted:?}"
        );
        let on_release = world.session("carol").on_branch(release);
        assert!(!approved(&on_release, "D1"));
        drop(on_release);
        let repicked = pick(&world, "hugo", release, &picked, draft);
        assert!(
            matches!(repicked, Ok(PatchOutcome::Applied { .. })),
            "{repicked:?}"
        );
        let world = world.reopened();
        let on_release = world.session("carol").on_branch(branch(&world, "release"));
        assert!(approved(&on_release, "D1"), "and stays moved");
    });
}

/// A rule the decision does not meet refuses the move at the branch itself.
#[test]
fn a_branch_that_needs_a_bound_review_takes_no_pick_and_no_revert() {
    on_each_medium("patch-reviewed", |world| {
        let (release, draft, picked, held) = released(&world);
        let rules = BranchProtection::protected()
            .forbid_direct_writes()
            .require_bound_review_packet();
        protect(&world, release, rules);
        let before = revision(&world, release);
        for outcome in [
            pick(&world, "admin", release, &picked, draft),
            revert(&world, "admin", release, &held),
        ] {
            let Err(BranchDenial::Merge(cause)) = outcome else {
                panic!("the branch refuses the move: {outcome:?}");
            };
            assert!(
                matches!(
                    cause,
                    MergeDenial::Protected(BranchProtectionDenial::BoundReviewRequired)
                ),
                "{cause:?}"
            );
        }
        assert_eq!(revision(&world, release), before, "nothing moved");
    });
}
