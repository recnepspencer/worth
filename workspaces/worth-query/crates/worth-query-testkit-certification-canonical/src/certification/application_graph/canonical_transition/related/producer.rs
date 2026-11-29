//! Installed native producer, with ordinary admitted source reads and created output.
pub use super::{model::NestedValue, output::*, query};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
pub use worth_query_decl::facade::{worth_query_operation_creates, worth_query_operation_links};
pub use worth_query_host::facade::{
    application_contribution::*, declaration::application_schema::*, primary_graph::*, *,
};

#[path = "producer/preserve.rs"]
pub mod preserve;

#[derive(Clone, Debug, serde::Serialize)]
pub struct Input {
    pub identity: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denied;
worth_query_structured_value_binding!(pub InputBinding for Input { identity: "canonical-transition.produce.input.v1" });
worth_query_structured_value_binding!(pub PublishedBinding for Published { identity: "canonical-transition.produce.result.v1" });
worth_query_structured_value_binding!(pub DeniedBinding for Denied { identity: "canonical-transition.produce.denial.v1" });
worth_query_operation!(pub Produce for CanonicalSchema, input InputBinding);

worth_query_operation_creates!(Produce => [Derived]);
worth_query_operation_links!(Produce => [DerivedChildren]);

pub struct ProduceBinding;
pub type Scope = ApplicationMutationFieldScope<DocumentIdentityField>;
impl ApplicationMutationBinding<CanonicalSchema> for ProduceBinding {
    type Input = Input;
    type InputBinding = InputBinding;
    type Result = Published;
    type ResultBinding = PublishedBinding;
    type IdempotencyKey = u64;
    type Operation = Produce;
    type Decision = NestedValue;
    type Denial = Denied;
    type DenialBinding = DeniedBinding;
    type Output = DerivedOutputs;
    type ScopeBinding = Scope;
    type PrincipalBinding = DocumentPrincipalBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<query::ValueQuery>;
    const IDENTITY: &'static str = "canonical-transition.produce.binding.v1";
    const HANDLER_IDENTITY: &'static str = super::output::HANDLER_IDENTITY;
    const IDEMPOTENCY_IDENTITY: &'static str = "canonical-transition.produce.command.v1";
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
    type Binding = ProduceBinding;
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
impl OperationHandler<CanonicalSchema, ProduceBinding> for Handler {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, CanonicalSchema, ProduceBinding>,
    ) -> Result<NestedValue, HandlerFailure<Denied>> {
        let source = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(
                StorageModel,
                Document,
                DocumentFacts,
                "DocumentIdentityField",
            ),
            input.identity.clone(),
        ) {
            Ok(source) => source,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &source,
            select_field::<_, _, _, <DocumentValueField as RecordSelection>::Value, _, _>(
                StorageModel,
                Document,
                DocumentFacts,
                "DocumentValueField",
            ),
        ) {
            Ok(Some(source)) => Ok(source),
            Ok(None) => Err(HandlerFailure::Domain(Denied)),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        _: &Input,
        source: NestedValue,
        writer: &mut CandidateWriter<'_, CanonicalSchema, ProduceBinding>,
    ) -> Result<Published, HandlerFailure<Denied>> {
        let build = |writer: &mut CandidateWriter<'_, CanonicalSchema, ProduceBinding>| {
            let root = writer.create_entity(
                Derived::reference(),
                WorthQueryApplicationEntityKey::new("derived-report").unwrap(),
            )?;
            let left = writer.create_entity(
                Derived::reference(),
                WorthQueryApplicationEntityKey::new("derived-left").unwrap(),
            )?;
            let right = writer.create_entity(
                Derived::reference(),
                WorthQueryApplicationEntityKey::new("derived-right").unwrap(),
            )?;
            for (target, identity) in [
                (&root, "derived-report"),
                (&left, "derived-left"),
                (&right, "derived-right"),
            ] {
                writer.initialize_field(
                    target,
                    select_field::<_, _, _, String, _, _>(
                        StorageModel,
                        Derived,
                        DerivedFacts,
                        "DerivedIdentityField",
                    ),
                    identity.to_owned(),
                )?;
                writer.initialize_field(
                    target,
                    select_field::<_, _, _, <DerivedValueField as RecordSelection>::Value, _, _>(
                        StorageModel,
                        Derived,
                        DerivedFacts,
                        "DerivedValueField",
                    ),
                    calculate(&source),
                )?;
            }
            writer.create_output::<CreatedOutput>(&root)?;
            writer.create_output::<CreatedLeft>(&left)?;
            writer.create_output::<CreatedRight>(&right)?;
            writer.link(DerivedChildren::reference(), "root-left", &root, &left)?;
            writer.link(DerivedChildren::reference(), "root-right", &root, &right)
        };
        match build(writer) {
            Ok(()) => Ok(Published),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
pub struct Family;
pub const INITIAL: &[WorthQueryProducerApplicability] = &[WorthQueryProducerApplicability::new(
    "derived-report",
    WorthQueryProducerLifecyclePosture::Initial,
)];
impl WorthQueryProducerOutputFamily<CanonicalSchema> for Family {
    type Source = query::ReadBinding;
    type Entity = Derived;
    const IDENTITY: &'static str = "canonical-transition.output-family.v1";
    const SUPPORTED: &'static [WorthQueryProducerApplicability] =
        &[INITIAL[0], preserve::APPLICABILITY[0]];
    fn profile_kind(_: &NestedValue) -> &'static str {
        "derived-report"
    }
}
#[derive(Clone)]
pub struct Demand;
impl WorthQueryApplicationOutputDemand<CanonicalSchema> for Demand {
    type OutputFamily = Family;
    fn source_intent(&self) -> query::ReadValue {
        query::ReadValue {
            identity: "authored-nested".to_owned(),
        }
    }
}
pub struct Producer;
pub struct Provider;
impl WorthQueryApplicationProducerBinding<CanonicalSchema> for Producer {
    type Operation = ProduceBinding;
    type OutputFamily = Family;
    type Provider = Provider;
    type OutputRole = CreatedOutput;
    const IDENTITY: &'static str = "canonical-transition.producer.v1";
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] = INITIAL;
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
    const REUSE_POLICY: &'static str = "exact-source";
}
impl WorthQueryApplicationProducerProvider<CanonicalSchema, Producer> for Provider {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = super::output::PROVIDER_IDENTITY;
    fn operation_input(&self, _: &NestedValue) -> Input {
        Input {
            identity: "authored-nested".to_owned(),
        }
    }
    fn idempotency_key(&self, _: &NestedValue, identity: &[u8; 32]) -> u64 {
        u64::from_le_bytes(identity[..8].try_into().unwrap())
    }
}
