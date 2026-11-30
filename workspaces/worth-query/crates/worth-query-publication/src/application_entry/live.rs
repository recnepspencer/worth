use worth_query_declaration::facade::application_query::{
    ApplicationLiveQueryIntent, ApplicationQueryBinding, ApplicationQueryScopeBinding,
};
use worth_query_declaration::facade::application_schema::ApplicationStructuredValueBinding;
use worth_query_execution::facade::primary_graph::WorthQueryPrincipalResolutionRefusalKind as PrincipalRefusal;
use worth_query_execution::facade::primary_graph::{
    BridgeLiveResumeBasis, WorthQueryApplicationLiveCloseOutcome, WorthQueryApplicationLiveLease,
    WorthQueryApplicationLiveOutcome, WorthQueryApplicationProjection,
    WorthQueryPrimaryGraphApplicationRuntime, WorthQueryPrincipalResolutionDenialKind,
};
use worth_query_installation::facade::ApplicationSchema;

use super::WorthQueryApplicationRequest;

mod limits;
pub use limits::WorthQueryApplicationLiveLimits;

type Binding<Schema, Intent> =
    <Intent as worth_query_declaration::facade::application_query::ApplicationQueryIntent<
        Schema,
    >>::Binding;
type Query<Schema, Intent> = <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::Query;
type Parameters<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ParameterBinding as ApplicationStructuredValueBinding>::Value;
type QueryResult<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ResultBinding as ApplicationStructuredValueBinding>::Value;
type Principal<Schema, Intent> =
    <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::Principal;
type PrincipalIdentity<Schema, Intent> =
    <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity;
type Scope<Schema, Intent> = <<Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding as ApplicationQueryScopeBinding<Schema>>::Scope;
type LiveLease<'application, Schema, Intent> = WorthQueryApplicationLiveLease<
    'application,
    Schema,
    Query<Schema, Intent>,
    Parameters<Schema, Intent>,
    QueryResult<Schema, Intent>,
    Principal<Schema, Intent>,
    PrincipalIdentity<Schema, Intent>,
    Scope<Schema, Intent>,
    <Intent as ApplicationLiveQueryIntent<Schema>>::Target,
    <Intent as ApplicationLiveQueryIntent<Schema>>::LiveCause,
>;

