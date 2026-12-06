use super::*;
use worth_execution::ExecutionRequest;
use worth_query_execution::facade::application_home_integration::home_world_ports;
use worth_query_host::facade::{
    application_entry::WorthQueryApplicationRequestMutationDenial,
    branches::{BranchEntry, BranchName},
    primary_graph::{
        WorthQueryApplicationIdempotencyResolutionDenial,
        WorthQueryApplicationIdempotencyResolutionDenialKind,
    },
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
            let batch = publish(session.batch(), 7, (SHARED, Some(21)), Some(101));
            assert!(matches!(batch, Outcome::Committed(_)), "{batch:?}");
            (fork(&session, "inherited"), original)
        };
        // The serving reference takes a descendant of the sibling's head.
        // This makes the key visible while the publishing sibling never serves.
        let sibling_reader = home
            .local_session(local_principal(), &clock)
            .unwrap()
            .on_branch(inherited.branch());
        assert_foreign_receipt(&sibling_reader, &original);
        drop(sibling_reader);
        select_ordinary_root(&home, &inherited);
        let owner = home
            .local_session(local_principal(), &clock)
            .unwrap()
            .into_owned();
        let gesture = owner.begin_gesture("Retry inherited change").unwrap();
        gesture.with_session(|session| assert_foreign_receipt(session, &original));
        gesture
            .cancel()
            .unwrap_or_else(|(_, cause)| panic!("{cause:?}"));
        drop(owner);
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
        assert_foreign_receipt(&session, &original);
        assert_eq!(head(&session), serving);
        assert_eq!(outputs(&session), [22, 101]);
        drop(session);
        close_integration_home(home);
    });
}

fn assert_foreign_receipt(session: &Session<'_, Program>, original: &Original) {
    let before = head(session);
    let (batch, work) = session
        .with_work_ledger()
        .record(|session| try_publish(session.batch(), 7, (SHARED, Some(21)), Some(101)));
    let batch = batch.expect_err("a visible batch receipt from a foreign publication must refuse");
    let denial = std::iter::successors(Some(batch.cause() as &dyn std::error::Error), |cause| {
        cause.source()
    })
    .find_map(|cause| cause.downcast_ref::<WorthQueryApplicationIdempotencyResolutionDenial>())
    .unwrap_or_else(|| panic!("expected a refusal from batch idempotency admission: {batch:?}"));
    assert_eq!(
        denial.kind(),
        WorthQueryApplicationIdempotencyResolutionDenialKind::ForeignAdmission
    );
    assert_eq!(work.producer_evals::<Producer>(), 0);
    assert_eq!(head(session), before);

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
        session.snapshot_at_original_receipt(original, NonZeroUsize::new(16).unwrap()),
        Err(WorthQuerySessionHistoricalSnapshotDenial::History(
            WorthQueryApplicationHistorySelectionDenial::CommitUnavailable,
        )),
    ));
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
