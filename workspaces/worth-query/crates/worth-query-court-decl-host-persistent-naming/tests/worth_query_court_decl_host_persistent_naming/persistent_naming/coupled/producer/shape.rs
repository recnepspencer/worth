//! The authored edit that demands the producer's output: it writes the
//! model's value and, when `collide`, also creates and names one member under
//! the very birth the producer's primary takes, so the envelope's composed
//! plan mints one name twice.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;

#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Intent {
    pub key: String,
    pub value: u64,
    pub collide: bool,
}
worth_query_structured_value_binding!(pub Input for Intent { identity: "persistent-naming.shape.v1" });
worth_query_operation!(pub Shape for Schema, input Input; access {
    read_fields: [ModelFactsRow::COL.modelkey, ModelFactsRow::COL.modelvalue];
    writes: [ModelFactsRow::COL.modelvalue, select_field::<_, _, _, String, _, _>(Storage, Member, MemberFacts, "MemberKey"), select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue")];
    creates: [Member]; links: [ModelMember];
});
fn scope(input: &Intent) -> String {
    input.key.clone()
}
worth_query_mutation_binding!(pub Binding for Intent, schema Schema,
    identity "persistent-naming.shape.v1", input Input, operation Shape, result edit::ResultBinding,
    idempotency String, identity "persistent-naming.shape-key.v1", decision WorthQueryInvariantMutationTarget<Schema, Model>, denial edit::DenialBinding,
    handler identity "persistent-naming.shape-handler.v1", program required,
    coupled_outputs |visitor| { visitor.required::<super::StartPieces>(); },
    outputs NoApplicationMutationOutputs,
    principal Actor, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope ModelFactsRow::COL.modelkey, value scope,
);
impl WorthQueryApplicationRequiredOutputSource<Schema, super::StartPieces> for Binding {
    fn demand_from_source(
        input: &Intent,
    ) -> Result<super::Demand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(super::Demand(input.key.clone()))
    }
}

/// Members the edit to a registered value also creates and names, each
/// under its own occurrence, before its producer runs (#426).
static BEARS: std::sync::Mutex<std::collections::BTreeMap<u64, (String, String)>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Has the edit to `value` also create member `key` born under `occurrence`.
pub fn bear(value: u64, key: &str, occurrence: &str) {
    BEARS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(value, (key.to_owned(), occurrence.to_owned()));
}

fn borne(value: u64) -> Option<(String, String)> {
    BEARS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&value)
        .cloned()
}

pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        input: &Intent,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Model>, HandlerFailure<edit::Denial>>
    {
        let result = (|| {
            let model = reader.resolve_entity(ModelFactsRow::COL.modelkey, input.key.clone())?;
            reader.field(&model, ModelFactsRow::COL.modelvalue)?;
            reader.mutation_target(&model)
        })();
        match result {
            Ok(model) => Ok(model),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }

    fn build_candidate(
        &self,
        input: &Intent,
        model: WorthQueryInvariantMutationTarget<Schema, Model>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<edit::Edited, HandlerFailure<edit::Denial>> {
        let result = (|| {
            let model = writer.projected_entity(&model)?;
            writer.write_field(&model, ModelFactsRow::COL.modelvalue, input.value)?;
            if let Some((key, occurrence)) = borne(input.value) {
                let member = writer.create_entity_in_context(
                    &model,
                    Member::reference(),
                    WorthQueryApplicationEntityKey::new(key.clone()).unwrap(),
                )?;
                writer.initialize_field(
                    &member,
                    select_field::<_, _, _, String, _, _>(
                        Storage,
                        Member,
                        MemberFacts,
                        "MemberKey",
                    ),
                    key.clone(),
                )?;
                writer.initialize_field(
                    &member,
                    select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue"),
                    1,
                )?;
                writer.link(
                    ModelMember::reference(),
                    format!("owns:{key}"),
                    &model,
                    &member,
                )?;
                writer.name_created_entity(&member, outputs::birth(&occurrence, "authored"))?;
            }
            if input.collide {
                let key = format!("shape-{}-collide", input.key);
                let member = writer.create_entity_in_context(
                    &model,
                    Member::reference(),
                    WorthQueryApplicationEntityKey::new(key.clone()).unwrap(),
                )?;
                writer.initialize_field(
                    &member,
                    select_field::<_, _, _, String, _, _>(
                        Storage,
                        Member,
                        MemberFacts,
                        "MemberKey",
                    ),
                    key.clone(),
                )?;
                writer.initialize_field(
                    &member,
                    select_field::<_, _, _, u64, _, _>(Storage, Member, MemberFacts, "MemberValue"),
                    1,
                )?;
                writer.link(
                    ModelMember::reference(),
                    format!("owns:{key}"),
                    &model,
                    &member,
                )?;
                let occurrence = OccurrencePath::root(&super::occurrence(&input.key)).unwrap();
                let mut names = writer.naming_scope(occurrence);
                let birth = names.birth(MemberRole::Authored);
                names.name_entity(&member, birth)?;
            }
            Ok::<_, WorthQueryApplicationAttemptDenial>(())
        })();
        match result {
            Ok(()) => Ok(edit::Edited),
            Err(cause) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                cause,
            ))),
        }
    }
}

pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    schema
        .declared_operation::<Shape>(
            Shape::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .application_mutation_binding::<Binding>()
}

impl worth_query_decl::facade::application_schema::OperationWrites<Shape> for <ModelFactsRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<{ worth_query_decl::facade::application_schema::fragment::column_member("modelvalue") }>>::WriteMarker {}
