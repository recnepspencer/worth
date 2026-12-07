//! A Home whose parts carry stable names and whose owner governs its branches.
mod actions;
mod archive_meter;
pub(crate) mod cold_readmission;
mod groups;
mod history_refusal;
mod index_loss;
mod materialized_review;
mod patch_lineage;
mod promotion;
mod reach;
mod reconciliation;
mod relations;
mod replay;
mod workspace_navigation_court;
use std::path::Path;
use std::time::Duration;

use actions::{EditPartBinding, PartEdited, PartEditor, Piece};
use archive_meter::{
    Meter, MeterEditor, MeterSet, ReadMeterBinding, ReadMeterQuery, SetMeterBinding,
};
use groups::{
    part_value_filter, Assembly, ReadFilteredPartBinding, ReadFilteredPartQuery,
    ReadPlainPartBinding, ReadPlainPartQuery,
};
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
use worth_query_host::facade::application_naming::WorthQueryName;
use worth_query_host::facade::branches::{BranchAuthorization, DisclosureScope};
use worth_query_host::facade::forks::ForkAuthorization;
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
    members(Owner, Mapping, Part, Meter)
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
    aspects(OwnerFacts),
    relations(BranchReader),
    reference(PartSchema, Records)
)]
pub struct Owner;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Owner,
    from = Owner,
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
    reference(PartSchema, Records)
)]
pub struct BranchReader;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(MappingFacts),
    relations(MappingOwner),
    reference(PartSchema, Records)
)]
pub struct Mapping;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(PartFacts),
    relations(PartLink),
    reference(PartSchema, Records)
)]
pub struct Part;

#[derive(WorthQueryRelation)]
#[worth_query(
    to = Part,
    from = Part,
    cross_context = ApplicationRelationCrossContextPolicy::AllowExplicit,
    reference(PartSchema, Records)
)]
pub struct PartLink;

#[derive(WorthQueryRelation)]
#[worth_query(to = Owner, from = Mapping, reference(PartSchema, Records))]
pub struct MappingOwner;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = OwnerFacts, fragment = Records, entity = Owner)]
pub struct OwnerRow {
    #[worth_query(equality, unique, read_only)]
    pub owner_id: u64,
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
#[worth_query(bindings = Codecs, aspect = PartFacts, fragment = Records, entity = Part)]
pub struct PartRow {
    #[worth_query(equality, unique, read_only)]
    pub part_number: String,
    pub value: u64,
}

worth_query_structured_value_binding!(pub BodyDenial for WorthQueryOperationBodyDenial {
    identity: worth_query_identity!(PARTS, denial)
});

worth_query_principal_binding! {
    pub OwnerBinding in PartSchema, mapping Mapping => Owner {
        identity: MappingRow::COL.external_identity,
        status: MappingRow::COL.mapping_status,
        target: MappingOwner,
        principal: OwnerRow::COL.owner_id,
    }
    context pub Desktop {
        idempotency: u64 = worth_query_identity!(PARTS, idempotency),
        denial: BodyDenial,
    }
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Part, namespace = PARTS, member)]
pub struct PartView {
    #[worth_query(field = PartRow::COL.part_number)]
    pub part_number: String,
    #[worth_query(field = PartRow::COL.value)]
    pub value: u64,
    #[worth_query(name)]
    pub name: WorthQueryName<Part>,
    #[worth_query(group_name)]
    pub assembly: Option<WorthQueryName<Assembly>>,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = PartView, public = true, root = Part, scope = PartRow::COL.part_number, limits = 1,
)]
pub struct ReadPart {
    #[worth_query(scope)]
    pub part_number: String,
}

worth_query_ability!(pub GovernBranches scoped_to Owner, in PartSchema);
worth_query_policy!(pub GovernancePolicy in PartSchema);
worth_query_ability!(pub ReadBranches scoped_to Owner, in PartSchema);
worth_query_policy!(pub ReaderPolicy in PartSchema);

