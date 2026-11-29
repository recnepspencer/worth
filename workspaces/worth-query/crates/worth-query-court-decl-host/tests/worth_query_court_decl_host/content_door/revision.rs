//! Recorded inverse restores genuine Native content custody, not rendered data.
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{application_aftermath::*, application_query::*};
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Revise {
    pub key: String,
    pub samples: Vec<i64>,
    pub reference: Vec<u8>,
}
worth_query_structured_value_binding!(pub Input for Revise { identity: "content-revision.input.v1" });
#[derive(Debug)]
pub struct Revised;
worth_query_structured_value_binding!(pub ResultBinding for Revised { identity: "content-revision.result.v1" });
worth_query_operation!(pub ReviseSamples for Schema, input Input; access { read_fields: [select_field::<_, _, _, String, _, _>(ContentModel, Record, super::Identity, "Key"), select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(ContentModel, Record, Samples, "Values")]; writes: [select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(ContentModel, Record, Samples, "Values")]; });
fn key(input: &Revise) -> String {
    input.key.clone()
}
worth_query_mutation_binding!(pub Binding for Revise, schema Schema,
 identity "content-revision.binding.v1", input Input, operation ReviseSamples, result ResultBinding,
 idempotency String, identity "content-revision.idempotency.v1", decision WorthQueryInvariantMutationTarget<Schema, Record>,
 denial operation::DenialBinding, handler identity "content-revision.handler.v1", program required, outputs NoApplicationMutationOutputs,
 principal Actor, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
 scope Key, field select_field::<_, _, _, String, _, _>(ContentModel, Record, super::Identity, "Key"), value key,
);
pub struct Handler;
impl OperationHandler<Schema, Binding> for Handler {
    fn decide(
        &self,
        input: &Revise,
        reader: &mut DecisionReader<'_, '_, '_, Schema, Binding>,
    ) -> Result<WorthQueryInvariantMutationTarget<Schema, Record>, HandlerFailure<operation::Denial>>
    {
        let result = (|| {
            let row = reader.resolve_entity(
                select_field::<_, _, _, String, _, _>(ContentModel, Record, super::Identity, "Key"),
                input.key.clone(),
            )?;
            reader
                .content(&row, samples())
                .map_err(HandlerExecutionDenial::new)?;
            reader.mutation_target(&row)
        })();
        match result {
            Ok(row) => Ok(row),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        input: &Revise,
        target: WorthQueryInvariantMutationTarget<Schema, Record>,
        writer: &mut CandidateWriter<'_, Schema, Binding>,
    ) -> Result<Revised, HandlerFailure<operation::Denial>> {
        let result = (|| {
            let row = writer
                .projected_entity(&target)
                .map_err(HandlerExecutionDenial::new)?;
            if input.reference.is_empty() {
                let grid = codec::Grid {
                    rows: 1,
                    columns: input.samples.len() as u32,
                    samples: input.samples.clone(),
                    corrupt_result: false,
                    swallow_sink_refusal: false,
                    cancel_during_encoding: None,
                };
                writer
                    .write_content(&row, samples(), &grid)
                    .map_err(HandlerExecutionDenial::new)
            } else {
                let id = ContentRefId(
                    input
                        .reference
                        .as_slice()
                        .try_into()
                        .expect("correction carries a full identity"),
                );
                writer
                    .write_field(
                        &row,
                        select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(
                            ContentModel,
                            Record,
                            Samples,
                            "Values",
                        ),
                        BoundReference::new(id),
                    )
                    .map_err(HandlerExecutionDenial::new)
            }
        })();
        match result {
            Ok(()) => Ok(Revised),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
pub struct RegisterRevision;
impl worth_query_decl::facade::application_schema::fragment::Registration<Schema>
    for RegisterRevision
{
    fn register(
        schema: worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<
            Schema,
        >,
    ) -> Result<
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationBuilder<Schema>,
        worth_query_decl::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema
            .declared_operation(
                ReviseSamples::reference()
                    .definition()
                    .no_external_effect()
                    .no_aftermath()
                    .finish(),
            )
            .application_mutation_binding::<Binding>())
    }
}

impl worth_query_declaration::facade::application_schema::OperationWrites<ReviseSamples>
    for Values
{
}
