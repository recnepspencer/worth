//! A quality-management site: members hold standing role grants over a site.
//! No grant names a workflow, a parent, a grantor or a delegation limit; a
//! site carries the status its grants' currentness depends on.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_identity, worth_query_identity_namespace, worth_query_native_scalar_bindings,
    worth_query_principal_binding, worth_query_structured_value_binding, WorthQueryAction,
    WorthQueryRecord, WorthQueryRelation, WorthQuerySchema, WorthQueryVocabulary,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryInvariantMutationTarget, WorthQueryOperationBodyDenial,
};

pub const QMS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("standing-grant.dx.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.standing-grant.dx",
    name = "standing_grant_dx",
    members(super::program::QmsContribution)
)]
pub struct QmsSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "standing_grant_dx",
    bindings = Codecs,
    members(Member, Mapping, Site, RoleGrant, Assignment)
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
    aspects(MemberFacts),
    relations(RoleHolder, AssignmentHolder),
    reference(QmsSchema, Records)
)]
pub struct Member;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingMember),
    reference(QmsSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(SiteFacts), reference(QmsSchema, Records))]
pub struct Site;

/// One standing role over one site.
#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(RoleGrantFacts),
    relations(GrantSite),
    reference(QmsSchema, Records)
)]
pub struct RoleGrant;

/// One member's assignment to a site, enabled or disabled apart from any
/// grant: the audit role needs both an enabled assignment and a current grant.
#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(AssignmentFacts),
    relations(AssignmentSite),
    reference(QmsSchema, Records)
)]
pub struct Assignment;

#[derive(WorthQueryRelation)]
#[worth_query(to = Member, from = Mapping, reference(QmsSchema, Records))]
pub struct MappingMember;

/// The member an assignment belongs to.
#[derive(WorthQueryRelation)]
#[worth_query(to = Assignment, from = Member, reference(QmsSchema, Records))]
pub struct AssignmentHolder;

/// The site an assignment covers.
#[derive(WorthQueryRelation)]
#[worth_query(to = Site, from = Assignment, reference(QmsSchema, Records))]
pub struct AssignmentSite;

/// The member holding a role grant (the capability grantee).
#[derive(WorthQueryRelation)]
#[worth_query(to = RoleGrant, from = Member, reference(QmsSchema, Records))]
pub struct RoleHolder;

/// The site a role grant is standing over (the capability resource).
#[derive(WorthQueryRelation)]
#[worth_query(to = Site, from = RoleGrant, reference(QmsSchema, Records))]
pub struct GrantSite;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MemberFacts, fragment = Records, entity = Member, legacy_aliases)]
pub struct MemberRow {
    #[worth_query(equality, read_only)]
    pub member_id: u64,
}

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MappingFacts, fragment = Records, entity = Mapping, legacy_aliases)]
pub struct MappingRow {
    #[worth_query(equality)]
    pub external_identity: WorthQueryExternalPrincipalIdentity,
    #[worth_query(equality)]
    pub mapping_status: WorthQueryPrincipalMappingStatus,
}

/// `status` is `active` or `inactive`; every grant over the site depends on it.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = SiteFacts, fragment = Records, entity = Site, legacy_aliases)]
pub struct SiteRow {
    #[worth_query(equality, unique, read_only)]
    pub site_id: String,
    #[worth_query(equality)]
    pub site_status: String,
}

/// Why a role is held: a closed vocabulary stored by its durable code.
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthQueryVocabulary)]
#[worth_query(identity = "standing-grant.dx.purpose.v1", bindings = Codecs)]
pub enum GrantPurpose {
    Quality = 1,
    Safety = 2,
}

/// UTC bounds serve the review role; local calendar days serve approval.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = RoleGrantFacts, fragment = Records, entity = RoleGrant, legacy_aliases)]
pub struct RoleGrantRow {
    #[worth_query(equality, unique)]
    pub grant_id: String,
    #[worth_query(equality)]
    pub role: String,
    #[worth_query(equality)]
    pub purpose: GrantPurpose,
    #[worth_query(equality)]
    pub grant_status: String,
    pub valid_from: CanonicalTimestamp,
    pub valid_until: CanonicalTimestamp,
    pub first_day: CanonicalDate,
    pub last_day: CanonicalDate,
    /// The largest amount the holder may countersign.
    pub amount_limit: u64,
}

