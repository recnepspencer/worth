//! Live authority must restrict the working branch even when its own exact
//! grant and the original evidence still hold on that branch.
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, OnceLock,
};

use worth_foundational::facade::{
    EnvironmentIsolation, ForkPrincipalPolicy, HomeIncarnationDomain, OutboundPosture,
};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_declaration::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_home_integration::{
        create_environment_branch, home_product_branch, install_home_environments,
        EnvironmentGovernance, GovernedEnvironment,
    },
    domain_computation::{
        WorthQueryOperationAuthorizationDenialKind as Kind,
        WorthQueryOperationAuthorizationRefusalKind as Refusal, WorthQueryPrincipalResolutionMode,
    },
    primary_graph::WorthQuerySelectedProductOperation,
    product::WorthQueryProductBranch,
};

use super::capability_elevation::request_transition as elevation;
use super::capability_progression::{
    capability_input, time, CapabilityTouchOperation, IdentityExecutionSchema,
    TouchAccountCapability, World,
};
use super::workflow_approval_revalidation::{durable_approval_basis, revoke_parent};

const ORIGIN: &str = "court-origin";
const WORKING: &str = "court-working";

/// Supply environment placement to the installed execution fixture. World
/// creates and holds both real branches and Query observes their real bases.
#[derive(Debug, Default)]
struct Placement {
    environment: OnceLock<Arc<GovernedEnvironment>>,
    unix_nanos: AtomicU64,
}

impl EnvironmentGovernance for Placement {
    fn environment(&self, branch: &str) -> Option<Arc<GovernedEnvironment>> {
        if branch == WORKING {
            self.environment.get().cloned()
        } else {
            None
        }
    }

    fn clock_unix_nanos(&self, branch: &str) -> Option<u64> {
        let time = self.unix_nanos.load(Ordering::Relaxed);
        (branch == WORKING && time != 0).then_some(time)
    }

    fn admits_program_adoption(&self, _: &str, _: &[u8; 32]) -> bool {
        false
    }

    fn admits_derivation(&self, _: &str, _: &str) -> bool {
        true
    }
}

fn branch(
    world: &World,
    request: &WorthQueryRequestScope,
) -> (WorthQueryProductBranch, Arc<Placement>) {
    let external = world.authenticate("alice", std::time::Duration::from_secs(60), request);
    let runtime = &world.application;
    let placement = Arc::new(Placement::default());
    assert!(install_home_environments(runtime, placement.clone()));
    let branch = runtime
        .with_application_advancement(request, |phase| {
            let execution = phase
                .checked_execution_request_for(runtime.product_runtime())
                .unwrap();
            let root = runtime.product_runtime().root_product_branch();
            let origin =
                create_environment_branch(runtime, &phase, &execution, root, ORIGIN).unwrap();
            let working = create_environment_branch(
                runtime,
                &phase,
                &execution,
                home_product_branch(origin),
                WORKING,
            )
            .unwrap();
            placement
                .environment
                .set(Arc::new(GovernedEnvironment::new(
                    HomeIncarnationDomain::from_entropy([91; 32]).unwrap(),
                    EnvironmentIsolation::sandboxed(OutboundPosture::Captured),
                    Arc::default(),
                    ForkPrincipalPolicy::InheritProdPrincipals,
                    Arc::from([origin]),
                    Arc::<[WorthQueryExternalPrincipalIdentity]>::from([external
                        .identity()
                        .clone()]),
                )))
                .unwrap();
            home_product_branch(working)
        })
        .unwrap();
    (branch, placement)
}

fn authenticate(
    world: &World,
    selected: &WorthQuerySelectedProductOperation<'_, IdentityExecutionSchema>,
    phase: &WorthQueryAdvancementPhase<'_>,
    request: &WorthQueryRequestScope,
) -> super::capability_elevation::approval_transition::Authenticated {
    let external = world.authenticate("alice", std::time::Duration::from_secs(60), request);
    selected
        .resolve_authenticated_principal(
            phase,
            &world.binding,
            &external,
            request,
            WorthQueryPrincipalResolutionMode::Ordinary,
        )
        .unwrap()
}

#[test]
fn workflow_approval_readmission_in_a_fork_checks_the_live_delegation_parent() {
    let world = super::workflow_approval_revalidation::installed_delegated_capability_world();
    world.authorization_time.hold(time(100));
    let request = elevation::live_scope();
    let (branch, _) = branch(&world, &request);
    let runtime = &world.application;
    let (basis, admission) = runtime
        .with_application_advancement(&request, |phase| {
            let selected = runtime.on_branch(branch).select(&phase).unwrap();
            let principal = authenticate(&world, &selected, &phase, &request);
            let schema = runtime.installed_schema();
            let operation = schema
                .installed_operation(CapabilityTouchOperation::reference())
                .unwrap();
            let capability = schema
                .capability(
                    TouchAccountCapability::reference(),
                    CapabilityTouchOperation::reference(),
                )
                .unwrap();
            let access = selected
                .admit_capability_access(
                    &phase,
                    &principal,
                    &capability,
                    capability_input(100),
                    &request,
                )
                .unwrap();
            let admission = runtime
                .authorize_capability_operation(&phase, access, &operation, Default::default())
                .unwrap();
            let execution = phase
                .checked_execution_request_for(runtime.product_runtime())
                .unwrap();
            (durable_approval_basis(&execution, &admission), admission)
        })
        .unwrap();
    let readmit = || {
        runtime
            .with_application_advancement(&request, |phase| {
                let execution = phase
                    .checked_execution_request_for(runtime.product_runtime())
                    .unwrap();
                runtime.readmit_workflow_approval_authority(&execution, &basis, &admission)
            })
            .unwrap()
    };
    readmit().expect("the inherited approval is current");
    runtime
        .with_application_advancement(&request, |phase| revoke_parent(&phase, &world))
        .unwrap();
    assert_eq!(
        readmit().unwrap_err().kind(),
        Kind::Refused(Refusal::ForkCeiling)
    );
}

