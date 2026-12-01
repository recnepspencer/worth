//! A schema that names its records persistently does not merge yet.
use std::time::Duration;

use worth_query_decl::facade::application_naming::ApplicationNameSchemeBuilder;
use worth_query_decl::facade::{
    application_identity::ApplicationIdentityNamespace,
    application_program::*,
    application_schema::{fragment::*, *},
    authentication::*,
    worth_query_ability, worth_query_identity, worth_query_identity_namespace,
    worth_query_native_scalar_bindings, worth_query_policy, worth_query_principal_binding,
    worth_query_structured_value_binding, WorthQuery, WorthQueryRecord, WorthQueryRelation,
    WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::branches::{
    BranchAuthorization, BranchDenial, BranchName, DisclosureScope, MergeDenial, RefSpec,
};
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    eligibility::WorthQueryEligibilityQuestion, primary_graph::*, worth_query_application_program,
    WorthQueryApplicationHome, WorthQueryHomeConfig,
};

worth_query_decl::facade::worth_query_authentication_method!(PartMethod);
worth_query_decl::facade::worth_query_authentication_audience!(PartAudience);
worth_query_decl::facade::worth_query_principal_issuer!(PartIssuer);

const PARTS: ApplicationIdentityNamespace =
    worth_query_identity_namespace!("branch-merge.naming.v1");

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    schema,
    owner = "worth.branch-merge.naming",
    name = "branch_merge_naming",
    members(PartContribution)
)]
pub struct PartSchema;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    fragment,
    name = "branch_merge_naming",
    bindings = Codecs,
    members(Owner, Mapping, Part)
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
#[worth_query(entity, aspects(OwnerFacts), reference(PartSchema, Records))]
pub struct Owner;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(PartSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(PartFacts), reference(PartSchema, Records))]
pub struct Part;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(PartSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner, legacy_aliases)]
pub struct OwnerRow {
    #[worth_query(equality, unique, read_only)]
    pub owner_id: u64,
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
#[worth_query(bindings = Codecs, aspect = PartFacts, fragment = Records, entity = Part, legacy_aliases)]
pub struct PartRow {
    #[worth_query(equality, unique, read_only)]
    pub part_number: String,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(PARTS, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in PartSchema, mapping Mapping => Owner {
        identity: MappingFacts::external_identity(),
        status: MappingFacts::mapping_status(),
        target: MappingOwner,
        principal: OwnerId = OwnerFacts::owner_id(),
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(PARTS, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Part, namespace = PARTS, member)]
pub struct PartView {
    #[worth_query(field = PartNumber)]
    pub part_number: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = PartView, root = Part, scope = PartNumber, limits = 1,
)]
pub struct ReadPart {
    #[worth_query(scope)]
    pub part_number: String,
}

worth_query_ability!(pub GovernBranches scoped_to Owner, in PartSchema);
worth_query_policy!(pub GovernancePolicy in PartSchema);

/// The owner governs the branches, and every part has a persistent name.
pub struct NamedParts;
impl Registration<PartSchema> for NamedParts {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<PartSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<PartSchema>, ApplicationSchemaDeclarationDenial>
    {
        let path = ApplicationAuthorizationPathBuilder::from_principal(Owner::reference());
        let scheme = ApplicationNameSchemeBuilder::<PartSchema, Part>::new("parts.v1")
            .role_order(&["authored"])
            .require_authored_occurrence()
            .build()
            .expect("one authored role is a scheme");
        builder
            .policy(GovernancePolicy::reference())
            .ability(GovernBranches::reference())
            .ability_policy(
                GovernBranches::reference(),
                GovernancePolicy::reference(),
                [path.allow(Owner::reference())],
            )
            .application_name_scheme::<Part>(scheme)
    }
}

pub struct PartFeature;
impl ApplicationFeature<PartSchema> for PartFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "branch-merge.naming.feature.v1";
}

worth_query_application_program! {
    pub feature PartQueries<PartSchema> for PartFeature => PartRuntime {
        query(ReadPartBinding) { definition: ReadPartQuery::definition(); };
    }
}

worth_query_application_program! {
    pub program PartProgram for PartSchema {
        identity: "branch-merge.naming.program.v1",
        rules: ApplicationRuleLeaf,
        contribution: PartContribution {
            identity: "branch-merge.naming.contribution.v1",
            members: [Records, OwnerBinding, NamedParts],
        },
        feature_definition: PartQueries,
    }
}

impl worth_query_host::InstallableProgram for PartProgram {
    type Schema = PartSchema;

