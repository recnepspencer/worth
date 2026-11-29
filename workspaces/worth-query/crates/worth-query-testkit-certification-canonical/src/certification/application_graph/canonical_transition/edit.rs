//! Ordinary authored source edit, retained for the eventual successor journey.
pub use super::{model::NestedValue, schema::*};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_host::facade::{
    declaration::{application_operation::*, application_schema::*},
    primary_graph::*,
    *,
};
#[derive(Clone, Debug, serde::Deserialize, worth_foundational::facade::WorthValue)]
pub struct Input {
    pub identity: String,
    pub value: NestedValue,
}
#[derive(Clone, Debug)]
pub struct Edited;
#[derive(Clone, Debug)]
pub struct Denied;
worth_query_structured_value_binding!(pub InputBinding for Input { identity: "canonical-transition.edit.input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Edited { identity: "canonical-transition.edit.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denied { identity: "canonical-transition.edit.denial.v1" });
worth_query_operation!(pub Edit for CanonicalSchema, input InputBinding;
    writes [DocumentValueField]
);

pub struct EditBinding;
impl ApplicationMutationAdmissionBinding<CanonicalSchema> for EditBinding {
    type Admission = ApplicationConventionalAdmission;
}
pub type Scope = ApplicationMutationFieldScope<DocumentIdentityField>;
impl ApplicationMutationBinding<CanonicalSchema> for EditBinding {
    type Input = Input;
    type InputBinding = InputBinding;
    type Result = Edited;
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = Edit;
    type Decision = WorthQueryInvariantMutationTarget<CanonicalSchema, Document>;
    type Denial = Denied;
    type DenialBinding = DenialBinding;
    type Output = NoApplicationMutationOutputs;
    type ScopeBinding = Scope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = NoApplicationMutationSource;
    const IDENTITY: &'static str = "canonical-transition.edit.binding.v1";
    const HANDLER_IDENTITY: &'static str = "canonical-transition.edit.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "canonical-transition.edit.command.v1";
    fn scope_field() -> DocumentIdentityField {
        select_field::<_, _, _, String, _, _>(
            StorageModel,
            Document,
            DocumentFacts,
            "DocumentIdentityField",
        )
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        CanonicalSchema,
        DocumentPrincipalBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        DocumentPrincipalBinding::reference()
    }
}
impl ApplicationMutationIntent<CanonicalSchema> for Input {
    type Binding = EditBinding;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(&self) -> Scope {
        Scope::new(
            select_field::<_, _, _, String, _, _>(
                StorageModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            self.identity.clone(),
        )
    }
}
pub struct Handler;
impl OperationHandler<CanonicalSchema, EditBinding> for Handler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, CanonicalSchema, EditBinding>,
    ) -> Result<WorthQueryInvariantMutationTarget<CanonicalSchema, Document>, HandlerFailure<Denied>>
    {
        let root = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                StorageModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            input.identity.clone(),
        ) {
            Ok(root) => root,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &root,
            select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(
                StorageModel,
                Document,
                DocumentFacts,
                "DocumentValueField",
            ),
        ) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(HandlerFailure::Domain(Denied)),
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&root) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        input: &Input,
        target: WorthQueryInvariantMutationTarget<CanonicalSchema, Document>,
        writer: &mut CandidateWriter<'_, CanonicalSchema, EditBinding>,
    ) -> Result<Edited, HandlerFailure<Denied>> {
        let target = match writer.projected_entity(&target) {
            Ok(target) => target,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        match writer.write_field(
            &target,
            select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(
                StorageModel,
                Document,
                DocumentFacts,
                "DocumentValueField",
            ),
            input.value.clone(),
        ) {
            Ok(()) => Ok(Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
