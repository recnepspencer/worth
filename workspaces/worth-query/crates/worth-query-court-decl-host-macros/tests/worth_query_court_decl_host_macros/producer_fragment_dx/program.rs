//! The sketch program: one feature owns the owner's actions, and the outline
//! feature the producer pair that captures its inputs.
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
    domain::WorthQueryInstalledApplicationSchema, primary_graph::*, WorthQueryHomeConfig,
};
use worth_query_host::Home;

use super::branch_governance::{branch_authorization, BranchGovernance};
use super::create_sketch::*;
use super::element::*;
use super::operation::*;
use super::outline_link::peer_reader::*;
use super::outline_link::{weight, LinkEffect, ReadOutlineLinksQuery};
use super::producer::*;
use super::retirement::*;
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(SketchMethod);
worth_query_decl::facade::worth_query_authentication_audience!(SketchAudience);
worth_query_decl::facade::worth_query_principal_issuer!(SketchIssuer);

const ENTRY: &str = "producer-fragment.dx.entry.v1";
const OUTLINE: &str = "producer-fragment.dx.outline.v1";

pub struct OneSketch;
impl ApplicationLocalityScope for OneSketch {
    const IDENTITY: &'static str = "producer-fragment.dx.one-sketch";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
pub struct Redrawing;
impl ApplicationChangeShape for Redrawing {
    const IDENTITY: &'static str = "producer-fragment.dx.redrawing";
    const POSTURE: ApplicationChangePosture = ApplicationChangePosture::Reconstruct;
}

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = SketchSchema, identity = ENTRY,
    provides(SketchOutput),
    actions(
        (DrawBinding, ElementsDrawn),
        (SolveElementBinding, ElementSolved),
        (StampBinding, SketchStamped),
        (DiscardBinding, SketchDataDiscarded),
        (CreateSketchBinding, SketchCreated),
    ),
    locality_and_change = (OneSketch, Redrawing),
)]
pub struct SketchEntry;

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = SketchSchema, identity = OUTLINE,
    inputs = ApplicationFeatureInputList<
        SketchInput,
        ApplicationFeatureInputList<PrerequisiteInput, ApplicationFeatureInputLeaf>,
    >,
    queries(ReadSketchQuery, ReadOutlineQuery, ReadOutlineByKeyQuery, ReadOutlineLinksQuery),
    artifacts(OutlineArtifact),
    outputs = OutlineTree,
    readiness = OutlineRow::COL.runs,
    required_pair(initial = FirstProducer, preserve = LaterProducer),
)]
pub struct OutlineFeature;

pub struct SketchOutput;
impl ApplicationOutputPort<SketchSchema, SketchEntry> for SketchOutput {
    type Value = SketchView;
    const IDENTITY: &'static str = "sketch-output";
}
pub struct SketchInput;
impl ApplicationInputPort<SketchSchema, OutlineFeature> for SketchInput {
    type Value = SketchView;
    const IDENTITY: &'static str = "sketch-input";
    const REQUIRED: bool = false;
}
pub struct OutlineOutput;
impl ApplicationOutputPort<SketchSchema, OutlineFeature> for OutlineOutput {
    type Value = SketchView;
    const IDENTITY: &'static str = "outline-output";
}
pub struct PrerequisiteInput;
impl ApplicationInputPort<SketchSchema, OutlineFeature> for PrerequisiteInput {
    type Value = SketchView;
    const IDENTITY: &'static str = "prerequisite-input";
    const REQUIRED: bool = false;
}

pub struct OutlineArtifact;
impl ApplicationDerivedArtifact<SketchSchema, OutlineFeature> for OutlineArtifact {
    type Output = OutlineOutput;
    type Locality = OneSketch;
    const IDENTITY: &'static str = "producer-fragment.dx.outline-artifact";
    const RETENTION: ApplicationArtifactRetention = ApplicationArtifactRetention::Reconstructive;
    const SUCCESSION: ApplicationArtifactSuccession = ApplicationArtifactSuccession::Replace;
    const REQUIRED: bool = true;
    const PRODUCER_FAMILY: &'static str = PROFILE;
    const DEPENDENCIES: &'static [ApplicationArtifactDependency] =
        &[ApplicationArtifactDependency::new(ENTRY)];
    const REUSE_RULE: &'static str = "exact-source";
    const STOPPED_OUTCOME: &'static str = "producer-fragment.dx.refused";
}

