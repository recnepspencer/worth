use super::*;
use worth_query_host::facade::primary_graph::HandlerFailure;
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Edit {
    pub key: String,
    pub value: u64,
}
#[derive(Clone, Debug)]
pub struct Edited;
#[derive(Clone, Debug, Eq, PartialEq, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub enum Denial {
    InvalidModelGraph,
    ModelMismatch,
    ValueOutOfRange,
}
worth_query_structured_value_binding!(pub ResultBinding for Edited { identity: "owned-model.edit-result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "owned-model.denial.v1" });
worth_query_value_binding!(pub ProducerDenialBinding for Denial { identity: "owned-model.producer-denial.v1", scalar: String, canonical: ValueDecodeBounds::new(64, 32, 4, 4), });
macro_rules! edit_binding {
    ($module:ident, $operation:ident, $entity:ident, $key:ty = $key_field:expr, $value:ty = $value_field:expr, $identity:literal) => {
        pub mod $module {
            use super::*;
            #[derive(Clone, Debug, WorthValue)]
            #[worth_value(crate = "worth_query_decl::facade::application_schema")]
            pub struct Intent(pub Edit);
            worth_query_structured_value_binding!(pub Input for Intent { identity: $identity });
            worth_query_operation!(pub $operation for Schema, input Input; access { read_fields: [$key_field, $value_field]; writes: [$value_field]; });
            impl OperationWrites<$operation> for $value {}
            fn scope(input: &Intent) -> String { input.0.key.clone() }
            worth_query_mutation_binding!(pub Binding for Intent, schema Schema,
                identity $identity, input Input, operation $operation, result ResultBinding,
                idempotency String, identity $identity, decision WorthQueryInvariantMutationTarget<Schema, $entity>, denial DenialBinding,
                handler identity $identity, program required, outputs NoApplicationMutationOutputs,
                principal Actor, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
                scope $key, field $key_field, value scope,
            );
            pub struct Handler;
            impl OperationHandler<Schema, Binding> for Handler {
                fn decide(&self, input: &Intent, reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>) -> Result<WorthQueryInvariantMutationTarget<Schema, $entity>, HandlerFailure<Denial>> {
                    if input.0.value>1000 { return Err(HandlerFailure::Domain(Denial::ValueOutOfRange)); }
                    let result = (|| { let entity = reader.resolve_entity($key_field, input.0.key.clone())?; reader.field(&entity, $value_field)?; reader.mutation_target(&entity) })();
                    match result { Ok(target) => Ok(target), Err(error) => Err(HandlerFailure::Execution(error)) }
                }
                fn build_candidate(&self, input: &Intent, target: WorthQueryInvariantMutationTarget<Schema, $entity>, writer: &mut CandidateWriter<'_, Schema, Binding>) -> Result<Edited, HandlerFailure<Denial>> {
                    let result = writer.projected_entity(&target).and_then(|entity| writer.write_field(&entity, $value_field, input.0.value));
                    match result { Ok(()) => Ok(Edited), Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(error))) }
                }
            }
        }
    };
}
edit_binding!(
    model,
    PatchModel,
    Model,
    <ModelFactsRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("modelkey") }>>::Selector = ModelFactsRow::COL.modelkey,
    <ModelFactsRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("modelvalue") }>>::WriteMarker = ModelFactsRow::COL.modelvalue,
    "owned-model.edit-source.v1"
);
edit_binding!(
    member,
    PatchMember,
    Member,
    MemberKey = MemberKey::at("MemberKey"),
    MemberValue = MemberValue::at("MemberValue"),
    "owned-model.edit-member.v1"
);
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    schema
        .declared_operation::<model::PatchModel>(
            model::PatchModel::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .application_mutation_binding::<model::Binding>()
        .declared_operation::<member::PatchMember>(
            member::PatchMember::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .application_mutation_binding::<member::Binding>()
}
