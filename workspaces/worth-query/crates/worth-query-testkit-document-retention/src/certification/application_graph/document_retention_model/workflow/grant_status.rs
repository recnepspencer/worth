//! An ordinary, owner-published grant change for workflow wait-currentness courts.

use super::operation_authorization;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_host::facade::{
    declaration::{
        application_operation::{
            ApplicationMutationBinding, ApplicationMutationFieldScope, ApplicationMutationIntent,
            NoApplicationMutationOutputs, NoApplicationMutationSource,
        },
        application_schema::{
            ApplicationPrincipalBindingRef, ApplicationSchemaDeclarationBuilder, EqualityPredicate,
            NoApplicationUnit, ReadOnly, U64ApplicationValueBinding,
        },
    },
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
        WorthQueryInvariantMutationTarget,
    },
    worth_query_operation, worth_query_operation_reads, worth_query_operation_writes,
    worth_query_portable_type, worth_query_structured_value_binding,
};

pub use super::super::schema::{
    DocumentPrincipalBinding, DocumentRetentionSchema, ExternalMapping, Principal,
};
pub use super::declaration::{
    WorkflowAuthoringGrant, WorkflowAuthoringGrantFacts, WorkflowGrantIdentityField,
    WorkflowGrantStatusField,
};

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct WorkflowGrantStatusInput {
    pub grant_identity: String,
    pub status: String,
}

worth_query_portable_type!(WorkflowGrantStatusInput => "worth.query.certification.workflow-grant-status-input.v1");
worth_query_structured_value_binding!(pub WorkflowGrantStatusInputBinding for WorkflowGrantStatusInput {
    identity: "worth.query.certification.workflow-grant-status-input.v1"
});
worth_query_operation!(pub WorkflowGrantStatusOperation for DocumentRetentionSchema, input WorkflowGrantStatusInputBinding;
    writes [WorkflowGrantStatusField]
);

#[derive(Clone, Debug)]
pub struct WorkflowGrantStatusIntent {
    pub input: WorkflowGrantStatusInput,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowGrantStatusChanged;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkflowGrantStatusDenial {
    InvalidStatus,
    Unchanged,
}

worth_query_structured_value_binding!(pub WorkflowGrantStatusChangedBinding for WorkflowGrantStatusChanged {
    identity: "worth.query.certification.workflow-grant-status-changed.v1"
});
worth_query_structured_value_binding!(pub WorkflowGrantStatusDenialBinding for WorkflowGrantStatusDenial {
    identity: "worth.query.certification.workflow-grant-status-denial.v1"
});

pub struct WorkflowGrantStatusBinding;

pub type GrantScope = ApplicationMutationFieldScope<WorkflowGrantIdentityField>;

impl ApplicationMutationBinding<DocumentRetentionSchema> for WorkflowGrantStatusBinding {
    type Input = WorkflowGrantStatusInput;
    type InputBinding = WorkflowGrantStatusInputBinding;
    type Result = WorkflowGrantStatusChanged;
    type ResultBinding = WorkflowGrantStatusChangedBinding;
    type IdempotencyKey = u64;
    type Operation = WorkflowGrantStatusOperation;
    type Decision =
        WorthQueryInvariantMutationTarget<DocumentRetentionSchema, WorkflowAuthoringGrant>;
    type Denial = WorkflowGrantStatusDenial;
    type DenialBinding = WorkflowGrantStatusDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = GrantScope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;

    const IDENTITY: &'static str = "worth.query.certification.workflow-grant-status-binding.v1";
    const HANDLER_IDENTITY: &'static str =
        "worth.query.certification.workflow-grant-status-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.workflow-grant-status-command.v1";

    fn scope_field() -> WorkflowGrantIdentityField {
        select_field::<_, _, _, <WorkflowGrantIdentityField as RecordSelection>::Value, _, _>(
            super::declaration::WorkflowGrants,
            WorkflowAuthoringGrant,
            WorkflowAuthoringGrantFacts,
            "WorkflowGrantIdentityField",
        )
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        DocumentRetentionSchema,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}

impl ApplicationMutationIntent<DocumentRetentionSchema> for WorkflowGrantStatusIntent {
    type Binding = WorkflowGrantStatusBinding;

    fn input(&self) -> &WorkflowGrantStatusInput {
        &self.input
    }

