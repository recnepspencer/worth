//! The program-typed Home binds real workflow vocabulary and retains scoped close custody.
use std::sync::Arc;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryAdmissionClock, WorthQueryCancellationSource, WorthQueryRequestInterruption,
            WorthQueryRequestScope,
        },
        runtime::time::ControlledTime,
        WorthQueryHomeClosePolicyRefused, DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home,
};

use super::{
    program::{config, BirthProgram},
    signing,
    workflow::{install_vocabulary, resources, RequestWorkflow},
};

#[test]
fn program_home_attaches_workflow_and_retries_cancelled_close() {
    let home =
        Home::<BirthProgram>::open_memory(config(Arc::new(ControlledTime::at_unix_secs(42))))
            .expect("open the seeded program");
    assert!(home.workflow_vocabulary::<RequestWorkflow>().is_none());

    let installed = install_vocabulary(home.workflow_installation(resources()));
    let signing = signing::install(home.installed_schema());
    let home = home
        .retain_workflow_spec(installed, signing.signing_owner())
        .unwrap();
    assert!(home.workflow_vocabulary::<RequestWorkflow>().is_some());

    let clock = WorthQueryAdmissionClock::system();
    let stop = WorthQueryCancellationSource::new();
    stop.cancel();
    let scope = WorthQueryRequestScope::new(None, stop.token(), clock.clone());
    let Err(WorthQueryHomeClosePolicyRefused::Interrupted {
        owner: home,
        cause: WorthQueryRequestInterruption::Cancelled,
    }) = home.close_with_policy_in_scope(DEFAULT_HOST_EXECUTION_POLICY, &scope)
    else {
        panic!("cancelled close must return program-typed Home custody");
    };
    assert!(home.workflow_vocabulary::<RequestWorkflow>().is_some());

    let scope =
        WorthQueryRequestScope::new(None, WorthQueryCancellationSource::new().token(), clock);
    let closed = home
        .close_with_policy_in_scope(DEFAULT_HOST_EXECUTION_POLICY, &scope)
        .unwrap();
    assert!(closed.is_closed());
    closed.reclaim();
}
