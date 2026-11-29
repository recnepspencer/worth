//! The irreversible inverse and independent edits use an ordinary installed handler.
use super::{
    edit::{DenialBinding, Edited, MissingValue, ResultBinding, Value},
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::worth_query_mutation_binding;
use worth_query_host::facade::{
    declaration::{application_operation::*, application_schema::*},
    primary_graph::*,
    *,
};
#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct OtherEdit {
    pub key: String,
    pub value: Value,
}
worth_query_structured_value_binding!(pub OtherInputBinding for OtherEdit { identity: "numeric-correction.other-input.v1" });
worth_query_operation!(pub EditOther for NumericSchema, input OtherInputBinding;
    writes [Primary, Ceiling, ReadEnabled]
);

pub fn key(input: &OtherEdit) -> String {
    input.key.clone()
}
worth_query_mutation_binding!(
    pub OtherBinding for OtherEdit, schema NumericSchema,
    identity "numeric-correction.other-binding.v1", input OtherInputBinding,
    operation EditOther, result ResultBinding,
    idempotency String, identity "numeric-correction.other-key.v1",
    decision WorthQueryInvariantMutationTarget<NumericSchema, Number>, denial DenialBinding,
    handler identity "numeric-correction.other-handler.v1",
    inspection_disclosure super::causal_inspection::SourceOnlyDisclosure,
    outputs NoApplicationMutationOutputs,
    principal ActorBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key,
    field select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"), value key,
);
pub struct Handler;
pub static DECISIONS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub static CANDIDATES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn handler_contacts() -> (usize, usize) {
    (
        DECISIONS.load(std::sync::atomic::Ordering::Relaxed),
        CANDIDATES.load(std::sync::atomic::Ordering::Relaxed),
    )
}
impl OperationHandler<NumericSchema, OtherBinding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &OtherEdit,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, OtherBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        HandlerFailure<MissingValue>,
    > {
        DECISIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let root = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(root) => root,
            Err(error) => return Err(HandlerFailure::Execution(error)),
        };
        let present = match input.value {
            Value::AdjacentPrimary(_) | Value::Calculated(_) => {
                return Err(HandlerFailure::Domain(MissingValue))
            }
            Value::Primary(value) => {
                match reader.field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(
                        NumericModel,
                        Number,
                        NumberFacts,
                        "Ceiling",
                    ),
                ) {
                    Ok(Some(ceiling)) if value <= ceiling => {}
                    Ok(_) => return Err(HandlerFailure::Domain(MissingValue)),
                    Err(cause) => return Err(HandlerFailure::Execution(cause)),
                }
                reader
                    .field(
                        &root,
                        select_field::<_, _, _, Counter, _, _>(
                            NumericModel,
                            Number,
                            NumberFacts,
                            "Primary",
                        ),
                    )
                    .map(|value| value.is_some())
            }
            Value::Ceiling(_) => reader
                .field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(
                        NumericModel,
                        Number,
                        NumberFacts,
                        "Ceiling",
                    ),
                )
                .map(|value| value.is_some()),
            Value::Secondary(_) => reader
                .field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(
                        NumericModel,
                        Number,
                        NumberFacts,
                        "Secondary",
                    ),
                )
                .map(|value| value.is_some()),
            Value::ReadEnabled(_) => reader
                .field(
                    &root,
                    select_field::<_, _, _, bool, _, _>(
                        NumericModel,
                        Number,
                        NumberFacts,
                        "ReadEnabled",
                    ),
                )
                .map(|value| value.is_some()),
        };
        match present {
            Ok(true) => {}
            Ok(false) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(error) => return Err(HandlerFailure::Execution(error)),
        }
        match reader.mutation_target(&root) {
            Ok(target) => Ok(target),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        input: &OtherEdit,
        target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        writer: &mut CandidateWriter<'_, NumericSchema, OtherBinding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        CANDIDATES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let target = match writer.projected_entity(&target) {
            Ok(target) => target,
            Err(error) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    error,
                )))
            }
        };
        let written = match input.value {
            Value::AdjacentPrimary(_) | Value::Calculated(_) => {
                return Err(HandlerFailure::Domain(MissingValue))
            }
            Value::Primary(value) => writer.write_field(
                &target,
                select_field::<_, _, _, Counter, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "Primary",
                ),
                Counter(value),
            ),
            Value::Ceiling(value) => writer.write_field(
                &target,
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
                value,
            ),
            Value::Secondary(value) => writer.write_field(
                &target,
                select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Secondary"),
                value,
            ),
            Value::ReadEnabled(value) => writer.write_field(
                &target,
                select_field::<_, _, _, bool, _, _>(
                    NumericModel,
                    Number,
                    NumberFacts,
                    "ReadEnabled",
                ),
                value,
            ),
        };
        match written {
            Ok(()) => Ok(Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
