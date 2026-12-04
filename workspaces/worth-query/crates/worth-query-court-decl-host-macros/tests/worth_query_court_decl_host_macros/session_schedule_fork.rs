//! S22: a fork can read its records while its shared Signal clock stays fenced,
//! so a sandbox never fires a recurring rule, on each medium.
use super::*;
use worth_query_host::facade::{
    branches::BranchAuthorization,
    eligibility::WorthQueryEligibilityQuestion,
    forks::{ForkAuthorization, ForkSpec},
    SessionScheduleDenial,
};

/// The fixture's owner forks the Home and governs its branches.
impl InstallableProgram for Program {
    type Schema = Schema;

    fn fork_authorization() -> Option<ForkAuthorization<Schema>> {
        Some(ForkAuthorization::forking(operates()))
    }

    fn branch_authorization() -> Option<BranchAuthorization<Schema>> {
        Some(
            BranchAuthorization::reading(operates())
                .creating(operates())
                .deleting(operates())
                .merging(operates()),
        )
    }
}

fn operates() -> WorthQueryEligibilityQuestion<Schema, Context, FireAuthorization, <RuleIdentityRecord as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("id") }>>::Selector>{
    WorthQueryEligibilityQuestion::new(
        Context,
        ApplicationAbilityRef::<Schema, FireAuthorization, Rule>::from_schema_identifiers(
            "RunFixtureOperations",
            Rule::reference().name(),
        ),
        RuleIdentityRecord::COL.id,
        "hub".to_owned(),
    )
}

#[test]
fn a_fork_cannot_advance_the_shared_signal_clock() {
    use worth_query_host::facade::WorthQueryApplicationHome as ApplicationHome;
    let clock = WorthQueryAdmissionClock::system();
    fenced(
        ApplicationHome::open_memory(config(&clock)).unwrap(),
        &clock,
    );
    let directory = TestDirectory::new("fork-signal");
    let home = ApplicationHome::open_directory(directory.path(), config(&clock));
    fenced(home.expect("the Directory Home opens"), &clock);
}

fn fenced(
    home: worth_query_host::facade::WorthQueryApplicationHome<Schema, Program>,
    clock: &WorthQueryAdmissionClock,
) {
    let production = home.local_session(owner(), clock).unwrap();
    let scope = production.fresh_scope();
    let principal = production.current_principal();
    let sandbox = production
        .branches()
        .fork_environment(ForkSpec::sandbox("signal"))
        .unwrap();
    let fork = sandbox.session(&principal, &scope).unwrap();
    let installed = home.runtime().conditional::<Recurrence>().unwrap();
    let handle = installed.temporal().clock_handle();
    let graph = home.primary_graph();
    graph
        .with_application_advancement(&scope, |phase| {
            let execution = phase
                .checked_execution_request_for(graph.product_runtime())
                .unwrap();
            let selected = graph.on_branch(fork.branch()).select(&phase).unwrap();
            let denial = selected
                .conditional_clock(&execution, handle)
                .err()
                .expect("Signal writes require an isolated basis");
            assert_eq!(
                denial.kind(),
                WorthQueryConditionalClockObservationDenialKind::SharedForkSignalBasis
            );
        })
        .unwrap();
    let attempted = WorthQueryClockCoordinate::from_nanoseconds(35);
    let clock = installed.desktop_clock();
    let before = clock.current_time().nanoseconds();
    let policy = WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap();
    assert!(matches!(
        fork.schedule()
            .catch_up_until::<Recurrence>(clock, attempted, policy),
        Err(SessionScheduleDenial::ForkBranch)
    ));
    assert_eq!(clock.current_time().nanoseconds(), before);
    let now = WorthQueryClockCoordinate::from_nanoseconds(10);
    let report = production
        .schedule()
        .catch_up_until::<Recurrence>(clock, now, policy)
        .unwrap();
    assert_eq!(
        report.fired(),
        1,
        "Production still owns its first scheduled wake"
    );
}