    fn branch_authorization() -> Option<BranchAuthorization<PartSchema>> {
        let governs = || {
            WorthQueryEligibilityQuestion::new(
                Desktop,
                GovernBranches::reference(),
                OwnerFacts::owner_id(),
                1,
            )
        };
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .merging(governs())
                .disclosing(numbered(), governs()),
        )
    }
}

/// Which parts there are, by their numbers.
fn numbered() -> DisclosureScope<PartSchema> {
    DisclosureScope::new()
        .entity(Part::reference())
        .column(PartFacts::part_number())
}

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(PartIssuer, "owner").unwrap()
}

fn open(clock: &WorthQueryAdmissionClock) -> WorthQueryApplicationHome<PartSchema, PartProgram> {
    let build = ApplicationBuildIdentity::parse("4a4a4a4a-4a4a-4a4a-8a4a-4a4a4a4a4a4b").unwrap();
    let config = WorthQueryHomeConfig::new(build, (PartRuntime::new(),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| {
            let binding = installed
                .principal_binding(OwnerBinding::reference())
                .unwrap();
            graph
                .bind_principal(
                    &binding,
                    WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
                    1,
                    identity(),
                    WorthQueryPrincipalMappingStatus::Enabled,
                )
                .map(drop)
        });
    WorthQueryApplicationHome::open_memory(config)
        .unwrap_or_else(|denial| panic!("the named Home opens: {denial}"))
}

fn authenticated(
    home: &WorthQueryApplicationHome<PartSchema, PartProgram>,
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryAuthenticatedExternalPrincipal<PartSchema> {
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(),
        PartAudience,
        PartMethod,
        Duration::from_secs(600),
    )
    .unwrap()
    .admit(home.primary_graph().installed_schema(), clock.clone())
    .expect("local principal admits")
    .authenticate_local(&scope)
    .expect("local principal authenticates")
}

#[test]
fn a_schema_that_names_its_records_is_refused_and_not_half_merged() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&clock);
    let session = home.session(authenticated(&home, &clock));
    let branches = session.branches();
    let main = session.branch();
    let head = branches.observe(main).expect("the head is observed");
    let side = branches
        .create_branch(main, &BranchName::new("side").unwrap(), head.revision())
        .expect("a branch at the head");
    let (side, at_side) = (side.branch(), side.revision());
    for refused in [
        branches.preview_merge(main, side).map(drop),
        branches
            .merge(main, head.revision(), side, at_side)
            .map(drop),
    ] {
        assert!(
            matches!(
                refused,
                Err(BranchDenial::Merge(MergeDenial::NamingMergeNotYetAdmitted))
            ),
            "{refused:?}"
        );
    }
    let after = branches.observe(main).expect("the head is observed");
    assert_eq!(after.revision(), head.revision());
}

/// What the schema refuses, it refuses whether the two heads are one commit or a
/// commit apart. An edit a caller is not shown is what puts them a commit apart.
#[test]
fn one_commit_and_a_commit_apart_are_refused_alike() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&clock);
    let session = home.session(authenticated(&home, &clock));
    let branches = session.branches();
    let main = session.branch();
    for name in ["target", "source"] {
        let at = branches.observe(main).expect("the head is observed");
        branches
            .create_branch(main, &BranchName::new(name).unwrap(), at.revision())
            .expect("a branch at the head");
    }
    let named = |name| RefSpec::Branch(BranchName::new(name).unwrap());
    let [target, source] = ["target", "source"].map(named);
    let one_commit = branches.preview_merge_within(&numbered(), &target, &target);
    let apart = branches.preview_merge_within(&numbered(), &target, &source);
    assert!(
        matches!(
            one_commit,
            Err(BranchDenial::Merge(MergeDenial::NamingMergeNotYetAdmitted))
        ),
        "{one_commit:?}"
    );
    assert_eq!(format!("{one_commit:?}"), format!("{apart:?}"));
}
