//! Installed operation readmission for transitions that consume an earlier lifecycle receipt.
macro_rules! terminal_admission {
    ($authorize:ident, $with_request:ident,
     $predecessor:ty, $denial:ty, $refuse:ident,
     $draft:ident, $mint:ident, $return_predecessor:ident $(,)?) => {
impl<Schema> WorthQueryPrimaryGraphApplicationRuntime<Schema>
where
    Schema: ApplicationSchema,
{
    pub fn $authorize<Capability, Operation, Input>(
        &self,
        phase: &worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase<'_>,
        approved: $predecessor,
        access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
    ) -> Result<
        WorthQueryAdmittedApplicationOperation<
            Schema,
            Operation,
            Input,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
        $denial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Input: ApplicationCapabilityRequest<Schema, Capability>,
        Input: 'static,
    {
        if let Err(denial) = access.refuse_stale_incarnation(self) {
            return Err($refuse(approved, denial));
        }
        let execution = match worth_query_execution_runtime::facade::request_execution::phase_custody::execution_request_for(phase, &self.runtime.product_runtime) {
            Ok(execution) => execution,
            Err(_) => return Err($refuse(approved, worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial::new(worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind::Refused(AuthorizationRefusal::ForeignPhase), "phase-custody"))),
        };
        self.$with_request(
            &execution,
            approved,
            access,
            operation,
            preconditions,
        )
    }

    pub fn $with_request<Capability, Operation, Input>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        approved: $predecessor,
        access: WorthQueryAdmittedApplicationCapabilityAccess<Schema, Capability, Operation, Input>,
        operation: &WorthQueryInstalledApplicationOperation<Schema, Operation, Input>,
        preconditions: TypedMutationPreconditions<
            Schema,
            Operation,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
    ) -> Result<
        WorthQueryAdmittedApplicationOperation<
            Schema,
            Operation,
            Input,
            <Input as ApplicationCapabilityRequest<Schema, Capability>>::Scope,
        >,
        $denial,
    >
    where
        Operation: ApplicationOperationMarkerIdentity<Schema>,
        Input: ApplicationCapabilityRequest<Schema, Capability>,
        Input: 'static,
    {
        if let Err(denial) = access.refuse_stale_incarnation(self) {
            return Err($refuse(approved, denial));
        }
        let draft = match $draft(self, &approved, &access, operation) {
            Ok(draft) => draft,
            Err(denial) => return Err($refuse(approved, denial)),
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
            Err(denial) => return Err($refuse(approved, denial)),
        };
        admission
            .$mint(execution, draft.bind(approved))
            .map_err(|(denial, binding)| $refuse(binding.$return_predecessor(), denial))
    }
}
    };
}

pub(super) use terminal_admission;
