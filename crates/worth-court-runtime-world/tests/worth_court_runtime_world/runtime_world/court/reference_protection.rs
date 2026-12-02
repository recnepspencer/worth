//! Branch protection, judged where a reference moves or ends.
use worth_execution::ExecutionRequest;
use worth_proof::{
    InstalledReferenceMoveOwner, ReferenceMoveAbilities, ReferenceMoveDecision, ReferenceMoveKind,
};
use worth_runtime_world::facade::*;

mod governed;
mod navigation;
mod protection_trace;
use governed::*;

/// M7a-integrate: no publication reaches a protected reference around its rules.
#[test]
fn a_protected_branch_moves_only_by_a_merge_its_rules_allow() {
    use BranchProtectionDenial as Denial;
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let world = Governed::new();
    let (court, root) = (&world.court, &world.root);
    let mut side = world.fork(&request, root, "side");
    world.publish(&side).unwrap();
    side = court.observe(&side);
    let merging = || root.clone().merging(side.clone()).unwrap();

    world.protect(
        &request,
        root,
        BranchProtection::protected()
            .forbid_direct_writes()
            .require_bound_review_packet(),
    );
    assert_eq!(world.publish(root), Err(Denial::DirectWriteForbidden));
    // No ability makes a direct write one the rules allow.
    let write = world.decide(root, root, ReferenceMoveKind::Write, REVIEWED);
    assert_eq!(
        world.admit(root, &write).unwrap_err(),
        Denial::DirectWriteForbidden
    );
    assert_eq!(world.publish(&merging()), Err(Denial::MergeAbilityRequired));
    for (abilities, refused) in [
        (
            ReferenceMoveAbilities::default(),
            Denial::MergeAbilityRequired,
        ),
        (MERGE, Denial::BoundReviewRequired),
    ] {
        let decided = world.decide(root, root, ReferenceMoveKind::Merge, abilities);
        assert_eq!(world.admit(&merging(), &decided).unwrap_err(), refused);
    }
    assert_eq!(&court.observe(root), root, "no refused move took effect");

    let decided = world.decide(root, root, ReferenceMoveKind::Merge, REVIEWED);
    let admitted = world.admit(&merging(), &decided).unwrap();
    world.publish(&admitted).unwrap();
    let merged = court.observe(root);
    assert_eq!(merged.commit_generation(), side.commit_generation() + 1);
    assert_eq!(
        world.publish(&merged),
        Err(Denial::DirectWriteForbidden),
        "the merge did not lift the protection"
    );
    assert_eq!(
        world.admit(&merged, &decided).unwrap_err(),
        Denial::PermitMismatch,
        "a decision is spent by the move it was made for"
    );
    world.retire(&request, &side).unwrap();
    drop((admitted, merged, side));
    finish(world);
}

/// M7b: a protected reference cannot be ended, by any way of ending it.
#[test]
fn a_protected_branch_refuses_deletion_archive_and_unpermitted_fast_forward() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let world = Governed::new();
    let branches = world.court.world.branch_port();
    let release = world.fork(&request, &world.root, "release");
    world.protect(
        &request,
        &release,
        BranchProtection::protected().forbid_delete(),
    );
    assert_eq!(
        world.retire(&request, &release),
        Err(BranchProtectionDenial::DeleteForbidden)
    );
    let decided = world.decide(&release, &world.root, ReferenceMoveKind::Retire, REVIEWED);
    assert_eq!(
        world.admit(&release, &decided).unwrap_err(),
        BranchProtectionDenial::DeleteForbidden,
        "no ability overrides it"
    );
    let archived = branches.archive_branch(&request, release.lifecycle_incarnation());
    assert!(
        matches!(
            archived,
            Err(RuntimeWorldBranchArchiveDenial::Protection(
                BranchProtectionDenial::DeleteForbidden
            ))
        ),
        "{archived:?}"
    );
    // It still serves and still takes the writes its rules allow.
    world.publish(&release).unwrap();

    world.protect(
        &request,
        &world.root,
        BranchProtection::protected().require_merge_ability(),
    );
    let ahead = world.court.observe(&release);
    let refused = branches.adopt_product_root(&request, &world.root, &ahead);
    assert!(
        matches!(
            refused,
            Err(ProductRootAdoptionDenial::Protection(
                BranchProtectionDenial::MergeAbilityRequired
            ))
        ),
        "a fast-forward is a merge: {refused:?}"
    );
    assert_eq!(world.court.observe(&world.root), world.root);

    let state = world.protect(&request, &ahead, BranchProtection::protected());
    assert_eq!(state, 2, "each change is one epoch");
    world.retire(&request, &ahead).unwrap();
    drop((release, ahead));
    finish(world);
}

