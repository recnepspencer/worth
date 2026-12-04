use super::{advancement_denial, ExecutionRequest, QueryRequestExecution};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_contracts::facade::WorthQueryAdvancementDenial;

/// The source is always known; bootstrap and owner-only phases cannot lend a
/// Relational request by omitting a comparison.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AdvancementSource {
    Relational(u64),
    ProductOwner(worth_runtime_world::facade::RuntimeWorldOwnerIdentity),
    Bootstrap,
}

/// Runtime custody of an active request, never retained in a product.
pub struct ActiveAdvancement<'scope> {
    pub(super) execution: &'scope QueryRequestExecution<'scope>,
    /// The one trusted admission instant every operation, envelope stage and
    /// commit of this advancement observes; read at most once.
    pub(super) admitted_at: &'scope std::sync::OnceLock<AdmittedAt>,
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
                super::Resource::ForeignAdvancementPhase,
            ) => Ok(Self(())),
            denial => Err(denial),
        }
    }
}

impl From<WorthQueryForeignAdvancementPhase>
    for worth_query_execution_contracts::facade::WorthQueryAdvancementDenial
{
    fn from(_: WorthQueryForeignAdvancementPhase) -> Self {
        Self::Resource(super::Resource::ForeignAdvancementPhase)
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
    pub(super) active: &'scope ActiveAdvancement<'scope>,
    pub(super) source: AdvancementSource,
    pub(super) owner: Option<worth_runtime_world::facade::RuntimeWorldOwnerIdentity>,
}

impl<'scope> WorthQueryAdvancementPhase<'scope> {
    pub(crate) fn world_owner(
        &self,
    ) -> Option<worth_runtime_world::facade::RuntimeWorldOwnerIdentity> {
        self.owner
    }

    /// The advancement's trusted admission instant: the first reading offered
    /// fixes it, and every later caller in this advancement receives the same.
    pub(crate) fn settle_admitted_at(&self, first: impl FnOnce() -> AdmittedAt) -> AdmittedAt {
        *self.active.admitted_at.get_or_init(first)
    }

    fn admitted_request(&self) -> ExecutionRequest<'scope, 'scope> {
        self.active
            .execution
            .execution_request()
            .expect("admitted advancement")
    }
    /// Borrows execution only after the receiving installed runtime accepts custody.
    pub(crate) fn execution_request_for(
        &self,
        runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    ) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryForeignAdvancementPhase> {
        self.request_for_owner(runtime.fields().owner.owner_identity())
    }

    /// Lends the admitted request and preserves the shared advancement refusal.
    pub fn checked_execution_request_for(
        &self,
        runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    ) -> Result<
        ExecutionRequest<'scope, 'scope>,
        worth_query_execution_contracts::facade::WorthQueryAdvancementDenial,
    > {
        self.execution_request_for(runtime).map_err(Into::into)
    }

    /// Checks the receiving runtime and this phase's current interruption state.
    pub fn check_live_for(
        &self,
        runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    ) -> Result<(), worth_query_execution_contracts::facade::WorthQueryAdvancementDenial> {
        self.checked_execution_request_for(runtime)?
            .check_live()
            .map_err(|stop| {
                super::advancement_denial(worth_execution::WorkCeilingDenial::Stopped(stop))
            })
    }

    pub(crate) fn request_for_owner(
        &self,
        owner: worth_runtime_world::facade::RuntimeWorldOwnerIdentity,
    ) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryForeignAdvancementPhase> {
        if self.owner != Some(owner) {
            return Err(WorthQueryForeignAdvancementPhase(()));
        }
        Ok(self.admitted_request())
    }

    pub(crate) fn request_for_source(
        &self,
        source_instance: u64,
    ) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryForeignAdvancementPhase> {
        if self.source != AdvancementSource::Relational(source_instance) {
            return Err(WorthQueryForeignAdvancementPhase(()));
        }
        Ok(self.admitted_request())
    }

    pub(crate) fn request_for_managed(
        &self,
        observation: &crate::domain_computation::managed_run::WorthQueryManagedRelationalObservation,
    ) -> Result<ExecutionRequest<'scope, 'scope>, WorthQueryForeignAdvancementPhase> {
        match observation.owner_identity() {
            Some(owner) => self.request_for_owner(owner),
            None => self.request_for_source(observation.identity().runtime_instance_id()),
        }
    }

    pub(crate) fn with_request_scope<R>(
        &self,
        runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
        scope: &WorthQueryRequestScope,
        body: impl for<'request> FnOnce(WorthQueryAdvancementPhase<'request>) -> R,
    ) -> Result<R, WorthQueryAdvancementDenial> {
        let parent = self.execution_for(runtime)?;
        let execution = parent.descendant(Some(scope));
        execution
            .execution_request()
            .map_err(WorthQueryAdvancementDenial::Resource)?
            .consult()
            .map_err(advancement_denial)?;
        let active = ActiveAdvancement {
            execution: &execution,
            admitted_at: self.active.admitted_at,
        };
        Ok(body(WorthQueryAdvancementPhase {
            active: &active,
            source: self.source,
            owner: self.owner,
        }))
    }

    pub fn complete(self) {}
    pub(crate) fn execution_for(
        &self,
        runtime: &crate::domain_computation::execution_runtime::product_world::WorthQueryProductRuntime,
    ) -> Result<&QueryRequestExecution<'scope>, WorthQueryForeignAdvancementPhase> {
        self.request_for_owner(runtime.fields().owner.owner_identity())?;
        Ok(self.active.execution)
    }
}

impl<'scope> WorthQueryAdvancementPhase<'scope> {
    pub(crate) fn test_host_request(&self) -> super::test_host_policy::TestHostRequest<'scope> {
        super::test_host_policy::TestHostRequest::from_installed(self)
    }

    /// Budget-only fixture controls borrow the existing host request.
    pub fn borrowed_request_for_test(&self) -> ExecutionRequest<'_, '_> {
        self.admitted_request()
    }
}

mod court_doors_for_test;

worth_query_admission::query_denial_report!(WorthQueryForeignAdvancementPhase, _denial => worth_query_admission::query_denial_description!("query.runtime.foreign_advancement_phase", Conflict, "Foreign advancement phase denied."));

impl std::error::Error for WorthQueryForeignAdvancementPhase {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}
