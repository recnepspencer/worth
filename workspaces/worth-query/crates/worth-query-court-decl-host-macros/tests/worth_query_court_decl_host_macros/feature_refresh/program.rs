//! The part program, opened over the parts and links a court names.
use std::time::Duration;

use worth_query_decl::facade::{
    application_program::*,
    application_schema::{fragment::Registration, *},
    authentication::*,
    WorthQueryFeature, WorthQueryProgram,
};
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_contribution::*,
    application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*, WorthQueryApplicationHome,
    WorthQueryHomeConfig,
};

use super::family::*;
use super::invariant::{self, Buildable};
use super::schema::*;
use super::scope_path_courts::{
    InspectSource, ScopedParts, ScopedPartsLinks, ScopedShape, ScopedShapeRead, SourceInspection,
};

worth_query_decl::facade::worth_query_authentication_method!(PartMethod);
worth_query_decl::facade::worth_query_authentication_audience!(PartAudience);
worth_query_decl::facade::worth_query_principal_issuer!(PartIssuer);

pub struct OnePart;
impl ApplicationLocalityScope for OnePart {
    const IDENTITY: &'static str = "feature-refresh.one-part";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
pub struct Editing;
impl ApplicationChangeShape for Editing {
    const IDENTITY: &'static str = "feature-refresh.editing";
    const POSTURE: ApplicationChangePosture = ApplicationChangePosture::Reconstruct;
}

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = PartSchema, identity = "feature-refresh.feature.v1",
    actions((EditBinding, PartEdited)), locality_and_change = (OnePart, Editing),
)]
pub struct PartFeature;

worth_query_decl::facade::worth_query_ability!(pub GovernParts scoped_to Owner, in PartSchema);
worth_query_decl::facade::worth_query_policy!(pub PartGovernance in PartSchema);

pub struct Contracts;
impl Registration<PartSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<PartSchema>, ApplicationSchemaDeclarationDenial>
    {
        let edit = EditOp::reference().definition();
        Ok(invariant::declare(PartFeature::declare_members(schema))
            .declared_operation::<EditOp>(edit.no_external_effect().no_aftermath().finish())
            .application_mutation_binding::<EditBinding>()
            .policy(PartGovernance::reference())
            .ability(GovernParts::reference())
            .ability_policy(
                GovernParts::reference(),
                PartGovernance::reference(),
                [
                    ApplicationAuthorizationPathBuilder::from_principal(Owner::reference())
                        .allow(Owner::reference()),
                ],
            )
            .policy(SourceInspection::reference())
            .ability(InspectSource::reference())
            .ability_policy(
                InspectSource::reference(),
                SourceInspection::reference(),
                [
                    ApplicationAuthorizationPathBuilder::from_principal(Owner::reference())
                        .forward(Inspects::reference())
                        .allow(Part::reference()),
                ],
            ))
    }
}

pub struct PartContribution;
impl ApplicationSchemaContribution<PartSchema> for PartContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("feature-refresh.contribution.v1");
    type Members = (
        Records,
        OwnerBinding,
        Contracts,
        PartsLinks,
        PartShapeRead,
        PartProfileRead,
        ScopedPartsLinks,
        ScopedShapeRead,
    );
}
impl WorthQueryApplicationContribution<PartSchema> for PartContribution {
    type Configuration = PartEditor;
    fn contracts(
        _: &mut WorthQueryApplicationContributionContracts<PartSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }
    fn configure(
        editor: PartEditor,
        setup: &mut WorthQueryApplicationContributionSetup<'_, PartSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<EditBinding, _>(editor)?;
        setup.reading(PartShapeRead::reference(), PartShape)?;
        setup.feature_refresh::<Parts>()?;
        setup.reading(PartProfileRead::reference(), PartProfile)?;
        setup.reading(ScopedShapeRead::reference(), ScopedShape)?;
        setup.feature_refresh::<ScopedParts>()?;
        invariant::install(setup)
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = PartSchema, identity = "feature-refresh.program.v1",
    contributions = (PartContribution,), features = PartFeature,
    rules = ApplicationRuleList<
        ApplicationRuleAt<
            ApplicationLocalRuleRef<PartSchema, PartFeature, Buildable>,
            ApplicationCommitBoundary,
        >,
        ApplicationRuleLeaf,
    >,
)]
pub struct PartProgram;

