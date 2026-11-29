//! Alternate-row selector capability & alias-shift mutation contract for watch-entity courts.

use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{
    application_capability::*,
    application_operation::*,
    application_program::*,
    application_schema::{fragment::Registration, *},
    worth_query_capability, worth_query_operation, worth_query_operation_reads,
    worth_query_operation_writes, worth_query_portable_type, worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::{
    CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
    WorthQueryInvariantMutationTarget, WorthQueryOperationDurableCapability,
};
use worth_query_host::facade::shared_access::{ScopeAccess, ScopeGrantAction, ScopeGrantPurpose};

use super::capabilities::{
    build_capability_contract, text, ProjectCapabilityInputBinding, SharedAccessContext,
    SharedPrincipalBinding,
};
use super::mutations::{ProjectFieldScope, U64ResultBinding, UnitDenialBinding};
use super::schema::{
    ExternalMapping, GrantModeField, Principal, Project, ProjectAliasField, ProjectKeyField,
    ProjectVersionField, SharedProjectSchema,
};

worth_query_capability!(pub WatchProjectByAliasCapability in SharedProjectSchema);
worth_query_operation!(
    pub WatchProjectByAliasOperation for SharedProjectSchema,
    input ProjectCapabilityInputBinding
);
worth_query_operation_reads!(WatchProjectByAliasOperation => [
    ProjectKeyField,
    ProjectVersionField
]);

impl ApplicationCapabilityRequest<SharedProjectSchema, WatchProjectByAliasCapability> for String {
    type Scope = Project;
    type Context = SharedAccessContext;

    fn capability_request(
        &self,
    ) -> Result<
        ApplicationCapabilityRequestProjection<SharedProjectSchema, Project, SharedAccessContext>,
        ApplicationCapabilityRequestProjectionDenial,
    > {
        Ok(ApplicationCapabilityRequestProjection::new(
            ApplicationCapabilityEntitySelector::new(
                select_field::<_, _, _, String, _, _>(
                    super::schema::SharedModel,
                    Project,
                    super::schema::ProjectStateAspect,
                    "ProjectAlias",
                ),
                text(self),
            )
            .unwrap(),
            worth_query_host::facade::shared_access::scope_grant_value(ScopeGrantAction::Access),
            worth_query_host::facade::shared_access::scope_grant_value(ScopeGrantPurpose::Shared),
            ApplicationCapabilityRequestContext::new(SharedAccessContext::reference()),
        )
        .field(worth_query_host::facade::shared_access::scope_grant_value(
            ScopeAccess::ReadAndWatch,
        )))
    }
}

impl Registration<SharedProjectSchema> for WatchProjectByAliasOperation {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema
            .operation(
                Self::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .operation_projection_work_budget(Self::reference(), 64)
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(
                    super::schema::SharedModel,
                    Project,
                    super::schema::ProjectStateAspect,
                    "ProjectKey",
                ),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(
                    super::schema::SharedModel,
                    Project,
                    super::schema::ProjectStateAspect,
                    "ProjectVersion",
                ),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(
                    super::schema::SharedModel,
                    Project,
                    super::schema::ProjectStateAspect,
                    "ProjectAlias",
                ),
            ))
    }
}

impl Registration<SharedProjectSchema> for WatchProjectByAliasCapability {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema.capability(build_capability_contract(
            WatchProjectByAliasCapability::reference(),
            WatchProjectByAliasOperation::reference(),
            select_field::<_, _, _, <GrantModeField as RecordSelection>::Value, _, _>(
                super::schema::SharedModel,
                super::schema::ProjectGrant,
                super::schema::ProjectGrantAspect,
                "GrantMode",
            ),
            vec![worth_query_host::facade::shared_access::scope_grant_value(
                ScopeAccess::ReadAndWatch,
            )],
        )))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SetProjectAliasInput {
    pub project_key: String,
    pub next_alias: String,
}
worth_query_portable_type!(SetProjectAliasInput => "worth.query.court.shared_access.set_alias_input.v1");
worth_query_structured_value_binding!(pub SetProjectAliasInputBinding for SetProjectAliasInput {
    identity: "worth.query.court.shared_access.set_alias_input_binding.v1"
});
worth_query_operation!(pub SetProjectAlias for SharedProjectSchema, input SetProjectAliasInputBinding);
worth_query_operation_reads!(SetProjectAlias => [ProjectKeyField]);
worth_query_operation_writes!(SetProjectAlias => [ProjectAliasField]);

