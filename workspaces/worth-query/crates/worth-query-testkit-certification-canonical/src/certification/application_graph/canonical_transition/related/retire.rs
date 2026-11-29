//! Precise ordinary retirement uses completed role and adjacency observations.
pub use super::{
    output::*,
    producer::{Denied, DeniedBinding, ProduceBinding, Published, PublishedBinding},
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_decl::facade::{worth_query_operation_deletes, worth_query_operation_unlinks};
pub use worth_query_host::facade::{declaration::application_schema::*, primary_graph::*, *};
#[derive(Clone, Debug, serde::Serialize)]
pub struct Input {
    pub identity: String,
}
worth_query_structured_value_binding!(pub InputBinding for Input {identity:"canonical-related.retire.input.v1"});
worth_query_operation!(pub Retire for CanonicalSchema,input InputBinding);
worth_query_operation_reads!(Retire => [Derived, DerivedChildren]);
worth_query_operation_unlinks!(Retire=>[DerivedChildren]);
worth_query_operation_deletes!(Retire=>[Derived]);
pub struct Binding;
pub type Scope = ApplicationMutationFieldScope<DocumentIdentityField>;
pub struct Decision {
    pub targets: Vec<WorthQueryInvariantMutationTarget<CanonicalSchema, Derived>>,
}
impl ApplicationMutationAdmissionBinding<CanonicalSchema> for Binding {
    type Admission = ApplicationConventionalAdmission;
}
impl ApplicationMutationBinding<CanonicalSchema> for Binding {
    type Input = Input;
    type InputBinding = InputBinding;
    type Result = Published;
    type ResultBinding = PublishedBinding;
    type IdempotencyKey = u64;
    type Operation = Retire;
    type Decision = Decision;
    type Denial = Denied;
    type DenialBinding = DeniedBinding;
    type Output = RetiredOutputs;
    type ScopeBinding = Scope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<super::query::ValueQuery>;
    const IDENTITY: &'static str = "canonical-related.retire.binding.v1";
    const HANDLER_IDENTITY: &'static str = "canonical-related.retire.handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "canonical-related.retire.command.v1";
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
    type Binding = Binding;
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
impl OperationHandler<CanonicalSchema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        _: &Input,
        reader: &mut DecisionReader<'_, '_, '_, CanonicalSchema, Binding>,
    ) -> Result<Decision, HandlerFailure<Denied>> {
        let root=reader.prior_output_preserved_or_created::<super::producer::preserve::Binding,PreservedOutput,ProduceBinding,CreatedOutput>();
        let left=reader.prior_output_preserved_or_created::<super::producer::preserve::Binding,PreservedLeft,ProduceBinding,CreatedLeft>();
        let right=reader.prior_output_preserved_or_created::<super::producer::preserve::Binding,PreservedRight,ProduceBinding,CreatedRight>();
        let mut targets = Vec::with_capacity(3);
        for (index, target) in [root, left, right].into_iter().enumerate() {
            let target = match target {
                Ok(target) => target,
                Err(error) => return Err(HandlerFailure::Execution(error)),
            };
            if index == 0
                && let Err(error) = reader.relations_from(DerivedChildren::reference(), &target)
            {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )));
            }
            match reader.field(
                &target,
                select_field::<_, _, _, <DerivedValueField as RecordSelection>::Value, _, _>(
                    StorageModel,
                    Derived,
                    DerivedFacts,
                    "DerivedValueField",
                ),
            ) {
                Ok(Some(_)) => {}
                Ok(None) => return Err(HandlerFailure::Domain(Denied)),
                Err(error) => return Err(HandlerFailure::Execution(error)),
            }
            match reader.mutation_target(&target) {
                Ok(target) => targets.push(target),
                Err(error) => return Err(HandlerFailure::Execution(error)),
            }
        }
        Ok(Decision { targets })
    }
    fn build_candidate(
        &self,
        _: &Input,
        decision: Decision,
        writer: &mut CandidateWriter<'_, CanonicalSchema, Binding>,
    ) -> Result<Published, HandlerFailure<Denied>> {
        let build = |writer: &mut CandidateWriter<'_, CanonicalSchema, Binding>| {
            let mut targets = decision.targets.iter();
            let root = writer.projected_entity(targets.next().unwrap())?;
            let left = writer.projected_entity(targets.next().unwrap())?;
            let right = writer.projected_entity(targets.next().unwrap())?;
            writer.unlink(DerivedChildren::reference(), &root, &left)?;
            writer.unlink(DerivedChildren::reference(), &root, &right)?;
            for target in [&root, &left, &right] {
                writer.delete_entity(Derived::reference(), target)?;
            }
            writer.retire_output::<RetiredOutput>(&root)?;
            writer.retire_output::<RetiredLeft>(&left)?;
            writer.retire_output::<RetiredRight>(&right)
        };
        match build(writer) {
            Ok(()) => Ok(Published),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
