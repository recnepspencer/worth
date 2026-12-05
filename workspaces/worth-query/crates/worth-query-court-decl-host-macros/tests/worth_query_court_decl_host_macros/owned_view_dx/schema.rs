//! Sketches own elements by key. An element's constrained solve carries a
//! certificate stored as content, and `Datum` joins the same endpoints unowned.
use serde::{Deserialize, Serialize};
use worth_foundational::facade::ContentRefId;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQueryOneOf,
    WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const OWNED_VIEW: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("owned-view.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.owned-view.dx",
    name = "owned_view_dx",
    members(super::program::SketchContribution)
)]
pub struct SketchSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "owned_view_dx", bindings = Codecs,
    members(Owner, Mapping, Sketch, Element)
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
    const IDENTITY: CanonicalDigestId = CanonicalDigestId::new([0xC7; 32]);
    const NAME: &'static str = "owned-view-certificate";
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
    relations(ElementOf, Datum),
    reference(SketchSchema, Records)
)]
pub struct Element;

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

/// The same endpoints as [`ElementOf`], owning nothing.
#[derive(WorthQueryRelation)]
#[worth_query(from = Element, to = Sketch, reference(SketchSchema, Records))]
pub struct Datum;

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

/// An element's solve state. A constrained solve carries its certificate.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, WorthQueryOneOf)]
#[worth_query(bindings = Codecs, fragment = Records, entity = Element)]
pub enum Solve {
    Unsolved,
    Constrained { certificate: ContentRefId },
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(OWNED_VIEW, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in SketchSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(OWNED_VIEW, idempotency),
        denial: BodyDenial,
    }
}
