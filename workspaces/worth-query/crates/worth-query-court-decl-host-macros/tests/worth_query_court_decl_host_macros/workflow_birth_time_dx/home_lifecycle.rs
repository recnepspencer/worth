//! A program-typed Home keeps its program type through close refusal and
//! waits out an in-flight owned call when retiring with bounded backoff.
use std::sync::{mpsc, Arc};
use std::time::Duration;

use worth_query_host::{
    facade::{
        runtime::time::ControlledTime, WorthQueryApplicationHomeClosePhase,
        WorthQueryHomeClosePolicyRefused, WorthQueryHomeRetirementStop,
        DEFAULT_HOST_EXECUTION_POLICY,
    },
    Home, HomeCloseRefused,
};

use super::{
    program::{config, owner, BirthProgram},
    signing,
    workflow::{install_vocabulary, resources, RequestWorkflow},
};

pub(crate) fn open_bound_home() -> Home<BirthProgram> {
    let home =
        Home::<BirthProgram>::open_memory(config(Arc::new(ControlledTime::at_unix_secs(42))))
            .expect("open the seeded program");
    assert!(home.retained_workflow_spec::<RequestWorkflow>().is_none());
    let installed = install_vocabulary(home.workflow_installation(resources()));
    let signing = signing::install(home.installed_schema());
    let home = home
        .retain_workflow_spec(installed, signing.signing_owner())
        .unwrap();
    assert!(home.retained_workflow_spec::<RequestWorkflow>().is_some());
    home
}

/// Holds an owned call open on another thread until `release` is sent.
fn hold_owned_call(home: &Home<BirthProgram>) -> (mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let caller = owner(home.installed_schema());
    let owned = home.session(&caller.principal).into_owned();
    let (entered, inside) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        owned
            .with_session(|_| {
                entered.send(()).unwrap();
                released.recv().unwrap();
            })
            .expect("the call starts while the Home is open");
    });
    inside.recv().unwrap();
    (release, holder)
}

#[test]
fn a_refused_program_home_close_resumes_as_the_same_program_home() {
    let home = open_bound_home();
    let caller = owner(home.installed_schema());
    assert_eq!(
        home.active_branch(),
        home.session(&caller.principal).branch(),
        "the Home's active branch is the branch its sessions target",
    );
    let (release, holder) = hold_owned_call(&home);
    let Err(WorthQueryHomeClosePolicyRefused::Close(refused)) =
        home.close_with(DEFAULT_HOST_EXECUTION_POLICY)
    else {
        panic!("an in-flight owned call must refuse close");
    };
    let refused: HomeCloseRefused<BirthProgram> = refused;
    assert_eq!(
        refused.phase(),
        WorthQueryApplicationHomeClosePhase::QueryAdmission
    );
    let home: Home<BirthProgram> = refused.resume().expect("pre-seal custody resumes");
    assert!(
        home.retained_workflow_spec::<RequestWorkflow>().is_some(),
        "the resumed Home keeps its program type and retained workflow",
    );
    release.send(()).unwrap();
    holder.join().unwrap();
    let closed = home.close_with(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
    closed.reclaim();
}

#[test]
fn retirement_backoff_waits_out_an_in_flight_call_and_stops_at_its_timeout() {
    let home = open_bound_home();
    let (release, holder) = hold_owned_call(&home);
    let refused = home
        .retire_with_backoff(DEFAULT_HOST_EXECUTION_POLICY, Duration::from_millis(30))
        .expect_err("a call held past the timeout keeps the Home");
    assert!(matches!(
        refused.cause(),
        WorthQueryHomeRetirementStop::Close { .. }
    ));

    let releaser = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(40));
        release.send(()).unwrap();
    });
    refused
        .retry_with_backoff(DEFAULT_HOST_EXECUTION_POLICY, Duration::from_secs(10))
        .expect("retirement completes once the call returns");
    releaser.join().unwrap();
    holder.join().unwrap();
}

#[test]
fn retirement_backoff_with_an_unbounded_timeout_retires_without_overflow() {
    open_bound_home()
        .retire_with_backoff(DEFAULT_HOST_EXECUTION_POLICY, Duration::MAX)
        .expect("an idle Home retires under an unbounded timeout");
}
