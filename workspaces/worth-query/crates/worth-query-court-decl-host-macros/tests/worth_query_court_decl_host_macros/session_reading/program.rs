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

use super::branch_signal_disclosure::{
    disable_watcher, CatalogRead, DisableWatcherBinding, DisableWatcherOperation, WatcherDisabled,
};
use super::branch_signal_parity::{BranchDag, BranchDagRead};
use super::derived_graph::{
    self, Artifact, CountBinding, CountCollection, CountComputation, CountOp, Counted,
    LiveIntroductions, RelatedBodies,
};
use super::readings::*;
use super::schema::*;
use super::touch_report::{
    self, ReportArtifact, ReportBinding, ReportComputation, ReportOp, Reported,
};

worth_query_decl::facade::worth_query_authentication_method!(BodyMethod);
worth_query_decl::facade::worth_query_authentication_audience!(BodyAudience);
worth_query_decl::facade::worth_query_principal_issuer!(BodyIssuer);

pub const OWNERS: [u64; 2] = [1, 2];
pub const DISABLED_OWNER: u64 = 3;
pub const OUTSIDER: u64 = 4;
pub const BODY_IDS: [u64; 3] = [1, 2, 3];
pub const BODY_WITHOUT_FACES: u64 = 4;
/// Each seeded body's size and each seeded face's area.
pub const AREA: u64 = 10;

pub struct GovernedAuthorization;
impl OperationRequiresAbility<GovernedRead> for GovernedAuthorization {}
impl OperationRequiresAbility<BranchDagRead> for GovernedAuthorization {}
impl OperationRequiresAbility<DisableWatcherOperation> for GovernedAuthorization {}
impl Registration<BodySchema> for GovernedAuthorization {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<BodySchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<BodySchema>, ApplicationSchemaDeclarationDenial>
    {
        let owner = Owner::reference();
        let ability = ApplicationAbilityRef::<BodySchema, Self, Owner>::from_schema_identifiers(
            "RunFixtureOperations",
            owner.name(),
        );
        let policy =
            ApplicationPolicyRef::<BodySchema, Self>::from_schema_identifier("FixtureOwnerPolicy");
        let grants = OWNERS.map(|id| {
            ApplicationAuthorizationPathBuilder::from_principal(owner)
                .where_equal(
                    OwnerRow::COL.id,
                    ApplicationEncodedScalarValue::try_new(id).unwrap(),
                )
                .unwrap()
                .allow(owner)
        });
        Ok(schema
            .policy(policy)
            .ability(ability)
            .ability_policy(ability, policy, grants)
            .operation_requires_ability(GovernedRead::reference(), ability)
            .operation_requires_ability(BranchDagRead::reference(), ability)
            .operation_requires_ability(DisableWatcherOperation::reference(), ability))
    }
}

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
    actions((EditBinding, BodyEdited), (CountBinding, Counted), (ReportBinding, Reported), (DisableWatcherBinding, WatcherDisabled)), locality_and_change = (OneBody, Editing),
    artifacts(Artifact, ReportArtifact), collections(CountCollection),
    computations(CountComputation, ReportComputation),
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
        Ok(
            Bodies::declare_members(schema)
                .declared_operation(disable_watcher())
                .application_mutation_binding::<DisableWatcherBinding>()
                .declared_operation::<EditOp>(edit.no_external_effect().no_aftermath().finish())
                .application_mutation_binding::<EditBinding>()
                .declared_operation::<CountOp>(
                    CountOp::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .application_mutation_binding::<CountBinding>()
                .declared_operation::<ReportOp>(
                    ReportOp::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .application_mutation_binding::<ReportBinding>()
                .rule_readable_collection::<Bodies, CountCollection, _, _, _>(
                    RelatedBodies::reference(),
                )
                .declared_operation::<GovernedRead>(
                    governed.no_external_effect().no_aftermath().finish(),
                )
                .declared_operation::<BranchDagRead>(
                    BranchDagRead::reference()
                        .definition()
                        .no_external_effect()
                        .no_aftermath()
                        .finish(),
                )
                .components(Clusters::definition())
                .components(Groups::definition()),
        )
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
        RelatedBodies,
        LiveIntroductions,
        Contracts,
        GovernedAuthorization,
        CatalogRead,
        DisplayRead,
        FaceAreaRead,
        SurroundingsRead,
        ReachableFaceGroupsRead,
        OrbitOrderRead,
        LiveEventTargetsRead,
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
        setup.operation_body::<DisableWatcherBinding>()?;
        setup.reading(DisplayRead::reference(), Display(probe.clone()))?;
        setup.reading(FaceAreaRead::reference(), FaceArea(probe.clone()))?;
        setup.reading(SurroundingsRead::reference(), Surroundings(probe.clone()))?;
        setup.reading(OrbitOrderRead::reference(), OrbitOrder)?;
        setup.reading(LiveEventTargetsRead::reference(), LiveEventTargets)?;
        derived_graph::configure(setup)?;
        touch_report::configure(setup)?;
        setup.reading(
            ReachableFaceGroupsRead::reference(),
            ReachableFaceGroups(probe.clone()),
        )?;
        setup.reading(GovernedRead::reference(), Governed(probe.clone()))?;
        setup.reading(BranchDagRead::reference(), BranchDag(probe.clone()))?;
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

impl worth_query_host::InstallableProgram for BodyProgram {
    type Schema = BodySchema;

    fn branch_authorization(
    ) -> Option<worth_query_host::facade::branches::BranchAuthorization<BodySchema>> {
        use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;
        let owner = || {
            WorthQueryEligibilityQuestion::new(
            Desk,
            ApplicationAbilityRef::<BodySchema, GovernedAuthorization, Owner>::from_schema_identifiers(
                "RunFixtureOperations", Owner::reference().name(),
            ),
            OwnerRow::COL.id,
            OWNERS[0],
        )
        };
        Some(
            CatalogRead::authorization()
                .creating(owner())
                .deleting(owner())
                .merging(owner())
                .administering(owner()),
        )
    }
}

pub(super) fn identity(owner: u64) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(BodyIssuer, format!("owner-{owner}")).unwrap()
}

pub(crate) fn body_key(id: u64) -> WorthQueryApplicationEntityKey<BodySchema, Body> {
    WorthQueryApplicationEntityKey::new(format!("body-{id}")).unwrap()
}

fn face_key(id: u64) -> WorthQueryApplicationEntityKey<BodySchema, Face> {
    WorthQueryApplicationEntityKey::new(format!("face-{id}")).unwrap()
}

pub(crate) fn seed(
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
        (OUTSIDER, Enabled),
    ] {
        graph.bind_principal(
            &binding,
            WorthQueryApplicationPrincipalKey::new(format!("owner-{owner}")).unwrap(),
            owner,
            identity(owner),
            status,
        )?;
    }
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        CatalogGrant::reference(),
        "branch-catalog-reader",
        WorthQueryApplicationEntityKey::new(format!("owner-{}", OWNERS[1])).unwrap(),
        WorthQueryApplicationEntityKey::new(format!("owner-{}", OWNERS[0])).unwrap(),
    ))?;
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
    for (from, to) in [(1, 2), (2, 1), (3, 4), (4, 3)] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            NextBody::reference(),
            format!("orbit-{from}-{to}"),
            body_key(from),
            body_key(to),
        ))?;
    }
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        PreviousBodyEvent::reference(),
        "previous-event",
        body_key(1),
        body_key(2),
    ))?;
    Ok(())
}

