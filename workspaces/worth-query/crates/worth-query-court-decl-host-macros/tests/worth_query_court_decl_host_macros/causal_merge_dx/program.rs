//! The part program: an entry feature owns the owner's actions, the footprint
//! feature its fresh-evaluating producer pair, and merges derive footprints again.
use std::{path::Path, time::Duration};

use worth_query_decl::facade::{
    application_program::*,
    application_schema::{fragment::Registration, *},
    authentication::*,
    worth_query_ability, worth_query_policy, WorthQueryFeature, WorthQueryProgram,
};
use worth_query_host::facade::branches::{BranchAuthorization, MergeRecomputation};
use worth_query_host::facade::eligibility::WorthQueryEligibilityQuestion;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_contribution::*,
    application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*, WorthQueryApplicationHome,
    WorthQueryHomeConfig,
};

use super::creation::*;
use super::measure::*;
use super::schema::*;
use super::sizing::*;

worth_query_decl::facade::worth_query_authentication_method!(PartMethod);
worth_query_decl::facade::worth_query_authentication_audience!(PartAudience);
worth_query_decl::facade::worth_query_principal_issuer!(PartIssuer);
worth_query_ability!(pub GovernBranches scoped_to Owner, in PartSchema);
worth_query_policy!(pub GovernancePolicy in PartSchema);

pub struct OnePart;
impl ApplicationLocalityScope for OnePart {
    const IDENTITY: &'static str = "causal-merge.dx.one-part";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
pub struct Measuring;
impl ApplicationChangeShape for Measuring {
    const IDENTITY: &'static str = "causal-merge.dx.measuring";
    const POSTURE: ApplicationChangePosture = ApplicationChangePosture::Reconstruct;
}

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = PartSchema, identity = "causal-merge.dx.entry.v1",
    provides(PartOutput),
    actions((WidenBinding, PartWidened), (DeepenBinding, PartDeepened), (AddPartBinding, PartAdded)),
    locality_and_change = (OnePart, Measuring),
)]
pub struct PartEntry;

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = PartSchema, identity = "causal-merge.dx.footprints.v1",
    inputs = ApplicationFeatureInputList<PartInput, ApplicationFeatureInputLeaf>,
    queries(ReadPartQuery, ReadFootprintQuery),
    outputs = FootprintGraph,
    readiness = FootprintRow::COL.area,
    required_pair(initial = FirstMeasureProducer, preserve = RemeasureProducer),
)]
pub struct FootprintFeature;

pub struct PartOutput;
impl ApplicationOutputPort<PartSchema, PartEntry> for PartOutput {
    type Value = PartView;
    const IDENTITY: &'static str = "part-output";
}
pub struct PartInput;
impl ApplicationInputPort<PartSchema, FootprintFeature> for PartInput {
    type Value = PartView;
    const IDENTITY: &'static str = "part-input";
    const REQUIRED: bool = false;
}
pub struct MeasurePart;
impl ApplicationConnectionIdentity for MeasurePart {
    const IDENTITY: &'static str = "causal-merge.dx.measure-part.v1";
}
impl ApplicationOccurrenceConnectionBinding<PartSchema, PartEntry, FootprintFeature>
    for MeasurePart
{
}
impl WorthQueryApplicationRequiredOutputConnection<PartSchema> for MeasurePart {
    type Source = FirstMeasureBinding;
    type Demand = FootprintDemand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        measured: &FirstMeasure,
    ) -> Result<FootprintDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(FootprintDemand(measured.part))
    }
}
pub type FootprintGraph = ApplicationDemandOutputGraph<
    ApplicationConnectionRef<
        PartSchema,
        PartEntry,
        PartOutput,
        FootprintFeature,
        PartInput,
        MeasurePart,
    >,
    ApplicationOutputLeaf,
>;

