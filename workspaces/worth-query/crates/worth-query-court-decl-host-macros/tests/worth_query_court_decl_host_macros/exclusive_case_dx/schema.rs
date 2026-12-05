//! Dimensions with one required exclusive kind, and notes whose remark and
//! style are optional. No row declares top-level field aliases.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryOneOf, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const SKETCH: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("exclusive-case.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.exclusive-case.dx",
    name = "exclusive_case_dx",
    members(super::program::SketchContribution)
)]
pub struct SketchSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "exclusive_case_dx", bindings = Codecs,
    members(Owner, Mapping, Dimension, Note)
)]
pub struct Records;

worth_query_native_scalar_bindings!(pub Codecs);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Codecs {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Codecs {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(OwnerFacts), reference(SketchSchema, Records))]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(SketchSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(DimensionFacts, Exclusive<KindCases>),
    relations(DimensionNotes),
    reference(SketchSchema, Records)
)]
pub struct Dimension;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(NoteFacts, Option<RemarkFacts>, Option<Exclusive<StyleCases>>),
    reference(SketchSchema, Records)
)]
pub struct Note;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(SketchSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(to = Note, from = Dimension, reference(SketchSchema, Records))]
pub struct DimensionNotes;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

// `id` repeats across these rows: each stays on its own row's `COL`.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = DimensionFacts, fragment = Records, entity = Dimension)]
pub struct DimensionRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = NoteFacts, fragment = Records, entity = Note)]
pub struct NoteRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = RemarkFacts, fragment = Records, entity = Note)]
pub struct RemarkRow {
    pub text: Option<String>,
}

/// What a dimension measures.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, WorthQueryOneOf)]
#[worth_query(bindings = Codecs, fragment = Records, entity = Dimension)]
pub enum Kind {
    Free,
    Length { value: u64, label: String },
    Angle { degrees: u64 },
}

/// How a note is drawn, when it is drawn specially.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, WorthQueryOneOf)]
#[worth_query(bindings = Codecs, fragment = Records, entity = Note, cases_mod = drawn_style)]
pub enum Style {
    Plain,
    Bold { weight: u64 },
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(SKETCH, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in SketchSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(SKETCH, idempotency),
        denial: BodyDenial,
    }
}

worth_query_structured_value_binding!(pub NestedNoteBinding for () {
    identity: worth_query_identity!(SKETCH, projection)
});

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = SketchSchema, root = Note, namespace = SKETCH, member)]
pub struct NoteView {
    #[worth_query(field = NoteRow::COL.id)]
    pub id: u64,
    #[worth_query(field = RemarkRow::COL.text)]
    pub remark: Option<String>,
    #[worth_query(one_of = StyleCases)]
    pub style: Option<Style>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = SketchSchema, root = Dimension, namespace = SKETCH, member)]
pub struct DimensionView {
    #[worth_query(field = DimensionRow::COL.id)]
    pub id: u64,
    #[worth_query(one_of = KindCases)]
    pub kind: Kind,
    #[worth_query(relation = DimensionNotes, nested = NestedNoteBinding)]
    pub notes: Vec<NoteView>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = SketchSchema, root = Dimension, namespace = SKETCH, member)]
pub struct NumericDimensionView {
    #[worth_query(field = DimensionRow::COL.id)]
    pub id: u64,
    #[worth_query(
        one_of = KindCases,
        cases(kind_cases::LengthAspect, kind_cases::AngleAspect)
    )]
    pub kind: Option<Kind>,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    result = DimensionView, public = true, root = Dimension, scope = DimensionRow::COL.id,
    cardinality = ExactlyOne, limits = 8,
)]
pub struct ReadDimension {
    #[worth_query(scope)]
    pub dimension: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    result = NumericDimensionView, public = true, root = Dimension, scope = DimensionRow::COL.id,
    cardinality = ExactlyOne, limits = 8,
)]
pub struct ReadNumericDimension {
    #[worth_query(scope)]
    pub dimension: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SKETCH, member,
    result = NoteView, public = true, root = Note, scope = NoteRow::COL.id,
    cardinality = OptionalOne, limits = 8,
)]
pub struct ReadNote {
    #[worth_query(scope)]
    pub note: u64,
}
