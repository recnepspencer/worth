//! Independent operation admission through the caller's original Native loan.
use super::validation::{denial, validate_conventional_preflight, ConventionalPreflightEntrance};
use crate::domain_computation::authorization::admission::operation_observation::ObservedConventionalOperationRuntimeExt as _;
use crate::domain_computation::authorization::WorthQueryRetainedAuthorizationDecisionFacts;
use crate::domain_computation::primary_graph::{
    WorthQueryApplicationEntityIdentity, WorthQueryAuthenticatedPrincipal,
    WorthQueryPrimaryGraphApplicationRuntime,
};
use crate::domain_computation::provider_session::WorthQueryGraphWorkSessionIdentity;
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_contracts::facade::{
    WorthQueryOperationAuthorizationDenialKind as Kind,
    WorthQueryOperationAuthorizationRefusalKind as Refusal,
};
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial as Denial;
use worth_query_installation::facade::{ApplicationSchema, InstalledOperationView};
use worth_relational::facade::{runtime::RelationalRuntime, snapshots::SnapshotHandle};

type Observe<'a> = dyn Fn(
        &worth_execution::ExecutionRequest<'_, '_>,
        &RelationalRuntime,
        SnapshotHandle,
        InstalledOperationView<'_>,
    ) -> Result<WorthQueryRetainedAuthorizationDecisionFacts, Denial>
    + 'a;

/// This owner alone constructs the callback. It holds genuine issued C inputs,
/// not the outer operation's grant, and cannot acquire a Native transport.
pub struct BorrowedReadOperationAdmission<'a> {
    observe: Box<Observe<'a>>,
    pub session: WorthQueryGraphWorkSessionIdentity,
    pub principal: worth_relational::facade::identity::EntityId,
    pub scope: worth_relational::facade::identity::EntityId,
}
impl<'a> BorrowedReadOperationAdmission<'a> {
    pub fn new<S, P, I, E>(
        runtime: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
        principal: &'a WorthQueryAuthenticatedPrincipal<S, P, I>,
        scope: &'a WorthQueryApplicationEntityIdentity<S, E>,
        request: &'a WorthQueryRequestScope,
        session: WorthQueryGraphWorkSessionIdentity,
    ) -> Self
    where
        S: ApplicationSchema,
    {
        Self {
            session,
            principal: principal.principal_entity_id(),
            scope: scope.entity_id(),
            observe: Box::new(move |execution, native, snapshot, operation| {
                let result = (|| {
                    validate_conventional_preflight(
                        runtime,
                        principal,
                        scope,
                        operation,
                        request,
                        ConventionalPreflightEntrance::BorrowedRead,
                    )?;
                    runtime
                        .observe_current_operation_borrowed(
                            execution, principal, scope, operation, session, native, snapshot,
                        )?
                        .retain_for(operation)
                })();
                result.map_err(|cause: Denial| {
                    if cause.kind() == Kind::Refused(Refusal::CapabilityAuthorizationMissing) {
                        cause
                    } else {
                        denial(
                            cause.kind(),
                            format!("{}: {}", operation.operation(), cause.subject()),
                        )
                    }
                })
            }),
        }
    }
    pub fn observe(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        native: &RelationalRuntime,
        snapshot: SnapshotHandle,
        operation: InstalledOperationView<'_>,
    ) -> Result<WorthQueryRetainedAuthorizationDecisionFacts, Denial> {
        // The common preflight checks this read's own requirements, never an outer grant.
        (self.observe)(execution, native, snapshot, operation)
    }
}
