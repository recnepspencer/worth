//! Undo and redo of a personal workspace reference: a move along the head's
//! own first-parent line to a retained commit, at the next generation, refused
//! on any protected or shared reference before any component moves.
use super::governed::*;
use std::num::NonZeroUsize;
use worth_execution::ExecutionRequest;
use worth_runtime_world::facade::*;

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
    world
        .court
        .world
        .branch_port()
        .navigate_product_branch(&request, expected, target)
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
