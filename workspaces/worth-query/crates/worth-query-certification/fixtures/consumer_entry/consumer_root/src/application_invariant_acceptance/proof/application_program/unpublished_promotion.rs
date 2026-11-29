//! Original source custody survives cancellation between Native and World.
use super::*;
use std::time::Duration;
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::application_entry::{
    WorthQueryApplicationDiscoveredMutationOutcome, WorthQueryProgramSourceRecoveryProgress,
};
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;

macro_rules! promotion_court {
    ($test:ident, $outcome:ident, $root:ty, $execute:ident, $recover:ident, $promote:ident $(, $controls:expr)?) => {
        #[test]
        fn $test() {
            let world = installation::install(&crate::installed_schema());
            let application = &world.application;
            let adapter = authentication::admit(application.installed_schema());
            let scope = authentication::request_scope();
            let authenticate = |scope: &WorthQueryRequestScope| {
                authentication::block_on(adapter.authenticate(
                    authentication::LocalCredential::issued_for_model_owner(),
                    scope,
                ))
                .unwrap()
            };
            let principal = authenticate(&scope);
            let request = application.request(&principal, &scope);
            let original_head = request
                .retain_current_read()
                .unwrap()
                .selected_commit()
                .clone();
            let input = PlanarSourceAdjustment {
                scope_key: "anchor-a".to_owned(),
                replacement_y: length(2),
            };
            let source = request
                .query(PlanarRead {
                    body_key: input.scope_key.clone(),
                })
                .execute()
                .unwrap()
                .observed_sources()[0]
                .clone();
            let key = 10_682u64;
            let wrong_key = 10_683u64;
            let cancellation = WorthQueryCancellationSource::new();
            let stopped = WorthQueryRequestScope::new(
                None,
                cancellation.token(),
                WorthQueryAdmissionClock::system(),
            );
            let stopped_principal = authenticate(&stopped);
            let stopped_request = application.request(&stopped_principal, &stopped);
            let pause = application
                .world_operation_control_for_test()
                .pause_before_product_compare_for_test(NonZeroUsize::MIN);
            let outcome = std::thread::scope(|threads| {
                let cancel = threads.spawn(move || {
                    assert!(pause.wait_until_reached(Duration::from_secs(10)));
                    cancellation.cancel();
                    pause.release();
                });
                let outcome = stopped_request
                    .advanced()
                    .mutate(input.clone())
                    .expect_source(source.clone())
                    .idempotency(&key)
                    .$execute::<crate::ConsumerProgram, $root>(
                        application,
                        ExecutionAllocationPolicy::SystemAllocation,
                    );
                let outcome = outcome.unwrap_or_else(|cause| panic!("source admission: {cause:?}"));
                if let $outcome::NotPerformed(ref cause) = outcome {
                    panic!("the original occurrence did not reach World comparison: {cause:?}");
                }
                cancel.join().unwrap();
                outcome
            });
            let $outcome::ProductUnpublished(mut partial) = outcome else {
                panic!("the original Native occurrence must reach the unpublished World boundary");
            };
            assert_eq!(
                request.retain_current_read().unwrap().selected_commit(),
                &original_head
            );
            let original = || {
                request
                    .advanced()
                    .mutate(input.clone())
                    .expect_source(source.clone())
                    .idempotency(&key)
            };
            let wrong = application.runtime().with_application_completion(&scope, |phase| {
                request
                    .advanced()
                    .mutate(input.clone())
                    .expect_source(source.clone())
                    .idempotency(&wrong_key)
                    .$recover(&phase, &mut partial, application)
            }).unwrap();
            assert!(wrong.is_err(), "a different key cannot advance the original Native source");
            assert_eq!(
                request.retain_current_read().unwrap().selected_commit(),
                &original_head
            );
            assert_eq!(
                application.runtime().with_application_completion(&scope, |phase|
                    original().$recover(&phase, &mut partial, application)
                ).unwrap().unwrap(),
                WorthQueryProgramSourceRecoveryProgress::Performed
            );
            let adopted = request
                .retain_current_read()
                .unwrap()
                .selected_commit()
                .clone();
            assert_ne!(adopted, original_head);
            let (_, mut partial) = application.runtime().with_application_completion(&scope, |phase| request
                .advanced()
                .mutate(input.clone())
                .expect_source(source.clone())
                .idempotency(&wrong_key)
                .$promote(&phase, partial, application $(, $controls)?)
                ).unwrap()
                .err()
                .expect("a different key must refuse and return the original source");
            // Each original writer can report its own retained cancellation once.
            // The three discovered rows have at most two writers apiece plus
            // the source writer itself.
            let mut retained_stops = 0;
            let _promoted = loop {
                match application.runtime().with_application_completion(&scope, |phase|
                    original().$promote(&phase, partial, application $(, $controls)?)
                ).unwrap() {
                    Ok(promoted) => break promoted,
                    Err((
                        worth_query_host::facade::application_entry::WorthQueryApplicationRecoveryRequestDenial::Idempotency(cause),
                        returned,
                    )) if cause.kind() == worth_query_host::facade::primary_graph::WorthQueryApplicationIdempotencyResolutionDenialKind::ExecutionDenied(Err(
                        worth_query_host::facade::primary_graph::WorthQueryProviderSessionControlStopKind::Cancelled,
                    )) => {
                        retained_stops += 1;
                        assert!(retained_stops <= 7, "each original writer reports at most one stop");
                        partial = returned;
                    }
                    Err((cause, _)) => panic!("the recorded original must promote: {cause:?}"),
                }
            };
            assert_eq!(
                request.retain_current_read().unwrap().selected_commit(),
                &adopted
            );
        }
    };
}

promotion_court!(
    fixed_original_publication_promotes_only_for_its_key,
    WorthQueryApplicationPerformedMutationOutcome,
    crate::application_program::ConsumerRequiredSharedRoot,
    execute_performed,
    recover_unpublished_required_in_advancement,
    promote_recovered_required_outputs_in_advancement
);
promotion_court!(
    discovered_original_publication_promotes_only_for_its_key,
    WorthQueryApplicationDiscoveredMutationOutcome,
    crate::ConsumerDiscoveredProgramRoot,
    execute_performed_discovered,
    recover_unpublished_discovered_in_program_in_advancement,
    promote_recovered_discovered_outputs_in_advancement,
    WorthQueryOutputDemandControls::default()
);
