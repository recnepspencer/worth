//! The guarded counterpart of the ordinary retention write used by workflow courts.

use worth_query_decl::facade::application_schema::fragment::select_field;
pub use worth_query_host::facade::{
    declaration::{
        application_operation::{
            ApplicationMutationBinding, ApplicationMutationIntent, NoApplicationMutationOutputs,
            NoApplicationMutationSource,
        },
        application_schema::{
            ApplicationPrincipalBindingRef, EqualityPredicate, NoApplicationUnit, OperationReads,
            OperationWrites, ReadOnly, U64ApplicationValueBinding,
        },
    },
    primary_graph::{
        CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure, OperationHandler,
        WorthQueryInvariantMutationTarget,
    },
};

pub use super::super::schema::{
    Document, DocumentFacts, DocumentIdentityField, DocumentPrincipalBinding,
    DocumentRetentionField, DocumentRetentionSchema, ExternalMapping, Principal, SetRetention,
    SetRetentionInputBinding,
};
pub use super::{
    DocumentRetentionWritten, SetRetentionDenial, SetRetentionInput, SetRetentionScope,
};

#[derive(Clone, Debug)]
pub struct ReviewedSetRetentionIntent {
    pub input: SetRetentionInput,
}

pub struct ReviewedSetRetentionBinding;

impl ApplicationMutationBinding<DocumentRetentionSchema> for ReviewedSetRetentionBinding {
    type Input = SetRetentionInput;
    type InputBinding = SetRetentionInputBinding;
    type Result = DocumentRetentionWritten;
    type ResultBinding = super::DocumentRetentionWrittenBinding;
    type IdempotencyKey = u64;
    type Operation = SetRetention;
    type Decision = WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>;
    type Denial = SetRetentionDenial;
    type DenialBinding = super::SetRetentionDenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = SetRetentionScope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;

    const IDENTITY: &'static str =
        "worth.query.certification.document-retention.reviewed-set-binding.v1";
    const HANDLER_IDENTITY: &'static str =
        "worth.query.certification.document-retention.reviewed-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str =
        "worth.query.certification.document-retention.reviewed-command.v1";
    const WORKFLOW_POSTURE: worth_query_decl::facade::application_operation::WorkflowPosture<
        DocumentRetentionSchema,
    > = worth_query_decl::facade::application_operation::WorkflowPosture::guarded(|| {
        worth_query_decl::facade::application_operation::ApplicationWorkflowExecutionRequirements::requiring_approval::<super::super::workflow::WorkflowApprovalCapability>()
    });

    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            super::super::schema::RetentionModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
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

impl ApplicationMutationIntent<DocumentRetentionSchema> for ReviewedSetRetentionIntent {
    type Binding = ReviewedSetRetentionBinding;

    fn input(&self) -> &SetRetentionInput {
        &self.input
    }

    fn scope_binding(&self) -> SetRetentionScope {
        SetRetentionScope::new(
            select_field::<_, _, _, String, _, _>(
                super::super::schema::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.input.identity.clone(),
        )
    }
}

pub struct ReviewedSetRetentionHandler;

impl<Binding> OperationHandler<DocumentRetentionSchema, Binding> for ReviewedSetRetentionHandler
where
    Binding: ApplicationMutationBinding<
        DocumentRetentionSchema,
        Input = SetRetentionInput,
        Result = DocumentRetentionWritten,
        Decision = WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        Denial = SetRetentionDenial,
    >,
    DocumentRetentionField: OperationWrites<Binding::Operation>,
{
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &SetRetentionInput,
        reader: &mut DecisionReader<'_, '_, '_, DocumentRetentionSchema, Binding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        HandlerFailure<SetRetentionDenial>,
    > {
        let document = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                super::super::schema::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            input.identity.clone(),
        ) {
            Ok(document) => document,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &document,
            select_field::<_, _, _, u64, _, _>(
                super::super::schema::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentRetentionField",
            ),
        ) {
            Ok(Some(current)) if current == input.retention_days => {
                return Err(HandlerFailure::Domain(
                    SetRetentionDenial::RetentionUnchanged,
                ))
            }
            Ok(_) => {}
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&document) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }

    fn build_candidate(
        &self,
        input: &SetRetentionInput,
        target: WorthQueryInvariantMutationTarget<DocumentRetentionSchema, Document>,
        writer: &mut CandidateWriter<'_, DocumentRetentionSchema, Binding>,
    ) -> Result<DocumentRetentionWritten, HandlerFailure<SetRetentionDenial>> {
        super::candidate_tracking::record_candidate(input.retention_days);
        let document = match writer.projected_entity(&target) {
            Ok(document) => document,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        if let Err(error) = writer.write_field(
            &document,
            select_field::<_, _, _, u64, _, _>(
                super::super::schema::RetentionModel,
                Document,
                DocumentFacts,
                "DocumentRetentionField",
            ),
            input.retention_days,
        ) {
            return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            )));
        }
        Ok(DocumentRetentionWritten {
            retention_days: input.retention_days,
        })
    }
}

impl
    worth_query_decl::facade::application_operation::ApplicationMutationAdmissionBinding<
        DocumentRetentionSchema,
    > for ReviewedSetRetentionBinding
{
    type Admission =
        worth_query_decl::facade::application_operation::ApplicationConventionalAdmission;
}
