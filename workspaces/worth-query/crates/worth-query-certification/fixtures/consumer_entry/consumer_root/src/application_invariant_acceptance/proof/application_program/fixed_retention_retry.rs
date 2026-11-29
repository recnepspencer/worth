//! A committed occurrence retains its source when the original request stops.
use super::*;
use std::time::Duration;
use worth_query_host::facade::admission::authenticated_principal::{
    WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestScope,
};
use worth_query_host::facade::application_entry::WorthQueryRequiredOutputPreparationDenial;
use worth_query_host::facade::primary_graph::WorthQueryOutputDemandDenialKind;
use worth_query_host::facade::runtime::ExecutionAllocationPolicy;

#[test]
fn fixed_retention_retry_requires_the_original_recorded_commit() {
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
    let original = PlanarSourceAdjustment {
        scope_key: "anchor-a".to_owned(),
        replacement_y: length(2),
    };
    let observation = request
        .query(PlanarRead {
            body_key: original.scope_key.clone(),
        })
        .execute()
        .unwrap()
        .observed_sources()[0]
        .clone();
    let original_key = 10_684u64;
    let wrong_key = 10_685u64;
    let cancellation = WorthQueryCancellationSource::new();
    let stopped = WorthQueryRequestScope::new(
        None,
        cancellation.token(),
        WorthQueryAdmissionClock::system(),
    );
    let stopped_principal = authenticate(&stopped);
    let stopped_request = application.request(&stopped_principal, &stopped);
    let pause = application.pause_after_commit_before_answer_for_test();
    let outcome = std::thread::scope(|threads| {
        let cancel = threads.spawn(move || {
            let reached = pause.wait_until_reached(Duration::from_secs(10));
            cancellation.cancel();
            pause.release();
            reached
        });
        let outcome = stopped_request
            .advanced()
            .mutate(original.clone())
            .expect_source(observation.clone())
            .idempotency(&original_key)
            .execute_performed::<crate::ConsumerProgram, crate::application_program::ConsumerRequiredSharedRoot>(
                application,
                ExecutionAllocationPolicy::SystemAllocation,
            )
            .unwrap_or_else(|cause| panic!("original source admission: {cause:?}"));
        if let WorthQueryApplicationPerformedMutationOutcome::NotPerformed(ref cause) = outcome {
            panic!("the original occurrence did not commit: {cause:?}");
        }
        assert!(
            cancel.join().unwrap(),
            "the original occurrence reached its resolved commit"
        );
        outcome
    });
    let WorthQueryApplicationPerformedMutationOutcome::RequiredOutputDenied(failure) = outcome
    else {
        panic!("cancellation at the resolved commit must refuse retention");
    };
    assert!(matches!(
        failure.denial(),
        WorthQueryRequiredOutputPreparationDenial::DemandExecution(denial)
            if denial.kind() == WorthQueryOutputDemandDenialKind::Cancelled
    ));
    let commit = failure
        .receipt()
        .committed_product_publication()
        .composite_commit()
        .clone();
    let retry = |key| {
        request
            .advanced()
            .mutate(original.clone())
            .expect_source(observation.clone())
            .idempotency(key)
    };
    let (_, failure) = application.runtime().with_application_completion(&scope, |phase| retry(&wrong_key)
        .retry_required_output_retention_in_advancement(&phase, failure, application)).unwrap()
        .err()
        .expect("a different key cannot claim the committed source");
    let original = application.runtime().with_application_completion(&scope, |phase| retry(&original_key)
        .retry_required_output_retention_in_advancement(&phase, failure, application)).unwrap()
        .unwrap_or_else(|(cause, _)| panic!("exact original retention retry: {cause:?}"));
    assert_eq!(
        original
            .receipt()
            .committed_product_publication()
            .composite_commit(),
        &commit
    );
}
