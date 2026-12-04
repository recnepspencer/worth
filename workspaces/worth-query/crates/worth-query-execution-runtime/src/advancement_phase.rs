use crate::domain_computation::primary_graph::application_contribution::request_execution::{
    advancement_denial, QueryRequestExecution,
};
use worth_execution::ExecutionRequest;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;

/// The source is always known; bootstrap and owner-only phases cannot lend a
/// Relational request by omitting a comparison.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AdvancementSource {
    Relational(u64),
    ProductOwner(worth_runtime_world::facade::RuntimeWorldOwnerIdentity),
    Bootstrap,
}

/// Runtime custody of an active request, never retained in a product.
pub(crate) struct ActiveAdvancement<'scope> {
    pub(crate) execution: &'scope QueryRequestExecution<'scope>,
    /// The one trusted admission instant every operation, envelope stage and
    /// commit of this advancement observes; read at most once.
    pub(crate) admitted_at: &'scope std::sync::OnceLock<AdmittedAt>,
}

pub(crate) type AdmittedAt = Result<
    worth_foundational::facade::CanonicalTimestamp,
    worth_query_execution_contracts::facade::runtime_time::WorthQueryRuntimeTimeDenial,
>;

/// The receiving installed runtime differs from the one that lent the phase.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct WorthQueryForeignAdvancementPhase(());

impl TryFrom<worth_query_execution_contracts::facade::WorthQueryAdvancementDenial>
    for WorthQueryForeignAdvancementPhase
{
    type Error = worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;

    fn try_from(denial: Self::Error) -> Result<Self, Self::Error> {
        match denial {
            worth_query_execution_contracts::facade::WorthQueryAdvancementDenial::Resource(
                worth_query_execution_contracts::facade::WorthQueryManagedComputationResourceDenial::ForeignAdvancementPhase,
            ) => Ok(Self(())),
            denial => Err(denial),
        }
    }
}

impl From<WorthQueryForeignAdvancementPhase>
    for worth_query_execution_contracts::facade::WorthQueryAdvancementDenial
{
    fn from(_: WorthQueryForeignAdvancementPhase) -> Self {
        Self::Resource(worth_query_execution_contracts::facade::WorthQueryManagedComputationResourceDenial::ForeignAdvancementPhase)
    }
}

/// A phase borrows custody during one higher-ranked callback.
/// Completion consumes it; neither a caller nor a product can manufacture it.
///
/// A callback cannot return its phase.
///
/// A paused slot outside the callback cannot retain a phase.
///
/// A host-held product cannot contain borrowed execution custody.
///
/// Completion consumes custody, so another use of the phase is forbidden.
pub struct WorthQueryAdvancementPhase<'scope> {
    pub(crate) active: &'scope ActiveAdvancement<'scope>,
    pub(crate) source: AdvancementSource,
    pub(crate) owner: Option<worth_runtime_world::facade::RuntimeWorldOwnerIdentity>,
}

impl<'scope> WorthQueryAdvancementPhase<'scope> {
    fn admitted_request(&self) -> ExecutionRequest<'scope, 'scope> {
        self.active
            .execution
            .execution_request()
            .expect("admitted advancement")
    }

    /// Lends the admitted request and preserves the shared advancement refusal.
    pub fn checked_execution_request_for(
        &self,
        runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    ) -> Result<
        ExecutionRequest<'scope, 'scope>,
        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    > {
        execution_request_for(self, runtime).map_err(Into::into)
    }

    /// Checks the receiving runtime and this phase's current interruption state.
    pub fn check_live_for(
        &self,
        runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    ) -> Result<(), worth_query_execution_contracts::facade::WorthQueryAdvancementDenial> {
        self.checked_execution_request_for(runtime)?
            .check_live()
            .map_err(|stop| advancement_denial(worth_execution::WorkCeilingDenial::Stopped(stop)))
    }

    pub(crate) fn request_for_managed(
        &self,
        observation: &crate::domain_computation::managed_run::WorthQueryManagedRelationalObservation,
    ) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryForeignAdvancementPhase> {
        match observation.owner_identity() {
            Some(owner) => request_for_owner(self, owner),
            None => request_for_source(self, observation.identity().runtime_instance_id()),
        }
    }

    pub fn complete(self) {}
}

impl<'scope> WorthQueryAdvancementPhase<'scope> {
    fn test_host_request(&self) -> crate::domain_computation::primary_graph::application_contribution::request_execution::TestHostRequest<'scope>{
        crate::domain_computation::primary_graph::application_contribution::request_execution::TestHostRequest::from_installed(self)
    }

    /// Budget-only fixture controls borrow the existing host request.
    pub fn borrowed_request_for_test(&self) -> ExecutionRequest<'_, '_> {
        self.admitted_request()
    }
}

pub fn world_owner<'scope>(
    phase: &WorthQueryAdvancementPhase<'scope>,
) -> Option<worth_runtime_world::facade::RuntimeWorldOwnerIdentity> {
    phase.owner
}

/// The advancement's trusted admission instant: the first reading offered
/// fixes it, and every later caller in this advancement receives the same.
pub fn settle_admitted_at<'scope>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    first: impl FnOnce() -> AdmittedAt,
) -> AdmittedAt {
    *phase.active.admitted_at.get_or_init(first)
}

/// Borrows execution only after the receiving installed runtime accepts custody.
pub fn execution_request_for<'scope>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryForeignAdvancementPhase> {
    request_for_owner(phase, runtime.fields().owner.owner_identity())
}

pub fn request_for_owner<'scope>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    owner: worth_runtime_world::facade::RuntimeWorldOwnerIdentity,
) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryForeignAdvancementPhase> {
    if phase.owner != Some(owner) {
        return Err(WorthQueryForeignAdvancementPhase(()));
    }
    Ok(phase.admitted_request())
}

pub fn request_for_source<'scope>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    source_instance: u64,
) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryForeignAdvancementPhase> {
    if phase.source != AdvancementSource::Relational(source_instance) {
        return Err(WorthQueryForeignAdvancementPhase(()));
    }
    Ok(phase.admitted_request())
}

pub fn with_request_scope<'scope, R>(
    phase: &WorthQueryAdvancementPhase<'scope>,
    runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    scope: &WorthQueryRequestScope,
    body: impl for<'request> FnOnce(WorthQueryAdvancementPhase<'request>) -> R,
) -> Result<R, WorthQueryAdvancementDenial> {
    let parent = execution_for(phase, runtime)?;
    let execution = parent.descendant(Some(scope));
    execution
        .execution_request()
        .map_err(WorthQueryAdvancementDenial::Resource)?
        .consult()
        .map_err(advancement_denial)?;
    let active = ActiveAdvancement {
        execution: &execution,
        admitted_at: phase.active.admitted_at,
    };
    Ok(body(WorthQueryAdvancementPhase {
        active: &active,
        source: phase.source,
        owner: phase.owner,
    }))
}

pub fn execution_for<'phase, 'scope>(
    phase: &'phase WorthQueryAdvancementPhase<'scope>,
    runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
) -> Result<&'phase QueryRequestExecution<'scope>, WorthQueryForeignAdvancementPhase> {
    request_for_owner(phase, runtime.fields().owner.owner_identity())?;
    Ok(phase.active.execution)
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryForeignAdvancementPhase, _denial => worth_query_admission::query_denial_description!("query.runtime.foreign_advancement_phase", Conflict, "Foreign advancement phase denied."));

impl std::error::Error for WorthQueryForeignAdvancementPhase {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
