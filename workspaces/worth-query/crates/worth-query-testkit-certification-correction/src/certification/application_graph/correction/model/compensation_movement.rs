//! Separate ordinary credit and debit actions with an explicit compensation binding.
use super::{
    edit::{DenialBinding, Edited, MissingValue, ResultBinding},
    query,
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::worth_query_mutation_binding;
use worth_query_host::facade::primary_graph::HandlerFailure;
use worth_query_host::facade::{
    declaration::{
        application_aftermath::*, application_operation::*, application_program::*,
        application_query::*, application_schema::*,
    },
    primary_graph::*,
    *,
};

pub struct BalanceDecision {
    pub target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
    pub next: u64,
}
pub fn debit_contacts() -> usize {
    DEBITS.load(std::sync::atomic::Ordering::Relaxed)
}

#[macro_export]
macro_rules! worlds_certification_application_graph_correction_model_compensation_movement_rs_movement {
    ($Input:ident, $Codec:ident, $Operation:ident, $Binding:ident, $Handler:ident, $Counter:ident,
     $arithmetic:ident, $input_id:literal, $binding_id:literal, $handler_id:literal) => {
        #[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
        pub struct $Input { pub key: String, pub amount: u64 }
        impl $Input {
            fn scope_key(input: &Self) -> String { input.key.clone() }
        }
        worth_query_structured_value_binding!(pub $Codec for $Input { identity: $input_id });
        worth_query_operation!(pub $Operation for NumericSchema, input $Codec);
        worth_query_operation_reads!($Operation => [Key, Primary]);
        worth_query_operation_writes!($Operation => [Primary]);
        impl ApplicationDeclaredOperation<NumericSchema> for $Operation {
            fn declare_access(schema: ApplicationSchemaDeclarationBuilder<NumericSchema>) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
                schema.operation_projection_work_budget(Self::reference(), 8)
                    .operation_read_field(Self::reference(), select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"))
                    .operation_read_field(Self::reference(), select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"))
                    .operation_write(Self::reference(), select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"))
            }
        }
        worth_query_mutation_binding!(
            pub $Binding for $Input, schema NumericSchema,
            identity $binding_id, input $Codec, operation $Operation, result ResultBinding,
            idempotency String, identity "numeric-compensation.command.v1",
            decision BalanceDecision, denial DenialBinding,
            handler identity $handler_id, outputs NoApplicationMutationOutputs,
            principal ActorBinding, mapping ExternalMapping, principal_entity Principal,
            principal_identity u64, identity_binding U64ApplicationValueBinding,
            scope Key,
            field select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"), value $Input::scope_key,
        );
        pub struct $Handler;
        static $Counter: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        impl OperationHandler<NumericSchema, $Binding> for $Handler {
    fn declared_durable_capabilities(
    ) -> Option<&'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability]> {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

            fn decide(&self, input: &$Input, reader: &mut DecisionReader<'_, '_, '_, NumericSchema, $Binding>) -> Result<BalanceDecision, HandlerFailure<MissingValue>> {
                $Counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let root = match reader.resolve_entity(select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"), input.key.clone()) {
                    Ok(root) => root, Err(error) => return Err(HandlerFailure::Execution(error)),
                };
                let balance = match reader.field(&root, select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary")) {
                    Ok(Some(balance)) => balance,
                    Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
                    Err(error) => return Err(HandlerFailure::Execution(error)),
                };
                let Some(next) = balance.0.$arithmetic(input.amount) else { return Err(HandlerFailure::Domain(MissingValue)) };
                match reader.mutation_target(&root) {
                    Ok(target) => Ok(BalanceDecision { target, next }),
                    Err(error) => Err(HandlerFailure::Execution(error)),
                }
            }
            fn build_candidate(&self, _: &$Input, decision: BalanceDecision, writer: &mut CandidateWriter<'_, NumericSchema, $Binding>) -> Result<Edited, HandlerFailure<MissingValue>> {
                let target = match writer.projected_entity(&decision.target) {
                    Ok(target) => target,
                    Err(error) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error))),
                };
                match writer.write_field(&target, select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"), Counter(decision.next)) {
                    Ok(()) => Ok(Edited),
                    Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error))),
                }
            }
        }
    }
}
pub use crate::worlds_certification_application_graph_correction_model_compensation_movement_rs_movement as movement;
movement!(
    Credit,
    CreditInput,
    CreditOperation,
    CreditBinding,
    CreditHandler,
    CREDITS,
    checked_add,
    "numeric-compensation.credit.input.v1",
    "numeric-compensation.credit.binding.v1",
    "numeric-compensation.credit.handler.v1"
);
movement!(
    Debit,
    DebitInput,
    DebitOperation,
    DebitBinding,
    DebitHandler,
    DEBITS,
    checked_sub,
    "numeric-compensation.debit.input.v1",
    "numeric-compensation.debit.binding.v1",
    "numeric-compensation.debit.handler.v1"
);

pub struct RegisterCredit;
impl worth_query_decl::facade::application_schema::fragment::Registration<NumericSchema>
    for RegisterCredit
{
    fn register(
        schema: worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<
            NumericSchema,
        >,
    ) -> Result<
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<
            NumericSchema,
        >,
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema
            .declared_operation(
                CreditOperation::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<CreditBinding>())
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
    schema
        .declared_operation(
            DebitOperation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .application_mutation_binding::<DebitBinding>()
}

pub struct Feature;
impl ApplicationFeature<NumericSchema> for Feature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "numeric-compensation.feature.v1";
}
pub struct Completion;
impl ApplicationActionDelivery<NumericSchema, CreditBinding> for Completion {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "numeric-compensation.credit.completion.v1";
}
impl ApplicationActionDelivery<NumericSchema, DebitBinding> for Completion {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "numeric-compensation.debit.completion.v1";
}
pub fn feature() -> ApplicationFeatureSpec {
    ApplicationFeatureSpec::root::<NumericSchema, Feature>()
        .action::<CreditBinding, Completion>()
        .finish_action()
        .action::<DebitBinding, Completion>()
        .finish_action()
        .finish()
}