    fn scope_binding(&self) -> GrantScope {
        GrantScope::new(
            select_field::<_, _, _, <WorkflowGrantIdentityField as RecordSelection>::Value, _, _>(
                super::declaration::WorkflowGrants,
                WorkflowAuthoringGrant,
                WorkflowAuthoringGrantFacts,
                "WorkflowGrantIdentityField",
            ),
            self.input.grant_identity.clone().into(),
        )
    }
}

pub struct WorkflowGrantStatusHandler;

impl OperationHandler<DocumentRetentionSchema, WorkflowGrantStatusBinding>
    for WorkflowGrantStatusHandler
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &WorkflowGrantStatusInput,
        reader: &mut DecisionReader<
            '_,
            '_,
            '_,
            DocumentRetentionSchema,
            WorkflowGrantStatusBinding,
        >,
    ) -> Result<
        WorthQueryInvariantMutationTarget<DocumentRetentionSchema, WorkflowAuthoringGrant>,
        HandlerFailure<WorkflowGrantStatusDenial>,
    > {
        if input.status != "active" && input.status != "revoked" {
            return Err(HandlerFailure::Domain(
                WorkflowGrantStatusDenial::InvalidStatus,
            ));
        }
        let grant = match reader.resolve_entity(
            select_field::<_, _, _, <WorkflowGrantIdentityField as RecordSelection>::Value, _, _>(
                super::declaration::WorkflowGrants,
                WorkflowAuthoringGrant,
                WorkflowAuthoringGrantFacts,
                "WorkflowGrantIdentityField",
            ),
            input.grant_identity.clone().into(),
        ) {
            Ok(grant) => grant,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &grant,
            select_field::<_, _, _, String, _, _>(
                super::declaration::WorkflowGrants,
                WorkflowAuthoringGrant,
                WorkflowAuthoringGrantFacts,
                "WorkflowGrantStatusField",
            ),
        ) {
            Ok(Some(current)) if current == input.status => {
                return Err(HandlerFailure::Domain(WorkflowGrantStatusDenial::Unchanged))
            }
            Ok(_) => {}
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&grant) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        input: &WorkflowGrantStatusInput,
        target: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, WorkflowAuthoringGrant>,
        writer: &mut CandidateWriter<'_, DocumentRetentionSchema, WorkflowGrantStatusBinding>,
    ) -> Result<WorkflowGrantStatusChanged, HandlerFailure<WorkflowGrantStatusDenial>> {
        let grant = match writer.projected_entity(&target) {
            Ok(grant) => grant,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        if let Err(error) = writer.write_field(
            &grant,
            select_field::<_, _, _, String, _, _>(
                super::declaration::WorkflowGrants,
                WorkflowAuthoringGrant,
                WorkflowAuthoringGrantFacts,
                "WorkflowGrantStatusField",
            ),
            input.status.clone(),
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            )));
        }
        Ok(WorkflowGrantStatusChanged)
    }
}

pub fn install_members(
    schema: ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema>,
) -> ApplicationSchemaDeclarationBuilder<DocumentRetentionSchema> {
    schema
        .operation(
            WorkflowGrantStatusOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(WorkflowGrantStatusOperation::reference(), 64)
        .operation_read_field(
            WorkflowGrantStatusOperation::reference(),
            select_field::<_, _, _, <WorkflowGrantIdentityField as RecordSelection>::Value, _, _>(
                super::declaration::WorkflowGrants,
                WorkflowAuthoringGrant,
                WorkflowAuthoringGrantFacts,
                "WorkflowGrantIdentityField",
            ),
        )
        .operation_read_field(
            WorkflowGrantStatusOperation::reference(),
            select_field::<_, _, _, String, _, _>(
                super::declaration::WorkflowGrants,
                WorkflowAuthoringGrant,
                WorkflowAuthoringGrantFacts,
                "WorkflowGrantStatusField",
            ),
        )
        .operation_write(
            WorkflowGrantStatusOperation::reference(),
            select_field::<_, _, _, String, _, _>(
                super::declaration::WorkflowGrants,
                WorkflowAuthoringGrant,
                WorkflowAuthoringGrantFacts,
                "WorkflowGrantStatusField",
            ),
        )
        .operation_requires_ability(
            WorkflowGrantStatusOperation::reference(),
            operation_authorization::grantor_ability(),
        )
        .application_mutation_binding::<WorkflowGrantStatusBinding>()
}

impl
    worth_query_decl::facade::application_operation::ApplicationMutationAdmissionBinding<
        DocumentRetentionSchema,
    > for WorkflowGrantStatusBinding
{
    type Admission =
        worth_query_decl::facade::application_operation::ApplicationConventionalAdmission;
}
