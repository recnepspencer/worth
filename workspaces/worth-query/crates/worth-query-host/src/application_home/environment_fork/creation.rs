//! Creating a fork: authorize, declare, pin, then branch.

use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest};
use worth_foundational::facade::{EnvironmentIsolation, ForkPrincipalPolicy, OutboundPosture};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    application_home_integration::{
        create_environment_branch, home_branch_observation, home_product_branch,
        home_scoped_effect_permitted,
    },
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
    product::WorthQueryProductBranch,
};
use worth_store_application::{
    HomeForkCatalog, HomeForkEntry, HomeForkForker, HomeForkId, HomeForkManifest,
};

use super::environments::origin_branch;
use super::fork::{Fork, ForkCustody};
use super::maintenance::ForkSettlement;
use super::spec::{ForkOrigin, ForkSpec};
use super::typestate::{ForkPosture, Promotable};
use super::{ForkAbility, ForkDenial};
use crate::program::InstallableProgram;
use crate::session::WorthQueryHostSession;

/// Fork the Session's branch. The work does not grow with the Home.
pub(crate) fn fork_environment<P, Posture>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    spec: ForkSpec<Posture>,
) -> Result<Fork<P, Posture, Promotable>, ForkDenial>
where
    P: InstallableProgram,
    Posture: ForkPosture,
{
    let principal = session.call_principal();
    if principal.confinement().is_some() {
        return Err(ForkDenial::NotForker);
    }
    if principal.is_expired() {
        return Err(ForkDenial::AuthenticationExpired);
    }
    drop(principal);
    let scope = session.fresh_scope();
    let lease = session.open_lease(&scope)?;
    let graph = session.home.graph_runtime();
    let entry = graph.with_funded_application_completion(
        &scope,
        ExecutionAllocationPolicy::Execution(&lease),
        |phase| {
            let execution = phase.checked_execution_request_for(graph.product_runtime())?;
            require_abilities(session, &scope, &phase, &spec)?;
            let settlement =
                ForkSettlement::enter(session.home.environments(), graph, &phase, &execution);
            settlement.settle_interrupted()?;
            let source = match &spec.origin {
                ForkOrigin::LiveHead => session.branch(),
                ForkOrigin::AtTag(tag) => {
                    crate::application_home::branch_catalog::tagged_branch(graph, &execution, tag)
                        .map_err(ForkDenial::Origin)?
                }
            };
            let fork = declare(session, &execution, &spec, source)?;
            match build(&settlement, fork, source) {
                Ok(entry) => Ok(entry),
                Err(cause) => {
                    // Whatever could not be released stays governed and is
                    // settled by the next fork operation or reopening.
                    let _ = settlement.retire(fork);
                    Err(cause)
                }
            }
        },
    )??;
    let custody = ForkCustody::of(&session.home, entry)?;
    let installed_branch = session.home.installed_branch_authorization();
    let installed_fork = session.home.installed_fork_authorization();
    Ok(Fork::from_parts(
        session.home.runtime().clone(),
        session.home.global().cloned(),
        custody,
        installed_branch,
        installed_fork,
    ))
}

fn require_abilities<P: InstallableProgram, Posture>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    scope: &worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    phase: &WorthQueryAdvancementPhase<'_>,
    spec: &ForkSpec<Posture>,
) -> Result<(), ForkDenial> {
    let authorization = session
        .home
        .fork_authorization()
        .ok_or(ForkDenial::AbilityNotDeclared(ForkAbility::ForkEnvironment))?;
    let principal = session.call_principal();
    let request = session.request_as(&principal, scope);
    authorization.require(ForkAbility::ForkEnvironment, &request, phase)?;
    if spec.principals == ForkPrincipalPolicy::ImpersonateInSandbox {
        authorization.require(ForkAbility::ImpersonateInSandbox, &request, phase)?;
    }
    if sends_unscoped(spec.isolation) {
        authorization.require(ForkAbility::LiveOutboundOverride, &request, phase)?;
    }
    let scoped = authorization.scoped_effects();
    for class in spec.effects.classes() {
        if !scoped.governs(class) {
            return Err(ForkDenial::EffectAbilityNotDeclared(class.to_owned()));
        }
        let graph = session.home.graph_runtime();
        if !home_scoped_effect_permitted(graph, scoped, phase, scope, &principal, class) {
            return Err(ForkDenial::EffectAbilityDenied(class.to_owned()));
        }
    }
    super::authorization::install_scoped_effects(session.home.graph_runtime(), &authorization);
    Ok(())
}