/// Every edit of a sketch requires that sketch's outline.
pub struct StartOutline;
impl ApplicationConnectionIdentity for StartOutline {
    const IDENTITY: &'static str = "producer-fragment.dx.start-outline.v1";
}
impl ApplicationOccurrenceConnectionBinding<SketchSchema, SketchEntry, OutlineFeature>
    for StartOutline
{
}
impl WorthQueryApplicationRequiredOutputConnection<SketchSchema> for StartOutline {
    type Source = DrawBinding;
    type Demand = OutlineDemand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        draw: &Draw,
    ) -> Result<OutlineDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(OutlineDemand(draw.sketch))
    }
}
macro_rules! starts_outline {
    ($($binding:ident($input:ident)),*) => {$(
        impl WorthQueryApplicationRequiredOutputSource<SketchSchema, StartOutline> for $binding {
            fn demand_from_source(
                edit: &$input,
            ) -> Result<OutlineDemand, WorthQueryRequiredOutputConnectionDenial> {
                Ok(OutlineDemand(edit.sketch))
            }
        }
    )*};
}
starts_outline!(
    DrawBinding(Draw),
    SolveElementBinding(SolveElement),
    StampBinding(Stamp)
);

/// The port a capture must declare. No outline requires another.
pub struct NoPrerequisite;
impl ApplicationConnectionIdentity for NoPrerequisite {
    const IDENTITY: &'static str = "producer-fragment.dx.no-prerequisite.v1";
}
impl ApplicationOccurrenceConnectionBinding<SketchSchema, OutlineFeature, OutlineFeature>
    for NoPrerequisite
{
}
impl WorthQueryApplicationDependentOutputConnection<SketchSchema> for NoPrerequisite {
    type RootDemand = OutlineDemand;
    type Demand = OutlineDemand;
    type Discovery = ReadSketch;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn discovery_from_root(
        root: &OutlineDemand,
    ) -> Result<ReadSketch, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ReadSketch { sketch: root.0 })
    }
    fn demands_from_discovery(
        _: &SketchView,
    ) -> Result<Vec<OutlineDemand>, WorthQueryRequiredOutputConnectionDenial> {
        Ok(Vec::new())
    }
}
pub type Prerequisite = ApplicationConnectionRef<
    SketchSchema,
    OutlineFeature,
    OutlineOutput,
    OutlineFeature,
    PrerequisiteInput,
    NoPrerequisite,
>;
pub struct Outlines;
impl ApplicationOccurrenceComponent<SketchSchema> for Outlines {
    type Connections = (ApplicationCapturedInputConnection<Prerequisite, Capture>,);
}
pub type OutlineTree = ApplicationOutputGraph<
    ApplicationConnectionRef<
        SketchSchema,
        SketchEntry,
        SketchOutput,
        OutlineFeature,
        SketchInput,
        StartOutline,
    >,
    ApplicationOutputOccurrences<Outlines>,
>;

/// The features' operations, and the principal-only mode of its producers'.
pub struct Contracts;
impl Registration<SketchSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<SketchSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<SketchSchema>, ApplicationSchemaDeclarationDenial>
    {
        let (first, later) = (FirstOutlineOp::reference(), LaterOutlineOp::reference());
        let schema = PeerFeature::declare_members(SketchEntry::declare_members(schema));
        Ok(OutlineFeature::declare_members(schema)
            .declared_operation::<DrawOp>(definition(DrawOp::reference()))
            .application_mutation_binding::<DrawBinding>()
            .operation_initialize_relation_field(DrawOp::reference(), element_position())
            .declared_operation::<SolveElementOp>(definition(SolveElementOp::reference()))
            .application_mutation_binding::<SolveElementBinding>()
            .declared_operation::<StampOp>(definition(StampOp::reference()))
            .application_mutation_binding::<StampBinding>()
            .declared_operation::<DiscardOp>(definition(DiscardOp::reference()))
            .application_mutation_binding::<DiscardBinding>()
            .declared_operation::<CreateSketchOp>(definition(CreateSketchOp::reference()))
            .application_mutation_binding::<CreateSketchBinding>()
            .declared_operation::<FirstOutlineOp>(definition(first))
            .application_mutation_binding::<FirstOutlineBinding>()
            .operation_requires_principal(first)
            .operation_initialize_relation_field(first, weight())
            .declared_operation::<LaterOutlineOp>(definition(later))
            .application_mutation_binding::<LaterOutlineBinding>()
            .operation_requires_principal(later)
            .operation_write_relation_field(later, weight())
            .declared_operation::<ReadElements>(definition(ReadElements::reference()))
            .declared_operation::<ReadElementRows>(definition(ReadElementRows::reference())))
    }
}

pub(super) fn definition<Op, Input>(
    operation: ApplicationOperationRef<SketchSchema, Op, Input>,
) -> ApplicationOperationDefinition<SketchSchema, Op, Input> {
    operation
        .definition()
        .no_external_effect()
        .no_aftermath()
        .finish()
}

