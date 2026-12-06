use worth_foundational_identities::facade::CanonicalDigestId;
use worth_query_decl::facade::{
    application_schema::{fragment::Scalar, *},
    authentication::*,
    worth_query_native_scalar_bindings, worth_query_principal_binding,
    worth_query_structured_value_binding, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::{ContentRefId, WorthQueryOperationBodyDenial};

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.query.court",
    name = "directory_custody",
    members(super::program::Contribution)
)]
pub struct Schema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(fragment, bindings = Bindings, members(Entry, Principal, Identity))]
pub struct Records;

worth_query_native_scalar_bindings!(pub Bindings);
impl Scalar<WorthQueryExternalPrincipalIdentity> for Bindings {
    type Binding = WorthQueryExternalPrincipalIdentityBinding;
    const WRITABLE: bool = false;
}
impl Scalar<WorthQueryPrincipalMappingStatus> for Bindings {
    type Binding = WorthQueryPrincipalMappingStatusBinding;
}
impl Scalar<ContentRefId> for Bindings {
    type Binding = ContentRefApplicationValueBinding;

    fn content_format() -> Option<ApplicationContentBindingRecipe> {
        Some(ApplicationContentBindingRecipe::of::<Bytes>())
    }
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(EntryFacts), reference(Schema, Records))]
pub struct Entry;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Bindings, aspect = EntryFacts, fragment = Records, entity = Entry)]
pub struct EntryRow {
    #[worth_query(equality, unique)]
    pub id: u64,
    pub payload: Option<ContentRefId>,
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(PrincipalFacts), reference(Schema, Records))]
pub struct Principal;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Bindings, aspect = PrincipalFacts, fragment = Records, entity = Principal)]
pub struct PrincipalRow {
    #[worth_query(equality, read_only)]
    pub id: u64,
}

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(IdentityFacts),
    relations(Identifies),
    reference(Schema, Records)
)]
pub struct Identity;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Bindings, aspect = IdentityFacts, fragment = Records, entity = Identity)]
pub struct IdentityRow {
    #[worth_query(equality)]
    pub subject: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRelation)]
#[worth_query(from = Identity, to = Principal, reference(Schema, Records))]
pub struct Identifies;

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: "worth.query.court.directory-custody.denial.v1",
});

worth_query_principal_binding! {
    pub PrincipalBinding in Schema, mapping Identity => Principal {
        identity: IdentityRow::COL.subject,
        status: IdentityRow::COL.status,
        target: Identifies,
        principal: PrincipalRow::COL.id,
    }
    context pub Context {
        idempotency: u64 = "worth.query.court.directory-custody.key.v1",
        denial: BodyDenial,
    }
}

#[derive(Clone, Copy)]
pub struct Bytes;

impl ApplicationContentBinding for Bytes {
    type Value = Vec<u8>;
    const IDENTITY: CanonicalDigestId = CanonicalDigestId::new([0xB7; 32]);
    const NAME: &'static str = "court-directory-bytes";
    const VERSION: u32 = 1;
    const MAXIMUM_FRAME_BYTES: usize = 64 * 1024;

    fn payload_length(
        value: &Vec<u8>,
        control: &mut dyn ApplicationContentControl,
    ) -> Result<usize, ApplicationContentCodecDenial> {
        control.checkpoint(1)?;
        Ok(value.len())
    }

    fn encode(
        value: &Vec<u8>,
        encoder: &mut dyn ApplicationContentEncoder,
    ) -> Result<(), ApplicationContentCodecDenial> {
        encoder.append(value)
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
