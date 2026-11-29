//! The installed producer consumes the actual scalar query and performs its read.
use super::super::schema::*;
use super::{queries::data, Total, Value};
use worth_query_decl::facade::application_schema::fragment::select_field;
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
    pub scalar: Option<u64>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Published;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceChanged;
worth_query_structured_value_binding!(pub InputBinding for Calculate { identity: "numeric-scalar.calculate-input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Published { identity: "numeric-scalar.calculate-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for SourceChanged { identity: "numeric-scalar.calculate-denial.v1" });
worth_query_operation!(pub CalculateScalar for NumericSchema, input InputBinding;
    writes [Calculated, Total]
);

pub struct Outputs;
pub struct NumberOutput;
impl WorthQueryApplicationOutputRole for NumberOutput {
    type Schema = NumericSchema;
    type Contract = Outputs;
    type Entity = Number;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "scalar-calculated-number";
}
impl ApplicationMutationOutputContract<NumericSchema> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[NumberOutput::DESCRIPTOR];
}
pub struct Binding;
type Scope = ApplicationMutationFieldScope<Key>;
impl ApplicationMutationBinding<NumericSchema> for Binding {
    type Input = Calculate;
    type InputBinding = InputBinding;
    type Result = Published;
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = CalculateScalar;
    type Decision = WorthQueryInvariantMutationTarget<NumericSchema, Number>;
    type Denial = SourceChanged;
    type DenialBinding = DenialBinding;
    type Output = Outputs;
    type ScopeBinding = Scope;
    type PrincipalBinding = ActorBinding;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    type SourceExpectation = ApplicationQueryMutationSource<data::Query>;
    const IDENTITY: &'static str = "numeric-scalar.calculate-binding.v1";
    const HANDLER_IDENTITY: &'static str = "numeric-scalar.calculate-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "numeric-scalar.calculate-key.v1";
    fn scope_field() -> Key {
        select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key")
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
        Scope::new(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            self.key.clone(),
        )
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
        HandlerFailure<SourceChanged>,
    > {
        let target = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(target) => target,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        match reader.field(
            &target,
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        ) {
            Ok(Some(value)) if value.0 == input.primary => {}
            Ok(_) => return Err(HandlerFailure::Domain(SourceChanged)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        }
        match reader.field(&target, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarFacts, "Value")) {
            Ok(value) if value == input.scalar => {}
            Ok(_) => return Err(HandlerFailure::Domain(SourceChanged)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        }
        match reader.field(
            &target,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
        ) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(HandlerFailure::Domain(SourceChanged)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        }
        if let Err(cause) = reader.field(&target, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarResult, "Total")) {
            return Err(HandlerFailure::Execution(cause));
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
    ) -> Result<Published, HandlerFailure<SourceChanged>> {
        let result = writer.projected_entity(&target).and_then(|target| {
            writer.write_field(
                &target,
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
                input.primary * 2 + 1 + input.scalar.unwrap_or(0),
            )?;
            writer.write_field(
                &target,
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarResult, "Total"),
                input.primary * 3 + 2 + 7 * (input.scalar.unwrap_or(0) % 4),
            )?;
            writer.preserve_output::<NumberOutput>(&target)
        });
        match result {
            Ok(()) => Ok(Published),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
pub struct Family;
const APPLICABILITY: &[WorthQueryProducerApplicability] = &[
    WorthQueryProducerApplicability::new(
        "scalar-calculated-number",
        WorthQueryProducerLifecyclePosture::Initial,
    ),
    WorthQueryProducerApplicability::new(
        "scalar-calculated-number",
        WorthQueryProducerLifecyclePosture::Preserve,
    ),
];
impl WorthQueryProducerOutputFamily<NumericSchema> for Family {
    type Source = data::Binding;
    type Entity = Number;
    const IDENTITY: &'static str = "numeric-scalar.family.v1";
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = APPLICABILITY;
    fn profile_kind(_: &data::Row) -> &'static str {
        "scalar-calculated-number"
    }
}
#[derive(Clone)]
pub struct Demand {
    pub key: String,
}
impl WorthQueryApplicationOutputDemand<NumericSchema> for Demand {
    type OutputFamily = Family;
    fn source_intent(&self) -> data::Read {
        data::Read {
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
    type OutputRole = NumberOutput;
    const IDENTITY: &'static str = "numeric-scalar.producer.v1";
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] = APPLICABILITY;
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
    const REUSE_POLICY: &'static str = "exact-source";
}
impl WorthQueryApplicationProducerProvider<NumericSchema, Producer> for Provider {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = "numeric-scalar.provider.v1";
    fn operation_input(&self, row: &data::Row) -> Calculate {
        Calculate {
            key: "numeric".to_owned(),
            primary: row.input,
            scalar: row.scalar,
        }
    }
    fn idempotency_key(&self, _: &data::Row, source: &[u8; 32]) -> u64 {
        u64::from_le_bytes(source[..8].try_into().unwrap())
    }
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
    schema
        .operation(
            CalculateScalar::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(CalculateScalar::reference(), 8)
        .operation_read_field(
            CalculateScalar::reference(),
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
        )
        .operation_read_field(
            CalculateScalar::reference(),
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        )
        .operation_read_field(CalculateScalar::reference(), select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarFacts, "Value"))
        .operation_read_field(
            CalculateScalar::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
        )
        .operation_read_field(CalculateScalar::reference(), select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarResult, "Total"))
        .operation_write(
            CalculateScalar::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
        )
        .operation_write(CalculateScalar::reference(), select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarResult, "Total"))
        .application_mutation_binding::<Binding>()
}
