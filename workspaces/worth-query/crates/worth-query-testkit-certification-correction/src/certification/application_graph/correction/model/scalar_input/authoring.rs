//! Ordinary scalar mutation captures the original binding/input/publication.
use super::super::{
    edit::{DenialBinding, Edited, MissingValue, ResultBinding},
    schema::*,
};
use super::{queries::inspection, Value};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::worth_query_mutation_binding;
use worth_query_host::facade::{
    declaration::{application_operation::*, application_query::*, application_schema::*},
    primary_graph::*,
    *,
};
#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Edit {
    pub key: String,
    pub value: u64,
}
worth_query_structured_value_binding!(pub InputBinding for Edit { identity: "numeric-scalar.edit-input.v1" });
worth_query_operation!(pub SetScalar for NumericSchema, input InputBinding;
    writes [Value]
);

fn key(input: &Edit) -> String {
    input.key.clone()
}
worth_query_mutation_binding!(pub Binding for Edit, schema NumericSchema,
    identity "numeric-scalar.edit-binding.v1", input InputBinding, operation SetScalar, result ResultBinding,
    idempotency String, identity "numeric-scalar.edit-key.v1",
    decision WorthQueryInvariantMutationTarget<NumericSchema, Number>, denial DenialBinding,
    handler identity "numeric-scalar.edit-handler.v1", program required, inspection_disclosure Disclosure,
    outputs NoApplicationMutationOutputs,
    principal ActorBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key,
    field select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"), value key,);
pub struct Disclosure;
impl ApplicationSourceDisclosureBinding<NumericSchema> for Disclosure {
    const IDENTITY: &'static str = "numeric-scalar.original-source.v1";
    type Source = Binding;
    type Disclosure = inspection::Binding;
    fn disclosure_parameters(
        _: &Edit,
    ) -> Result<
        ApplicationQueryParameterSet<inspection::Query>,
        ApplicationSourceDisclosureParameterDenial,
    > {
        Ok(ApplicationQueryParameterSet::new())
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
        input: &Edit,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, Binding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        HandlerFailure<MissingValue>,
    > {
        let target = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(target) => target,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        if let Err(cause) = reader.field(&target, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarFacts, "Value")) {
            return Err(HandlerFailure::Execution(cause));
        }
        match reader.mutation_target(&target) {
            Ok(target) => Ok(target),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Edit,
        target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        writer: &mut CandidateWriter<'_, NumericSchema, Binding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        let result = writer
            .projected_entity(&target)
            .and_then(|target| writer.write_field(&target, select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarFacts, "Value"), input.value));
        match result {
            Ok(()) => Ok(Edited),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<NumericSchema>,
) -> ApplicationSchemaDeclarationBuilder<NumericSchema> {
    schema
        .operation(
            SetScalar::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_projection_work_budget(SetScalar::reference(), 8)
        .operation_read_field(
            SetScalar::reference(),
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
        )
        .operation_read_field(SetScalar::reference(), select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarFacts, "Value"))
        .operation_write(SetScalar::reference(), select_field::<_, _, _, u64, _, _>(NumericModel, Number, crate::facade::certification::application_graph::correction::model::schema::storage_model::ScalarFacts, "Value"))
        .application_mutation_binding::<Binding>()
}