#[test]
fn elevation_request_in_a_fork_rechecks_its_exact_upper_bound_in_live_production() {
    let world = elevation::request_world();
    let request = elevation::live_scope();
    let (branch, _) = branch(&world, &request);
    let runtime = &world.application;
    let authorize = || {
        runtime
            .with_application_advancement(&request, |phase| {
                authorize_elevation(&world, branch, &phase, &request)
            })
            .unwrap()
    };
    authorize().expect("the exact upper bound is current");
    runtime
        .with_application_advancement(&request, |phase| {
            super::capability_commit_revalidation::revoke_grant(&phase, &world);
        })
        .unwrap();
    let denial = authorize()
        .err()
        .expect("the fork must lose the revoked upper bound");
    assert_eq!(denial.kind(), Kind::Refused(Refusal::ForkCeiling));
}

fn authorize_elevation(
    world: &World,
    branch: WorthQueryProductBranch,
    phase: &WorthQueryAdvancementPhase<'_>,
    request: &WorthQueryRequestScope,
) -> Result<
    worth_query_execution::facade::domain_computation::WorthQueryAdmittedApplicationOperation<
        IdentityExecutionSchema,
        elevation::RequestCapabilityElevationOperation,
        elevation::RequestElevationInput,
        elevation::Account,
    >,
    worth_query_execution::facade::domain_computation::WorthQueryOperationAuthorizationDenial,
> {
    let runtime = &world.application;
    let selected = runtime.on_branch(branch).select(phase).unwrap();
    let principal = authenticate(world, &selected, phase, request);
    let capability = runtime
        .installed_schema()
        .capability(
            elevation::RequestElevationCapability::reference(),
            elevation::RequestCapabilityElevationOperation::reference(),
        )
        .unwrap();
    let access = selected
        .admit_capability_access(
            phase,
            &principal,
            &capability,
            elevation::honest_input(),
            request,
        )
        .expect("request authority is separate from the upper bound");
    runtime.authorize_elevation_request(
        phase,
        access,
        &elevation::request_operation(world),
        Default::default(),
    )
}

#[test]
fn an_elevation_request_can_commit_after_the_fork_clock_passes_its_expiry() {
    let world = elevation::request_world();
    let request = elevation::live_scope();
    let (branch, placement) = branch(&world, &request);
    placement
        .unix_nanos
        .store(100_000_000_000, Ordering::Relaxed);
    // Its trusted window is [100, 105). Only the application clock moves.
    placement
        .unix_nanos
        .store(106_000_000_000, Ordering::Relaxed);
    let runtime = &world.application;
    let program = runtime
        .with_application_advancement(&request, |phase| {
            let admission = authorize_elevation(&world, branch, &phase, &request).unwrap();
            elevation::project_request(&phase, &world, admission)
                .materialize_elevation_request_program()
                .unwrap()
        })
        .unwrap();
    let outcome = runtime.compare_and_commit_governance(program, elevation::idempotency(183, 183));
    assert!(
        matches!(
            outcome,
            elevation::WorthQueryElevationRequestOutcome::Requested(_)
        ),
        "{outcome:?}"
    );
}

#[test]
fn a_frozen_fork_cannot_keep_an_expired_elevation_upper_bound_current() {
    let world = elevation::installed_elevated_capability_world(
        elevation::CapabilityElevationScenario::ExpiringSupport,
    );
    world.authorization_time.hold(time(100));
    let request = elevation::live_scope();
    let (branch, placement) = branch(&world, &request);
    placement
        .unix_nanos
        .store(100_000_000_000, Ordering::Relaxed);
    let authorize = || {
        world
            .application
            .with_application_advancement(&request, |phase| {
                authorize_elevation(&world, branch, &phase, &request)
            })
            .unwrap()
    };
    authorize().expect("the upper bound allows elevation at the origin");
    world.authorization_time.hold(time(103));
    let denial = authorize()
        .err()
        .expect("the upper bound expired at 102 on the Home clock");
    assert!(
        matches!(
            denial.kind(),
            Kind::Refused(Refusal::CapabilityGrantMissing | Refusal::CapabilityExpired)
        ),
        "{denial}"
    );
}
