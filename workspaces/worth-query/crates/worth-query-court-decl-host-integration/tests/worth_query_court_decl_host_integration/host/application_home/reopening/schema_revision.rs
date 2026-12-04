//! A cross-build court using a real Directory Home from the predecessor build.
//!
//! Run this ignored court with WORTH_QUERY_SCHEMA_REVISION_HOME set to a fresh
//! path and WORTH_QUERY_SCHEMA_REVISION_PHASE=write in the revision-4 build.
//! Then run with the same path and phase=read in the revision-5 build.
//! Select this court with nextest's `--run-ignored only -E 'test(schema_revision)'`.
//! The writer is built with the predecessor revision in
//! `schema_layout/provider_aftermath_causality.rs`. The court uses the same
//! production opening path in both builds.
use super::*;
use std::{error::Error, path::PathBuf};
use worth_query_host::facade::primary_graph::{
    WorthQueryPrimaryGraphInstallationDenial, WorthQueryPrimaryGraphInstallationDenialKind,
};

#[test]
#[ignore = "requires a real Directory Home written by the revision-4 build"]
fn older_aspect_revision_refuses_before_native_installation() {
    let path = PathBuf::from(std::env::var_os("WORTH_QUERY_SCHEMA_REVISION_HOME").unwrap());
    let build = ApplicationBuildIdentity::parse(env!("WORTH_IMPLEMENTATION_BUILD_ID")).unwrap();
    let lease = checkpoint_capture::lease(128 * 1024 * 1024);
    let execution = worth_execution::ExecutionRequest::leased(&lease);
    match std::env::var("WORTH_QUERY_SCHEMA_REVISION_PHASE")
        .unwrap()
        .as_str()
    {
        "write" => write_home(path, build, execution),
        "read" => refuse_old_home(path, build, execution),
        phase => panic!("unknown cross-build court phase {phase}"),
    }
}

fn write_home(
    path: PathBuf,
    build: ApplicationBuildIdentity,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) {
    let initialized = Arc::new(AtomicUsize::new(0));
    let request = fixture::request(path, build, initialized.clone(), Arc::default());
    let home = with_bootstrap_advancement_from_request(execution, |phase| {
        request.open_in_advancement(&phase)
    })
    .unwrap()
    .unwrap_or_else(|refused| opening_failed("writer", &refused));
    assert_eq!(initialized.load(Ordering::SeqCst), 1);
    home.close(&execution)
        .unwrap_or_else(|refused| panic!("writer close: {refused:?}"));
}

fn refuse_old_home(
    path: PathBuf,
    build: ApplicationBuildIdentity,
    execution: worth_execution::ExecutionRequest<'_, '_>,
) {
    let initialized = Arc::new(AtomicUsize::new(0));
    let contacts = Arc::new(AtomicUsize::new(0));
    let request = fixture::request(path, build, initialized.clone(), contacts.clone());
    let refused = with_bootstrap_advancement_from_request(execution, |phase| {
        request.open_in_advancement(&phase)
    })
    .unwrap()
    .err()
    .expect("revision-5 open must refuse the revision-4 Home");
    assert_eq!(initialized.load(Ordering::SeqCst), 0);
    assert_eq!(contacts.load(Ordering::SeqCst), 0);
    let error: &(dyn Error + 'static) = &refused;
    let installation = std::iter::successors(Some(error), |cause| (*cause).source())
        .find_map(|cause| cause.downcast_ref::<WorthQueryPrimaryGraphInstallationDenial>())
        .unwrap_or_else(|| panic!("expected the typed installation refusal: {refused:?}"));
    assert_eq!(
        installation.kind(),
        WorthQueryPrimaryGraphInstallationDenialKind::InvalidSchemaMember
    );
    let expected = "entity worth-query-aftermath-causality: aspect aftermath-causality revision 4 stored, 5 installed";
    assert_eq!(installation.subject(), expected);
    let debug = format!("{refused:?}");
    assert!(debug.contains(expected), "{debug}");
    refused
        .close(&execution)
        .unwrap_or_else(|refused| panic!("refusal close: {refused:?}"));
}
