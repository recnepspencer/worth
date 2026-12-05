//! Sketches own elements by key. A producer derives one outline per sketch from
//! its elements, including a solve whose certificate is stored as content.
use serde::{Deserialize, Serialize};
use worth_foundational::facade::ContentRefId;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryEdit, WorthQueryOneOf, WorthQueryRecord, WorthQueryRelation, WorthQueryRow,
    WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const OUTLINES: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("producer-fragment.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.producer-fragment.dx",
    name = "producer_fragment_dx",
    members(super::program::OutlineContribution)
)]
pub struct SketchSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "producer_fragment_dx", bindings = Codecs,
    members(Owner, Mapping, Sketch, Element, Outline)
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
/// Every content column of this fragment stores a [`Certificate`] frame.
impl Scalar<ContentRefId> for Codecs {
    type Binding = ContentRefApplicationValueBinding;
    fn content_format() -> Option<ApplicationContentBindingRecipe> {
        Some(ApplicationContentBindingRecipe::of::<Certificate>())
    }
}

/// Opaque certificate bytes, stored exactly as given.
#[derive(Clone, Copy)]
pub struct Certificate;
impl ApplicationContentBinding for Certificate {
    type Value = Vec<u8>;
    const IDENTITY: CanonicalDigestId = CanonicalDigestId::new([0xC8; 32]);
    const NAME: &'static str = "producer-fragment-certificate";
    const VERSION: u32 = 1;
    const MAXIMUM_FRAME_BYTES: usize = 1024;
    fn payload_length(
        value: &Vec<u8>,
        control: &mut dyn ApplicationContentControl,
    ) -> Result<usize, ApplicationContentCodecDenial> {
        control.checkpoint(1)?;
        Ok(value.len())
    }
    fn encode(
        value: &Vec<u8>,
        out: &mut dyn ApplicationContentEncoder,
    ) -> Result<(), ApplicationContentCodecDenial> {
        out.append(value)
    }
    fn validate(
        bytes: &[u8],
        control: &mut dyn ApplicationContentControl,
    ) -> Result<(), ApplicationContentCodecDenial> {
        control.checkpoint(bytes.len() as u64)
    }
    fn verify_encoding(
        value: &Vec<u8>,
        bytes: &[u8],
        control: &mut dyn ApplicationContentControl,
    ) -> Result<(), ApplicationContentCodecDenial> {
        control.checkpoint(bytes.len() as u64)?;
        if value.as_slice() == bytes {
            Ok(())
        } else {
            Err(ApplicationContentCodecDenial::EncodingInconsistency)
        }
    }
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
    aspects(SketchFacts, StampFacts),
    reference(SketchSchema, Records)
)]
pub struct Sketch;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ElementFacts, Exclusive<SolveCases>),
    relations(WithAspects<ElementOf, (ElementLinkFacts,)>),
    reference(SketchSchema, Records)
)]
pub struct Element;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(OutlineFacts, Exclusive<OutlineMarkCases>),
    relations(OutlineOf, WithAspects<super::outline_link::OutlineLink, (super::outline_link::OutlineLinkFacts,)>),
    reference(SketchSchema, Records)
)]
pub struct Outline;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(SketchSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRelation)]
#[worth_query(
    from = Element,
    to = Sketch,
    reference(SketchSchema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target(),
    owned(key = ElementRow::COL.key, cascade_delete = true)
)]
pub struct ElementOf;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ElementLinkFacts)]
pub struct ElementLinkRow {
    pub position: u64,
}

pub fn element_position(
) -> RelationFieldSelection<Records, Element, ElementOf, ElementLinkFacts, u64> {
    select_relation_field(Records, Element, ElementOf, ElementLinkFacts, "Position")
}

#[derive(WorthQueryRelation)]
#[worth_query(
    from = Outline,
    to = Sketch,
    reference(SketchSchema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target(),
    owned(key = OutlineRow::COL.sketch, cascade_delete = false)
)]
pub struct OutlineOf;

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

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SketchFacts, fragment = Records, entity = Sketch)]
pub struct SketchRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = StampFacts, fragment = Records, entity = Sketch)]
pub struct StampRow {
    pub stamp: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ElementFacts, fragment = Records, entity = Element)]
pub struct ElementRow {
    #[worth_query(equality)]
    pub key: String,
    pub degree: u64,
}

/// What the producer read, as text: its sketch through the capture, and the
/// sketch of its previous publication through the predecessor reader.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OutlineFacts, fragment = Records, entity = Outline)]
pub struct OutlineRow {
    #[worth_query(equality, unique)]
    pub sketch: u64,
    pub runs: u64,
    pub captured: String,
    pub predecessor: String,
}

/// Unit cases whose presence changes on every preserve.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, WorthQueryOneOf)]
#[worth_query(bindings = Codecs, fragment = Records, entity = Outline)]
pub enum OutlineMark {
    Odd,
    Even,
}

impl OutlineMark {
    pub fn for_run(runs: u64) -> Self {
        if runs % 2 == 0 {
            Self::Even
        } else {
            Self::Odd
        }
    }
}

/// The outline columns each later run changes.
#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Outline, aspect = OutlineFacts)]
pub struct OutlineRun {
    #[worth_query(column = OutlineRow::COL.runs)]
    pub runs: FieldEdit<u64>,
    #[worth_query(column = OutlineRow::COL.captured)]
    pub captured: FieldEdit<String>,
    #[worth_query(column = OutlineRow::COL.predecessor)]
    pub predecessor: FieldEdit<String>,
}

/// An element's solve state. A constrained solve carries its certificate.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, WorthQueryOneOf)]
#[worth_query(bindings = Codecs, fragment = Records, entity = Element)]
pub enum Solve {
    Unsolved,
    Approximate { degree: u64 },
    Constrained { certificate: ContentRefId },
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(OUTLINES, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in SketchSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(OUTLINES, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = SketchSchema, root = Sketch, namespace = OUTLINES, member)]
pub struct SketchView {
    #[worth_query(field = SketchRow::COL.id)]
    pub id: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = SketchSchema, root = Outline, namespace = OUTLINES, member)]
pub struct OutlineView {
    #[worth_query(field = OutlineRow::COL.runs)]
    pub runs: u64,
    #[worth_query(field = OutlineRow::COL.captured)]
    pub captured: String,
    #[worth_query(field = OutlineRow::COL.predecessor)]
    pub predecessor: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    result = SketchView, public = true, root = Sketch, scope = SketchRow::COL.id,
    cardinality = ExactlyOne, limits = 8,
)]
pub struct ReadSketch {
    #[worth_query(scope)]
    pub sketch: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    result = OutlineView, public = true, root = Outline, scope = SketchRow::COL.id,
    root_path(reverse(OutlineOf)),
    cardinality = OptionalOne, limits = 8,
)]
pub struct ReadOutline {
    #[worth_query(scope)]
    pub sketch: u64,
}
