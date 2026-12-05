//! Cross-fork redo cold-reopen and wide-sibling ancestry courts.
use super::*;
use worth_foundational::facade::DurableSignalBranchIdentity;
use worth_signal::facade::durability::SignalDurableBranchDescriptor;
use worth_signal::facade::{SignalGraph, SignalRuntime};

fn durable_signal_descriptor(
    f: &Fixture,
    head: &ProductBranchObservation,
) -> SignalDurableBranchDescriptor {
    let branch = DurableSignalBranchIdentity::from_recorded(
        f.signal().binding().owner(),
        head.basis().signal_basis().branch_id().0,
    );
    f.signal().source_port().observe(branch).unwrap()
}

fn publish_signal_edit(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    from: &ProductBranchObservation,
    authored_key: Option<&str>,
) -> ProductBranchObservation {
    let branch = from.branch_identity().clone();
    let token = RuntimeWorldCancellationSource::new().token();
    let port = f.world.publication_port();
    let WorldOpenAttemptOutcome::Opened(opened) = port
        .prepare_query_publication_with_signal(
            request,
            from.clone(),
            f.recorder.program_source(from),
            None,
            &token,
            None,
        )
        .unwrap()
        .advance(request)
    else {
        panic!("Signal open")
    };
    let prepared = opened.prepare_signal(&f.native, request, None).unwrap();
    let mut program = SignalRuntime::build_for::<()>(SignalGraph::new());
    let recipe = super::super::super::artifact_source::signal_medium::authored_recipe(&mut program);
    let outcome = port.execute_durable_with_signal(*request, prepared, &mut (), &token, |tx| {
        if let Some(key) = authored_key {
            recipe.keyed(key).node_in_transaction(tx);
        } else {
            tx.emit_event(());
        }
        Ok(())
    });
    let WorldDurablePublicationOutcome::Performed(done) = outcome else {
        panic!("Signal edit: {outcome:?}");
    };
    drop(done.consume());
    f.world
        .observation_port()
        .observe_product_branch(&branch)
        .unwrap()
}

#[test]
fn redo_across_fork_restores_forks_own_signal_state_on_cold_reopen() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let base = root(&mut f, &request);
    let commit_a = publish_signal_edit(&f, &request, &base, Some("base"));
    let a_descriptor = durable_signal_descriptor(&f, &commit_a);
    let a_image = f
        .signal()
        .read_definition_with_topology(&a_descriptor, &request)
        .unwrap()
        .topology()
        .graph()
        .clone();

    let fork_init = fork_both_owners(&f, &request, &commit_a, "redo-fork");
    let fork_b = publish_signal_edit(&f, &request, &fork_init, Some("fork"));
    let b_descriptor = durable_signal_descriptor(&f, &fork_b);
    let b_image = f
        .signal()
        .read_definition_with_topology(&b_descriptor, &request)
        .unwrap()
        .topology()
        .graph()
        .clone();
    assert_ne!(
        a_image.as_bytes(),
        b_image.as_bytes(),
        "B must carry a distinct Signal authored image from ancestor A"
    );

    let fork_signal_branch = fork_b.basis().signal_basis().branch_id();
    let b_gen = fork_b.basis().signal_basis().observation().generation();
    let source_advanced = publish_signal_edit(&f, &request, &commit_a, Some("main-successor"));
    let (a_commit, b_commit) = (at(&commit_a).0, at(&fork_b).0);

    // Undo fork across the fork boundary to A, then redo back to B before closing.
    let fork_at_a = step_to(&f, &request, &fork_b, a_commit).unwrap();
    assert!(
        f.signal()
            .workspace_port()
            .has_cross_branch_selection(fork_at_a.basis().signal_basis()),
        "cross-branch undo selects ancestor A on fork's Signal cell"
    );
    let fork_redone_b = step_to(&f, &request, &fork_at_a, b_commit).unwrap();
    assert!(
        !f.signal()
            .workspace_port()
            .has_cross_branch_selection(fork_redone_b.basis().signal_basis()),
        "redo back to B clears cross-branch selection live"
    );
    let expected_fork = at(&fork_redone_b);
    let expected_main = at(&source_advanced);
    drop((
        base,
        commit_a,
        fork_init,
        fork_b,
        source_advanced,
        fork_at_a,
        fork_redone_b,
    ));

    // Cold reopen must restore B (not A) on both World and Signal.
    let f = f.reopen(&request);
    let reopened_main = head(&f);
    let reopened_fork = observe_named(&f, &request, "redo-fork");
    assert_eq!(at(&reopened_main), expected_main);
    assert_eq!(at(&reopened_fork), expected_fork);
    assert_eq!(
        reopened_fork
            .basis()
            .signal_basis()
            .observation()
            .generation(),
        b_gen
    );
    assert!(
        !f.signal()
            .workspace_port()
            .has_cross_branch_selection(reopened_fork.basis().signal_basis()),
        "reopened fork must serve B, not stale cross-branch selection A"
    );

    // Publishing fresh monotonic Signal C from B keeps B's definition and authored image (NOT A's).
    let fork_c = publish_signal_edit(&f, &request, &reopened_fork, None);
    let c_descriptor = durable_signal_descriptor(&f, &fork_c);
    let c_image = f
        .signal()
        .read_definition_with_topology(&c_descriptor, &request)
        .unwrap()
        .topology()
        .graph()
        .clone();
    assert_eq!(
        c_descriptor.definition(),
        b_descriptor.definition(),
        "C authored from B must reuse B's definition rather than re-authoring from ancestor A"
    );
    assert_eq!(c_image.as_bytes(), b_image.as_bytes());
    assert_eq!(parent(&fork_c), Some(b_commit));
    assert_eq!(
        fork_c.basis().signal_basis().branch_id(),
        fork_signal_branch
    );
    assert!(fork_c.basis().signal_basis().observation().generation() > b_gen);
    let final_fork = at(&fork_c);
    drop((reopened_main, reopened_fork, fork_c));

    let f = f.reopen(&request);
    assert_eq!(at(&observe_named(&f, &request, "redo-fork")), final_fork);
    f.finish(&request);
}

