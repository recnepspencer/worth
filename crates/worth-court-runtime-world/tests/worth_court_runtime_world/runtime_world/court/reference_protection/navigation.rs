//! Undo and redo of a personal workspace reference: a move along the head's
//! own first-parent line to a retained commit, at the next generation, refused
//! on any protected or shared reference before any component moves.
use super::governed::*;
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_proof::ReferenceMoveKind;
use worth_runtime_world::facade::*;

mod signal_points;

const BUDGET: NonZeroUsize = NonZeroUsize::new(64).unwrap();

fn undo_target(world: &Governed, head: &ProductBranchObservation) -> ProductBranchObservation {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let parent = head
        .parent_commit()
        .expect("a published head has a parent")
        .clone();
    world
        .court
        .world
        .branch_port()
        .observe_ancestor(&request, head, &parent, BUDGET)
        .unwrap()
}

fn navigate(
    world: &Governed,
    expected: &ProductBranchObservation,
    target: &ProductBranchObservation,
) -> Result<ProductBranchObservation, ProductBranchNavigationDenial> {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let authority = world.court.observe(&world.root);
    let decision = world.decide(expected, &authority, ReferenceMoveKind::Navigate, MERGE);
    let admitted = world.admit(expected, &decision);
    world.court.world.branch_port().navigate_product_branch(
        &request,
        admitted.as_ref().unwrap_or(expected),
        target,
    )
}

#[test]
fn undo_and_redo_move_the_reference_one_step_without_authoring_a_commit() {
    let world = Governed::new();
    world.publish(&world.root).unwrap();
    let first = world.court.observe(&world.root);
    world.publish(&first).unwrap();
    let second = world.court.observe(&first);

    let undone = navigate(&world, &second, &undo_target(&world, &second)).unwrap();
    assert_eq!(undone.selected_commit(), first.selected_commit());
    assert_eq!(undone.commit_generation(), first.commit_generation());
    assert_eq!(
        undone.reference_generation().get(),
        second.reference_generation().get() + 1,
        "navigation advances the reference generation by exactly one"
    );
    assert_eq!(
        &world.court.observe(&undone),
        &undone,
        "the undone head serves"
    );

    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let step = world
        .court
        .world
        .branch_port()
        .observe_redo_step(&request, &undone, second.selected_commit(), BUDGET)
        .unwrap();
    let redone = navigate(&world, &undone, &step).unwrap();
    assert_eq!(redone.selected_commit(), second.selected_commit());
    assert!(redone.reference_generation() > undone.reference_generation());

    // A commit authored from an undone head descends from the head it undid to.
    let rewound = navigate(&world, &redone, &undo_target(&world, &redone)).unwrap();
    world.publish(&rewound).unwrap();
    let diverged = world.court.observe(&rewound);
    assert_eq!(diverged.parent_commit(), Some(first.selected_commit()));
    drop((first, second, undone, step, redone, rewound, diverged));
    finish(world);
}

#[test]
fn a_protected_or_shared_reference_refuses_navigation_and_stays_put() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    for rules in [
        BranchProtection::protected().forbid_direct_writes(),
        BranchProtection::protected().share_workspace(),
    ] {
        assert_eq!(rules.custody_mode(), WorkspaceCustodyMode::Shared);
        let world = Governed::new();
        world.publish(&world.root).unwrap();
        let published = world.court.observe(&world.root);
        world.protect(&request, &published, rules);
        let head = world.court.observe(&published);
        let target = undo_target(&world, &head);
        assert!(matches!(
            navigate(&world, &head, &target),
            Err(ProductBranchNavigationDenial::Protection(
                BranchProtectionDenial::NavigationForbidden
            ))
        ));
        assert_eq!(&world.court.observe(&head), &head, "nothing moved");
        drop((published, head, target));
        finish(world);
    }
}

