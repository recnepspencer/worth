//! Cross-fork workspace selection validates ancestry upward without scanning siblings or descendants.
use crate::branch::{
    validate_signal_branch_name, SignalWorkspacePort, SignalWorkspaceSelectionDenial,
};
use crate::data::graph::SignalGraph;
use crate::logic::transaction::SignalRuntime;

use super::super::SignalOwnerCancellationSource;

#[test]
fn cross_fork_ancestry_checks_walk_upward_without_visiting_unrelated_siblings_or_descendants() {
    let mut graph = SignalGraph::new();
    let _node = graph.create_node();
    let mut runtime = SignalRuntime::build_for::<()>(graph);
    let root_branch = runtime.current_branch();
    let root_basis = runtime
        .observe_signal_branch_basis(root_branch.clone())
        .expect("root basis observes");
    let (mid_branch, mid_basis) = runtime
        .fork_signal_branch("mid", &root_basis)
        .expect("mid forks from root")
        .into_parts();

    let (basis_port, mutation_port, lifecycle_port) =
        runtime.owner_port_slots().expect("runtime seals");
    let owner = basis_port.upgrade_owner().expect("owner remains live");
    let workspace = SignalWorkspacePort(basis_port.clone());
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
    let leaf_branch = leaf_receipt.created_branch().clone();
    let leaf_basis = leaf_receipt.created_basis().clone();
    let unrelated_sibling = first_sibling_basis.expect("unrelated sibling exists");

    // Verify exact upward hop counts: 1 hop for direct parent, 2 hops for grandparent,
    // and never scanning any of the 250+ unrelated sibling/descendant branches.
    let admission = owner.admit().expect("owner admits");
    assert_eq!(
        owner
            .metadata
            .is_branch_ancestor_with_hops(&admission, mid_branch.id, leaf_branch.id)
            .unwrap(),
        (true, 1)
    );
    assert_eq!(
        owner
            .metadata
            .is_branch_ancestor_with_hops(&admission, root_branch.id, leaf_branch.id)
            .unwrap(),
        (true, 2)
    );
    assert_eq!(
        owner
            .metadata
            .is_branch_ancestor_with_hops(&admission, unrelated_sibling.branch_id(), leaf_branch.id)
            .unwrap(),
        (false, 2)
    );
    assert_eq!(
        owner
            .metadata
            .is_branch_ancestor_with_hops(&admission, leaf_branch.id, root_branch.id)
            .unwrap(),
        (false, 0)
    );
    drop(admission);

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
    let retirable_id = retirable.branch_id();
    let plan = match lifecycle_port.plan_retirement_exact(
        retirable,
        crate::branch::SignalBranchRetirementReason::Rejected,
    ) {
        worth_proof::TransitionOutcome::Success(plan) => plan,
        other => panic!("plans leaf sibling retirement: {other:?}"),
    };
    let outcome = lifecycle_port.retire_exact(plan, &token);
    assert!(
        matches!(outcome, worth_proof::TransitionOutcome::Success(_)),
        "retires leaf sibling: {outcome:?}"
    );
    let admission = owner.admit().expect("owner admits after retirement");
    assert_eq!(
        owner
            .metadata
            .is_branch_ancestor_with_hops(&admission, root_branch.id, retirable_id)
            .unwrap(),
        (false, 0)
    );
    assert_eq!(
        owner
            .metadata
            .is_branch_ancestor_with_hops(&admission, root_branch.id, leaf_branch.id)
            .unwrap(),
        (true, 2)
    );
}
