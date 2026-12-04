use super::*;
use worth_query_execution::court_doors_for_test::domain_computation::application_aftermath::commit_causality::ApplicationCommitCausality;

#[test]
fn ordinary_commit_options_cannot_publish_an_elevation_bound_program() {
    let world = request_world();
    let request = live_scope();
    let principal = world
        .application
        .with_host_advancement(|phase| {
            authenticated_principal(&phase.test_host_request_for_test(), &world, &request)
        })
        .expect("the fixture read owns its installed host call");

    world
        .application
        .with_host_advancement(|phase| {
            let host = phase.test_host_request_for_test();
            let execution = host.borrowed_request_for_test();
            let plans = [
                CommitPlan::ordinary(idempotency(73, 73))
                    .in_advancement(&phase)
                    .retain_output_observation(),
                CommitPlan::ordinary(idempotency(74, 74))
                    .within_request(&phase, &execution)
                    .causality(ApplicationCommitCausality::DryRun)
                    .retain_client_observation()
                    .retain_output_observation(),
                CommitPlan::ordinary(idempotency(75, 75))
                    .within_request(&phase, &execution)
                    .for_output_producer(None)
                    .retain_output_observation(),
            ];
            for plan in plans {
                let program = request_reads(&host, &world, &principal, &request, honest_input())
                    .begin_effect_program()
                    .finish()
                    .expect("the admitted elevation candidate is complete");
                let outcome = world.application.compare_and_commit(
                    program,
                    plan,
                    AllocationPolicy::SystemAllocation,
                );
                let WorthQueryApplicationCommitOutcome::Denied(denial) = outcome else {
                    panic!("ordinary plans must refuse elevation-bound candidates: {outcome:?}");
                };
                assert_eq!(
                    denial.kind(),
                    WorthQueryApplicationCommitDenialKind::ElevationTransitionRequired
                );
            }
        })
        .expect("the cases use a live advancement");
}
