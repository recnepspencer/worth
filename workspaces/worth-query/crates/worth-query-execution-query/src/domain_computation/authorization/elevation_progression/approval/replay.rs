use worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for;
use crate::domain_computation::authorization::operation_admission::capability_admission::preparation::observation::admitted_access::AdmittedCapabilityAccessRuntimeExt as _;
use super::*;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial;

impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    /// Only returns an exact committed replay. A fresh approval cannot leave
    /// this path as an admitted operation when its original support is stale.
    pub fn replay_elevation_approval_after_fresh_denial<Capability, Operation, Input>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        requested: WorthQueryRequestedElevation,
        access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        WorthQueryElevationApprovalOutcome,
        (
            Option<WorthQueryApplicationIdempotencyResolutionDenial>,
            WorthQueryRequestedElevation,
        ),
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Input: ApplicationCapabilityRequest<Schema, Capability> + Clone + Send + Sync + 'static,
    {
        if let Err(denial) = access.refuse_stale_incarnation(self) {
            return Err((
                Some(WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(denial)),
                requested,
            ));
        }
        let execution = match execution_request_for(phase, &self.runtime.product_runtime) {
            Ok(execution) => execution,
            Err(_) => {
                return Err((
                    Some(
                        WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(
                            WorthQueryOperationAuthorizationDenial::new(
                                WorthQueryOperationAuthorizationDenialKind::Refused(
                                    AuthorizationRefusal::ForeignPhase,
                                ),
                                "phase-custody",
                            ),
                        ),
                    ),
                    requested,
                ));
            }
        };
        self.replay_elevation_approval_after_fresh_denial_with_request(
            &execution,
            requested,
            access,
            operation,
            preconditions,
            idempotency,
        )
    }

    pub fn replay_elevation_approval_after_fresh_denial_with_request<Capability, Operation, Input>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        requested: WorthQueryRequestedElevation,
        access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
        idempotency: WorthQueryApplicationIdempotencyBinding,
    ) -> Result<
        WorthQueryElevationApprovalOutcome,
        (
            Option<WorthQueryApplicationIdempotencyResolutionDenial>,
            WorthQueryRequestedElevation,
        ),
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Input: ApplicationCapabilityRequest<Schema, Capability> + Clone + Send + Sync + 'static,
    {
        if let Err(denial) = access.refuse_stale_incarnation(self) {
            return Err((
                Some(WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(denial)),
                requested,
            ));
        }
        let draft = match bind_approval(execution, self, &requested, &access, operation) {
            Ok(draft) => draft,
            Err(denial) => match denial.kind() {
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Stopped(_) => {
                return Err((
                    Some(
                        WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(
                            denial,
                        ),
                    ),
                    requested,
                ))
                }
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(_) => return Err((None, requested)),
            },
        };
        let admission = match progress_capability_operation(
            execution,
            self,
            access,
            operation,
            preconditions,
            WorthQueryCapabilityOperationProgression::ElevationLifecycle,
        ) {
            Ok(admission) => admission,
            Err(denial) => match denial.kind() {
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Stopped(_) => {
                return Err((
                    Some(
                        WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(
                            denial,
                        ),
                    ),
                    requested,
                ))
                }
                worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(_) => return Err((None, requested)),
            },
        };
        let mut admission = admission
            .bind_elevation_approval(execution, draft.bind(requested))
            .map_err(|(denial, binding)| {
                let cause = match denial.kind() {
                    worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Stopped(_) => Some(WorthQueryApplicationIdempotencyResolutionDenial::from_authorization(denial)),
                    worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(_) => None,
                };
                (cause, binding.into_requested())
            })?;
        match self.resolve_admitted_governance_replay_with_request::<worth_query_execution_attempt::facade::primary_graph::application_attempt::elevation_approval_program::ElevationApproval, _, _, _>(
            execution,
            &mut admission,
            idempotency,
        ) {
            Ok(Some(outcome)) => Ok(outcome),
            Ok(None) => Err((
                None,
                admission
                    .take_elevation_approval_binding()
                    .expect("the replay probe retains its approval binding")
                    .into_requested(),
            )),
            Err((denial, requested)) => Err((Some(denial), requested)),
        }
    }
}