/// Whether the fork's own effects reach an external owner whatever their
/// class. A scoped fork's classes need their own abilities instead.
const fn sends_unscoped(isolation: EnvironmentIsolation) -> bool {
    matches!(isolation.outbound(), OutboundPosture::LiveOutboundOverride)
}

/// Record the fork and govern its branches before either exists.
fn declare<P: InstallableProgram, Posture>(
    session: &WorthQueryHostSession<'_, P::Schema, P>,
    execution: &ExecutionRequest<'_, '_>,
    spec: &ForkSpec<Posture>,
    source: WorthQueryProductBranch,
) -> Result<HomeForkId, ForkDenial> {
    let environments = session.home.environments();
    let catalog = environments.catalog();
    let graph = session.home.graph_runtime();
    let origin = home_branch_observation(graph, source).map_err(ForkDenial::BranchObservation)?;
    crate::application_home::branch_catalog::admit_branch_from(graph, execution, &origin)
        .map_err(ForkDenial::Origin)?;
    let parent = environments.fork_of(origin.branch_identity().name().as_str());
    if let Some(parent) = parent {
        super::maintenance::require_active_lease(
            session.home.graph_runtime(),
            &catalog.retention()?,
            &catalog.entry(parent)?,
        )?;
    }
    let now = maintenance_time(session.home.graph_runtime())?;
    let domain = HomeForkCatalog::mint_domain()?;
    let principal = session.call_principal();
    let clock_unix_nanos = spec.clock_frozen_at_origin.then_some(now);
    let lease_ends_unix_nanos = match spec.lease {
        None => None,
        Some(lease) => Some(
            lease
                .ends_after(now)
                .ok_or(ForkDenial::LeaseUnrepresentable)?,
        ),
    };
    let fork = catalog.declare(
        execution,
        HomeForkManifest {
            name: spec.name.clone(),
            domain,
            isolation: spec.isolation,
            effects: spec.effects.clone(),
            principals: spec.principals,
            branch: branch_name(domain),
            parent,
            forker: HomeForkForker::new(
                principal.identity().issuer().to_owned(),
                principal.identity().subject().to_owned(),
            ),
            clock_unix_nanos,
            lease_ends_unix_nanos,
        },
    )?;
    environments.govern(&catalog.entry(fork)?)?;
    Ok(fork)
}

/// A name no other fork of any Home has.
fn branch_name(domain: worth_foundational::facade::HomeIncarnationDomain) -> String {
    use std::fmt::Write;
    let mut name = String::from("environment-");
    for byte in &domain.bytes()[..16] {
        write!(name, "{byte:02x}").expect("writing to a String cannot fail");
    }
    name
}

/// Pin the root, create both branches, and publish the fork.
fn build<S: ApplicationSchema>(
    settlement: &ForkSettlement<'_, S>,
    fork: HomeForkId,
    source: WorthQueryProductBranch,
) -> Result<HomeForkEntry, ForkDenial> {
    let ForkSettlement {
        environments,
        execution,
        ..
    } = settlement;
    let catalog = environments.catalog();
    let branch = catalog.entry(fork)?.manifest.branch.clone();
    catalog.pin(execution, fork)?;
    let created = |source, name: &str| {
        create_environment_branch(settlement.graph, settlement.phase, execution, source, name)
            .map_err(ForkDenial::Branch)
    };
    // The working branch starts from the origin branch, so both start at one
    // commit however the source moves meanwhile.
    let origin_name = origin_branch(&branch);
    let origin = created(source, &origin_name)?;
    environments.note_branch(&origin_name, origin)?;
    let working = created(home_product_branch(origin), &branch)?;
    environments.bind(&branch, working)?;
    catalog.publish(execution, fork)?;
    Ok(catalog.entry(fork)?)
}

/// The Home's own wall clock. A fork's clock never stands in for it.
pub(in crate::application_home) fn maintenance_time<S: ApplicationSchema>(
    graph: &WorthQueryPrimaryGraphApplicationRuntime<S>,
) -> Result<u64, ForkDenial> {
    let now = graph
        .runtime_clock()
        .admission_timestamp()
        .map_err(|_| ForkDenial::ClockUnavailable)?;
    u64::try_from(now.micros_since_unix_epoch)
        .ok()
        .and_then(|micros| micros.checked_mul(1_000))
        .ok_or(ForkDenial::ClockUnavailable)
}
