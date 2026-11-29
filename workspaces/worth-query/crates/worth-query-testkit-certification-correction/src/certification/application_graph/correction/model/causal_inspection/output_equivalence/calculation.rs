//! A real installed parity producer reads source A and preserves output B.
use super::super::super::{query, schema::*};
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
    pub operand: Option<u64>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Published;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceChanged;
worth_query_structured_value_binding!(pub InputBinding for Calculate { identity: "parity-output.calculation-input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Published { identity: "parity-output.calculation-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for SourceChanged { identity: "parity-output.calculation-denial.v1" });
worth_query_operation!(pub CalculateParity for NumericSchema, input InputBinding;
    writes [Calculated]
);

pub struct Outputs;
pub struct ParityNumber;
impl WorthQueryApplicationOutputRole for ParityNumber {
    type Schema = NumericSchema;
    type Contract = Outputs;
    type Entity = Number;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "parity-number";
}
impl ApplicationMutationOutputContract<NumericSchema> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[ParityNumber::DESCRIPTOR];
}
pub struct Binding;
type Scope = ApplicationMutationFieldScope<Key>;
impl ApplicationMutationBinding<NumericSchema> for Binding {
    type Input = Calculate;
    type InputBinding = InputBinding;
    type Result = Published;
    type ResultBinding = ResultBinding;
    type IdempotencyKey = u64;
    type Operation = CalculateParity;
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
    type SourceExpectation = ApplicationQueryMutationSource<query::ReadQuery>;
    const IDENTITY: &'static str = "parity-output.calculation-binding.v1";
    const HANDLER_IDENTITY: &'static str = "parity-output.calculation-handler.v1";
    const IDEMPOTENCY_IDENTITY: &'static str = "parity-output.calculation-key.v1";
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
        match reader.field(
            &target,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Operand"),
        ) {
            Ok(value) if value == input.operand => {}
            Ok(_) => return Err(HandlerFailure::Domain(SourceChanged)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        }
        // The output is resolved independently; the source identity cannot stand in for it.
        let target = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            "observer".to_owned(),
        ) {
            Ok(target) => target,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        match reader.field(
            &target,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
        ) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(HandlerFailure::Domain(SourceChanged)),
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
    ) -> Result<Published, HandlerFailure<SourceChanged>> {
        let build = |writer: &mut CandidateWriter<'_, NumericSchema, Binding>| {
            let target = writer.projected_entity(&target)?;
            writer.write_field(
                &target,
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
                input.primary % 2,
            )?;
            writer.preserve_output::<ParityNumber>(&target)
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
const APPLICABILITY: &[WorthQueryProducerApplicability] = &[
    WorthQueryProducerApplicability::new(
        "parity-number",
        WorthQueryProducerLifecyclePosture::Initial,
    ),
    WorthQueryProducerApplicability::new(
        "parity-number",
        WorthQueryProducerLifecyclePosture::Preserve,
    ),
];
impl WorthQueryProducerOutputFamily<NumericSchema> for Family {
    type Source = query::ReadBinding;
    type Entity = Number;
    const IDENTITY: &'static str = "parity-output.calculation-family.v1";
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = APPLICABILITY;
    fn profile_kind(_: &query::Row) -> &'static str {
        "parity-number"
    }
}
pub struct Producer;
pub struct Provider;
impl WorthQueryApplicationProducerBinding<NumericSchema> for Producer {
    type Operation = Binding;
    type OutputFamily = Family;
    type Provider = Provider;
    type OutputRole = ParityNumber;
    const IDENTITY: &'static str = "parity-output.calculation-producer.v1";
    const APPLICABILITY: &'static [WorthQueryProducerApplicability] = APPLICABILITY;
    const REQUIRED_INVARIANTS: &'static [WorthQueryProducerInvariantRequirement] = &[];
    const REUSE_POLICY: &'static str = "exact-source";
    const INPUT_REUSE: Option<WorthQueryProducerInputReuseContract> =
        Some(WorthQueryProducerInputReuseContract::canonical_bitwise(
            WorthQueryDecisionContextDependencies::NONE,
        ));
    fn output_equivalence(
    ) -> Option<WorthQueryProducerOutputEquivalence<NumericSchema, Self::OutputRole>> {
        Some(
            WorthQueryProducerOutputEquivalence::exact_u64(select_field::<_, _, _, u64, _, _>(
                NumericModel,
                Number,
                NumberFacts,
                "Calculated",
            ))
            .unwrap(),
        )
    }
}
impl WorthQueryApplicationProducerProvider<NumericSchema, Producer> for Provider {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = "parity-output.calculation-provider.v1";
    fn operation_input(&self, row: &query::Row) -> Calculate {
        Calculate {
            key: "numeric".to_owned(),
            primary: row.primary,
            operand: row.operand,
        }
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
            CalculateParity::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(CalculateParity::reference(), 8)
        .operation_read_field(
            CalculateParity::reference(),
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
        )
        .operation_read_field(
            CalculateParity::reference(),
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        )
        .operation_read_field(
            CalculateParity::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
        )
        .operation_read_field(
            CalculateParity::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Operand"),
        )
        .operation_write(
            CalculateParity::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
        )
        .application_mutation_binding::<Binding>()
}
