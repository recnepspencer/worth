use crate::domain_computation::primary_graph::application_contribution::request_execution::QueryRequestExecution;
use worth_execution::ExecutionRequest;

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

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryForeignAdvancementPhase, _denial => worth_query_admission::query_denial_description!("query.runtime.foreign_advancement_phase", Conflict, "Foreign advancement phase denied."));

impl std::error::Error for WorthQueryForeignAdvancementPhase {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
