//! Signal-changing steps select the same immutable point live and on reopen.
use super::super::owner_evidence::mixed_definition;
use super::*;

mod cross_fork;
mod replay;

#[test]
fn signal_only_and_mixed_steps_restore_their_selected_points_on_reopen() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    for mixed in [false, true] {
        let mut f = if mixed {
            Fixture::bridge_journal(&request)
        } else {
            Fixture::journal(&request)
        };
        let base = root(&mut f, &request);
        let signal_generation = |head: &ProductBranchObservation| {
            head.basis().signal_basis().observation().generation().get()
        };
        let native_target = |head: &ProductBranchObservation| {
            head.basis()
                .relational_basis()
                .descriptor()
                .reference()
                .target()
                .clone()
        };
        let (old_signal, old_native) = (signal_generation(&base), native_target(&base));
        let token = RuntimeWorldCancellationSource::new().token();
        let port = f.world.publication_port();
        let outcome = if mixed {
            let prepared = mixed_definition::prepare(&f, &request, &base, "next");
            mixed_definition::publish(&port, &request, prepared, &token)
        } else {
            let WorldOpenAttemptOutcome::Opened(opened) = port
                .prepare_query_publication_with_signal(
                    &request,
                    base.clone(),
                    f.recorder.program_source(&base),
                    None,
                    &token,
                    None,
                )
                .unwrap()
                .advance(&request)
            else {
                panic!("Signal open")
            };
            let prepared = opened.prepare_signal(&f.native, &request, None).unwrap();
            port.execute_durable_with_signal(request, prepared, &mut (), &token, |_| Ok(()))
        };
        let WorldDurablePublicationOutcome::Performed(done) = outcome else {
            panic!("Signal-changing publication: {outcome:?}");
        };
        drop(done.consume());
        let tip = head(&f);
        let (tip_signal, tip_native) = (signal_generation(&tip), native_target(&tip));
        assert_ne!(old_signal, tip_signal);
        assert_eq!(old_native != tip_native, mixed);
        let (base_commit, tip_commit) = (at(&base).0, at(&tip).0);
        let undone = step_to(&f, &request, &tip, base_commit).unwrap();
        assert_eq!(signal_generation(&undone), old_signal);
        owners_agree(&f, &undone);
        drop((base, tip, undone));
        let f = f.reopen(&request);
        let reopened = head(&f);
        assert_eq!(
            (at(&reopened).0, signal_generation(&reopened)),
            (base_commit, old_signal)
        );
        owners_agree(&f, &reopened);
        let redone = step_to(&f, &request, &reopened, tip_commit).unwrap();
        assert_eq!(signal_generation(&redone), tip_signal);
        owners_agree(&f, &redone);
        drop((reopened, redone));
        let f = f.reopen(&request);
        let reopened = head(&f);
        assert_eq!(
            (at(&reopened).0, signal_generation(&reopened)),
            (tip_commit, tip_signal)
        );
        owners_agree(&f, &reopened);
        drop(reopened);
        f.finish(&request);
    }
}

