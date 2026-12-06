use super::*;
use worth_execution::ExecutionRequest;
use worth_query_execution::facade::application_home_integration::home_world_ports;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestMutationDenial,
    branches::{BranchEntry, BranchName},
    primary_graph::WorthQueryApplicationIdempotencyResolutionDenialKind,
    product::WorthQueryProductBranch,
    WorthQueryApplicationHome,
};
use worth_query_testkit_host::facade::host::test_request_policy::serial_request;

#[test]
fn an_inherited_sibling_receipt_stays_foreign_after_workspace_adoption() {
    with_media("workspace-foreign-receipt", |path| {
        let clock = WorthQueryAdmissionClock::system();
        let home = open_integration_home(path, &clock);
        let sibling = {
            let serving = home.local_session(local_principal(), &clock).unwrap();
            fork(&serving, "sibling")
        };
        let (inherited, original) = {
            let session = home
                .local_session(local_principal(), &clock)
                .unwrap()
                .on_branch(sibling.branch());
            session.run_with_key(direct_input(21), &1).unwrap();
            let Err(RunDenial::RecoveredCommitted(original)) =
                session.run_with_key(direct_input(21), &1)
            else {
                panic!("the sibling recovers its own original receipt");
            };
            (fork(&session, "inherited"), original)
        };
        // The serving reference takes a descendant of the sibling's head.
        // This makes the key visible while the publishing sibling never serves.
        select_ordinary_root(&home, &inherited);
        adopt_from(
            home.local_session(local_principal(), &clock).unwrap(),
            2,
            22,
        );
        let home = if let Some(path) = path {
            close_integration_home(home);
            let home = open_integration_home(Some(path), &clock);
            assert_eq!(
                home.open_disposition(),
                WorthQueryHomeOpenDisposition::Opened
            );
            home
        } else {
            home
        };
        let session = home.local_session(local_principal(), &clock).unwrap();
        let serving = head(&session);
        let retry = session.run_with_key(direct_input(21), &1);
        let Err(RunDenial::Request(denial)) = retry else {
            panic!("the visible sibling key must refuse: {retry:?}");
        };
        let WorthQueryApplicationRequestMutationDenial::Idempotency(denial) = *denial else {
            panic!("expected a refusal from idempotency admission: {denial:?}");
        };
        assert_eq!(
            denial.kind(),
            WorthQueryApplicationIdempotencyResolutionDenialKind::ForeignAdmission
        );
        assert!(matches!(
            session.snapshot_at_original_receipt(&original, NonZeroUsize::new(16).unwrap()),
            Err(WorthQuerySessionHistoricalSnapshotDenial::History(
                WorthQueryApplicationHistorySelectionDenial::CommitUnavailable,
            )),
        ));
        assert_eq!(head(&session), serving);
        assert_eq!(outputs(&session), [22, 101]);
        drop(session);
        close_integration_home(home);
    });
}

fn fork(session: &Session<'_, Program>, name: &str) -> BranchEntry {
    let branches = session.branches();
    let source = branches.observe(session.branch()).unwrap();
    branches
        .create_branch(
            session.branch(),
            &BranchName::new(name).unwrap(),
            source.revision(),
        )
        .unwrap()
}

fn select_ordinary_root(home: &IntegrationHome, inherited: &BranchEntry) {
    let world = home_world_ports(home.runtime().runtime());
    let branches = world.branch_port();
    let observations = world.observation_port();
    let root = observations.observe_root_product_branch().unwrap();
    let selected: WorthQueryProductBranch = inherited.branch();
    let installed = branches
        .installed_product_branch(inherited.name())
        .unwrap()
        .unwrap();
    let candidate = observations
        .observe_product_branch_occurrence(installed.lifecycle_incarnation())
        .unwrap();
    assert_eq!(
        selected.occurrence_ordinal(),
        candidate.lifecycle_incarnation().ordinal()
    );
    let policy = serial_request();
    branches
        .adopt_product_root(&ExecutionRequest::serial(&policy), &root, &candidate)
        .unwrap();
    assert_eq!(home.active_branch(), selected);
}

type IntegrationHome = WorthQueryApplicationHome<schema::Schema, Program>;

fn open_integration_home(path: Option<&Path>, clock: &WorthQueryAdmissionClock) -> IntegrationHome {
    match path {
        Some(path) => IntegrationHome::open_directory(path, config(clock)),
        None => IntegrationHome::open_memory(config(clock)),
    }
    .expect("the integration Home opens")
}

fn close_integration_home(home: IntegrationHome) {
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap_or_else(|denial| panic!("the integration Home closes: {denial:?}"))
        .reclaim();
}
