use crate::domain_computation::primary_graph::tests::application_attempt::product_races::*;
use worth_query_execution::facade::primary_graph::CommitPlan;

#[test]
#[expect(clippy::disallowed_methods, reason = "Client-race court")]
fn concurrent_independent_attempts_preserve_one_product_winner_and_the_exact_loser_posture() {
    {
        let world = installed_authorization_world(true, worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system());
        let request = live_scope();

        let principal = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();
                authenticated_principal(
                    &(host_custody.phase_for_application_for_test(&world.application))
                        .test_host_request_for_test(),
                    &world,
                    &request,
                )
            })
            .expect("the fixture read owns its installed host call");
        let accounts = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();
                [
                    resolved_account(
                        &(host_custody.phase_for_application_for_test(&world.application))
                            .test_host_request_for_test(),
                        &world,
                        "open",
                        &request,
                    ),
                    resolved_account(
                        &(host_custody.phase_for_application_for_test(&world.application))
                            .test_host_request_for_test(),
                        &world,
                        "unrelated",
                        &request,
                    ),
                ]
            })
            .expect("the fixture read owns its installed host call");
        let replacements = ["first-independent", "second-independent"];
        let keys = [idempotency(13, 13), idempotency(14, 14)];
        let selected = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();
                world.selected_product(
                    &(host_custody.phase_for_application_for_test(&world.application))
                        .test_host_request_for_test(),
                )
            })
            .expect("the fixture read owns its installed host call");
        let commit_count = || {
            world
                .application
                .with_host_advancement(|phase| {
                    let host_custody = phase.test_host_request_for_test();
                    (*(*(*world.application.runtime_for_test()).primary_provider_for_test())
                        .graph_for_test())
                    .with_runtime(&host_custody.borrowed_request_for_test(), |runtime| {
                        runtime.history().immutable_commit_count()
                    })
                })
                .expect("the fixture read owns its installed host call")
        };
        let baseline = commit_count();
        let first = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();
                admitted_program(
                    &host_custody.phase_for_application_for_test(&world.application),
                    &world,
                    &principal,
                    &accounts[0],
                    &request,
                    replacements[0],
                )
            })
            .expect("the fixture read owns its installed host call");
        let second = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();
                admitted_program(
                    &host_custody.phase_for_application_for_test(&world.application),
                    &world,
                    &principal,
                    &accounts[1],
                    &request,
                    replacements[1],
                )
            })
            .expect("the fixture read owns its installed host call");
        let (left, right) = std::thread::scope(|scope| {
            let left = scope.spawn(|| {
                world.application.compare_and_commit(
                    first,
                    CommitPlan::ordinary(keys[0]),
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
            });
            let right = scope.spawn(|| {
                world.application.compare_and_commit(
                    second,
                    CommitPlan::ordinary(keys[1]),
                    worth_execution::ExecutionAllocationPolicy::SystemAllocation,
                )
            });
            (left.join().unwrap(), right.join().unwrap())
        });
        if let (
            WorthQueryApplicationCommitOutcome::Committed(left),
            WorthQueryApplicationCommitOutcome::Committed(right),
        ) = (&left, &right)
        {
            assert_ne!(
                left.committed_product_publication(),
                right.committed_product_publication()
            );
            assert_eq!(commit_count(), baseline + 2);
            let current = world
                .application
                .with_host_advancement(|phase| {
                    let host_custody = phase.test_host_request_for_test();
                    world.selected_product(
                        &(host_custody.phase_for_application_for_test(&world.application))
                            .test_host_request_for_test(),
                    )
                })
                .expect("the fixture read owns its installed host call");
            assert!(
                current.product().relational_basis_descriptor() == left.basis_descriptor()
                    || current.product().relational_basis_descriptor() == right.basis_descriptor()
            );
            return;
        }
        let (winner, loser, loser_index) = match (left, right) {
            (WorthQueryApplicationCommitOutcome::Committed(winner), loser) => (winner, loser, 1),
            (loser, WorthQueryApplicationCommitOutcome::Committed(winner)) => (winner, loser, 0),
            pair => {
                panic!("same-head race must produce exactly one performed product: {pair:?}")
            }
        };
        let current = world
            .application
            .with_host_advancement(|phase| {
                let host_custody = phase.test_host_request_for_test();
                world.selected_product(
                    &(host_custody.phase_for_application_for_test(&world.application))
                        .test_host_request_for_test(),
                )
            })
            .expect("the fixture read owns its installed host call");
        assert_ne!(
            current.product().selected_commit(),
            selected.product().selected_commit()
        );
        assert_eq!(
            current.product().relational_basis_descriptor(),
            winner.basis_descriptor()
        );
        match loser {
        WorthQueryApplicationCommitOutcome::ProductStale(stale) => {
            assert_eq!(
                stale.expected_product().selected_commit(),
                selected.product().selected_commit()
            );
            if let Some(observed) = stale.observed_product() {
                assert_eq!(
                    observed.selected_commit(),
                    current.product().selected_commit()
                );
            }
            assert_eq!(
                commit_count(),
                baseline + 1,
                "no-effect loser must leave no lower commit"
            );
            let readmitted = world.application.with_host_advancement(|phase| { let host_custody = phase.test_host_request_for_test(); admitted_program(&host_custody.phase_for_application_for_test(&world.application),
                &world,
                &principal,
                &accounts[loser_index],
                &request,
                replacements[loser_index],
            ) }).expect("the fixture read owns its installed host call");
            let outcome = world
                .application
                .compare_and_commit(
readmitted,
CommitPlan::ordinary(keys[loser_index]),
worth_execution::ExecutionAllocationPolicy::SystemAllocation,
);
            let WorthQueryApplicationCommitOutcome::Committed(fresh) = outcome else {
                panic!("explicit fresh admission must commit the unchanged independent facts: {outcome:?}");
            };
            assert_ne!(
                fresh.committed_product_publication(),
                winner.committed_product_publication()
            );
            let after = world.application.with_host_advancement(|phase| { let host_custody = phase.test_host_request_for_test(); world.selected_product(&(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(), ) }).expect("the fixture read owns its installed host call");
            assert_eq!(
                after.product().relational_basis_descriptor(),
                fresh.basis_descriptor()
            );
            assert_eq!(commit_count(), baseline + 2);
        }
        WorthQueryApplicationCommitOutcome::Denied(denial)
            if denial.kind()
                == worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitDenialKind::ProductBasisStale
                && denial.stage()
                    == worth_query_execution::facade::domain_computation::WorthQueryApplicationCommitDenialStage::InvariantExecution =>
        {
            assert_eq!(
                commit_count(),
                baseline + 1,
                "pre-effect product-basis loser must leave no lower commit"
            );
            let readmitted = world.application.with_host_advancement(|phase| { let host_custody = phase.test_host_request_for_test(); admitted_program(&host_custody.phase_for_application_for_test(&world.application),
                &world,
                &principal,
                &accounts[loser_index],
                &request,
                replacements[loser_index],
            ) }).expect("the fixture read owns its installed host call");
            let outcome = world
                .application
                .compare_and_commit(
readmitted,
CommitPlan::ordinary(keys[loser_index]),
worth_execution::ExecutionAllocationPolicy::SystemAllocation,
);
            let WorthQueryApplicationCommitOutcome::Committed(fresh) = outcome else {
                panic!("fresh admission after pre-effect product staleness must commit: {outcome:?}");
            };
            assert_ne!(
                fresh.committed_product_publication(),
                winner.committed_product_publication()
            );
            assert_eq!(commit_count(), baseline + 2);
        }
        WorthQueryApplicationCommitOutcome::ProductUnpublished(partial) => {
            assert_eq!(
                partial.cause(),
                worth_runtime_world::facade::ProductUnpublishedCause::ProductPublicationLost
            );
            assert_eq!(partial.owner_effect_count(), 1);
            assert_eq!(partial.inspect().unwrap().owner_effect_count(), 1);
            assert_eq!(
                commit_count(),
                baseline + 2,
                "retained loser must represent its actual owner movement"
            );
            let after = world.application.with_host_advancement(|phase| { let host_custody = phase.test_host_request_for_test(); world.selected_product(&(host_custody.phase_for_application_for_test(&world.application)).test_host_request_for_test(), ) }).expect("the fixture read owns its installed host call");
            assert_eq!(
                after.product().selected_commit(),
                current.product().selected_commit(),
                "retained owner effects cannot move product truth"
            );
        }
        other => {
            panic!("race loser must retain exact no-effect or performed-owner evidence: {other:?}")
        }
    }
    }
}