#[test]
fn one_step_spans_several_first_parent_commits_but_never_leaves_the_line() {
    let world = Governed::new();
    world.publish(&world.root).unwrap();
    let first = world.court.observe(&world.root);
    let first_parent = undo_target(&world, &first);
    world.publish(&first).unwrap();
    let second = world.court.observe(&first);
    assert!(matches!(
        navigate(&world, &first, &first_parent),
        Err(ProductBranchNavigationDenial::HeadMoved)
    ));
    assert!(matches!(
        navigate(&world, &second, &second),
        Err(ProductBranchNavigationDenial::NotOnFirstParentLine)
    ));

    // A modal group's undo returns over every commit it adopted, and its redo
    // lands on the group's last commit again.
    let grandparent = undo_target(&world, &undo_target(&world, &second));
    let undone = navigate(&world, &second, &grandparent).unwrap();
    assert_eq!(undone.selected_commit(), grandparent.selected_commit());
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let port = world.court.world.branch_port();
    let tip = port
        .observe_redo_step(&request, &undone, second.selected_commit(), BUDGET)
        .unwrap();
    let redone = navigate(&world, &undone, &tip).unwrap();
    assert_eq!(redone.selected_commit(), second.selected_commit());

    // Once the head diverges, the old tip is on no line of it.
    let rewound = navigate(&world, &redone, &undo_target(&world, &redone)).unwrap();
    world.publish(&rewound).unwrap();
    let diverged = world.court.observe(&rewound);
    assert!(port
        .observe_redo_step(&request, &diverged, second.selected_commit(), BUDGET)
        .is_err());
    drop((
        first,
        first_parent,
        second,
        grandparent,
        undone,
        tip,
        redone,
    ));
    drop((rewound, diverged));
    finish(world);
}

#[test]
fn a_one_step_navigation_reads_one_first_parent_at_either_history_length() {
    use crate::court::ordinary_context::{budgets, CompositeSupplyChainCourt};
    let world = Governed::from_court(CompositeSupplyChainCourt::compile_config(
        true,
        budgets::limited(1_024, 2_048),
    ));
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let branch = world.court.world.branch_port();
    let mut head = world.root.clone();
    for count in 1..=1_000 {
        world.publish(&head).unwrap();
        let next = world.court.observe(&head);
        let previous = std::mem::replace(&mut head, next);
        if count == 100 || count == 1_000 {
            let bound = NonZeroUsize::MIN;
            let parent = branch
                .observe_recorded_step(&request, &head, previous.selected_commit().ordinal(), bound)
                .unwrap();
            let line = branch
                .fast_forward_relation(&request, &parent, &head, Some(bound))
                .unwrap();
            assert_eq!(line.relation(), FastForwardRelation::FastForward);
            assert_eq!(line.visited(), 1, "first parents at {count} commits");
            let undone = navigate(&world, &head, &parent).unwrap();
            let tip = branch
                .observe_recorded_step(&request, &undone, head.selected_commit().ordinal(), bound)
                .unwrap();
            head = navigate(&world, &undone, &tip).unwrap();
        }
    }
    drop(head);
    finish(world);
}

#[test]
fn a_side_navigation_refuses_when_its_serving_authority_revision_moves() {
    let world = Governed::new();
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    world.publish(&world.root).unwrap();
    let main = world.court.observe(&world.root);
    let side = world.fork(&request, &main, "workshop");
    world.publish(&side).unwrap();
    let side_head = world.court.observe(&side);
    let target = undo_target(&world, &side_head);
    let decision = world.decide(&side_head, &main, ReferenceMoveKind::Navigate, MERGE);
    let admitted = world.admit(&side_head, &decision).unwrap();
    world.publish(&main).unwrap();
    assert!(matches!(
        world
            .court
            .world
            .branch_port()
            .navigate_product_branch(&request, &admitted, &target),
        Err(ProductBranchNavigationDenial::Protection(
            BranchProtectionDenial::StaleAuthority
        ))
    ));
    assert_eq!(world.court.observe(&side_head), side_head);
    drop((main, side, side_head, target, admitted));
    finish(world);
}

#[test]
fn exhausted_result_custody_leaves_both_memory_heads_usable() {
    use crate::court::ordinary_context::{budgets, CompositeSupplyChainCourt};
    let world = Governed::from_court(CompositeSupplyChainCourt::compile_config(
        true,
        budgets::with_observation_capacity(32, 64, 8),
    ));
    world.publish(&world.root).unwrap();
    let first = world.court.observe(&world.root);
    world.publish(&first).unwrap();
    let second = world.court.observe(&first);
    let retained = undo_target(&world, &second);
    let world_port = world.court.world.observation_port();
    let mut loans = Vec::new();
    while let Ok(loan) = world_port.observe_root_product_branch() {
        loans.push(loan);
    }
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let decision = world.decide(&second, &second, ReferenceMoveKind::Navigate, MERGE);
    let expected = world.admit(&second, &decision).unwrap();
    assert!(matches!(
        world
            .court
            .world
            .branch_port()
            .navigate_product_branch(&request, &expected, &retained),
        Err(ProductBranchNavigationDenial::Branch(
            RuntimeWorldBranchAdmissionDenial::CapacityExhausted
        ))
    ));
    drop(loans);
    assert_eq!(world.court.observe(&second), second);
    world
        .publish(&second)
        .expect("the expected Native basis and the World reference still admit a commit");
    drop((first, second, retained, expected));
    finish(world);
}
