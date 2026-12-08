//! A branch-local principal status write invalidates the next ordinary action.
use super::legacy::{self, LegacyProgram, LegacyRuntime, LegacySchema, Registry, SetStatus};
use super::program::{identity, LocalProcess, StockAudience, BOSS};
use std::time::Duration;
use worth_query_decl::facade::authentication::WorthQueryPrincipalMappingStatus;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    primary_graph::WorthQueryApplicationPrincipalKey, WorthQueryApplicationHome,
    WorthQueryHomeConfig, WorthQueryRefusalCategory, WorthQueryUserFacingRefusal,
};

#[test]
fn a_warm_session_refuses_the_first_write_after_its_branch_account_is_disabled() {
    let clock = WorthQueryAdmissionClock::system();
    let build = ApplicationBuildIdentity::parse("5e1f0e1f-0000-4000-8000-5e1f0e1f0000").unwrap();
    let config = WorthQueryHomeConfig::new(build, (LegacyRuntime::new(),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, schema| {
            legacy::seed(graph, schema)?;
            let registry = schema.principal_binding(Registry::reference()).unwrap();
            for (subject, clerk) in [("alice", 2), ("first", 3), ("second", 4)] {
                graph.bind_principal(
                    &registry,
                    WorthQueryApplicationPrincipalKey::new(subject).unwrap(),
                    clerk,
                    identity(subject),
                    WorthQueryPrincipalMappingStatus::Enabled,
                )?;
            }
            Ok(())
        });
    let home = WorthQueryApplicationHome::<LegacySchema, LegacyProgram>::open_memory(config)
        .expect("branch registry Home opens");
    let session = |subject| {
        let scope = WorthQueryRequestScope::new(
            None,
            WorthQueryCancellationSource::new().token(),
            clock.clone(),
        );
        let principal = WorthQueryLocalProcessPrincipal::new(
            identity(subject),
            StockAudience,
            LocalProcess,
            Duration::from_secs(600),
        )
        .unwrap()
        .admit(home.runtime().installed_schema(), clock.clone())
        .unwrap()
        .authenticate_local(&scope)
        .unwrap();
        home.session(principal)
    };
    let disable = |subject| SetStatus {
        account: identity(subject),
    };
    let alice = session("alice");
    let before = home.committed_basis_version();
    alice
        .dry_run(disable("first"))
        .expect("Alice admits a candidate before the registry changes");
    alice
        .dry_run(disable("first"))
        .expect("Alice can repeat preparation on the warm session");
    assert_eq!(home.committed_basis_version(), before);
    session(BOSS.0)
        .run(disable("alice"))
        .expect("a second session disables Alice");
    let head = home.committed_basis_version();
    let refused = alice.run(disable("second")).expect_err("Alice is disabled");
    assert_eq!(
        refused.refusal_category(),
        WorthQueryRefusalCategory::PermissionDenied
    );
    assert_eq!(home.committed_basis_version(), head);
}
