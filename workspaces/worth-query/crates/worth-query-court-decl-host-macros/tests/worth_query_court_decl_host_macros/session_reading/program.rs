//! The body program, its seeded bodies and its two owners.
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
    WorthQueryDirectoryOpenDenial, WorthQueryHomeConfig,
};

use super::readings::*;
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(BodyMethod);
worth_query_decl::facade::worth_query_authentication_audience!(BodyAudience);
worth_query_decl::facade::worth_query_principal_issuer!(BodyIssuer);

pub const OWNERS: [u64; 2] = [1, 2];
pub const DISABLED_OWNER: u64 = 3;
pub const BODY_IDS: [u64; 3] = [1, 2, 3];
pub const BODY_WITHOUT_FACES: u64 = 4;
/// Each seeded body's size and each seeded face's area.
pub const AREA: u64 = 10;

fixture_owner_authorization!(GovernedAuthorization for BodySchema in Records, Owner; GovernedRead);

pub struct OneBody;
impl ApplicationLocalityScope for OneBody {
    const IDENTITY: &'static str = "session-reading.one-body";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
pub struct Editing;
impl ApplicationChangeShape for Editing {
    const IDENTITY: &'static str = "session-reading.editing";
    const POSTURE: ApplicationChangePosture = ApplicationChangePosture::Reconstruct;
}

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.bodies.v1",
    actions((EditBinding, BodyEdited)), locality_and_change = (OneBody, Editing),
)]
pub struct Bodies;

/// The edit, the governed read and the component set it can census.
pub struct Contracts;
impl Registration<BodySchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<BodySchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<BodySchema>, ApplicationSchemaDeclarationDenial>
    {
        let governed = GovernedRead::reference().definition();
        let edit = EditOp::reference().definition();
        Ok(Bodies::declare_members(schema)
            .declared_operation::<EditOp>(edit.no_external_effect().no_aftermath().finish())
            .application_mutation_binding::<EditBinding>()
            .declared_operation::<GovernedRead>(
                governed.no_external_effect().no_aftermath().finish(),
            )
            .components(Clusters::definition())
            .components(Groups::definition()))
    }
}

/// What the program installs: the shared probe, and whether it also installs
/// the reading that must be refused.
pub struct Installed {
    probe: Probe,
    undisclosed: bool,
}

pub struct BodyContribution;
impl ApplicationSchemaContribution<BodySchema> for BodyContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("session-reading.contribution.v1");
    type Members = (
        Records,
        OwnerBinding,
        Neighbours,
        Contracts,
        GovernedAuthorization,
        DisplayRead,
        FaceAreaRead,
        SurroundingsRead,
        ReachableFaceGroupsRead,
    );
}
impl WorthQueryApplicationContribution<BodySchema> for BodyContribution {
    type Configuration = Installed;
    fn contracts(
        _: &mut WorthQueryApplicationContributionContracts<BodySchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }
    fn configure(
        installed: Installed,
        setup: &mut WorthQueryApplicationContributionSetup<'_, BodySchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        let Installed { probe, undisclosed } = installed;
        setup.handler::<EditBinding, _>(BodyEditor)?;
        setup.reading(DisplayRead::reference(), Display(probe.clone()))?;
        setup.reading(FaceAreaRead::reference(), FaceArea(probe.clone()))?;
        setup.reading(SurroundingsRead::reference(), Surroundings(probe.clone()))?;
        setup.reading(
            ReachableFaceGroupsRead::reference(),
            ReachableFaceGroups(probe.clone()),
        )?;
        setup.reading(GovernedRead::reference(), Governed(probe.clone()))?;
        if undisclosed {
            setup.reading(GovernedRead::reference(), Undisclosed(probe))?;
        }
        Ok(())
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = BodySchema, identity = "session-reading.program.v1",
    contributions = (BodyContribution,), features = Bodies, rules = ApplicationRuleLeaf,
)]
pub struct BodyProgram;
pub type BodyHome = WorthQueryApplicationHome<BodySchema, BodyProgram>;

fn identity(owner: u64) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(BodyIssuer, format!("owner-{owner}")).unwrap()
}

fn body_key(id: u64) -> WorthQueryApplicationEntityKey<BodySchema, Body> {
    WorthQueryApplicationEntityKey::new(format!("body-{id}")).unwrap()
}

fn face_key(id: u64) -> WorthQueryApplicationEntityKey<BodySchema, Face> {
    WorthQueryApplicationEntityKey::new(format!("face-{id}")).unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<BodySchema>,
    installed: &WorthQueryInstalledApplicationSchema<BodySchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(OwnerBinding::reference())
        .unwrap();
    use WorthQueryPrincipalMappingStatus::{Disabled, Enabled};
    for (owner, status) in [
        (OWNERS[0], Enabled),
        (OWNERS[1], Enabled),
        (DISABLED_OWNER, Disabled),
    ] {
        graph.bind_principal(
            &binding,
            WorthQueryApplicationPrincipalKey::new(format!("owner-{owner}")).unwrap(),
            owner,
            identity(owner),
            status,
        )?;
    }
    for id in BODY_IDS.into_iter().chain([BODY_WITHOUT_FACES]) {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Body::reference(), body_key(id))
                .field(BodyRow::COL.id, id)
                .field(BodyRow::COL.size, AREA),
        )?;
        if id == BODY_WITHOUT_FACES {
            continue;
        }
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Face::reference(), face_key(id))
                .field(FaceRow::COL.code, id)
                .field(FaceRow::COL.area, AREA),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            BodyFace::reference(),
            format!("body-face-{id}"),
            body_key(id),
            face_key(id),
        ))?;
    }
    Ok(())
}

pub fn open(
    clock: &WorthQueryAdmissionClock,
    probe: &Probe,
    undisclosed: bool,
) -> Result<BodyHome, WorthQueryDirectoryOpenDenial<BodySchema, BodyProgram>> {
    let build = ApplicationBuildIdentity::parse("5e555e55-5e55-4e55-8e55-5e555e555e55").unwrap();
    let installed = Installed {
        probe: probe.clone(),
        undisclosed,
    };
    let config = WorthQueryHomeConfig::new(build, (installed,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    BodyHome::open_memory(config)
}

pub fn local(owner: u64) -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity(owner),
        BodyAudience,
        BodyMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}
