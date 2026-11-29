//! Ordinary optional-operand authoring with its own original source disclosure.
use super::{
    causal_inspection::query,
    edit::{DenialBinding, Edited, MissingValue, ResultBinding},
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::worth_query_mutation_binding;
use worth_query_host::facade::{
    declaration::{application_operation::*, application_query::*, application_schema::*},
    primary_graph::*,
    *,
};

#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct OperandEdit {
    pub key: String,
    pub value: Option<u64>,
}
worth_query_structured_value_binding!(pub InputBinding for OperandEdit { identity: "numeric-correction.operand-input.v1" });
worth_query_operation!(pub EditOperand for NumericSchema, input InputBinding;
    writes [Operand]
);

fn key(input: &OperandEdit) -> String {
    input.key.clone()
}
worth_query_mutation_binding!(
    pub OperandBinding for OperandEdit, schema NumericSchema,
    identity "numeric-correction.operand-binding.v1", input InputBinding,
    operation EditOperand, result ResultBinding,
    idempotency String, identity "numeric-correction.operand-key.v1",
    decision WorthQueryInvariantMutationTarget<NumericSchema, Number>, denial DenialBinding,
    handler identity "numeric-correction.operand-handler.v1",
    program required,
    inspection_disclosure Disclosure,
    outputs NoApplicationMutationOutputs,
    principal ActorBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key,
    field select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"), value key,
);

pub struct Disclosure;
impl ApplicationSourceDisclosureBinding<NumericSchema> for Disclosure {
    const IDENTITY: &'static str = "numeric-correction.operand-source.v1";
    type Source = OperandBinding;
    type Disclosure = query::Binding;
    fn disclosure_parameters(
        _: &OperandEdit,
    ) -> Result<
        ApplicationQueryParameterSet<query::Query>,
        ApplicationSourceDisclosureParameterDenial,
    > {
        Ok(ApplicationQueryParameterSet::new())
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
    schema
        .operation(
            EditOperand::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(EditOperand::reference(), 8)
        .operation_read_field(
            EditOperand::reference(),
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
        )
        .operation_read_field(
            EditOperand::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
        )
        .operation_read_field(
            EditOperand::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Operand"),
        )
        .operation_write(
            EditOperand::reference(),
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Operand"),
        )
        .application_mutation_binding::<OperandBinding>()
}

pub struct Handler;
impl OperationHandler<NumericSchema, OperandBinding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &OperandEdit,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, OperandBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        HandlerFailure<MissingValue>,
    > {
        let root = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(root) => root,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        match reader.field(
            &root,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
        ) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        // Complete the actual optional read before writing; propagate unavailable reads.
        if let Err(error) = reader.field(
            &root,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Operand"),
        ) {
            return Err(HandlerFailure::Execution(error));
        }
        match reader.mutation_target(&root) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        input: &OperandEdit,
        target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        writer: &mut CandidateWriter<'_, NumericSchema, OperandBinding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        let target = match writer.projected_entity(&target) {
            Ok(target) => target,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        match writer.write_optional_field(
            &target,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Operand"),
            input.value,
        ) {
            Ok(()) => Ok(Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
