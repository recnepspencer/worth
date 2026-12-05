//! Sketches whose profile outline and constrained solve certificate are Store
//! content. Each content column holds the frame's reference.
use serde::{Deserialize, Serialize};
use worth_foundational::facade::ContentRefId;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQuery,
    WorthQueryOneOf, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const SOLVE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("content-case.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.content-case.dx",
    name = "content_case_dx",
    members(super::program::SketchContribution)
)]
pub struct SketchSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment, name = "content_case_dx", bindings = Codecs,
    members(Owner, Mapping, Drawing, Sketch)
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
    const IDENTITY: CanonicalDigestId = CanonicalDigestId::new([0xC5; 32]);
    const NAME: &'static str = "content-case-certificate";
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
#[worth_query(entity, aspects(DrawingFacts), reference(SketchSchema, Records))]
pub struct Drawing;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(SketchFacts, ProfileFacts, Exclusive<SolveCases>),
    reference(SketchSchema, Records)
)]
pub struct Sketch;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(SketchSchema, Records))]
pub struct MappingOwner;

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
#[worth_query(bindings = Codecs, aspect = DrawingFacts, fragment = Records, entity = Drawing)]
pub struct DrawingRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SketchFacts, fragment = Records, entity = Sketch)]
pub struct SketchRow {
    #[worth_query(equality, unique, read_only)]
    pub id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ProfileFacts, fragment = Records, entity = Sketch)]
pub struct ProfileRow {
    #[worth_query(read_only)]
    pub outline: ContentRefId,
}

/// A sketch's solve state. A constrained solve carries its certificate.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize, WorthQueryOneOf)]
#[worth_query(bindings = Codecs, fragment = Records, entity = Sketch)]
pub enum Solve {
    Unsolved,
    Constrained {
        degrees_of_freedom: u64,
        certificate: ContentRefId,
    },
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(SOLVE, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in SketchSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(SOLVE, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = SketchSchema, root = Sketch, namespace = SOLVE, member)]
pub struct SketchView {
    #[worth_query(field = SketchRow::COL.id)]
    pub id: u64,
    #[worth_query(field = ProfileRow::COL.outline)]
    pub outline: ContentRefId,
    #[worth_query(one_of = SolveCases)]
    pub solve: Solve,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = SOLVE, member,
    result = SketchView, public = true, root = Sketch, scope = SketchRow::COL.id,
    cardinality = OptionalOne, limits = 8,
)]
pub struct ReadSketch {
    #[worth_query(scope)]
    pub sketch: u64,
}
