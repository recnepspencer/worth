use super::Identity;
use super::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Edit {
    pub mode: u64,
    pub samples: Vec<i64>,
    pub reference: Vec<u8>,
}
#[derive(Debug)]
pub struct Edited {
    pub before: Option<(ContentRefId, Vec<u8>)>,
    pub other: Option<ContentRefId>,
    pub version: Option<ContentRefId>,
    pub optional: Option<ContentRefId>,
}
#[derive(Clone, Debug)]
pub struct Denial;
worth_query_structured_value_binding!(pub InputBinding for Edit { identity: "content-door.input.v1" });
worth_query_structured_value_binding!(pub ResultBinding for Edited { identity: "content-door.result.v1" });
worth_query_structured_value_binding!(pub DenialBinding for Denial { identity: "content-door.denial.v1" });
worth_query_operation!(pub Change for Schema, input InputBinding;
    writes [UnboundValues, Values, OtherValues, VersionedValues]
);

worth_query_operation_creates!(Change => [Record]);
worth_query_operation_removes_aspects!(Change => [Samples]);
worth_query_operation_links!(Change=>[ContainsSamples]);
fn key(_: &Edit) -> String {
    "record".into()
}
worth_query_mutation_binding!(pub Binding for Edit, schema Schema,
    identity "content-door.binding.v1", input InputBinding, operation Change, result ResultBinding,
    idempotency String, identity "content-door.idempotency.v1", decision Decision,
    denial DenialBinding, handler identity "content-door.handler.v1", program required, outputs NoApplicationMutationOutputs,
    principal Actor, mapping Mapping, principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key, field select_field::<_, _, _, String, _, _>(ContentModel, Record, Identity, "Key"), value key,
);
pub struct Decision {
    target: WorthQueryInvariantMutationTarget<Schema, Record>,
    before: Option<(ContentRefId, Vec<u8>)>,
    other: Option<ContentRefId>,
    version: Option<ContentRefId>,
    optional: Option<ContentRefId>,
}
pub fn declare(schema: ApplicationSchemaDeclarationBuilder<Schema>) -> ApplicationSchemaDeclarationBuilder<Schema> {
    schema
        .declared_operation::<Change>(
            Change::reference()
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .application_mutation_binding::<Binding>()
}
impl ApplicationDeclaredOperation<Schema> for Change {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        shared_reads::change(schema)
            .operation_projection_work_budget(Change::reference(), 32)
            .operation_read_field(
                Change::reference(),
                select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(
                    ContentModel,
                    Record,
                    Samples,
                    "Values",
                ),
            )
            .operation_read_field(
                Change::reference(),
                select_field::<_, _, _, <OptionalValues as RecordSelection>::Value, _, _>(
                    ContentModel,
                    Record,
                    Samples,
                    "OptionalValues",
                ),
            )
            .operation_write(
                Change::reference(),
                select_field::<_, _, _, <OptionalValues as RecordSelection>::Value, _, _>(
                    ContentModel,
                    Record,
                    Samples,
                    "OptionalValues",
                ),
            )
            .operation_remove_aspect(Change::reference(), Samples::reference())
            .operation_write(
                Change::reference(),
                select_field::<_, _, _, <OtherValues as RecordSelection>::Value, _, _>(
                    ContentModel,
                    Record,
                    OtherSamples,
                    "OtherValues",
                ),
            )
            .operation_write(
                Change::reference(),
                select_field::<_, _, _, <VersionedValues as RecordSelection>::Value, _, _>(
                    ContentModel,
                    Record,
                    VersionedSamples,
                    "VersionedValues",
                ),
            )
            .operation_write(
                Change::reference(),
                select_field::<_, _, _, String, _, _>(ContentModel, Record, Identity, "Key"),
            )
            .operation_write(
                Change::reference(),
                select_field::<_, _, _, <Values as RecordSelection>::Value, _, _>(
                    ContentModel,
                    Record,
                    Samples,
                    "Values",
                ),
            )
            .operation_write(
                Change::reference(),
                select_field::<_, _, _, <UnboundValues as RecordSelection>::Value, _, _>(
                    ContentModel,
                    Record,
                    Samples,
                    "UnboundValues",
                ),
            )
            .operation_create(Change::reference(), Record::reference())
            .operation_link(Change::reference(), ContainsSamples::reference())
    }
}
pub struct Handler {
    pub cancellation: Option<WorthQueryCancellationSource>,
    pub computation: readers::computation::Installed,
}
mod handler;
