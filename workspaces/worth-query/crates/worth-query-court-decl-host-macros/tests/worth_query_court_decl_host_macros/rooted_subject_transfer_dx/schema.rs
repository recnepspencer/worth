//! Minimal multi-site dossier schema with a mutable `DossierSite` root edge
//! and standing grants anchored to `Site`.
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace, application_schema::fragment::*,
    authentication::*, worth_query_identity, worth_query_identity_namespace,
    worth_query_native_scalar_bindings, worth_query_principal_binding,
    worth_query_structured_value_binding, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const NAMESPACE: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("rooted-subject-transfer.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.rooted-subject-transfer.dx",
    name = "rooted_subject_transfer_dx",
    members(super::program::TransferContribution)
)]
pub struct TransferSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "rooted_subject_transfer_dx",
    bindings = Codecs,
    members(User, Mapping, Site, Dossier, Grant)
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
#[worth_query(
    entity,
    aspects(UserFacts),
    relations(Grantee),
    reference(TransferSchema, Records)
)]
pub struct User;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingUser),
    reference(TransferSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(SiteFacts), reference(TransferSchema, Records))]
pub struct Site;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(DossierFacts),
    relations(DossierSite),
    reference(TransferSchema, Records)
)]
pub struct Dossier;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(GrantFacts),
    relations(GrantSite),
    reference(TransferSchema, Records)
)]
pub struct Grant;

#[derive(WorthQueryRelation)]
#[worth_query(to = User, from = Mapping, reference(TransferSchema, Records))]
pub struct MappingUser;

#[derive(WorthQueryRelation)]
#[worth_query(to = Site, from = Dossier, reference(TransferSchema, Records))]
pub struct DossierSite;

#[derive(WorthQueryRelation)]
#[worth_query(to = Grant, from = User, reference(TransferSchema, Records))]
pub struct Grantee;

#[derive(WorthQueryRelation)]
#[worth_query(to = Site, from = Grant, reference(TransferSchema, Records))]
pub struct GrantSite;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = UserFacts, fragment = Records, entity = User, legacy_aliases)]
pub struct UserRow {
    #[worth_query(equality, read_only)]
    pub user_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping, legacy_aliases)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SiteFacts, fragment = Records, entity = Site, legacy_aliases)]
pub struct SiteRow {
    #[worth_query(equality, unique, read_only)]
    pub site_code: String,
    #[worth_query(equality)]
    pub active: bool,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = DossierFacts, fragment = Records, entity = Dossier, legacy_aliases)]
pub struct DossierRow {
    #[worth_query(equality, unique, read_only)]
    pub dossier_id: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = GrantFacts, fragment = Records, entity = Grant, legacy_aliases)]
pub struct GrantRow {
    #[worth_query(equality, unique)]
    pub grant_id: String,
    #[worth_query(equality)]
    pub action: String,
    #[worth_query(equality)]
    pub purpose: String,
    #[worth_query(equality)]
    pub status: String,
    #[worth_query(equality)]
    pub not_before: u64,
    #[worth_query(equality)]
    pub not_after: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(NAMESPACE, denial)
});

worth_query_principal_binding! {
    pub UserBinding in TransferSchema, mapping Mapping => User {
        identity: MappingFacts::external_identity(),
        status: MappingFacts::mapping_status(),
        target: MappingUser,
        principal: UserId = UserFacts::user_id(),
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(NAMESPACE, idempotency),
        denial: BodyDenial,
    }
}
