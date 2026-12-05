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
use worth_query_host::facade::forks::ForkAuthorization;
use worth_query_host::facade::{
    admission::authenticated_principal::*, application_contribution::*,
    application_installation::ApplicationBuildIdentity,
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*, WorthQueryApplicationHome,
    WorthQueryHomeConfig,
};

use super::creation::*;
pub use super::footprint_feature::FootprintFeature;
use super::footprint_feature::FootprintFeatureRequiredPair;
use super::frame_dependency::*;
use super::fresh_measure::*;
use super::measure::*;
use super::placement_edit::*;
use super::resize::{ResizeBinding, ResizeOp, Resized};
use super::schema::*;
use super::settled_gauge::*;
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
    actions((WidenAndMeasureBinding, PartWidenedAndMeasured), (WidenBinding, PartWidened), (DeepenBinding, PartDeepened), (ResizeBinding, Resized), (AddPartBinding, PartAdded), (PlaceBinding, PartPlaced), (LinkFrameBinding, FrameLinked)),
    locality_and_change = (OnePart, Measuring),
)]
pub struct PartEntry;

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
    type Source = WidenAndMeasureBinding;
    type Demand = FootprintDemand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        widened: &WidenAndMeasure,
    ) -> Result<FootprintDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(FootprintDemand(widened.part))
    }
}
impl WorthQueryApplicationRequiredOutputSource<PartSchema, MeasurePart> for WidenAndMeasureBinding {
    fn demand_from_source(
        widened: &WidenAndMeasure,
    ) -> Result<FootprintDemand, WorthQueryRequiredOutputConnectionDenial> {
        <MeasurePart as WorthQueryApplicationRequiredOutputConnection<PartSchema>>::demand_from_source(widened)
    }
}
pub type FootprintGraph = ApplicationOutputGraph<
    ApplicationConnectionRef<
        PartSchema,
        PartEntry,
        PartOutput,
        FootprintFeature,
        PartInput,
        MeasurePart,
    >,
    ApplicationOutputOccurrences<FrameDependencies>,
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
        let schema = FrameSource::register(FrameConsumer::register(schema)?)?;
        let schema = super::fresh_index_installation_court::declare(schema);
        let schema = gauge_cycle_operation(schema);
        Ok(
            GaugeFeature::declare_members(FootprintFeature::declare_members(schema))
                .declared_operation::<CreateGaugeOp>(definition(CreateGaugeOp::reference()))
                .application_mutation_binding::<CreateGaugeBinding>()
                .declared_operation::<UpdateGaugeOp>(definition(UpdateGaugeOp::reference()))
                .application_mutation_binding::<UpdateGaugeBinding>()
                .declared_operation::<LinkFrameOp>(definition(LinkFrameOp::reference()))
                .application_mutation_binding::<LinkFrameBinding>()
                .declared_operation::<PlaceOp>(definition(PlaceOp::reference()))
                .application_mutation_binding::<PlaceBinding>()
                .declared_operation::<WidenAndMeasureOp>(definition(WidenAndMeasureOp::reference()))
                .application_mutation_binding::<WidenAndMeasureBinding>()
                .declared_operation::<WidenOp>(definition(WidenOp::reference()))
                .application_mutation_binding::<WidenBinding>()
                .declared_operation::<DeepenOp>(definition(DeepenOp::reference()))
                .application_mutation_binding::<DeepenBinding>()
                .declared_operation::<ResizeOp>(definition(ResizeOp::reference()))
                .application_mutation_binding::<ResizeBinding>()
                .declared_operation::<AddPartOp>(definition(AddPartOp::reference()))
                .application_mutation_binding::<AddPartBinding>()
                .declared_operation::<FirstMeasureOp>(definition(first))
                .application_mutation_binding::<FirstMeasureBinding>()
                .operation_requires_principal(first)
                .declared_operation::<RemeasureOp>(definition(again))
                .application_mutation_binding::<RemeasureBinding>()
                .operation_requires_principal(again)
                .declared_operation::<ReadOldPart>(definition(ReadOldPart::reference()))
                .declared_operation::<FreshRemeasureOp>(definition(FreshRemeasureOp::reference()))
                .application_mutation_binding::<FreshRemeasureBinding>()
                .operation_requires_principal(FreshRemeasureOp::reference())
                .policy(GovernancePolicy::reference())
                .ability(GovernBranches::reference())
                .ability_policy(
                    GovernBranches::reference(),
                    GovernancePolicy::reference(),
                    [path.allow(Owner::reference())],
                ),
        )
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

type FreshReadiness = WorthQueryProducerReadiness<FootprintFeature, FreshRemeasureProducer>;

