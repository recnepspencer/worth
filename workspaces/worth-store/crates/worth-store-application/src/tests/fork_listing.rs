use std::num::NonZeroUsize;
use worth_execution::{
    CancellationSource, ExecutionRequest, MapKernelStop, SerialRequest, WorkCeilingDenial,
};
use worth_foundational::facade::{
    DeterminismContract, EnvironmentIsolation, ExecutionBudget, ExecutionPosture,
    ExecutionRequestPolicy, ForkPrincipalPolicy, OutboundPosture,
};

use crate::{HomeForkCatalog, HomeForkDenial, HomeForkForker, HomeForkManifest};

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
) {
    let fork = catalog
        .declare(
            execution,
            HomeForkManifest {
                name: name.into(),
                domain: HomeForkCatalog::mint_domain().unwrap(),
                isolation: EnvironmentIsolation::sandboxed(OutboundPosture::Captured),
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
}

#[test]
fn expired_fork_candidates_spend_the_page_and_lookahead_budget() {
    let directory = tempfile::tempdir().unwrap();
    let setup = request(None);
    let execution = ExecutionRequest::serial(&setup);
    let home = super::lifecycle::open(directory.path(), &execution);
    let catalog = home.forks();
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

#[cfg(feature = "certification-test-authority")]
#[test]
fn fork_listing_refuses_when_directory_pins_require_inspection() {
    use worth_runtime_world::facade::RetentionPortDenial;

    let directory = tempfile::tempdir().unwrap();
    let setup = request(None);
    let execution = ExecutionRequest::serial(&setup);
    let home = super::lifecycle::open(directory.path(), &execution);
    let catalog = home.forks();
    catalog.readmit(&execution).unwrap();
    publish(&catalog, &execution, "live", None);
    let page = || catalog.active_page(&execution, None, NonZeroUsize::MIN, 0);
    assert_eq!(page().unwrap().0[0].manifest.name, "live");

    home.context
        .serving
        .certification_require_serving_inspection();
    assert!(matches!(
        page(),
        Err(HomeForkDenial::Retention(
            RetentionPortDenial::StorageUnavailable
        ))
    ));
}
