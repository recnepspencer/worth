//! A guarded source operation with a separately admitted ordinary inverse.
use super::workflow::operation_authorization;
pub use super::{retention_entry::*, schema::*};
use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::{
    declaration::{application_operation::*, application_schema::*},
    *,
};

#[path = "correctable_retention/correction.rs"]
pub mod correction;
pub use correction::RegisterReviewedRetention;

worth_query_operation!(pub CorrectableRetention for DocumentRetentionSchema, input SetRetentionInputBinding; access {
 read_fields: [select_field::<_, _, _, String, _, _>(RetentionModel, Document, DocumentFacts, "DocumentIdentityField"), select_field::<_, _, _, u64, _, _>(RetentionModel, Document, DocumentFacts, "DocumentRetentionField")];
 writes: [select_field::<_, _, _, u64, _, _>(RetentionModel, Document, DocumentFacts, "DocumentRetentionField")];
});

impl worth_query_decl::facade::application_schema::OperationRequiresAbility<CorrectableRetention>
    for operation_authorization::ManageOwnedDocument
{
}

pub struct CorrectableRetentionBinding;
#[derive(Clone)]
pub struct CorrectableRetentionIntent {
    pub input: SetRetentionInput,
}
pub type Reviewed = ReviewedSetRetentionBinding;
pub type Schema = DocumentRetentionSchema;

impl ApplicationMutationBinding<Schema> for CorrectableRetentionBinding {
    type Input = SetRetentionInput;
    type InputBinding = SetRetentionInputBinding;
    type Result = <Reviewed as ApplicationMutationBinding<Schema>>::Result;
    type ResultBinding = <Reviewed as ApplicationMutationBinding<Schema>>::ResultBinding;
    type IdempotencyKey = u64;
    type Operation = CorrectableRetention;
    type Decision = <Reviewed as ApplicationMutationBinding<Schema>>::Decision;
    type Denial = <Reviewed as ApplicationMutationBinding<Schema>>::Denial;
    type DenialBinding = <Reviewed as ApplicationMutationBinding<Schema>>::DenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = <Reviewed as ApplicationMutationBinding<Schema>>::ScopeBinding;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "document-retention.correctable-reviewed.v1";
    const HANDLER_IDENTITY: &'static str = "document-retention.correctable-reviewed-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "document-retention.correctable-reviewed-command.v1";
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        Schema,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::guarded(|| {
        Reviewed::WORKFLOW_POSTURE.execution_requirements()
    });
    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            RetentionModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}
impl ApplicationMutationAdmissionBinding<Schema> for CorrectableRetentionBinding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationIntent<Schema> for CorrectableRetentionIntent {
    type Binding = CorrectableRetentionBinding;
    fn input(&self) -> &SetRetentionInput {
        &self.input
    }
    fn scope_binding(
        &self,
    ) -> <CorrectableRetentionBinding as ApplicationMutationBinding<Schema>>::ScopeBinding {
        ReviewedSetRetentionIntent {
            input: self.input.clone(),
        }
        .scope_binding()
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    schema.operation_projection_work_budget(CorrectableRetention::reference(), 8)
}

impl worth_query_decl::facade::application_schema::OperationWrites<CorrectableRetention>
    for DocumentRetentionField
{
}
