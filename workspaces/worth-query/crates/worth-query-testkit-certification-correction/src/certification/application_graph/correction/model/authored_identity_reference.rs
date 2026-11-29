//! An authored relation retains its original physical endpoint across restoration.
use super::{
    authentication::*,
    authored_identity_model::{AuthoredReference, Target},
    edit::{DenialBinding, Edited, MissingValue, ResultBinding},
    host,
    schema::*,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::worth_query_mutation_binding;
use worth_query_host::facade::{
    application_entry::*,
    declaration::{application_operation::*, application_program::*, application_schema::*},
    primary_graph::*,
    runtime::ExecutionAllocationPolicy,
    *,
};
use worth_relational::facade::identity::EntityId;

#[derive(Clone, Debug, worth_foundational::facade::WorthValue)]
pub struct Inspect {
    pub key: String,
    pub original: ((u32, u64), u32),
}
impl Inspect {
    pub fn scope_key(input: &Self) -> String {
        input.key.clone()
    }
}
worth_query_structured_value_binding!(pub Input for Inspect { identity: "authored-identity.inspect.input.v1" });
worth_query_operation!(pub Operation for NumericSchema, input Input;
    writes [Primary]
);
worth_query_operation_reads!(Operation => [Number, AuthoredReference]);

pub struct Decision {
    pub target: Target,
    pub value: u64,
}
worth_query_mutation_binding!(
    pub Binding for Inspect, schema NumericSchema,
    identity "authored-identity.inspect.v1", input Input, operation Operation, result ResultBinding,
    idempotency String, identity "authored-identity.command.v1",
    decision Decision, denial DenialBinding,
    handler identity "authored-identity.inspect.v1", outputs NoApplicationMutationOutputs,
    principal ActorBinding, mapping ExternalMapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key,
    field select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"), value Inspect::scope_key,
);
pub static STALE: AtomicUsize = AtomicUsize::new(0);
pub struct Handler;
impl OperationHandler<NumericSchema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Inspect,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, Binding>,
    ) -> Result<Decision, HandlerFailure<MissingValue>> {
        let parent = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(entity) => entity,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let references = match reader
            .reader()
            .decision_relations_from(AuthoredReference::reference(), &parent)
        {
            Ok(references) => references,
            Err(cause) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    cause,
                )))
            }
        };
        if references.is_empty() {
            STALE.fetch_add(1, Ordering::SeqCst);
            return Err(HandlerFailure::Domain(MissingValue));
        }
        let [original] = references.as_slice() else {
            panic!("the original authored reference is unique");
        };
        assert_eq!(
            identity_coordinates(original.to().entity_id()),
            input.original,
            "the live reference must name the full original receipt identity"
        );
        let value = match reader.field(
            original.to(),
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        ) {
            Ok(Some(value)) => value,
            Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        match reader.field(
            &parent,
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        ) {
            Ok(Some(_)) => (),
            Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        }
        match reader.mutation_target(&parent) {
            Ok(target) => Ok(Decision {
                target,
                value: value.0,
            }),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        _: &Inspect,
        decision: Decision,
        writer: &mut CandidateWriter<'_, NumericSchema, Binding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        let parent = match writer.projected_entity(&decision.target) {
            Ok(entity) => entity,
            Err(cause) => {
                return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                    cause,
                )))
            }
        };
        match writer.write_field(
            &parent,
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
            Counter(decision.value),
        ) {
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
            Operation::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .operation_read_entity(Operation::reference(), Number::reference())
        .operation_read_field(
            Operation::reference(),
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
        )
        .operation_read_field(
            Operation::reference(),
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        )
        .operation_read_relation(Operation::reference(), AuthoredReference::reference())
        .operation_write(
            Operation::reference(),
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        )
        .application_mutation_binding::<Binding>()
}
pub struct Feature;
impl ApplicationFeature<NumericSchema> for Feature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "authored-identity.reference.feature.v1";
}
pub struct Completion;
impl ApplicationActionDelivery<NumericSchema, Binding> for Completion {
    type Mode = ApplicationSourceCompletion;
    const IDENTITY: &'static str = "authored-identity.inspect.completion.v1";
}
pub fn feature() -> ApplicationFeatureSpec {
    ApplicationFeatureSpec::root::<NumericSchema, Feature>()
        .action::<Binding, Completion>()
        .finish_action()
        .finish()
}
pub fn identity_coordinates(identity: EntityId) -> ((u32, u64), u32) {
    (
        (identity.partition_value(), identity.local_slot_value()),
        identity.generation_value(),
    )
}