/// The features' operations, the producers' principal-only mode, and the
/// owner's governance of branches.
pub struct Contracts;
impl Registration<PartSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<PartSchema>, ApplicationSchemaDeclarationDenial>
    {
        let (first, again) = (FirstMeasureOp::reference(), RemeasureOp::reference());
        let schema = PartEntry::declare_members(schema);
        let path = ApplicationAuthorizationPathBuilder::from_principal(Owner::reference());
        Ok(FootprintFeature::declare_members(schema)
            .declared_operation::<WidenOp>(definition(WidenOp::reference()))
            .application_mutation_binding::<WidenBinding>()
            .declared_operation::<DeepenOp>(definition(DeepenOp::reference()))
            .application_mutation_binding::<DeepenBinding>()
            .declared_operation::<AddPartOp>(definition(AddPartOp::reference()))
            .application_mutation_binding::<AddPartBinding>()
            .declared_operation::<FirstMeasureOp>(definition(first))
            .application_mutation_binding::<FirstMeasureBinding>()
            .operation_requires_principal(first)
            .declared_operation::<RemeasureOp>(definition(again))
            .application_mutation_binding::<RemeasureBinding>()
            .operation_requires_principal(again)
            .policy(GovernancePolicy::reference())
            .ability(GovernBranches::reference())
            .ability_policy(
                GovernBranches::reference(),
                GovernancePolicy::reference(),
                [path.allow(Owner::reference())],
            ))
    }
}

fn definition<Op, Input>(
    operation: ApplicationOperationRef<PartSchema, Op, Input>,
) -> ApplicationOperationDefinition<PartSchema, Op, Input> {
    operation
        .definition()
        .no_external_effect()
        .no_aftermath()
        .finish()
}

pub struct PartContribution;
impl ApplicationSchemaContribution<PartSchema> for PartContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("causal-merge.dx.contribution.v1");
    type Members = (Records, OwnerBinding, Contracts);
}
impl WorthQueryApplicationContribution<PartSchema> for PartContribution {
    type Configuration = ();
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<PartSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.feature::<FootprintFeatureRequiredPair>()?;
        Ok(())
    }
    fn configure(
        (): (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, PartSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<WidenBinding, _>(PartHandler)?;
        setup.handler::<DeepenBinding, _>(PartHandler)?;
        setup.handler::<AddPartBinding, _>(PartHandler)?;
        setup.feature::<FootprintFeatureRequiredPair>(WorthQueryFeatureRuntime::new(
            WorthQueryFeatureRoleRuntime::new(Measurer, Measurer, ()),
            WorthQueryFeatureRoleRuntime::new(Measurer, Measurer, ()),
        ))
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = PartSchema, identity = "causal-merge.dx.program.v1",
    contributions = (PartContribution,), features = (PartEntry, FootprintFeature),
    rules = ApplicationRuleLeaf,
)]
pub struct PartProgram;
pub type PartHome = WorthQueryApplicationHome<PartSchema, PartProgram>;

impl worth_query_host::InstallableProgram for PartProgram {
    type Schema = PartSchema;

    fn branch_authorization() -> Option<BranchAuthorization<PartSchema>> {
        let governs = || {
            WorthQueryEligibilityQuestion::new(
                Desktop,
                GovernBranches::reference(),
                OwnerRow::COL.id,
                1,
            )
        };
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .merging(governs()),
        )
    }

    fn merge_recomputation() -> MergeRecomputation<Self> {
        MergeRecomputation::new().output::<FootprintGraph, _, _>(PartRow::COL.id, FootprintDemand)
    }
}

/// Seeded parts, each `WIDTH` by `DEPTH`.
pub const PART_IDS: [u64; 3] = [1, 2, 3];
pub const WIDTH: u64 = 2;
pub const DEPTH: u64 = 3;

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(PartIssuer, "owner").unwrap()
}

/// A principal of another owner: it may not read the parts' branches.
fn visitor() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(PartIssuer, "visitor").unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<PartSchema>,
    installed: &WorthQueryInstalledApplicationSchema<PartSchema>,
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
    graph.bind_principal(
        &binding,
        WorthQueryApplicationPrincipalKey::new("visitor").unwrap(),
        2_u64,
        visitor(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for id in PART_IDS {
        let key = WorthQueryApplicationEntityKey::new(format!("part-{id}")).unwrap();
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Part::reference(), key)
                .field(PartRow::COL.id, id)
                .field(PartRow::COL.width, WIDTH)
                .field(PartRow::COL.depth, DEPTH),
        )?;
    }
    Ok(())
}

pub fn open(directory: Option<&Path>, clock: &WorthQueryAdmissionClock) -> PartHome {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e11").unwrap();
    let config = WorthQueryHomeConfig::new(build, ((),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    match directory {
        Some(path) => PartHome::open_directory(path, config),
        None => PartHome::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("part Home opens: {denial}"))
}

pub fn local_visitor() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        visitor(),
        PartAudience,
        PartMethod,
        Duration::from_secs(600),
    )
    .unwrap()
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