/// `assignment_status` is `enabled` or `disabled`.
#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = AssignmentFacts, fragment = Records, entity = Assignment, legacy_aliases)]
pub struct AssignmentRow {
    #[worth_query(equality, unique, read_only)]
    pub assignment_id: String,
    #[worth_query(equality)]
    pub assignment_status: String,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(QMS, denial)
});

worth_query_principal_binding! {
    pub MemberBinding in QmsSchema, mapping Mapping => Member {
        identity: MappingFacts::external_identity(),
        status: MappingFacts::mapping_status(),
        target: MappingMember,
        principal: MemberId = MemberFacts::member_id(),
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(QMS, idempotency),
        denial: BodyDenial,
    }
}

/// Sets a site's status; every grant over it follows without being touched.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = QmsSchema, context = Desktop, namespace = QMS, member,
    input = SetSiteStatusInput, operation = SetSiteStatusOp, binding = SetSiteStatusBinding,
    delivery = SiteStatusSet, body, program, reads(Site)
)]
pub struct SetSiteStatus {
    #[worth_query(scope = SiteId)]
    pub site: String,
    pub status: String,
}

/// Enables or disables one site assignment; no grant is touched.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = QmsSchema, context = Desktop, namespace = QMS, member,
    input = SetAssignmentStatusInput, operation = SetAssignmentStatusOp,
    binding = SetAssignmentStatusBinding, delivery = AssignmentStatusSet, body, program,
    reads(Assignment)
)]
pub struct SetAssignmentStatus {
    #[worth_query(scope = AssignmentId)]
    pub assignment: String,
    pub status: String,
}

/// Sets one grant's status (`active` or `revoked`); its assignment stays.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = QmsSchema, context = Desktop, namespace = QMS, member,
    input = SetGrantStatusInput, operation = SetGrantStatusOp, binding = SetGrantStatusBinding,
    delivery = GrantStatusSet, body, program, reads(RoleGrant)
)]
pub struct SetGrantStatus {
    #[worth_query(scope = GrantId)]
    pub grant: String,
    pub status: String,
}

pub fn set_assignment_status_operation(
) -> ApplicationOperationDefinition<QmsSchema, SetAssignmentStatusOp, SetAssignmentStatus> {
    SetAssignmentStatusOp::reference()
        .typed_body()
        .assign_input(
            AssignmentFacts::assignment_status(),
            SetAssignmentStatus::status_input(),
        )
        .finish_pure_definition()
        .expect("the assignment status body admits")
}

pub fn set_grant_status_operation(
) -> ApplicationOperationDefinition<QmsSchema, SetGrantStatusOp, SetGrantStatus> {
    SetGrantStatusOp::reference()
        .typed_body()
        .assign_input(
            RoleGrantFacts::grant_status(),
            SetGrantStatus::status_input(),
        )
        .finish_pure_definition()
        .expect("the grant status body admits")
}

pub fn set_site_status_operation(
) -> ApplicationOperationDefinition<QmsSchema, SetSiteStatusOp, SetSiteStatus> {
    SetSiteStatusOp::reference()
        .typed_body()
        .assign_input(SiteFacts::site_status(), SetSiteStatus::status_input())
        .finish_pure_definition()
        .expect("the site status body admits")
}

/// Grants `member` a standing review role over `site` through a handler link.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = QmsSchema, context = Desktop, namespace = QMS, member,
    input = AssignRoleInput, operation = AssignRoleOp, binding = AssignRoleBinding,
    delivery = RoleAssigned, result = UnitApplicationValueBinding, decision = AssignDecision,
    program, inspection_disclosure = super::provenance::AssignRoleProvenance,
    access(
        read_entities: [Site, Member];
        read_fields: [SiteFacts::site_id(), MemberFacts::member_id()];
        writes: [
            RoleGrantFacts::grant_id(), RoleGrantFacts::role(), RoleGrantFacts::purpose(),
            RoleGrantFacts::grant_status(), RoleGrantFacts::valid_from(), RoleGrantFacts::valid_until(),
            RoleGrantFacts::first_day(), RoleGrantFacts::last_day(), RoleGrantFacts::amount_limit(),
        ];
        creates: [RoleGrant];
        links: [RoleHolder, GrantSite];
    )
)]
pub struct AssignRole {
    #[worth_query(scope = SiteId)]
    pub site: String,
    pub member: u64,
    pub grant: String,
}

/// The site and member the new grant links.
pub struct AssignDecision {
    pub site: WorthQueryInvariantMutationTarget<QmsSchema, Site>,
    pub member: WorthQueryInvariantMutationTarget<QmsSchema, Member>,
}