#[test]
fn a_fresh_signal_edit_can_commit_after_undo_and_cold_readmission() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let publish = |f: &Fixture, from: &ProductBranchObservation| {
        let token = RuntimeWorldCancellationSource::new().token();
        let port = f.world.publication_port();
        let WorldOpenAttemptOutcome::Opened(opened) = port
            .prepare_query_publication_with_signal(
                &request,
                from.clone(),
                f.recorder.program_source(from),
                None,
                &token,
                None,
            )
            .unwrap()
            .advance(&request)
        else {
            panic!("Signal open")
        };
        let prepared = opened.prepare_signal(&f.native, &request, None).unwrap();
        let outcome = port.execute_durable_with_signal(request, prepared, &mut (), &token, |tx| {
            tx.emit_event(());
            Ok(())
        });
        let WorldDurablePublicationOutcome::Performed(done) = outcome else {
            panic!("Signal edit from the selected point: {outcome:?}");
        };
        drop(done.consume());
        head(f)
    };
    for reopen in [false, true] {
        let mut f = Fixture::journal(&request);
        let base_commit = at(&root(&mut f, &request)).0;
        let tip = publish(&f, &head(&f));
        let prior_generation = tip.basis().signal_basis().observation().generation();
        let undone = step_to(&f, &request, &tip, base_commit).unwrap();
        assert_eq!(at(&undone).0, base_commit);
        drop((tip, undone));
        let f = if reopen { f.reopen(&request) } else { f };
        let edited = publish(&f, &head(&f));
        assert_eq!(parent(&edited), Some(base_commit));
        assert!(edited.basis().signal_basis().observation().generation() > prior_generation);
        let selected = at(&edited);
        drop(edited);
        let f = f.reopen(&request);
        assert_eq!(at(&head(&f)), selected);
        f.finish(&request);
    }
}

