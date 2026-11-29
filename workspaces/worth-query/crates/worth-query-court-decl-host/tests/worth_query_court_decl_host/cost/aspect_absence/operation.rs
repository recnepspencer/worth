#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub enum Mode {
    Present,
    Absent,
    Discover,
}
#[derive(Clone, Debug)]
pub struct Copied(pub u64);
worth_query_structured_value_binding!(pub ResultBinding for Copied { identity: "class-read-cost.result.v1" });
#[derive(Clone, Debug)]
pub enum Denial {
    Absent,
    NotOneClass,
}
worth_query_structured_value_binding!(pub Input for Mode { identity: "class-read-cost.input.v1" });
worth_query_structured_value_binding!(pub Refusal for Denial { identity: "class-read-cost.denial.v1" });
worth_query_operation!(pub CopySelected for Schema, input Input;
    writes [Sink]
);

fn scope(_: &Mode) -> String {
    "record".into()
}
worth_query_mutation_binding!(pub Binding for Mode, schema Schema,
    identity "class-read-cost.binding.v1", input Input, operation CopySelected, result ResultBinding,
    idempotency u64, identity "class-read-cost.command.v1", decision Decision, denial Refusal,
    handler identity "class-read-cost.handler.v1", program required, outputs NoApplicationMutationOutputs,
    principal Actor, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key, field select_field::<_, _, _, String, _, _>(ClassModel, Record, Identity, "Key"), value scope,
);
pub struct Decision {
    target: WorthQueryInvariantMutationTarget<Schema, Record>,
    value: u64,
}
impl ApplicationDeclaredOperation<Schema> for CopySelected {
    fn declare_access(
        mut schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema = schema
            .operation_projection_work_budget(Self::reference(), 32)
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, String, _, _>(ClassModel, Record, Identity, "Key"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(ClassModel, Record, Identity, "Sink"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(ClassModel, Record, Identity, "Sink"),
            );
        schema = class_access::grant(schema);
        schema
    }
}
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        mode: &Mode,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<Decision, HandlerFailure<Denial>> {
        let result = (|| {
            let root = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(ClassModel, Record, Identity, "Key"),
                "record".to_owned(),
            )?;
            let value = match mode {
                Mode::Present => reader.field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(
                        ClassModel,
                        Record,
                        classes::Class3,
                        "value",
                    ),
                )?,
                Mode::Absent => reader.field(
                    &root,
                    select_field::<_, _, _, u64, _, _>(
                        ClassModel,
                        Record,
                        classes::Class1,
                        "value",
                    ),
                )?,
                Mode::Discover => {
                    let mut found = None;
                    let mut count = 0;
                    class_access::probe(reader, &root, &mut found, &mut count)?;
                    if count != 1 {
                        return Ok(Err(Denial::NotOneClass));
                    }
                    found
                }
            };
            let Some(value) = value else {
                return Ok(Err(Denial::Absent));
            };
            reader.field(
                &root,
                select_field::<_, _, _, u64, _, _>(ClassModel, Record, Identity, "Sink"),
            )?;
            Ok(Ok(Decision {
                target: reader.mutation_target(&root)?,
                value,
            }))
        })();
        match result {
            Ok(Ok(decision)) => Ok(decision),
            Ok(Err(denial)) => Err(HandlerFailure::Domain(denial)),
            Err(denial) => Err(HandlerFailure::Execution(denial)),
        }
    }
    fn build_candidate(
        &self,
        _: &Mode,
        decision: Decision,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<Copied, HandlerFailure<Denial>> {
        let result = writer.projected_entity(&decision.target).and_then(|root| {
            writer.write_field(
                &root,
                select_field::<_, _, _, u64, _, _>(ClassModel, Record, Identity, "Sink"),
                decision.value,
            )
        });
        match result {
            Ok(()) => Ok(Copied(decision.value)),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