/// The workshop owner governs workspace branches.
impl worth_query_host::InstallableProgram for PartProgram {
    type Schema = PartSchema;

    fn branch_authorization(
    ) -> Option<worth_query_host::facade::branches::BranchAuthorization<PartSchema>> {
        use worth_query_host::facade::branches::BranchAuthorization;
        Some(BranchAuthorization::reading(governs()).creating(governs()))
    }

    fn fork_authorization() -> Option<worth_query_host::facade::forks::ForkAuthorization<PartSchema>>
    {
        Some(worth_query_host::facade::forks::ForkAuthorization::forking(
            governs(),
        ))
    }
}

fn governs() -> worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion<
    PartSchema,
    Desk,
    GovernParts,
    impl worth_query_decl::facade::application_schema::fragment::RecordSelection<
            Entity = Owner,
            Value = u64,
        > + Send
        + Sync,
> {
    worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion::new(
        Desk,
        GovernParts::reference(),
        OwnerRow::COL.id,
        1,
    )
}

pub type PartHome = WorthQueryApplicationHome<PartSchema, PartProgram>;

/// A seeded part of base 1, its cap, and the shape it starts with.
#[derive(Clone, Copy)]
pub struct SeededPart {
    pub id: u64,
    pub cap: u64,
    pub shape: u64,
}

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(PartIssuer, "owner").unwrap()
}

fn part_key(id: u64) -> WorthQueryApplicationEntityKey<PartSchema, Part> {
    WorthQueryApplicationEntityKey::new(format!("part-{id}")).unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<PartSchema>,
    installed: &WorthQueryInstalledApplicationSchema<PartSchema>,
    parts: &[SeededPart],
    links: &[(u64, u64)],
    inspected: &[u64],
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(OwnerBinding::reference())
        .unwrap();
    graph.bind_principal(
        &binding,
        WorthQueryApplicationPrincipalKey::new("owner").unwrap(),
        1_u64,
        identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for part in parts {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Part::reference(), part_key(part.id))
                .field(PartRow::COL.id, part.id)
                .field(PartRow::COL.base, 1)
                .field(PartRow::COL.cap, part.cap)
                .field(PartRow::COL.shape, part.shape),
        )?;
    }
    for &source in inspected {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            Inspects::reference(),
            format!("owner-inspects-{source}"),
            WorthQueryApplicationEntityKey::new("owner".to_owned()).unwrap(),
            part_key(source),
        ))?;
    }
    for (consumer, source) in links {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            DependsOn::reference(),
            format!("depends-{consumer}-{source}"),
            part_key(*consumer),
            part_key(*source),
        ))?;
    }
    Ok(())
}

/// Opens a Home over `parts`, each link naming a consumer and its source.
pub fn open(
    directory: Option<&std::path::Path>,
    clock: &WorthQueryAdmissionClock,
    editor: &PartEditor,
    parts: &[SeededPart],
    links: &[(u64, u64)],
    inspected: &[u64],
) -> PartHome {
    let build = ApplicationBuildIdentity::parse("fea7fea7-fea7-4ea7-8ea7-fea7fea7fea7").unwrap();
    let (parts, links, inspected) = (parts.to_vec(), links.to_vec(), inspected.to_vec());
    let config = WorthQueryHomeConfig::new(build, (editor.clone(),))
        .with_clock(clock.clone())
        .with_initial_state(move |_, graph, installed| {
            seed(graph, installed, &parts, &links, &inspected)
        });
    match directory {
        Some(path) => PartHome::open_directory(path, config),
        None => PartHome::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("part Home opens: {denial}"))
}

pub fn local_owner() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity(),
        PartAudience,
        PartMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}