/// Why a live query subscription did not open. `RetainedBasis` means `subscribe` was called
/// on a request pinned to a retained observation.
#[derive(Debug)]
pub enum WorthQueryApplicationLiveOpenRequestDenial {
    ExecutionRequest(
        worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    RetainedBasis,
    /// The runtime custody offered for an owned subscription belongs to
    /// another runtime than the one the subscription opened on.
    ForeignRuntime,
    InputPreparation(
        worth_query_declaration::facade::application_query::ApplicationQueryInputPreparationDenial,
    ),
    BindingInstallation(
        worth_query_installation::facade::WorthQueryApplicationQueryInstallationDenial,
    ),
    CapabilityInstallation(
        worth_query_installation::facade::WorthQueryApplicationCapabilityInstallationDenial,
    ),
    CapabilityAdmission(
        worth_query_execution::facade::primary_graph::WorthQueryOperationAuthorizationDenial,
    ),
    Limit(worth_query_installation::facade::WorthQueryApplicationQueryLimitDenial),
    ProductSelection(
        worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
    ),
    PrincipalResolution(
        worth_query_execution::facade::primary_graph::WorthQueryPrincipalResolutionDenial,
    ),
    ScopeResolution(worth_query_execution::facade::primary_graph::WorthQueryEntityResolutionDenial),
    Controls(worth_query_execution::facade::primary_graph::WorthQueryApplicationLiveControlDenial),
    Open(worth_query_execution::facade::primary_graph::WorthQueryApplicationLiveOpenDenial),
}

/// Why a live subscription could not take its next result. `ForeignApplication` and
/// `ForeignBranch` mean the fresh request came from another runtime or branch.
#[derive(Debug)]
pub enum WorthQueryApplicationLiveNextDenial {
    ExecutionRequest(
        worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial,
    ),
    ForeignApplication,
    ForeignBranch,
    BindingInstallation(
        worth_query_installation::facade::WorthQueryApplicationQueryInstallationDenial,
    ),
    ProductSelection(
        worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial,
    ),
    PrincipalResolution(
        worth_query_execution::facade::primary_graph::WorthQueryPrincipalResolutionDenial,
    ),
}

/// An open live query subscription. `next` takes the next result against a fresh request;
/// `close` ends it.
pub struct WorthQueryApplicationLiveSubscription<'application, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationLiveQueryIntent<Schema>,
    QueryResult<Schema, Intent>: WorthQueryApplicationProjection<Schema, Query<Schema, Intent>>,
{
    application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: worth_query_execution::facade::product::WorthQueryProductBranch,
    lease: LiveLease<'application, Schema, Intent>,
}

impl<'application, Schema, Intent>
    WorthQueryApplicationLiveSubscription<'application, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationLiveQueryIntent<Schema>,
    QueryResult<Schema, Intent>: WorthQueryApplicationProjection<Schema, Query<Schema, Intent>>,
{
    pub fn acknowledged_resume_basis(&self) -> Option<BridgeLiveResumeBasis> {
        self.lease.acknowledged_resume_basis()
    }

    pub fn buffered_cause_count(&self) -> usize {
        self.lease.buffered_cause_count()
    }

    pub(super) const fn new(
        application: &'application WorthQueryPrimaryGraphApplicationRuntime<Schema>,
        branch: worth_query_execution::facade::product::WorthQueryProductBranch,
        lease: LiveLease<'application, Schema, Intent>,
    ) -> Self {
        Self {
            application,
            branch,
            lease,
        }
    }

    pub fn next(
        &mut self,
        fresh_request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        WorthQueryApplicationLiveOutcome<Query<Schema, Intent>, QueryResult<Schema, Intent>>,
        WorthQueryApplicationLiveNextDenial,
    > {
        self.check_request_affinity(fresh_request)?;
        // The subscription's terminal law comes before the open: an interrupted request
        // ends the subscription with its own terminal outcome, and a later call reports
        // `Closed`. Neither check reads.
        if let Some(outcome) = self.lease.observe_interruption(fresh_request.scope) {
            return Ok(outcome);
        }
        let result = self
            .application
            .with_application_advancement(fresh_request.scope, |phase| {
                self.next_admitted_in_advancement(&phase, fresh_request)
            });
        match result {
            Ok(outcome) => outcome,
            Err(cause) => {
                use worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial as Denial;
                match cause {
                    // An interruption that lands between the check above and the open
                    // follows the same terminal law.
                    Denial::Interrupted(_) => {
                        if let Some(outcome) = self.lease.observe_interruption(fresh_request.scope)
                        {
                            return Ok(outcome);
                        }
                    }
                    Denial::Resource(_)
                    | Denial::NestedOpening
                    | Denial::NestedStopped
                    | Denial::Panicked => {}
                }
                Err(WorthQueryApplicationLiveNextDenial::ExecutionRequest(cause))
            }
        }
    }

    /// Advance from the current checkpoint under the caller's funded phase.
    pub fn next_in_advancement(
        &mut self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        fresh_request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        WorthQueryApplicationLiveOutcome<Query<Schema, Intent>, QueryResult<Schema, Intent>>,
        WorthQueryApplicationLiveNextDenial,
    > {
        self.check_request_affinity(fresh_request)?;
        phase
            .checked_execution_request_for(self.application.product_runtime())
            .map_err(WorthQueryApplicationLiveNextDenial::ExecutionRequest)?;
        if let Some(outcome) = self.lease.observe_interruption(fresh_request.scope) {
            return Ok(outcome);
        }
        self.next_admitted_in_advancement(phase, fresh_request)
    }

    fn check_request_affinity(
        &self,
        request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<(), WorthQueryApplicationLiveNextDenial> {
        if !std::ptr::eq(self.application, request.application) {
            return Err(WorthQueryApplicationLiveNextDenial::ForeignApplication);
        }
        if self.branch != request.branch {
            return Err(WorthQueryApplicationLiveNextDenial::ForeignBranch);
        }
        Ok(())
    }

    fn next_admitted_in_advancement(
        &mut self,
        phase: &worth_query_execution::facade::application_contribution::WorthQueryAdvancementPhase<
            '_,
        >,
        fresh_request: &WorthQueryApplicationRequest<'_, '_, '_, Schema>,
    ) -> Result<
        WorthQueryApplicationLiveOutcome<Query<Schema, Intent>, QueryResult<Schema, Intent>>,
        WorthQueryApplicationLiveNextDenial,
    > {
        let binding = self
            .application
            .installed_schema()
            .installed_query_binding::<Binding<Schema, Intent>>()
            .map_err(WorthQueryApplicationLiveNextDenial::BindingInstallation)?;
        use worth_query_execution::facade::primary_graph::WorthQueryProductBranchAdmissionDenial as Selection;
        let selected = match self
            .application
            .on_branch(fresh_request.branch)
            .select(phase)
        {
            Ok(selected) => selected,
            Err(Selection::Stopped(stop)) => return Ok(self.lease.end_with_read_stop(stop)),
            Err(
                cause @ (Selection::Refused(_)
                | Selection::BridgeBasis(_)
                | Selection::Activation(_)),
            ) => {
                return Err(WorthQueryApplicationLiveNextDenial::ProductSelection(cause));
            }
        };
        let principal = match selected.resolve_authenticated_principal(phase,
            binding.principal_binding(),
            fresh_request.principal,
            fresh_request.scope,
            worth_query_execution::facade::primary_graph::WorthQueryPrincipalResolutionMode::Ordinary,
        ) {
            Ok(principal) => principal,
            Err(denial) => match denial.kind() {
                WorthQueryPrincipalResolutionDenialKind::Stopped(stop) => return Ok(self.lease.end_with_read_stop(stop)),
                WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ForeignRuntime)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::StaleInstalledSchema)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::UnknownPrincipal)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::DisabledPrincipal)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::OutsideForkCeiling)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ConfinedPrincipal)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::AmbiguousPrincipal)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::MissingPrincipalTarget)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::AmbiguousPrincipalTarget)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::WrongPrincipalTargetKind)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::StalePrincipalProof) => {
                    return Ok(self.lease.terminate_stale_principal());
                }
                WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::PrimaryGraphNotInstalled)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::BindingNotInstalled)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::BranchMaterializationSuspended)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::IdentityIndexUnavailable)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::CorruptIdentityIndex)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ActiveSnapshotCapacityExhausted{ .. })
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::SnapshotIdentityExhausted)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::RetentionCapacityExhausted)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::RetentionIdentityExhausted) => return Err(WorthQueryApplicationLiveNextDenial::PrincipalResolution(denial)),
                // An expired proof is the caller's stale credential, not a
                // change to what the lease observes: refuse this poll and keep
                // the lease open, so a renewed session's next poll succeeds.
                WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ExpiredAuthentication)
                | WorthQueryPrincipalResolutionDenialKind::Refused(PrincipalRefusal::ForeignPhase) => return Err(WorthQueryApplicationLiveNextDenial::PrincipalResolution(denial)),
            },
        };
        Ok(self.lease.next(phase, &principal, fresh_request.scope))
    }

    pub fn close(self) -> WorthQueryApplicationLiveCloseOutcome {
        self.lease.close()
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryApplicationLiveOpenRequestDenial, "query.request.live_open", "The application live request could not open.",
    match {
        Self::ExecutionRequest(cause) => (from cause),
        Self::CapabilityAdmission(cause) => (from cause),
        Self::ProductSelection(cause) => (from cause),
        Self::PrincipalResolution(cause) => (from cause),
        Self::ScopeResolution(cause) => (from cause),
        Self::Open(cause) => (from cause),
        Self::RetainedBasis | Self::Controls(_) => (InvalidInput),
        Self::ForeignRuntime => (Authorization),
        Self::InputPreparation(cause) => (InvalidInput; cause),
        Self::BindingInstallation(cause) => (Defect; cause),
        Self::Limit(cause) => (Exhausted; cause),
        Self::CapabilityInstallation(cause) => (Defect; cause),
    }
);

worth_query_admission::query_denial_report!(
    WorthQueryApplicationLiveNextDenial, "query.request.live_next", "The application live read could not advance.",
    match {
        Self::ExecutionRequest(cause) => (from cause),
        Self::ProductSelection(cause) => (from cause),
        Self::PrincipalResolution(cause) => (from cause),
        Self::ForeignApplication | Self::ForeignBranch => (Authorization),
        Self::BindingInstallation(cause) => (Defect; cause),
    }
);
