//! The declared root is retired while a same-kind collateral record is mutated.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Input {
    pub key: String,
    pub collateral_third_observation: bool,
}
worth_query_structured_value_binding!(pub InputBinding for Input {identity: "native-record-patterns.complete-retire-input.v1"});
worth_query_operation!(pub Retire for Schema, input InputBinding;
    writes [AnnotationNote]
);
worth_query_operation_reads!(Retire => [Record]);
impl OperationDeletes<Retire> for Record {}
pub struct Outputs;
pub struct Retired;
impl WorthQueryApplicationOutputRole for Retired {
    type Schema = Schema;
    type Contract = Outputs;
    type Entity = Record;
    type Action = WorthQueryRetireOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "complete-retired";
}
impl ApplicationMutationOutputContract<Schema> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[Retired::DESCRIPTOR];
}
fn scope(_: &Input) -> String {
    "neighbour".to_owned()
}
pub struct Decision {
    root: WorthQueryInvariantMutationTarget<Schema, Record>,
    collateral: WorthQueryInvariantMutationTarget<Schema, Record>,
}
worth_query_mutation_binding!(pub Binding for Input, schema Schema,
    identity "native-record-patterns.complete-retire.v1", input InputBinding,
    operation Retire, result authoring::ResultBinding,
    idempotency String, identity "native-record-patterns.complete-retire-key.v1",
    decision Decision, denial authoring::DenialBinding,
    handler identity "native-record-patterns.complete-retire-handler.v1",
    program required, outputs Outputs,
    principal Actor, mapping Mapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key, field select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"), value scope,
);
impl ApplicationDeclaredOperation<Schema> for Retire {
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
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, First, "FirstValue"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Second, "SecondValue"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Second, "SecondRequired"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Third, "ThirdValue"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(
                    PatternModel,
                    Record,
                    crate::aspect_patterns::one_of::sparse::annotation::Annotation,
                    "Value",
                ),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(
                    PatternModel,
                    Record,
                    crate::aspect_patterns::one_of::sparse::annotation::Annotation,
                    "Note",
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
            .operation_delete(Self::reference(), Record::reference())
    }
}
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        input: &Input,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<Decision, HandlerFailure<authoring::Denial>> {
        let decision = (|| {
            let root = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"),
                input.key.clone(),
            )?;
            let collateral = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"),
                "neighbour".to_owned(),
            )?;
            reader.entity(&root, Record::reference())?;
            for entity in [&root, &collateral] {
                reader.field(
                    entity,
                    select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"),
                )?;
                reader.field(
                    entity,
                    select_field::<_, _, _, u64, _, _>(PatternModel, Record, First, "FirstValue"),
                )?;
                reader.field(
                    entity,
                    select_field::<_, _, _, u64, _, _>(PatternModel, Record, Second, "SecondValue"),
                )?;
                reader.field(
                    entity,
                    select_field::<_, _, _, u64, _, _>(
                        PatternModel,
                        Record,
                        Second,
                        "SecondRequired",
                    ),
                )?;
                reader.field(
                    entity,
                    select_field::<_, _, _, u64, _, _>(
                        PatternModel,
                        Record,
                        crate::aspect_patterns::one_of::sparse::annotation::Annotation,
                        "Value",
                    ),
                )?;
                reader.field(
                    entity,
                    select_field::<_, _, _, u64, _, _>(
                        PatternModel,
                        Record,
                        crate::aspect_patterns::one_of::sparse::annotation::Annotation,
                        "Note",
                    ),
                )?;
            }
            if !input.collateral_third_observation {
                reader.field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(PatternModel, Record, Third, "ThirdValue"),
                )?;
            }
            reader.field(
                &collateral,
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Third, "ThirdValue"),
            )?;
            Ok(Decision {
                root: reader.mutation_target(&root)?,
                collateral: reader.mutation_target(&collateral)?,
            })
        })();
        match decision {
            Ok(value) => Ok(value),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        _: &Input,
        decision: Decision,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<authoring::Edited, HandlerFailure<authoring::Denial>> {
        let result = (|| {
            let root = writer.projected_entity(&decision.root)?;
            let collateral = writer.projected_entity(&decision.collateral)?;
            writer.write_field(
                &collateral,
                select_field::<_, _, _, u64, _, _>(
                    PatternModel,
                    Record,
                    crate::aspect_patterns::one_of::sparse::annotation::Annotation,
                    "Note",
                ),
                78,
            )?;
            writer.delete_entity(Record::reference(), &root)?;
            writer.retire_output::<Retired>(&root)
        })();
        match result {
            Ok(()) => Ok(authoring::Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