pub struct PartContribution;
impl ApplicationSchemaContribution<PartSchema> for PartContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("causal-merge.dx.contribution.v1");
    type Members = (Records, OwnerBinding, Contracts);
}
impl WorthQueryApplicationContribution<PartSchema> for PartContribution {
    type Configuration = MeasureConfig;
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<PartSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.feature::<FootprintFeatureRequiredPair>()?;
        declare_gauge(contracts)?;
        contracts.producer::<FreshRemeasureProducer>()?;
        contracts.conditional::<FreshReadiness>()?;
        Ok(())
    }
    fn configure(
        config: MeasureConfig,
        setup: &mut WorthQueryApplicationContributionSetup<'_, PartSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        install_gauge(setup)?;
        setup.handler::<WidenAndMeasureBinding, _>(PartHandler)?;
        setup.handler::<WidenBinding, _>(PartHandler)?;
        setup.handler::<DeepenBinding, _>(PartHandler)?;
        setup.handler::<ResizeBinding, _>(PartHandler)?;
        setup.handler::<AddPartBinding, _>(PartHandler)?;
        setup.handler::<PlaceBinding, _>(PlacePart)?;
        setup.handler::<LinkFrameBinding, _>(LinkFrameHandler)?;
        super::fresh_index_installation_court::configure(setup)?;
        let ordinary = Measurer {
            material_probes: 0,
            trace: config.trace.clone(),
        };
        let initial = Measurer {
            material_probes: config.material_probes,
            trace: config.trace,
        };
        let fresh = FreshMeasurer {
            measure: ordinary.clone(),
            forbidden_read: config.forbidden_read,
            settled_inputs: config.settled_inputs,
        };
        setup.handler::<FreshRemeasureBinding, _>(fresh.clone())?;
        setup.producer::<FreshRemeasureProducer>(fresh)?;
        setup.conditional::<FreshReadiness>(())?;
        setup.feature::<FootprintFeatureRequiredPair>(WorthQueryFeatureRuntime::new(
            WorthQueryFeatureRoleRuntime::new(initial.clone(), initial, ()),
            WorthQueryFeatureRoleRuntime::new(ordinary.clone(), ordinary, ()),
        ))
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = PartSchema, identity = "causal-merge.dx.program.v1",
    contributions = (PartContribution,), features = (PartEntry, GaugeFeature, FootprintFeature),
    rules = ApplicationRuleLeaf,
)]
pub struct PartProgram;
pub type PartHome = WorthQueryApplicationHome<PartSchema, PartProgram>;

impl worth_query_host::InstallableProgram for PartProgram {
    type Schema = PartSchema;

    fn branch_authorization() -> Option<BranchAuthorization<PartSchema>> {
        Some(
            BranchAuthorization::reading(governs())
                .creating(governs())
                .deleting(governs())
                .merging(governs()),
        )
    }

    fn fork_authorization() -> Option<ForkAuthorization<PartSchema>> {
        Some(ForkAuthorization::forking(governs()))
    }

    fn merge_recomputation() -> MergeRecomputation<Self> {
        let recomputation = MergeRecomputation::new();
        if super::fresh_recomputation_court::DEFER_RECOMPUTATION.get() {
            recomputation
        } else {
            let recomputation = if super::settled_upstream_court::GAUGE_SETTLEMENT.get() {
                recomputation.output::<GaugeGraph, _, _>(PartRow::COL.id, GaugeDemand)
            } else {
                recomputation
            };
            recomputation.output::<FootprintGraph, _, _>(PartRow::COL.id, FootprintDemand)
        }
    }
}

fn governs() -> WorthQueryEligibilityQuestion<
    PartSchema,
    Desktop,
    GovernBranches,
    <OwnerRow as worth_query_decl::facade::application_schema::fragment::RecordColumnMember<
        { worth_query_decl::facade::application_schema::fragment::column_member("id") },
    >>::Selector,
> {
    WorthQueryEligibilityQuestion::new(Desktop, GovernBranches::reference(), OwnerRow::COL.id, 1)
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

pub(super) fn seed(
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
                .field(PartRow::COL.depth, DEPTH)
                .field(PartRow::COL.material, id.to_string()),
        )?;
    }
    Ok(())
}

pub fn open(directory: Option<&Path>, clock: &WorthQueryAdmissionClock) -> PartHome {
    open_with_material_probes(directory, clock, 0)
}

pub(super) fn open_with_material_probes(
    directory: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
    material_probes: usize,
) -> PartHome {
    open_with_config(
        directory,
        clock,
        MeasureConfig {
            material_probes,
            ..Default::default()
        },
    )
}

#[derive(Default)]
pub struct MeasureConfig {
    pub material_probes: usize,
    pub trace: Option<std::sync::Arc<std::sync::Mutex<Vec<MeasureEvent>>>>,
    pub forbidden_read: Option<ForbiddenRead>,
    pub framed_parts: bool,
    pub settled_inputs: bool,
}

pub(super) fn open_with_config(
    directory: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
    config: MeasureConfig,
) -> PartHome {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e11").unwrap();
    let framed_parts = config.framed_parts;
    let settled_inputs = config.settled_inputs;
    let config = WorthQueryHomeConfig::new(build, (config,))
        .with_clock(clock.clone())
        .with_initial_state(move |_, graph, installed| {
            seed(graph, installed)?;
            if framed_parts {
                seed_frames(graph)?;
            }
            if settled_inputs {
                seed_gauge(graph)?;
            }
            Ok(())
        });
    match directory {
        Some(path) => PartHome::open_directory(path, config),
        None => PartHome::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("part Home opens: {denial:?}"))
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