/// The owner governs the branches, and every part has a persistent name.
pub struct NamedParts;
impl Registration<PartSchema> for NamedParts {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<PartSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<PartSchema>, ApplicationSchemaDeclarationDenial>
    {
        let path = ApplicationAuthorizationPathBuilder::from_principal(Owner::reference());
        let scheme = ApplicationNameSchemeBuilder::<PartSchema, Part>::new("parts.v1")
            .role_order(&["authored", "piece"])
            .split_discriminator::<Piece>()
            .require_authored_occurrence()
            .build()
            .expect("one authored role is a scheme");
        builder
            .policy(GovernancePolicy::reference())
            .ability(GovernBranches::reference())
            .policy(ReaderPolicy::reference())
            .ability(ReadBranches::reference())
            .ability_policy(
                ReadBranches::reference(),
                ReaderPolicy::reference(),
                [
                    ApplicationAuthorizationPathBuilder::from_principal(Owner::reference())
                        .allow(Owner::reference()),
                    ApplicationAuthorizationPathBuilder::from_principal(Owner::reference())
                        .forward(BranchReader::reference())
                        .allow(Owner::reference()),
                ],
            )
            .ability_policy(
                GovernBranches::reference(),
                GovernancePolicy::reference(),
                [path.allow(Owner::reference())],
            )
            .application_name_scheme::<Part>(scheme)?
            .application_group_name_scheme::<Assembly>(groups::scheme())?
            .application_name_scheme::<PartLink>(relations::scheme())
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
        query(ReadPlainPartBinding) { definition: ReadPlainPartQuery::definition(); };
        query(ReadFilteredPartBinding) {
            definition: ReadFilteredPartQuery::definition().where_filter(part_value_filter());
        };
        action edit(EditPartBinding, PartEdited, PartEditor) as EditPartAction {};
        action set_meter(SetMeterBinding, MeterSet, MeterEditor) as SetMeterAction {};
        query(ReadMeterBinding) { definition: ReadMeterQuery::definition(); };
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

    fn fork_authorization() -> Option<ForkAuthorization<PartSchema>> {
        Some(ForkAuthorization::forking(
            WorthQueryEligibilityQuestion::new(
                Desktop,
                GovernBranches::reference(),
                OwnerRow::COL.owner_id,
                1,
            ),
        ))
    }

    fn branch_authorization() -> Option<BranchAuthorization<PartSchema>> {
        let governs = || {
            WorthQueryEligibilityQuestion::new(
                Desktop,
                GovernBranches::reference(),
                OwnerRow::COL.owner_id,
                1,
            )
        };
        Some(
            BranchAuthorization::reading(WorthQueryEligibilityQuestion::new(
                Desktop,
                ReadBranches::reference(),
                OwnerRow::COL.owner_id,
                1,
            ))
            .creating(governs())
            .deleting(governs())
            .merging(governs())
            .disclosing(numbered(), governs())
            .reaching(PartRow::COL.part_number, |number: String| {
                let owner = if matches!(number.as_str(), "parent-1" | "chain-0-3") {
                    1
                } else {
                    2
                };
                WorthQueryEligibilityQuestion::new(
                    Desktop,
                    GovernBranches::reference(),
                    OwnerRow::COL.owner_id,
                    owner,
                )
            }),
        )
    }
}

/// Which parts there are, by their numbers.
fn numbered() -> DisclosureScope<PartSchema> {
    DisclosureScope::new()
        .entity(Part::reference())
        .column(PartRow::COL.part_number)
}

fn identity(name: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(PartIssuer, name).unwrap()
}

pub(crate) fn open(
    path: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryApplicationHome<PartSchema, PartProgram> {
    let build = ApplicationBuildIdentity::parse("4a4a4a4a-4a4a-4a4a-8a4a-4a4a4a4a4a4b").unwrap();
    let config = WorthQueryHomeConfig::new(build, (PartRuntime::new(PartEditor, MeterEditor),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| {
            let binding = installed
                .principal_binding(OwnerBinding::reference())
                .unwrap();
            for (name, id) in [("owner", 1), ("reviewer", 2)] {
                graph.bind_principal(
                    &binding,
                    WorthQueryApplicationPrincipalKey::new(name).unwrap(),
                    id,
                    identity(name),
                    WorthQueryPrincipalMappingStatus::Enabled,
                )?;
            }
            let key = |name| WorthQueryApplicationEntityKey::new(name).unwrap();
            graph.bind_relation(WorthQueryApplicationRelationSeed::new(
                BranchReader::reference(),
                "reviewer-reads",
                key("reviewer"),
                key("owner"),
            ))
        });
    match path {
        None => WorthQueryApplicationHome::open_memory(config),
        Some(path) => WorthQueryApplicationHome::open_directory(path, config),
    }
    .unwrap_or_else(|denial| panic!("the named Home opens: {denial}"))
}

fn authenticated(
    home: &WorthQueryApplicationHome<PartSchema, PartProgram>,
    clock: &WorthQueryAdmissionClock,
) -> WorthQueryAuthenticatedExternalPrincipal<PartSchema> {
    authenticated_as(home, clock, "owner")
}

fn authenticated_as(
    home: &WorthQueryApplicationHome<PartSchema, PartProgram>,
    clock: &WorthQueryAdmissionClock,
    name: &str,
) -> WorthQueryAuthenticatedExternalPrincipal<PartSchema> {
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        clock.clone(),
    );
    WorthQueryLocalProcessPrincipal::new(
        identity(name),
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