pub struct OutlineContribution;
impl ApplicationSchemaContribution<SketchSchema> for OutlineContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("producer-fragment.dx.contribution.v1");
    type Members = (Records, OwnerBinding, Contracts, BranchGovernance);
}
impl WorthQueryApplicationContribution<SketchSchema> for OutlineContribution {
    type Configuration = Outliner;
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<SketchSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.feature::<OutlineFeatureRequiredPair>()?;
        contracts.producer::<PeerObserver>()?;
        contracts.conditional::<PeerReadiness>()?;
        Ok(())
    }
    fn configure(
        outliner: Outliner,
        setup: &mut WorthQueryApplicationContributionSetup<'_, SketchSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<DrawBinding, _>(ElementHandler)?;
        setup.handler::<SolveElementBinding, _>(ElementHandler)?;
        setup.handler::<StampBinding, _>(ElementHandler)?;
        setup.handler::<ObservePeerBinding, _>(PeerReader)?;
        setup.producer::<PeerObserver>(PeerReader)?;
        setup.conditional::<PeerReadiness>(())?;
        setup.handler::<DiscardBinding, _>(DiscardHandler)?;
        setup.handler::<CreateSketchBinding, _>(CreateSketchHandler)?;
        setup.producer_with_input_capture::<FirstProducer, Capture, _>(
            outliner.clone(),
            outliner.clone(),
        )?;
        setup
            .producer_with_input_capture::<LaterProducer, Capture, _>(outliner.clone(), outliner)?;
        setup.conditional::<WorthQueryProducerReadiness<OutlineFeature, FirstProducer>>(())?;
        setup.conditional::<WorthQueryProducerReadiness<OutlineFeature, LaterProducer>>(())
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = SketchSchema, identity = "producer-fragment.dx.program.v1",
    contributions = (OutlineContribution,), features = (SketchEntry, OutlineFeature, PeerFeature),
    rules = ApplicationRuleLeaf,
)]
pub struct SketchProgram;
impl worth_query_host::InstallableProgram for SketchProgram {
    type Schema = SketchSchema;

    fn branch_authorization(
    ) -> Option<worth_query_host::facade::branches::BranchAuthorization<SketchSchema>> {
        Some(branch_authorization())
    }
}

/// The seeded sketches. The last already owns one unsolved element.
pub const SKETCHES: [u64; 3] = [1, 2, SEEDED];
pub const SEEDED: u64 = 3;

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(SketchIssuer, "owner").unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<SketchSchema>,
    installed: &WorthQueryInstalledApplicationSchema<SketchSchema>,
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
    for sketch in SKETCHES {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Sketch::reference(),
                WorthQueryApplicationEntityKey::new(format!("sketch-{sketch}")).unwrap(),
            )
            .field(SketchRow::COL.id, sketch)
            .field(StampRow::COL.stamp, 0_u64),
        )?;
    }
    let element = || WorthQueryApplicationEntityKey::new("element-a").unwrap();
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(Element::reference(), element())
            .field(ElementRow::COL.key, "a".to_owned())
            .field(ElementRow::COL.degree, 1_u64)
            .one_of(&Solve::Unsolved),
    )?;
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        ElementOf::reference(),
        "element-a-of",
        element(),
        WorthQueryApplicationEntityKey::new(format!("sketch-{SEEDED}")).unwrap(),
    ))?;
    Ok(())
}

fn config(
    clock: &WorthQueryAdmissionClock,
    outliner: Outliner,
) -> WorthQueryHomeConfig<'static, SketchSchema, SketchProgram> {
    let build = ApplicationBuildIdentity::parse("0d0c0d0c-0e0f-4e0f-8e0f-0e0f0e0f0e11").unwrap();
    WorthQueryHomeConfig::new(build, (outliner,))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed))
}

/// Opens a Memory Home, or opens or reopens a Directory Home at `path`.
pub fn open(
    clock: &WorthQueryAdmissionClock,
    path: Option<&std::path::Path>,
) -> Home<SketchProgram> {
    let config = config(clock, Outliner::default());
    match path {
        Some(path) => Home::<SketchProgram>::open_directory(path, config),
        None => Home::<SketchProgram>::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("sketch Home opens: {denial:?}"))
}

pub fn open_with_decision_inputs(
    clock: &WorthQueryAdmissionClock,
    link_effect: Option<LinkEffect>,
) -> Home<SketchProgram> {
    Home::<SketchProgram>::open_memory(config(
        clock,
        Outliner {
            read_elements_in_decision: true,
            link_effect,
        },
    ))
    .unwrap_or_else(|denial| panic!("sketch Home opens: {denial:?}"))
}

pub fn local_owner() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity(),
        SketchAudience,
        SketchMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}
