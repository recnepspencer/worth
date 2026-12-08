//! A scoped fork's admitted classes are part of its declaration: a Directory
//! Home reopened reads back the same scope, and a declaration whose scope
//! contradicts its isolation is never recorded.
use std::num::NonZeroUsize;
use worth_execution::{CancellationSource, ExecutionRequest, SerialRequest};
use worth_foundational::facade::{
    DeterminismContract, EnvironmentIsolation, ExecutionBudget, ExecutionPosture,
    ExecutionRequestPolicy, ForkEffectScope, ForkPrincipalPolicy, OutboundPosture,
};

use worth_query_host::facade::{HomeForkCatalog, HomeForkDenial, HomeForkForker, HomeForkManifest};

fn request() -> SerialRequest {
    SerialRequest::from_policy(
        &ExecutionRequestPolicy::new(
            ExecutionPosture::Serial,
            DeterminismContract::CanonicalBitwise,
            ExecutionBudget::new(NonZeroUsize::MIN, None, None),
        ),
        CancellationSource::new().token(),
        None,
    )
}

fn manifest(name: &str, isolation: EnvironmentIsolation, effects: &[&str]) -> HomeForkManifest {
    HomeForkManifest {
        name: name.into(),
        domain: HomeForkCatalog::mint_domain().unwrap(),
        isolation,
        effects: effects.iter().copied().collect::<ForkEffectScope>(),
        principals: ForkPrincipalPolicy::InheritProdPrincipals,
        branch: format!("fork/{name}"),
        parent: None,
        forker: HomeForkForker::new("issuer".into(), "subject".into()),
        clock_unix_nanos: None,
        lease_ends_unix_nanos: None,
    }
}

#[test]
fn a_scoped_forks_classes_are_read_back_after_its_home_reopens() {
    let directory = tempfile::tempdir().unwrap();
    let setup = request();
    let execution = ExecutionRequest::serial(&setup);
    let (home, journals) = super::open(directory.path(), &execution);
    let catalog = journals.forks();
    catalog.readmit(&execution).unwrap();
    let declared = manifest(
        "preview",
        EnvironmentIsolation::live().scoped(),
        &["notice-b", "notice-a"],
    );
    let fork = catalog.declare(&execution, declared.clone()).unwrap();
    catalog.pin(&execution, fork).unwrap();
    catalog.publish(&execution, fork).unwrap();
    drop(catalog);
    drop(journals);
    assert!(matches!(
        home.close(&execution)
            .unwrap_or_else(|cause| panic!("close: {:?}", cause.reason())),
        worth_store_application::ApplicationHomeCloseOutcome::Closed { .. }
    ));

    let (_home, journals) = super::open(directory.path(), &execution);
    let catalog = journals.forks();
    catalog.readmit(&execution).unwrap();
    let reopened = catalog.entry(fork).unwrap();
    assert_eq!(*reopened.manifest, declared);
    assert_eq!(
        reopened.manifest.isolation.outbound(),
        OutboundPosture::Scoped
    );
    assert_eq!(
        reopened.manifest.effects.classes().collect::<Vec<_>>(),
        ["notice-a", "notice-b"]
    );
}

#[test]
fn a_declaration_whose_scope_contradicts_its_isolation_is_not_recorded() {
    let directory = tempfile::tempdir().unwrap();
    let setup = request();
    let execution = ExecutionRequest::serial(&setup);
    let (_home, journals) = super::open(directory.path(), &execution);
    let catalog = journals.forks();
    catalog.readmit(&execution).unwrap();
    let unscoped = manifest(
        "override",
        EnvironmentIsolation::sandboxed(OutboundPosture::LiveOutboundOverride),
        &["notice-a"],
    );
    assert!(matches!(
        catalog.declare(&execution, unscoped),
        Err(HomeForkDenial::Malformed)
    ));
    assert!(catalog.named("override").unwrap().is_none());
}
