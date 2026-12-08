//! The part program: an entry feature owns the owner's actions, the footprint
//! feature its fresh-evaluating producer pair, and merges derive footprints again.
use std::time::Duration;

mod home;
pub(super) use home::{open, open_with_config, open_with_material_probes, MeasureConfig};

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
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*, WorthQueryApplicationHome,
};

use super::creation::*;
pub use super::footprint_feature::FootprintFeature;
use super::footprint_feature::FootprintFeatureRequiredPair;
use super::frame_dependency::*;
use super::fresh_measure::*;
use super::measure::*;
use super::placement_edit::*;
use super::published_outcome_court::{AreaLimit, CommitRules};
use super::resize::{ResizeBinding, ResizeOp, Resized};
use super::schema::*;
use super::settled_gauge::*;
use super::settled_upstream_court::materialized::readers::{
    ObserveOutputBinding, ObserveOutputHandler, ObserveOutputOp, OutputObserved,
};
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
    actions((WidenAndMeasureBinding, PartWidenedAndMeasured), (WidenBinding, PartWidened), (DeepenBinding, PartDeepened), (ResizeBinding, Resized), (AddPartBinding, PartAdded), (PlaceBinding, PartPlaced), (LinkFrameBinding, FrameLinked), (ObserveOutputBinding, OutputObserved)),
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
        let schema = super::spatial_settlement_court::declare(schema);
        let schema = super::published_outcome_court::declare(gauge_cycle_operation(schema));
        let schema = if super::settled_upstream_court::diff::NAMING.get() {
            let scheme =
                worth_query_decl::facade::application_naming::ApplicationNameSchemeBuilder::<
                    PartSchema,
                    Part,
                >::new("review-records.v1")
                .role_order(&["authored"])
                .build()
                .expect("the optional authored naming role is valid");
            schema.application_name_scheme::<Part>(scheme)?
        } else {
            schema
        };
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
                .declared_operation::<ObserveOutputOp>(definition(ObserveOutputOp::reference()))
                .application_mutation_binding::<ObserveOutputBinding>()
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
        use super::spatial_settlement_court::incremental::{active, RequiredPair};
        if active() {
            contracts.feature::<RequiredPair>()?;
        } else {
            contracts.feature::<FootprintFeatureRequiredPair>()?;
        }
        declare_gauge(contracts)?;
        if !super::spatial_settlement_court::declare_producer(contracts)? {
            contracts.producer::<FreshRemeasureProducer>()?;
            contracts.conditional::<FreshReadiness>()?;
        }
        Ok(())
    }
    fn configure(
        config: MeasureConfig,
        setup: &mut WorthQueryApplicationContributionSetup<'_, PartSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        install_gauge(setup)?;
        let publish_outcome = config.publish_outcome;
        setup.invariant(
            AreaLimit::reference(),
            ApplicationInvariantExecutionPoint::CommitBoundary,
            move |resolver| AreaLimit::resolve(resolver, publish_outcome),
        )?;
        setup.handler::<WidenAndMeasureBinding, _>(PartHandler)?;
        setup.handler::<WidenBinding, _>(PartHandler)?;
        setup.handler::<ObserveOutputBinding, _>(ObserveOutputHandler)?;
        setup.handler::<DeepenBinding, _>(PartHandler)?;
        setup.handler::<ResizeBinding, _>(PartHandler)?;
        setup.handler::<AddPartBinding, _>(PartHandler)?;
        setup.handler::<PlaceBinding, _>(PlacePart)?;
        setup.handler::<LinkFrameBinding, _>(LinkFrameHandler)?;
        super::fresh_index_installation_court::configure(setup)?;
        let ordinary = Measurer {
            material_probes: 0,
            publish_outcome: config.publish_outcome,
            trace: config.trace.clone(),
        };
        let initial = Measurer {
            material_probes: config.material_probes,
            publish_outcome: config.publish_outcome,
            trace: config.trace,
        };
        let fresh = FreshMeasurer {
            measure: ordinary.clone(),
            forbidden_read: config.forbidden_read,
            settled_inputs: config.settled_inputs,
        };
        setup.handler::<FreshRemeasureBinding, _>(fresh.clone())?;
        if !super::spatial_settlement_court::install_producer(setup, &fresh)? {
            setup.producer::<FreshRemeasureProducer>(fresh)?;
            setup.conditional::<FreshReadiness>(())?;
        }
        let runtime = WorthQueryFeatureRuntime::new(
            WorthQueryFeatureRoleRuntime::new(initial.clone(), initial, ()),
            WorthQueryFeatureRoleRuntime::new(ordinary.clone(), ordinary, ()),
        );
        use super::spatial_settlement_court::incremental::{active, RequiredPair};
        if active() {
            super::spatial_settlement_court::index::install_items(setup)?;
            super::spatial_settlement_court::index::install_outputs(setup)?;
            setup.feature::<RequiredPair>(runtime)
        } else {
            setup.feature::<FootprintFeatureRequiredPair>(runtime)
        }
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = PartSchema, identity = "causal-merge.dx.program.v1",
    contributions = (PartContribution,), features = (PartEntry, GaugeFeature, FootprintFeature),
    rules = CommitRules,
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
                .merging(governs())
                .administering(governs()),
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
        let seed = WorthQueryApplicationEntitySeed::new(Part::reference(), key)
            .field(PartRow::COL.id, id)
            .field(PartRow::COL.width, WIDTH)
            .field(PartRow::COL.depth, DEPTH)
            .field(PartRow::COL.material, id.to_string());
        let seed = if super::settled_upstream_court::diff::NAMING.get() {
            seed.persistent_name("authored")
        } else {
            seed
        };
        graph.bind_entity(seed)?;
        super::spatial_settlement_court::seed_membership(graph, id)?;
    }
    Ok(())
}

pub fn local_owner() -> WorthQueryLocalProcessPrincipal {
    local_principal(identity())
}

fn local_principal(
    identity: WorthQueryExternalPrincipalIdentity,
) -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity,
        PartAudience,
        PartMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}

pub fn local_visitor() -> WorthQueryLocalProcessPrincipal {
    local_principal(visitor())
}
