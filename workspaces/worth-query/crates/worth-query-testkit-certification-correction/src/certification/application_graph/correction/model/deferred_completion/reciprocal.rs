//! A reciprocal is undefined at a genuinely restored zero source.
use super::{query, schema::*};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::{
    application_contribution::*,
    declaration::{application_operation::*, application_schema::*},
    primary_graph::*,
    *,
};
#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Calculate {
    pub key: String,
    pub primary: u64,
    pub operand: Option<u64>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Published;
#[derive(Clone, Debug, Eq, PartialEq, worth_foundational::facade::WorthValue)]
pub enum ReciprocalDenial {
    SourceChanged,
    DivisionByZero,
}
worth_query_structured_value_binding!(pub InputBinding for Calculate { identity: "numeric-correction.reciprocal-input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Published { identity: "numeric-correction.reciprocal-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for ReciprocalDenial { identity: "numeric-correction.reciprocal-denial.v1" });
worth_query_operation!(pub CalculateReciprocal for NumericSchema, input InputBinding;
    writes [Calculated]
);

worth_query_decl::facade::worth_query_value_binding!(pub DenialValue for ReciprocalDenial {
    identity: "numeric-correction.reciprocal-denial-value.v1", scalar: String,
    canonical: ValueDecodeBounds::new(96, 64, 1, 2),
});

pub struct Outputs;
pub struct ReciprocalNumber;
impl WorthQueryApplicationOutputRole for ReciprocalNumber {
    type Schema = NumericSchema;
    type Contract = Outputs;
    type Entity = Number;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "reciprocal-number";
}
impl ApplicationMutationOutputContract<NumericSchema> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[ReciprocalNumber::DESCRIPTOR];
}
pub struct Binding;
pub type Scope = ApplicationMutationFieldScope<Key>;
impl ApplicationMutationBinding<NumericSchema> for Binding {
    type Input = Calculate;
    type InputBinding = InputBinding;
    type Result = Published;
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = CalculateReciprocal;
    type Decision = WorthQueryInvariantMutationTarget<NumericSchema, Number>;
    type Denial = ReciprocalDenial;
    type DenialBinding = DenialBinding;
    type Output = Outputs;
    type ScopeBinding = Scope;
    type PrincipalBinding = ActorBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<query::ReadQuery>;
    const IDENTITY: &'static str = "numeric-correction.reciprocal-binding.v1";
    const HANDLER_IDENTITY: &'static str = "numeric-correction.reciprocal-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "numeric-correction.reciprocal-key.v1";
    fn scope_field() -> Key {
        select_field::<_, _, _, String, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Key")
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        NumericSchema,
        ActorBinding,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ActorBinding::reference()
    }
}
impl ApplicationMutationIntent<NumericSchema> for Calculate {
    type Binding = Binding;
    fn input(&self) -> &Self {
        self
    }
    fn scope_binding(&self) -> Scope {
        Scope::new(select_field::<_, _, _, String, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Key"), self.key.clone())
    }
}
pub struct Handler;
impl OperationHandler<NumericSchema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Calculate,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, Binding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        HandlerFailure<ReciprocalDenial>,
    > {
        let target = match reader.resolve_entity(select_field::<_, _, _, String, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Key"), input.key.clone()) {
            Ok(target) => target,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        match reader.field(&target, select_field::<_, _, _, <Primary as RecordSelection>::Value, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Primary")) {
            Ok(Some(value)) if value.0 == input.primary => {}
            Ok(_) => return Err(HandlerFailure::Domain(ReciprocalDenial::SourceChanged)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        }
        if input.primary == 0 {
            return Err(HandlerFailure::Domain(ReciprocalDenial::DivisionByZero));
        }
        match reader.field(&target, select_field::<_, _, _, u64, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Operand")) {
            Ok(value) if value == input.operand => {}
            Ok(_) => return Err(HandlerFailure::Domain(ReciprocalDenial::SourceChanged)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        }
        match reader.field(&target, select_field::<_, _, _, u64, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Calculated")) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(HandlerFailure::Domain(ReciprocalDenial::SourceChanged)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        }
        match reader.mutation_target(&target) {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Calculate,
        target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        writer: &mut CandidateWriter<'_, NumericSchema, Binding>,
    ) -> Result<Published, HandlerFailure<ReciprocalDenial>> {
        let build = |writer: &mut CandidateWriter<'_, NumericSchema, Binding>| {
            let target = writer.projected_entity(&target)?;
            writer.write_field(&target, select_field::<_, _, _, u64, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Calculated"), 120 / input.primary)?;
            writer.preserve_output::<ReciprocalNumber>(&target)
        };
        match build(writer) {
            Ok(()) => Ok(Published),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
pub struct Family;
pub const APPLICABILITY: &[WorthQueryProducerApplicability] = &[
    WorthQueryProducerApplicability::new(
        "reciprocal-number",
        WorthQueryProducerLifecyclePosture::Initial,
    ),
    WorthQueryProducerApplicability::new(
        "reciprocal-number",
        WorthQueryProducerLifecyclePosture::Preserve,
    ),
];
impl WorthQueryProducerOutputFamily<NumericSchema> for Family {
    type Source = query::ReadBinding;
    type Entity = Number;
    const IDENTITY: &'static str = "numeric-correction.reciprocal-family.v1";
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = APPLICABILITY;
    fn profile_kind(_: &query::Row) -> &'static str {
        "reciprocal-number"
    }
}
#[derive(Clone)]
pub struct Demand {
    pub key: String,
}
impl WorthQueryApplicationOutputDemand<NumericSchema> for Demand {
    type OutputFamily = Family;
    fn source_intent(&self) -> query::Read {
        query::Read {
            key: self.key.clone(),
        }
    }
}
pub struct Producer;
pub struct Provider;
impl WorthQueryApplicationProducerBinding<NumericSchema> for Producer {
    type Operation = Binding;
    type OutputFamily = Family;
    type Provider = Provider;
    type OutputRole = ReciprocalNumber;
    const IDENTITY: &'static str = "numeric-correction.reciprocal-producer.v1";
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] = APPLICABILITY;
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
    const REUSE_POLICY: &'static str = "exact-source";
}
impl WorthQueryApplicationProducerProvider<NumericSchema, Producer> for Provider {
    type DenialValue = DenialValue;
    const SEMANTIC_IDENTITY: &'static str = "numeric-correction.reciprocal-provider.v1";
    fn operation_input(&self, row: &query::Row) -> Calculate {
        Calculate {
            key: "numeric".to_owned(),
            primary: row.primary,
            operand: row.operand,
        }
    }
    fn domain_denial_reason(&self, denial: &ReciprocalDenial) -> Option<&'static str> {
        Some(match denial {
            ReciprocalDenial::SourceChanged => "The reciprocal source changed.",
            ReciprocalDenial::DivisionByZero => "A reciprocal is undefined for zero.",
        })
    }
    fn idempotency_key(&self, _: &query::Row, source: &[u8; 32]) -> u64 {
        u64::from_le_bytes(source[..8].try_into().unwrap())
    }
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
    schema
        .operation(
            CalculateReciprocal::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(CalculateReciprocal::reference(), 8)
        .operation_read_field(CalculateReciprocal::reference(), select_field::<_, _, _, String, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Key"))
        .operation_read_field(CalculateReciprocal::reference(), select_field::<_, _, _, <Primary as RecordSelection>::Value, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Primary"))
        .operation_read_field(
            CalculateReciprocal::reference(),
            select_field::<_, _, _, u64, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Calculated"),
        )
        .operation_read_field(CalculateReciprocal::reference(), select_field::<_, _, _, u64, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Operand"))
        .operation_write(
            CalculateReciprocal::reference(),
            select_field::<_, _, _, u64, _, _>(crate::facade::certification::application_graph::correction::model::schema::NumericModel, crate::facade::certification::application_graph::correction::model::schema::Number, crate::facade::certification::application_graph::correction::model::schema::NumberFacts, "Calculated"),
        )
        .application_mutation_binding::<Binding>()
}