pub fn open(
    clock: &WorthQueryAdmissionClock,
    probe: &Probe,
    undisclosed: bool,
) -> Result<BodyHome, WorthQueryDirectoryOpenDenial<BodySchema, BodyProgram>> {
    open_on(None, clock, probe, undisclosed)
}

pub fn open_on(
    path: Option<&std::path::Path>,
    clock: &WorthQueryAdmissionClock,
    probe: &Probe,
    undisclosed: bool,
) -> Result<BodyHome, WorthQueryDirectoryOpenDenial<BodySchema, BodyProgram>> {
    open_placed(
        path,
        clock,
        probe,
        undisclosed,
        worth_execution::workers::ExecutionPlacement::Serial,
    )
}

pub fn open_placed(
    path: Option<&std::path::Path>,
    clock: &WorthQueryAdmissionClock,
    probe: &Probe,
    undisclosed: bool,
    placement: worth_execution::workers::ExecutionPlacement,
) -> Result<BodyHome, WorthQueryDirectoryOpenDenial<BodySchema, BodyProgram>> {
    let mut config = config(clock, probe, undisclosed);
    if matches!(
        placement,
        worth_execution::workers::ExecutionPlacement::Parallel { .. }
    ) {
        config = config
            .with_execution_authority(crate::execution_authority::process_execution_authority())
            .with_execution_placement(placement);
    }
    match path {
        Some(path) => BodyHome::open_directory(path, config),
        None => BodyHome::open_memory(config),
    }
}

pub(crate) fn config(
    clock: &WorthQueryAdmissionClock,
    probe: &Probe,
    undisclosed: bool,
) -> WorthQueryHomeConfig<'static, BodySchema, BodyProgram> {
    let build = ApplicationBuildIdentity::parse("5e555e55-5e55-4e55-8e55-5e555e555e55").unwrap();
    let installed = Installed {
        probe: probe.clone(),
        undisclosed,
    };
    WorthQueryHomeConfig::new(build, (installed,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed))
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
