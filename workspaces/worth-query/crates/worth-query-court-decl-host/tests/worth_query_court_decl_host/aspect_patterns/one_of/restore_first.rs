//! Separate inverse operation: no recursive retained-preimage demand.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Restore {
    pub key: String,
    pub row: query::Row,
}
worth_query_structured_value_binding!(pub Input for Restore { identity: "native-record-patterns.restore-first-input.v1" });
worth_query_operation!(pub RestoreFirst for Schema, input Input);

worth_query_operation_removes_aspects!(RestoreFirst => [Second, Third]);
impl ApplicationDeclaredOperation<Schema> for RestoreFirst {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema
            .operation_projection_work_budget(Self::reference(), 32)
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
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, First, "FirstValue"),
            )
            .operation_remove_aspect(Self::reference(), Second::reference())
            .operation_remove_aspect(Self::reference(), Third::reference())
    }
}
fn key(input: &Restore) -> String {
    input.key.clone()
}
worth_query_mutation_binding!(pub Binding for Restore, schema Schema,
    identity "native-record-patterns.restore-first.v1", input Input,
    operation RestoreFirst, result authoring::ResultBinding,
    idempotency String, identity "native-record-patterns.restore-first-key.v1",
    decision ObservedTarget<Record>, denial authoring::DenialBinding,
    handler identity "native-record-patterns.restore-first-handler.v1",
    program required, outputs NoApplicationMutationOutputs,
    principal Actor, mapping Mapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key,
    field select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"), value key,
);
pub fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    schema
        .declared_operation::<RestoreFirst>(
            RestoreFirst::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .application_mutation_binding::<Binding>()
}
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }
    fn decide(
        &self,
        input: &Restore,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<ObservedTarget<Record>, HandlerFailure<authoring::Denial>> {
        // This input promises one complete First image. Missing a required
        // sibling must never inherit that sibling from a different live image.
        if !matches!(
            input.row,
            query::Row {
                class: 1,
                first: Some(_),
                second: None,
                required: None,
                third: None
            }
        ) {
            return Err(HandlerFailure::Domain(authoring::Denial::InvalidRestore));
        }
        let decision = (|| {
            let mut view = reader
                .fragment(PatternModel)
                .map_err(HandlerExecutionDenial::new)?;
            let item = view
                .resolve(
                    select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key")
                        .resolve()
                        .map_err(HandlerExecutionDenial::new)?,
                    input.key.clone(),
                )
                .map_err(HandlerExecutionDenial::new)?;
            let mut work = |_, _| Ok(());
            let meaning = view
                .read(&item, Meaning, &mut work)
                .map_err(HandlerExecutionDenial::new)?;
            Ok((
                Some(meaning.class()),
                view.target(&item).map_err(HandlerExecutionDenial::new)?,
            ))
        })();
        match decision {
            Ok((Some(2), target)) => Ok(target),
            Ok(_) => Err(HandlerFailure::Domain(authoring::Denial::WrongSourceClass)),
            Err(error) => Err(HandlerFailure::Execution(error)),
        }
    }
    fn build_candidate(
        &self,
        input: &Restore,
        target: ObservedTarget<Record>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<authoring::Edited, HandlerFailure<authoring::Denial>> {
        let Some(first) = input.row.first else {
            return Err(HandlerFailure::Domain(authoring::Denial::InvalidRestore));
        };
        let effect = (|| {
            let mut view = writer.fragment(PatternModel)?;
            let root = view.target(&target)?;
            let mut work = |_, _| Ok(());
            view.write_one_of(
                &root,
                &MeaningRow::First(FirstRow { first_value: first }),
                &mut work,
            )
        })();
        match effect {
            Ok(()) => Ok(authoring::Edited),
            Err(error) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(
                error,
            ))),
        }
    }
}