fn publish_signal_on(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    from: &ProductBranchObservation,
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
    let outcome = port.execute_durable_with_signal(*request, prepared, &mut (), &token, |tx| {
        tx.emit_event(());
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

fn fork_both_owners(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    source: &ProductBranchObservation,
    name: &str,
) -> ProductBranchObservation {
    let intent = ProductBranchCreationIntent::from_source(
        name,
        ProductBranchCreationPlans::new(
            RelationalBranchCreationPlan::ForkExact {
                target: worth_relational::facade::history::BranchId(format!("{name}-native")),
            },
            SignalBranchCreationPlan::fork_exact_named(format!("{name}-signal")).unwrap(),
        ),
    )
    .unwrap();
    let outcome = f
        .world
        .branch_port()
        .create_home_product_branch(
            request,
            RuntimeWorldHomeBranchCreationRequest::new(
                source.clone(),
                f.recorder.program_source(source),
                intent,
            ),
            &RuntimeWorldCancellationSource::new().token(),
        )
        .unwrap();
    match outcome {
        RuntimeWorldBranchCreationOutcome::Performed(branch) => branch,
        other => panic!("fork {name}: {other:?}"),
    }
}

fn observe_named(
    f: &Fixture,
    request: &ExecutionRequest<'_, '_>,
    name: &str,
) -> ProductBranchObservation {
    let installed = f
        .world
        .observation_port()
        .installed_product_branches(request)
        .unwrap();
    let branch = installed
        .branches()
        .iter()
        .find(|branch| branch.branch_identity().name().as_str() == name)
        .unwrap();
    f.world
        .observation_port()
        .observe_product_branch(branch.branch_identity())
        .unwrap()
}

#[test]
fn forking_exact_signal_from_a_rewound_head_reopens_and_advances_monotonically() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let base = root(&mut f, &request);
    let gen1 = publish_signal_on(&f, &request, &base);
    let gen2 = publish_signal_on(&f, &request, &gen1);
    assert_eq!(
        gen1.basis().signal_basis().observation().generation().get(),
        1
    );
    assert_eq!(
        gen2.basis().signal_basis().observation().generation().get(),
        2
    );

    let rewound = step_to(&f, &request, &gen2, at(&gen1).0).unwrap();
    assert_eq!(
        rewound
            .basis()
            .signal_basis()
            .observation()
            .generation()
            .get(),
        1
    );
    let forked = fork_both_owners(&f, &request, &rewound, "from-rewound");
    let main_at = at(&rewound);
    let fork_at = at(&forked);
    drop((base, gen1, gen2, rewound, forked));

    let f = f.reopen(&request);
    let reopened_main = head(&f);
    let reopened_fork = observe_named(&f, &request, "from-rewound");
    assert_eq!(at(&reopened_main), main_at);
    assert_eq!(
        reopened_main
            .basis()
            .signal_basis()
            .observation()
            .generation()
            .get(),
        1
    );
    assert_eq!(at(&reopened_fork), fork_at);
    assert_eq!(
        reopened_fork
            .basis()
            .signal_basis()
            .observation()
            .generation()
            .get(),
        0
    );

    let main_next = publish_signal_on(&f, &request, &reopened_main);
    let fork_next = publish_signal_on(&f, &request, &reopened_fork);
    assert!(
        main_next
            .basis()
            .signal_basis()
            .observation()
            .generation()
            .get()
            > 2
    );
    assert_eq!(
        fork_next
            .basis()
            .signal_basis()
            .observation()
            .generation()
            .get(),
        1
    );
    let (main_final, fork_final) = (at(&main_next), at(&fork_next));
    drop((reopened_main, reopened_fork, main_next, fork_next));

    let f = f.reopen(&request);
    assert_eq!(at(&head(&f)), main_final);
    assert_eq!(at(&observe_named(&f, &request, "from-rewound")), fork_final);
    f.finish(&request);
}

#[test]
fn advancing_signal_on_the_source_branch_does_not_block_undo_on_an_independent_durable_fork() {
    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let mut f = Fixture::journal(&request);
    let base = root(&mut f, &request);
    let commit_a = publish_signal_on(&f, &request, &base);
    let fork_b = fork_both_owners(&f, &request, &commit_a, "independent");
    let fork_signal_branch = fork_b.basis().signal_basis().branch_id();
    let source_advanced = publish_signal_on(&f, &request, &commit_a);
    let (a_commit, b_commit, base_commit) = (at(&commit_a).0, at(&fork_b).0, at(&base).0);

    let fork_at_a = step_to(&f, &request, &fork_b, a_commit).unwrap();
    assert_eq!(at(&fork_at_a).0, a_commit);
    assert_eq!(
        fork_at_a.basis().signal_basis().branch_id(),
        fork_signal_branch
    );
    owners_agree(&f, &source_advanced);
    let expected_fork = at(&fork_at_a);
    let expected_main = at(&source_advanced);
    drop((base, commit_a, fork_b, source_advanced, fork_at_a));

    let f = f.reopen(&request);
    let reopened_main = head(&f);
    let reopened_fork = observe_named(&f, &request, "independent");
    assert_eq!(at(&reopened_main), expected_main);
    assert_eq!(at(&reopened_fork), expected_fork);

    // Undo even further back to base (pre-fork), redo back to B, then undo to A and edit both.
    let fork_at_base = step_to(&f, &request, &reopened_fork, base_commit).unwrap();
    assert_eq!(at(&fork_at_base).0, base_commit);
    let fork_redone = step_to(&f, &request, &fork_at_base, b_commit).unwrap();
    assert_eq!(at(&fork_redone).0, b_commit);
    let fork_rewound = step_to(&f, &request, &fork_redone, a_commit).unwrap();
    let fork_edited = publish_signal_on(&f, &request, &fork_rewound);
    assert_eq!(parent(&fork_edited), Some(a_commit));
    assert_eq!(
        fork_edited.basis().signal_basis().branch_id(),
        fork_signal_branch
    );
    assert!(
        fork_edited
            .basis()
            .signal_basis()
            .observation()
            .generation()
            .get()
            > 0
    );
    let main_edited = publish_signal_on(&f, &request, &reopened_main);
    assert!(
        main_edited
            .basis()
            .signal_basis()
            .observation()
            .generation()
            .get()
            > reopened_main
                .basis()
                .signal_basis()
                .observation()
                .generation()
                .get()
    );
    let (main_final, fork_final) = (at(&main_edited), at(&fork_edited));
    drop((
        reopened_main,
        reopened_fork,
        fork_at_base,
        fork_redone,
        fork_rewound,
        fork_edited,
        main_edited,
    ));

    let f = f.reopen(&request);
    assert_eq!(at(&head(&f)), main_final);
    assert_eq!(at(&observe_named(&f, &request, "independent")), fork_final);
    f.finish(&request);
}
