//! General case transitions derive their inverse from captured fields and absence.
use super::*;
use worth_query_decl::facade::application_aftermath::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
pub(super) mod annotation;
mod correction;
mod handler;
mod zero_change_refusals;
use annotation::*;
pub(super) mod link_query;
pub use correction::RegisterSparseEdit;
pub use handler::Handler;

#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub enum Case {
    First { value: u64 },
    Second { value: u64, required: u64 },
    Annotation { value: Option<u64> },
    Unchanged,
}
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub struct Input {
    pub key: String,
    pub case: Case,
    pub link: LinkEdit,
    pub observation_fault: ObservationFault,
}
/// Deliberately incomplete decisions exercise the pre-publication retention guard.
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub enum ObservationFault {
    None,
    Unobserved,
    ForeignOnly,
    OtherRecordMutation,
}
/// A sparse inverse leaves an unchanged role alone, rather than inventing absence.
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub enum LinkEdit {
    Unchanged,
    Clear,
    Set(LinkTarget),
}
#[derive(Clone, Debug, WorthValue)]
#[worth_value(crate = "worth_query_decl::facade::application_schema")]
pub enum LinkTarget {
    Named(String),
    Historical {
        partition: u32,
        slot: u64,
        generation: u32,
    },
}
impl LinkTarget {
    fn historical(id: worth_query_decl::facade::application_aftermath::EntityId) -> Self {
        Self::Historical {
            partition: id.partition_id.0,
            slot: id.local_slot.0,
            generation: id.generation.0,
        }
    }
}
pub struct Companion;
impl worth_query_decl::facade::application_schema::fragment::Relation for Companion {
    const NAME: &'static str = "SparseCompanion";
    type To = Record;
}
impl Companion {
    pub fn reference() -> ApplicationRelationRef<Schema, Self, Record, Record> {
        worth_query_decl::facade::application_schema::fragment::relation(PatternModel, Record, Self)
    }
}
impl OperationReads<Edit> for Companion {}
impl OperationLinks<Edit> for Companion {}
impl OperationUnlinks<Edit> for Companion {}
worth_query_structured_value_binding!(pub InputValue for Input {identity: "native-record-patterns.sparse.input.v1"});
worth_query_operation!(pub Edit for Schema, input InputValue;
    writes [AnnotationValue]
);
worth_query_operation_reads!(Edit => [Record]);
worth_query_operation_removes_aspects!(Edit => [First, Second, Third, Annotation]);
pub struct Outputs;
pub struct Kept;
impl WorthQueryApplicationOutputRole for Kept {
    type Schema = Schema;
    type Contract = Outputs;
    type Entity = Record;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "kept-record";
}
impl ApplicationMutationOutputContract<Schema> for Outputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] = &[Kept::DESCRIPTOR];
}
fn key(input: &Input) -> String {
    input.key.clone()
}
pub struct Decision {
    selected: ObservedTarget<Record>,
    output: WorthQueryInvariantMutationTarget<Schema, Record>,
    previous_link: Option<WorthQueryInvariantMutationTarget<Schema, Record>>,
    next_link: Option<WorthQueryInvariantMutationTarget<Schema, Record>>,
    change_link: bool,
}
worth_query_mutation_binding!(pub Binding for Input, schema Schema,
    identity "native-record-patterns.sparse.v1", input InputValue,
    operation Edit, result authoring::ResultBinding,
    idempotency String, identity "native-record-patterns.sparse.key.v1",
    decision Decision, denial authoring::DenialBinding,
    handler identity "native-record-patterns.sparse.handler.v1",
    program required, outputs Outputs,
    principal Actor, mapping Mapping, principal_entity Principal,
    principal_identity u64, identity_binding U64ApplicationValueBinding,
    scope Key, field select_field::<_, _, _, String, _, _>(PatternModel, Record, Identity, "Key"), value key,
);
impl ApplicationDeclaredOperation<Schema> for Edit {
    fn declare_access(
        schema: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> ApplicationSchemaDeclarationBuilder<Schema> {
        schema
            .operation_projection_work_budget(Self::reference(), 32)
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
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Annotation, "Value"),
            )
            .operation_read_field(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Annotation, "Note"),
            )
            .operation_write(
                Self::reference(),
                select_field::<_, _, _, u64, _, _>(PatternModel, Record, Annotation, "Value"),
            )
            .operation_remove_aspect(Self::reference(), Annotation::reference())
            .operation_remove_aspect(Self::reference(), First::reference())
            .operation_remove_aspect(Self::reference(), Second::reference())
            .operation_remove_aspect(Self::reference(), Third::reference())
            .operation_read_relation(Self::reference(), Companion::reference())
            .operation_link(Self::reference(), Companion::reference())
            .operation_unlink(Self::reference(), Companion::reference())
    }
}
pub fn loci() -> Vec<DeclaredPreImageLocus<Schema>> {
    vec![
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, String, _, _>(
            PatternModel,
            Record,
            Identity,
            "Key",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            Annotation,
            "Value",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            First,
            "FirstValue",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            Second,
            "SecondValue",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            Second,
            "SecondRequired",
        )),
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            PatternModel,
            Record,
            Third,
            "ThirdValue",
        )),
    ]
}
