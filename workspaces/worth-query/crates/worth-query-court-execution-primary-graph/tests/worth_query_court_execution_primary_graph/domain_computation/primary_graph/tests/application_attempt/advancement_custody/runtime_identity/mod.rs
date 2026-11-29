//! A public phase cannot fund another installation's reads or mutation.
use crate::domain_computation::primary_graph::tests::application_attempt::advancement_custody::*;

#[test]
fn foreign_runtime_phase_refuses_query_and_commit_before_source_read() {
    let _observation =
        worth_query_execution::facade::domain_computation::WorthQueryExecutionObservation::install_on_this_thread();
    for placement in [Placement::SERIAL, Placement::parallel(NonZeroUsize::MIN)] {
        let _restore = Restore(place(placement), bound(None));
        let mut control_work = None;
        for foreign in [false, true] {
            let a = installed_authorization_world(true, worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system());
            let b = installed_authorization_world(true, worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system());
            let request = live_scope();
            let a_principal = a
                .application
                .with_host_advancement(|phase| {
                    authenticated_principal(&phase.test_host_request_for_test(), &a, &request)
                })
                .expect("installed host call opens");
            let b_principal = b
                .application
                .with_host_advancement(|phase| {
                    authenticated_principal(&phase.test_host_request_for_test(), &b, &request)
                })
                .expect("installed host call opens");
            let a_account = a
                .application
                .with_host_advancement(|phase| {
                    resolved_account(&phase.test_host_request_for_test(), &a, "open", &request)
                })
                .expect("installed host call opens");
            let b_account = b
                .application
                .with_host_advancement(|phase| {
                    resolved_account(&phase.test_host_request_for_test(), &b, "open", &request)
                })
                .expect("installed host call opens");
            let a_program = a
                .application
                .with_host_advancement(|phase| {
                    admitted_program(&phase, &a, &a_principal, &a_account, &request, "closed")
                })
                .expect("installed host call opens");
            let b_program = b
                .application
                .with_host_advancement(|phase| {
                    admitted_program(&phase, &b, &b_principal, &b_account, &request, "closed")
                })
                .expect("installed host call opens");
            let a_product = a
                .application
                .with_host_advancement(|phase| {
                    a.selected_product(&phase.test_host_request_for_test())
                })
                .expect("installed host call opens");
            let b_product = b
                .application
                .with_host_advancement(|phase| {
                    b.selected_product(&phase.test_host_request_for_test())
                })
                .expect("installed host call opens");
            reports();
            a.application.with_application_advancement(&request, |phase| {
            let before = reads();
            if foreign {
                let denied = b.application.try_reclaim_retired_storage(&phase).unwrap_err();
                assert!(matches!(denied.stop,
                    worth_query_execution::facade::domain_computation::WorthQueryStorageRetentionStop::ForeignPhase(_)));
                assert_eq!(denied.progress,
                    worth_query_execution::facade::domain_computation::WorthQueryStorageRetentionProgress::default());
                assert_eq!(reads(), before, "foreign maintenance cannot contact B");
            }
            let maintenance = a.application.try_reclaim_retired_storage(&phase).unwrap();
            assert!(maintenance.slots_scanned > 0, "same-owner pass reaches actual storage");
            let before = reads();
            if foreign {
            let denial = b_product.require_current_output_settlements(
                &phase,
                std::iter::empty(),
            ).unwrap_err();
            assert_eq!(
                denial.kind(),
                worth_query_execution::facade::domain_computation::WorthQueryOutputDemandDenialKind::ExecutionRequest(Denial::Resource(worth_query_execution::facade::application_contribution::WorthQueryManagedComputationResourceDenial::ForeignAdvancementPhase)),
            );
            assert_eq!(reads(), before, "foreign query cannot reach B's reader");
            }
            a_product.require_current_output_settlements(
                &phase,
                std::iter::empty(),
            ).unwrap();
            assert!(reads() > before, "A's same query door reaches its reader");
            let before = reads();
            if foreign {
            let refused = b.application.compare_and_commit_application_in_advancement(
                &phase, b_program, idempotency(179, 179),
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            );
            let WorthQueryApplicationCommitOutcome::Denied(denial) = refused else {
                panic!("foreign commit must refuse before revalidation");
            };
            assert!(matches!(
                denial.kind(),
                WorthQueryApplicationCommitDenialKind::ExecutionResource {
                    denial: Resource::ForeignAdvancementPhase,
                    partition_identity: None,
                    policy_ancestor: None,
                }
            ));
            assert_eq!(reads(), before, "foreign mutation cannot reach B's reader");
            }
            let admitted = a.application.compare_and_commit_application_in_advancement(
                &phase, a_program, idempotency(178, 178),
                worth_execution::ExecutionAllocationPolicy::SystemAllocation,
            );
            let WorthQueryApplicationCommitOutcome::Committed(_) = &admitted else {
                panic!("the same-installation candidate must commit: {admitted:?}");
            };
            assert!(reads() > before, "A's same commit door reaches its reader");
        }).unwrap();
            let requests = reports();
            assert_eq!(requests.len(), 1, "B never opens or charges a request");

            let charged = requests[0]
                .as_ref()
                .expect("the same-installation advancement completed")
                .charged_work();
            if foreign {
                assert_eq!(
                    Some(charged),
                    control_work,
                    "foreign doors charge no work beside the real same-installation control"
                );
            } else {
                control_work = Some(charged);
            }
        }
    }
}

#[test]
fn mutable_principal_reader_moves_the_installed_source_counter() {
    let _observation =
        worth_query_execution::facade::domain_computation::WorthQueryExecutionObservation::install_on_this_thread();
    let world = installed_authorization_world(
        true,
        worth_query_admission::facade::authenticated_principal::WorthQueryAdmissionClock::system(),
    );
    let request = live_scope();
    let external = world.authenticate("alice", std::time::Duration::from_secs(60), &request);
    let selected = world
        .application
        .with_host_advancement(|phase| world.selected_product(&phase.test_host_request_for_test()))
        .expect("installed host call opens");
    world
        .application
        .with_application_advancement(&request, |_phase| {
            let before = reads();
            selected.resolve_authenticated_principal(
            &_phase, &world.binding, &external, &request,
            worth_query_execution::facade::domain_computation::WorthQueryPrincipalResolutionMode::Ordinary,
        ).unwrap();
            assert_eq!(
                reads(),
                before + 1,
                "principal resolution enters its mutable source door once"
            );
        })
        .unwrap();
    // This lower public read door takes no phase yet; it closes in part two.
    // The assertion pins the observer's actual read boundary, not that carriage.
}
