use std::num::NonZeroUsize;
use worth_execution::{
    CancellationSource, ExecutionRequest, MapKernelStop, SerialRequest, WorkCeilingDenial,
};
use worth_foundational::facade::{
    DeterminismContract, EnvironmentIsolation, ExecutionBudget, ExecutionPosture,
    ExecutionRequestPolicy, ForkPrincipalPolicy, OutboundPosture,
};
use worth_store_application::ApplicationJournalCheckpoints;

use worth_query_host::facade::{
    HomeForkCatalog, HomeForkDenial, HomeForkForker, HomeForkId, HomeForkManifest,
};

fn request(work: Option<u64>) -> SerialRequest {
    SerialRequest::from_policy(
        &ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(NonZeroUsize::MIN, None, work),
        ),
        CancellationSource::new().token(),
        None,
    )
}

fn publish(
    catalog: &HomeForkCatalog,
    execution: &ExecutionRequest<'_, '_>,
    name: &str,
    lease_ends_unix_nanos: Option<u64>,
) -> HomeForkId {
    let fork = catalog
        .declare(
            execution,
            HomeForkManifest {
                name: name.into(),
                domain: HomeForkCatalog::mint_domain().unwrap(),
                isolation: EnvironmentIsolation::sandboxed(OutboundPosture::Captured),
                effects: Default::default(),
                principals: ForkPrincipalPolicy::InheritProdPrincipals,
                branch: format!("fork/{name}"),
                parent: None,
                forker: HomeForkForker::new("issuer".into(), "subject".into()),
                clock_unix_nanos: None,
                lease_ends_unix_nanos,
            },
        )
        .unwrap();
    catalog.pin(execution, fork).unwrap();
    catalog.publish(execution, fork).unwrap();
    fork
}

#[test]
fn expired_fork_candidates_spend_the_page_and_lookahead_budget() {
    let directory = tempfile::tempdir().unwrap();
    let setup = request(None);
    let execution = ExecutionRequest::serial(&setup);
    let (_home, journals) = super::open(directory.path(), &execution);
    let catalog = journals.forks();
    catalog.readmit(&execution).unwrap();
    publish(&catalog, &execution, "a-live", None);
    for name in ["b-elapsed", "c-elapsed", "d-elapsed"] {
        publish(&catalog, &execution, name, Some(1));
    }
    publish(&catalog, &execution, "e-live", None);

    let limit = NonZeroUsize::MIN;
    let budget = request(Some(2));
    let bounded = ExecutionRequest::serial(&budget);
    for after in [None, Some("a-live")] {
        assert!(matches!(
            catalog.active_page(&bounded, after, limit, 1),
            Err(HomeForkDenial::Execution(WorkCeilingDenial::Stopped(
                MapKernelStop::WorkCeiling
            )))
        ));
    }
    let (page, more) = catalog.active_page(&execution, None, limit, 1).unwrap();
    assert_eq!(page[0].manifest.name, "a-live");
    assert!(more);
    let (page, more) = catalog
        .active_page(&execution, Some("a-live"), limit, 1)
        .unwrap();
    assert_eq!(page[0].manifest.name, "e-live");
    assert!(!more);
}

#[test]
fn fork_listing_refuses_when_directory_pins_require_inspection() {
    use worth_runtime_world::facade::RetentionPortDenial;

    let directory = tempfile::tempdir().unwrap();
    let setup = request(None);
    let execution = ExecutionRequest::serial(&setup);
    let (home, journals) = super::open(directory.path(), &execution);
    let catalog = journals.forks();
    catalog.readmit(&execution).unwrap();
    publish(&catalog, &execution, "live", None);
    let page = || catalog.active_page(&execution, None, NonZeroUsize::MIN, 0);
    assert_eq!(page().unwrap().0[0].manifest.name, "live");

    home.physical_serving_for_test()
        .certification_require_serving_inspection();
    assert!(matches!(
        page(),
        Err(HomeForkDenial::Retention(
            RetentionPortDenial::StorageUnavailable
        ))
    ));
}

#[test]
fn the_fork_checkpoint_stays_the_same_size_after_retired_name_churn() {
    let directory = tempfile::tempdir().unwrap();
    let setup = request(None);
    let execution = ExecutionRequest::serial(&setup);
    let (_home, journals) = super::open(directory.path(), &execution);
    let catalog = journals.forks();
    catalog.readmit(&execution).unwrap();
    let live = publish(&catalog, &execution, "live", None);
    let before = journals.capture_forks(&execution).unwrap().as_bytes().len();

    for _ in 0..12 {
        let fork = publish(&catalog, &execution, "reused", None);
        catalog.begin_retirement(&execution, fork).unwrap();
        assert_eq!(
            catalog.finish_retirement(&execution, fork).unwrap(),
            worth_runtime_world::facade::LeaseState::Expired
        );
    }

    assert_eq!(
        journals.capture_forks(&execution).unwrap().as_bytes().len(),
        before
    );
    assert_eq!(catalog.named("live").unwrap().unwrap().id, live);
    assert!(catalog.named("reused").unwrap().is_none());
}