#[test]
fn redo_to_non_tip_own_signal_point_after_cross_fork_undo_reopens_to_exact_point() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let base = root(&mut f, &request);
    let commit_a = publish_signal_edit(&f, &request, &base, Some("base"));
    let fork_init = fork_both_owners(&f, &request, &commit_a, "redo-non-tip");
    let fork_b = publish_signal_edit(&f, &request, &fork_init, Some("fork"));
    let b_descriptor = durable_signal_descriptor(&f, &fork_b);
    let b_image = f
        .signal()
        .read_definition_with_topology(&b_descriptor, &request)
        .unwrap()
        .topology()
        .graph()
        .clone();
    let fork_c = publish_signal_edit(&f, &request, &fork_b, None);
    let (a_commit, b_commit) = (at(&commit_a).0, at(&fork_b).0);

    // Undo C -> B -> A (cross-branch), then redo A -> B (non-tip own point) and reopen.
    let at_b = step_to(&f, &request, &fork_c, b_commit).unwrap();
    let at_a = step_to(&f, &request, &at_b, a_commit).unwrap();
    let back_at_b = step_to(&f, &request, &at_a, b_commit).unwrap();
    let expected_b = at(&back_at_b);
    let b_gen = fork_b.basis().signal_basis().observation().generation();
    let c_gen = fork_c.basis().signal_basis().observation().generation();
    assert!(c_gen > b_gen);
    drop((
        base, commit_a, fork_init, fork_b, fork_c, at_b, at_a, back_at_b,
    ));

    let f = f.reopen(&request);
    let reopened = observe_named(&f, &request, "redo-non-tip");
    assert_eq!(at(&reopened), expected_b);
    assert_eq!(
        reopened.basis().signal_basis().observation().generation(),
        b_gen
    );
    f.signal()
        .basis_port()
        .compare_current_exact(reopened.basis().signal_basis())
        .expect("Signal live cell restored to exact non-tip point B, not tip C");
    assert_eq!(
        durable_signal_descriptor(&f, &reopened)
            .generation()
            .ordinal(),
        b_gen.get()
    );
    assert!(!f
        .signal()
        .workspace_port()
        .has_cross_branch_selection(reopened.basis().signal_basis()));
    let fork_d = publish_signal_edit(&f, &request, &reopened, None);
    let d_descriptor = durable_signal_descriptor(&f, &fork_d);
    let d_image = f
        .signal()
        .read_definition_with_topology(&d_descriptor, &request)
        .unwrap()
        .topology()
        .graph()
        .clone();
    assert_eq!(
        d_descriptor.definition(),
        b_descriptor.definition(),
        "Signal serves B, neither ancestor A nor undone tip C"
    );
    assert_eq!(d_image.as_bytes(), b_image.as_bytes());
    assert_eq!(parent(&fork_d), Some(b_commit));
    assert!(fork_d.basis().signal_basis().observation().generation() > c_gen);
    drop((reopened, fork_d));
    f.finish(&request);
}

#[test]
fn cross_fork_undo_succeeds_with_many_unrelated_sibling_and_child_forks() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let base = root(&mut f, &request);
    let commit_a = publish_signal_edit(&f, &request, &base, Some("wide-base"));
    let mid = fork_both_owners(&f, &request, &commit_a, "mid");
    for i in 0..16 {
        let sib = fork_both_owners(&f, &request, &commit_a, &format!("sib-{i}"));
        let _child = fork_both_owners(&f, &request, &sib, &format!("sib-{i}-child"));
    }
    for i in 0..16 {
        let _mid_sib = fork_both_owners(&f, &request, &mid, &format!("mid-sib-{i}"));
    }
    let leaf = fork_both_owners(&f, &request, &mid, "target-leaf");
    let leaf_b = publish_signal_edit(&f, &request, &leaf, Some("wide-leaf"));
    let b_descriptor = durable_signal_descriptor(&f, &leaf_b);
    let _source_advanced =
        publish_signal_edit(&f, &request, &commit_a, Some("wide-main-successor"));
    let (a_commit, b_commit) = (at(&commit_a).0, at(&leaf_b).0);

    // Undo across two fork boundaries (leaf -> mid -> A), then redo to B and reopen.
    let at_a = step_to(&f, &request, &leaf_b, a_commit).unwrap();
    assert_eq!(at(&at_a).0, a_commit);
    assert!(f
        .signal()
        .workspace_port()
        .has_cross_branch_selection(at_a.basis().signal_basis()));
    let back_at_b = step_to(&f, &request, &at_a, b_commit).unwrap();
    assert_eq!(at(&back_at_b).0, b_commit);
    let expected = at(&back_at_b);
    drop((base, commit_a, mid, leaf, leaf_b, at_a, back_at_b));

    let f = f.reopen(&request);
    let reopened_leaf = observe_named(&f, &request, "target-leaf");
    assert_eq!(at(&reopened_leaf), expected);
    assert!(!f
        .signal()
        .workspace_port()
        .has_cross_branch_selection(reopened_leaf.basis().signal_basis()));
    let leaf_c = publish_signal_edit(&f, &request, &reopened_leaf, None);
    let c_descriptor = durable_signal_descriptor(&f, &leaf_c);
    assert_eq!(c_descriptor.definition(), b_descriptor.definition());
    drop((reopened_leaf, leaf_c));
    f.finish(&request);
}
