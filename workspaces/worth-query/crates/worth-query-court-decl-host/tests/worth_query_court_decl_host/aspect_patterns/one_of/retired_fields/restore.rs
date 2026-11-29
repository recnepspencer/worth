//! A complete native image initializes a genuine successor in the retained scope.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Input {
    pub image: Image,
}
worth_query_structured_value_binding!(pub InputBinding for Input {identity: "native-record-patterns.complete-restore-input.v1"});
worth_query_operation!(pub Restore for Schema, input InputBinding);
worth_query_operation_reads!(Restore => [Record]);
impl OperationCreates<Restore> for Record {}
pub struct Outputs;
pub struct Created;
impl WorthQueryApplicationOutputRole for Created {
    type Schema = Schema;
    type Contract = Outputs;
    type Entity = Record;
    type Action = WorthQueryCreateOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "complete-restored";
}
impl ApplicationMutationOutputContract<Schema> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[Created::DESCRIPTOR];
}
fn scope(_: &Input) -> String {
    "neighbour".to_owned()
}
worth_query_mutation_binding!(pub Binding for Input, schema Schema,
    identity "native-record-patterns.complete-restore.v1", input InputBinding,
    operation Restore, result authoring::ResultBinding,
    idempotency String, identity "native-record-patterns.complete-restore-key.v1",
    decision WorthQueryInvariantMutationTarget<Schema, Record>, denial authoring::DenialBinding,
    handler identity "native-record-patterns.complete-restore-handler.v1",
    program required, outputs Outputs,
    principal Actor, mapping Mapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key, field select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"), value scope,
);
impl ApplicationDeclaredOperation<Schema> for Restore {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema
            .operation_projection_work_budget(Self::reference(), 64)
            .operation_read_entity(Self::reference(), Record::reference())
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, First, "FirstValue"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Second, "SecondValue"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Second, "SecondRequired"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Third, "ThirdValue"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(
                    PatternModel,
                    Record,
                    crate::aspect_patterns::one_of::sparse::annotation::Annotation,
                    "Value",
                ),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(
                    PatternModel,
                    Record,
                    crate::aspect_patterns::one_of::sparse::annotation::Annotation,
                    "Note",
                ),
            )
            .operation_create(Self::reference(), Record::reference())
    }
}
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        _: &Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Record>, HandlerFailure<authoring::Denial>>
    {
        let result = (|| {
            let context = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"),
                "neighbour".to_owned(),
            )?;
            reader.field(
                &context,
                select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"),
            )?;
            reader.mutation_target(&context)
        })();
        match result {
            Ok(value) => Ok(value),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        input: &Input,
        context: WorthQueryInvariantMutationTarget<Schema, Record>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<authoring::Edited, HandlerFailure<authoring::Denial>> {
        let result = (|| {
            let context = writer.projected_entity(&context)?;
            let root = writer.create_entity_in_context(
                &context,
                Record::reference(),
                WorthQueryApplicationEntityKey::new(&input.image.key).unwrap(),
            )?;
            writer.initialize_field(
                &root,
                select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"),
                input.image.key.clone(),
            )?;
            if let Some(value) = input.image.row.first {
                writer.initialize_field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(PatternModel, Record, First, "FirstValue"),
                    value,
                )?;
            }
            if let Some(value) = input.image.row.second {
                writer.initialize_field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(PatternModel, Record, Second, "SecondValue"),
                    value,
                )?;
            }
            if let Some(value) = input.image.row.required {
                writer.initialize_field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(
                        PatternModel,
                        Record,
                        Second,
                        "SecondRequired",
                    ),
                    value,
                )?;
            }
            if let Some(value) = input.image.row.third {
                writer.initialize_field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(PatternModel, Record, Third, "ThirdValue"),
                    value,
                )?;
            }
            if let Some(value) = input.image.annotation {
                writer.initialize_field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(
                        PatternModel,
                        Record,
                        crate::aspect_patterns::one_of::sparse::annotation::Annotation,
                        "Value",
                    ),
                    value,
                )?;
            }
            if let Some(value) = input.image.note {
                writer.initialize_field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(
                        PatternModel,
                        Record,
                        crate::aspect_patterns::one_of::sparse::annotation::Annotation,
                        "Note",
                    ),
                    value,
                )?;
            }
            writer.create_output::<Created>(&root)
        })();
        match result {
            Ok(()) => Ok(authoring::Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