pub struct SetProjectAliasBinding;
impl ApplicationMutationAdmissionBinding<SharedProjectSchema> for SetProjectAliasBinding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<SharedProjectSchema> for SetProjectAliasBinding {
    type Input = SetProjectAliasInput;
    type InputBinding = SetProjectAliasInputBinding;
    type Result = u64;
    type ResultBinding = U64ResultBinding;
    type IdempotencyKey = u64;
    type Operation = SetProjectAlias;
    type Decision = WorthQueryInvariantMutationTarget<SharedProjectSchema, Project>;
    type Denial = ();
    type DenialBinding = UnitDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = ProjectFieldScope;
    type PrincipalBinding = SharedPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "worth.query.court.shared_access.set_alias.v1";
    const HANDLER_IDENTITY: &'static str = "worth.query.court.shared_access.set_alias_handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "worth.query.court.shared_access.set_alias_cmd.v1";
    fn scope_field() -> ProjectKeyField {
        select_field::<_, _, _, String, _, _>(
            super::schema::SharedModel,
            Project,
            super::schema::ProjectStateAspect,
            "ProjectKey",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        SharedProjectSchema,
        SharedPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        SharedPrincipalBinding::reference()
    }
}

#[derive(Clone, Debug)]
pub struct SetProjectAliasIntent(pub SetProjectAliasInput);
impl ApplicationMutationIntent<SharedProjectSchema> for SetProjectAliasIntent {
    type Binding = SetProjectAliasBinding;
    fn input(&self) -> &SetProjectAliasInput {
        &self.0
    }
    fn scope_binding(&self) -> ProjectFieldScope {
        ProjectFieldScope::new(
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                Project,
                super::schema::ProjectStateAspect,
                "ProjectKey",
            ),
            self.0.project_key.clone(),
        )
    }
}

pub struct AliasCompletion;
impl ApplicationActionDelivery<SharedProjectSchema, SetProjectAliasBinding> for AliasCompletion {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "worth.query.court.shared_access.alias_completion.v1";
}

impl Registration<SharedProjectSchema> for SetProjectAlias {
    fn register(
        s: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(s.operation(
            Self::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(Self::reference(), 64)
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                Project,
                super::schema::ProjectStateAspect,
                "ProjectKey",
            ),
        )
        .operation_read_field(
            Self::reference(),
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                Project,
                super::schema::ProjectStateAspect,
                "ProjectAlias",
            ),
        )
        .operation_write(
            Self::reference(),
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                Project,
                super::schema::ProjectStateAspect,
                "ProjectAlias",
            ),
        ))
    }
}

impl Registration<SharedProjectSchema> for SetProjectAliasBinding {
    fn register(
        s: ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<SharedProjectSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(s.application_mutation_binding::<Self>())
    }
}

pub struct SetProjectAliasHandler;
impl OperationHandler<SharedProjectSchema, SetProjectAliasBinding> for SetProjectAliasHandler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &SetProjectAliasInput,
        reader: &mut DecisionReader<'_, '_, '_, SharedProjectSchema, SetProjectAliasBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<SharedProjectSchema, Project>, HandlerFailure<()>>
    {
        let project = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                Project,
                super::schema::ProjectStateAspect,
                "ProjectKey",
            ),
            input.project_key.clone(),
        ) {
            Ok(p) => p,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        if let Err(cause) = reader.field(
            &project,
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                Project,
                super::schema::ProjectStateAspect,
                "ProjectAlias",
            ),
        ) {
            return Err(HandlerFailure::Execution(cause));
        }
        match reader.mutation_target(&project) {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &SetProjectAliasInput,
        target: WorthQueryInvariantMutationTarget<SharedProjectSchema, Project>,
        writer: &mut CandidateWriter<'_, SharedProjectSchema, SetProjectAliasBinding>,
    ) -> Result<u64, HandlerFailure<()>> {
        let entity = match writer.projected_entity(&target) {
            Ok(e) => e,
            Err(c) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(c))),
        };
        match writer.write_field(
            &entity,
            select_field::<_, _, _, String, _, _>(
                super::schema::SharedModel,
                Project,
                super::schema::ProjectStateAspect,
                "ProjectAlias",
            ),
            input.next_alias.clone(),
        ) {
            Ok(()) => Ok(1),
            Err(c) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(c))),
        }
    }
}