/// M7c: a decision is void once the rules, the data it was made on, or the
/// reference itself has changed.
#[test]
fn a_decision_does_not_survive_the_state_it_was_made_for() {
    use BranchProtectionDenial as Denial;
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let world = Governed::new();
    let root = &world.root;
    let side = world.fork(&request, root, "side");
    let target = world.fork(&request, root, "target");
    let rules = BranchProtection::protected().require_merge_ability();
    let merging = || target.clone().merging(side.clone()).unwrap();

    assert_eq!(world.protect(&request, &target, rules), 1);
    let mut decided = world.decide(&target, root, ReferenceMoveKind::Merge, MERGE);
    let mut admitted = world.admit(&merging(), &decided).unwrap();
    // Even re-stating the same rules is a new policy.
    assert_eq!(world.protect(&request, &target, rules), 2);
    assert_eq!(world.publish(&admitted), Err(Denial::StaleProtectionEpoch));
    assert_eq!(
        world.admit(&merging(), &decided).unwrap_err(),
        Denial::StaleProtectionEpoch
    );

    decided = world.decide(&target, root, ReferenceMoveKind::Merge, MERGE);
    admitted = world.admit(&merging(), &decided).unwrap();
    // A revocation is a commit on the branch the ability was decided on.
    world.publish(root).unwrap();
    assert_eq!(world.publish(&admitted), Err(Denial::StaleAuthority));

    let current_root = world.court.observe(root);
    let root = &current_root;
    decided = world.decide(&target, root, ReferenceMoveKind::Merge, MERGE);
    assert_eq!(
        world.admit(&side, &decided).unwrap_err(),
        Denial::PermitMismatch,
        "a decision is for one reference"
    );
    let elsewhere = InstalledReferenceMoveOwner::fresh();
    let forged = elsewhere.admit_move(ReferenceMoveDecision {
        scope: world
            .court
            .world
            .branch_port()
            .reference_move_scope(&target, root, ReferenceMoveKind::Merge)
            .unwrap(),
        draft_digest: [4; 32],
        principal: [6; 32],
        abilities: REVIEWED,
    });
    assert_eq!(
        world.admit(&target, &forged).unwrap_err(),
        Denial::UnrecognizedAuthority
    );
    let denied = world.decide(root, root, ReferenceMoveKind::Administer, MERGE);
    assert_eq!(
        world.admit(root, &denied).unwrap_err(),
        Denial::AdministerAbilityRequired
    );
    world
        .publish(&world.admit(&merging(), &decided).unwrap())
        .unwrap();

    for branch in [&side, &target] {
        world
            .retire(&request, &world.court.observe(branch))
            .unwrap();
    }
    drop((admitted, side, target, current_root));
    finish(world);
}

/// A permit judged before another move wins is judged again at that instant.
#[test]
fn protection_set_after_preparation_refuses_the_prepared_move_at_its_instant() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let world = Governed::new();
    let prepared = world.court.prepare_cargo(&request, &world.root, "9");
    world.protect(
        &request,
        &world.root,
        BranchProtection::protected().forbid_direct_writes(),
    );
    let outcome = world.court.world.publication_port().execute_without_signal(
        request,
        prepared,
        &RuntimeWorldCancellationSource::new().token(),
    );
    let RuntimeWorldPublicationOutcome::ProductUnpublished(effects) = outcome else {
        panic!("the reference refuses after the owners acted: {outcome:?}")
    };
    assert_eq!(
        effects.cause(),
        ProductUnpublishedCause::BranchProtectionRefused
    );
    assert_eq!(world.court.observe(&world.root), world.root);
}

#[test]
fn an_unsealed_tag_reference_cannot_become_the_serving_root() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let world = Governed::new();
    let root = &world.root;
    let tag = world.fork(&request, root, "refs/tags/release");
    let branches = world.court.world.branch_port();
    assert_eq!(
        branches.frontier_tag(tag.lifecycle_incarnation()).unwrap(),
        None
    );
    assert!(matches!(
        branches.adopt_product_root(&request, root, &tag),
        Err(ProductRootAdoptionDenial::Protection(
            BranchProtectionDenial::ImmutableTag
        ))
    ));
    assert_eq!(
        world
            .court
            .world
            .observation_port()
            .observe_root_product_branch()
            .unwrap(),
        *root
    );
    world.retire(&request, &tag).unwrap();
    drop(tag);
    finish(world);
}
