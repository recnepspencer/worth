//! Cross-fork workspace selection validates ancestry upward without scanning siblings or descendants.
use worth_signal::facade::branch::{
    validate_signal_branch_name, SignalBranchRetirementReason, SignalOwnerCancellationSource,
    SignalWorkspaceSelectionDenial,
};

use super::lifecycle::populated_world;

#[test]
fn workspace_selection_accepts_ancestors_and_refuses_unrelated_forks() {
    let (world, _) = populated_world();
    let root_basis = world.main_basis.clone();
    let (_, mid_basis) = world.fork(&root_basis, "mid");
    let mutation_port = world.services.mutation_port();
    let lifecycle_port = world.services.lifecycle_port();
    let workspace = world.services.workspace_port();
    let token = SignalOwnerCancellationSource::new().token();

    // Populate many unrelated sibling forks under root and nested descendants under them,
    // plus many unrelated child forks under `mid`.
    let mut first_sibling_basis = None;
    let mut retirable_sibling_basis = None;
    for sibling_idx in 0..64 {
        let name = validate_signal_branch_name(format!("root-sibling-{sibling_idx}")).unwrap();
        let receipt = mutation_port
            .fork_exact(name, &root_basis, &token)
            .expect("sibling fork");
        let sibling_basis = receipt.created_basis().clone();
        if sibling_idx == 0 {
            first_sibling_basis = Some(sibling_basis.clone());
        }
        if sibling_idx == 63 {
            retirable_sibling_basis = Some(sibling_basis.clone());
        } else {
            for child_idx in 0..3 {
                let child_name =
                    validate_signal_branch_name(format!("sib-{sibling_idx}-child-{child_idx}"))
                        .unwrap();
                let _child = mutation_port
                    .fork_exact(child_name, &sibling_basis, &token)
                    .expect("grandchild fork");
            }
        }
    }
    for mid_child_idx in 0..64 {
        let name = validate_signal_branch_name(format!("mid-sibling-{mid_child_idx}")).unwrap();
        let _child = mutation_port
            .fork_exact(name, &mid_basis, &token)
            .expect("mid sibling fork");
    }

    let leaf_receipt = mutation_port
        .fork_exact(
            validate_signal_branch_name("target-leaf").unwrap(),
            &mid_basis,
            &token,
        )
        .expect("target leaf forks from mid");
    let leaf_basis = leaf_receipt.created_basis().clone();
    let unrelated_sibling = first_sibling_basis.expect("unrelated sibling exists");

    // Live cross-fork workspace selection from `leaf` back to `root` succeeds,
    // while selecting an unrelated sibling is denied with `ForeignBasis`.
    let serial = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(None),
        worth_execution::CancellationSource::new().token(),
        None,
    );
    let execution = worth_execution::ExecutionRequest::serial(&serial);
    workspace
        .retain_workspace_point(&execution, &root_basis)
        .expect("retains root point");
    workspace
        .retain_workspace_point(&execution, &unrelated_sibling)
        .expect("retains sibling point");
    assert!(matches!(
        workspace.select_workspace_point(&execution, &leaf_basis, &unrelated_sibling, || {
            Ok::<_, ()>(())
        }),
        Err(SignalWorkspaceSelectionDenial::ForeignBasis)
    ));
    let selected = workspace
        .select_workspace_point(&execution, &leaf_basis, &root_basis, || Ok::<_, ()>(()))
        .expect("ancestor selection admits");
    assert!(selected.is_ok());
    assert!(workspace.has_cross_branch_selection(&leaf_basis));

    // Selecting leaf's own point clears the cross-branch selection.
    let restored = workspace
        .select_workspace_point(&execution, &leaf_basis, &leaf_basis, || Ok::<_, ()>(()))
        .expect("own-branch selection admits");
    assert!(restored.is_ok());
    assert!(!workspace.has_cross_branch_selection(&leaf_basis));

    // Retiring an unrelated sibling cleans up its parent link without affecting leaf ancestry.
    let retirable = retirable_sibling_basis.expect("retirable sibling exists");
    let plan = match lifecycle_port
        .plan_retirement_exact(retirable, SignalBranchRetirementReason::Rejected)
    {
        worth_proof::TransitionOutcome::Success(plan) => plan,
        other => panic!("plans leaf sibling retirement: {other:?}"),
    };
    let outcome = lifecycle_port.retire_exact(plan, &token);
    assert!(
        matches!(outcome, worth_proof::TransitionOutcome::Success(_)),
        "retires leaf sibling: {outcome:?}"
    );
    assert!(workspace
        .select_workspace_point(&execution, &leaf_basis, &root_basis, || Ok::<_, ()>(()))
        .expect("root remains an ancestor after retirement")
        .is_ok());
}
