//! The sketch program over one seeded drawing, opened in memory or a directory.
use std::time::Duration;

use worth_query_decl::facade::application_program::*;
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::authentication::*;
use worth_query_decl::facade::{worth_query_ability, worth_query_policy};
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_installation::ApplicationBuildIdentity,
    branches::BranchAuthorization, domain::WorthQueryInstalledApplicationSchema,
    eligibility::WorthQueryEligibilityQuestion, primary_graph::*, worth_query_application_program,
    WorthQueryHomeConfig,
};
use worth_query_host::Home;

use super::read_content_court::*;
use super::read_only_content_court::*;
use super::reading_court::{PayloadAccess, PayloadReading};
use super::schema::*;
use super::sketch::*;

worth_query_decl::facade::worth_query_authentication_method!(SketchMethod);
worth_query_decl::facade::worth_query_authentication_audience!(SketchAudience);
worth_query_decl::facade::worth_query_principal_issuer!(SketchIssuer);
worth_query_ability!(pub GovernSketchBranches scoped_to Owner, in SketchSchema);
worth_query_policy!(pub SketchBranchPolicy in SketchSchema);

pub struct SketchBranchGovernance;
impl Registration<SketchSchema> for SketchBranchGovernance {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<SketchSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SketchSchema>, ApplicationSchemaDeclarationDenial>
    {
        let owner = Owner::reference();
        let path = ApplicationAuthorizationPathBuilder::from_principal(owner)
            .where_equal(
                OwnerRow::COL.id,
                ApplicationEncodedScalarValue::try_new(1_u64).unwrap(),
            )
            .unwrap();
        Ok(builder
            .policy(SketchBranchPolicy::reference())
            .ability(GovernSketchBranches::reference())
            .ability_policy(
                GovernSketchBranches::reference(),
                SketchBranchPolicy::reference(),
                [path.allow(owner)],
            ))
    }
}

pub struct SketchFeature;
impl ApplicationFeature<SketchSchema> for SketchFeature {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "content-case.dx.feature.v1";
}

worth_query_application_program! {
    pub feature SketchActions<SketchSchema> for SketchFeature => SketchRuntime {
        query(ReadSketchBinding) { definition: ReadSketchQuery::definition(); };
        action create(CreateSketchBinding, SketchCreated, SketchHandler) as CreateAction {};
        action solve(SolveSketchBinding, SketchSolved, SketchHandler) as SolveAction {};
        action uncertified(UncertifiedBinding, SketchUncertified, SketchHandler) as UncertifiedAction {};
        action inspect(InspectSketchBinding, SketchInspected, SketchHandler) as InspectAction {};
        action inspect_without_outline(InspectWithoutOutlineBinding, SketchInspectedWithoutOutline, SketchHandler) as InspectWithoutOutlineAction {};
        action edit_solve(EditSolveBinding, SketchSolveEdited, SketchHandler) as EditSolveAction {};
        reading(PayloadReading) { value: PayloadReading; };
    }
}

worth_query_application_program! {
    pub program SketchProgram for SketchSchema {
        identity: "content-case.dx.program.v1",
        rules: ApplicationRuleLeaf,
        contribution: SketchContribution {
            identity: "content-case.dx.contribution.v1",
            members: [Records, OwnerBinding, SketchBranchGovernance, PayloadAccess],
        },
        feature_definition: SketchActions,
    }
}
impl worth_query_host::InstallableProgram for SketchProgram {
    type Schema = SketchSchema;

    fn branch_authorization() -> Option<BranchAuthorization<SketchSchema>> {
        let permission = || {
            WorthQueryEligibilityQuestion::new(
                Desktop,
                GovernSketchBranches::reference(),
                OwnerRow::COL.id,
                1_u64,
            )
        };
        Some(
            BranchAuthorization::reading(permission())
                .creating(permission())
                .merging(permission()),
        )
    }
}

/// The one seeded drawing every sketch is created under.
pub const DRAWING: u64 = 1;

fn identity(subject: &str) -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(SketchIssuer, subject).unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<SketchSchema>,
    installed: &WorthQueryInstalledApplicationSchema<SketchSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(OwnerBinding::reference())
        .unwrap();
    for (id, subject) in [(1_u64, "owner"), (2, "reader")] {
        graph.bind_principal(
            &binding,
            WorthQueryApplicationPrincipalKey::new(subject).unwrap(),
            id,
            identity(subject),
            WorthQueryPrincipalMappingStatus::Enabled,
        )?;
    }
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Drawing::reference(),
            WorthQueryApplicationEntityKey::new("drawing-1").unwrap(),
        )
        .field(DrawingRow::COL.id, DRAWING),
    )?;
    Ok(())
}

/// A Home's configuration over the seeded drawing and whatever `more` adds.
pub fn config<'a>(
    clock: &WorthQueryAdmissionClock,
    more: impl FnOnce(
            &mut WorthQueryPrimaryGraphBootstrap<SketchSchema>,
        ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial>
        + 'a,
) -> WorthQueryHomeConfig<'a, SketchSchema, SketchProgram> {
    let build = ApplicationBuildIdentity::parse("c0c0c0c0-0e0f-4e0f-8e0f-0e0f0e0f0e0f").unwrap();
    let runtime = SketchRuntime::new(
        SketchHandler,
        SketchHandler,
        SketchHandler,
        SketchHandler,
        SketchHandler,
        SketchHandler,
    );
    WorthQueryHomeConfig::new(build, (runtime,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| {
            seed(graph, installed)?;
            more(graph)
        })
}

/// Opens a Memory Home, or opens or reopens a Directory Home at `path`.
pub fn open(
    clock: &WorthQueryAdmissionClock,
    path: Option<&std::path::Path>,
) -> Home<SketchProgram> {
    let config = config(clock, |_| Ok(()));
    match path {
        Some(path) => Home::<SketchProgram>::open_directory(path, config),
        None => Home::<SketchProgram>::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("sketch Home opens: {denial:?}"))
}

pub fn local_owner() -> WorthQueryLocalProcessPrincipal {
    local_principal("owner")
}

pub(super) fn local_principal(subject: &str) -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity(subject),
        SketchAudience,
        SketchMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}
