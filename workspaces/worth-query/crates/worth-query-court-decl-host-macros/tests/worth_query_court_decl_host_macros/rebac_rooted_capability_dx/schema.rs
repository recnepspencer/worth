//! Schema for context-rooted capability lifecycle courts (`Grant -> Folder -> Document`).
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_capability, worth_query_capability_context,
    worth_query_capability_context_entity_slot, worth_query_capability_provenance,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQueryRecord,
    WorthQueryRelation, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::WorthQueryOperationBodyDenial;

pub const ROOTED: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("rebac.rooted.capability.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.rebac.rooted.capability.dx",
    name = "rebac_rooted_capability_dx",
    members(super::program::RootedContribution)
)]
pub struct RootedSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "rebac_rooted_capability_dx",
    bindings = Codecs,
    members(User, Mapping, Folder, Document, Grant, Elevation, Review)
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

worth_query_capability_context!(pub FolderContext in RootedSchema);
worth_query_capability_context_entity_slot!(pub FolderSlot in RootedSchema, FolderContext => Folder);
worth_query_capability_context_entity_slot!(pub ElevationSlot in RootedSchema, FolderContext => Elevation);
worth_query_capability_context_entity_slot!(pub ReviewSlot in RootedSchema, FolderContext => Review);
worth_query_capability_provenance!(pub GrantProvenance in RootedSchema);

worth_query_capability!(pub EditDocCapability in RootedSchema);
worth_query_capability!(pub DelegateDocCapability in RootedSchema);
worth_query_capability!(pub RevokeDocCapability in RootedSchema);
worth_query_capability!(pub EmergDocCapability in RootedSchema);
worth_query_capability!(pub ReqElevCapability in RootedSchema);
worth_query_capability!(pub ApproveElevCapability in RootedSchema);
worth_query_capability!(pub RevokeElevCapability in RootedSchema);
worth_query_capability!(pub CompleteReviewCapability in RootedSchema);

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(UserFacts),
    relations(
        GrantHolder,
        GrantGrantor,
        ConflictDoc,
        ElevationRequester,
        ElevationApprover,
        Reviewer
    ),
    reference(RootedSchema, Records)
)]
pub struct User;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingUser),
    reference(RootedSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(FolderFacts),
    relations(FolderDoc, FolderChild),
    reference(RootedSchema, Records)
)]
pub struct Folder;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(DocumentFacts), reference(RootedSchema, Records))]
pub struct Document;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(GrantFacts),
    relations(GrantFolder, GrantParent),
    reference(RootedSchema, Records)
)]
pub struct Grant;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ElevationFacts),
    relations(ElevationGrant, ElevationDoc, ElevationReview),
    reference(RootedSchema, Records)
)]
pub struct Elevation;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(ReviewFacts),
    relations(ReviewDoc),
    reference(RootedSchema, Records)
)]
pub struct Review;

#[derive(WorthQueryRelation)]
#[worth_query(to = User, from = Mapping, reference(RootedSchema, Records))]
pub struct MappingUser;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Grant, from = User, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct GrantHolder;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Folder, from = Grant, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct GrantFolder;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Document, from = Folder, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct FolderDoc;

#[derive(WorthQueryRelation)]
#[worth_query(to = Folder, from = Folder, reference(RootedSchema, Records), acyclic)]
pub struct FolderChild;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Grant, from = Grant, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct GrantParent;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Grant, from = User, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct GrantGrantor;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Document, from = User, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct ConflictDoc;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Elevation, from = User, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct ElevationRequester;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Elevation, from = User, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct ElevationApprover;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Grant, from = Elevation, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct ElevationGrant;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Document, from = Elevation, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct ElevationDoc;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Review, from = Elevation, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct ElevationReview;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Document, from = Review, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct ReviewDoc;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Review, from = User, reference(RootedSchema, Records),
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
)]
pub struct Reviewer;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = UserFacts, fragment = Records, entity = User, legacy_aliases)]
pub struct UserRow {
    #[worth_query(equality, unique, read_only)]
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
#[worth_query(bindings = Codecs, aspect = FolderFacts, fragment = Records, entity = Folder, legacy_aliases)]
pub struct FolderRow {
    #[worth_query(equality, unique, read_only)]
    pub folder_id: String,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = DocumentFacts, fragment = Records, entity = Document, legacy_aliases)]
pub struct DocumentRow {
    #[worth_query(equality, unique, read_only)]
    pub doc_id: String,
    #[worth_query(equality)]
    pub workflow_id: String,
    pub note: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = GrantFacts, fragment = Records, entity = Grant, legacy_aliases)]
pub struct GrantRow {
    #[worth_query(equality, unique, read_only)]
    pub grant_id: String,
    #[worth_query(equality)]
    pub action: u64,
    #[worth_query(equality)]
    pub purpose: u64,
    #[worth_query(equality)]
    pub status: u64,
    #[worth_query(equality)]
    pub grant_workflow: String,
    #[worth_query(equality)]
    pub valid_from: u64,
    #[worth_query(equality)]
    pub valid_until: u64,
    #[worth_query(equality)]
    pub remaining: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ElevationFacts, fragment = Records, entity = Elevation, legacy_aliases)]
pub struct ElevationRow {
    #[worth_query(equality, unique, read_only)]
    pub elevation_id: String,
    #[worth_query(equality)]
    pub reason: String,
    #[worth_query(equality)]
    pub elev_status: u64,
    #[worth_query(equality)]
    pub not_before: u64,
    #[worth_query(equality)]
    pub not_after: u64,
    pub closed_at: Option<u64>,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ReviewFacts, fragment = Records, entity = Review, legacy_aliases)]
pub struct ReviewRow {
    #[worth_query(equality, unique, read_only)]
    pub review_id: String,
    #[worth_query(equality)]
    pub review_kind: u64,
    #[worth_query(equality)]
    pub review_status: u64,
    pub reviewed_at: Option<u64>,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(ROOTED, denial)
});

worth_query_principal_binding! {
    pub UserBinding in RootedSchema, mapping Mapping => User {
        identity: MappingFacts::external_identity(),
        status: MappingFacts::mapping_status(),
        target: MappingUser,
        principal: UserId = UserFacts::user_id(),
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(ROOTED, idempotency),
        denial: BodyDenial,
    }
}
