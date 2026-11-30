//! The panel program: each producer of the sheet pair names its own readiness.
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

use super::cut::*;
use super::panel::*;
use super::producer::*;
use super::readiness::BothOutputs;
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(PanelMethod);
worth_query_decl::facade::worth_query_authentication_audience!(PanelAudience);
worth_query_decl::facade::worth_query_principal_issuer!(PanelIssuer);

const ENTRY: &str = "diamond-readiness.entry.v1";
const SHEETS: &str = "diamond-readiness.sheets.v1";

pub struct OnePanel;
impl ApplicationLocalityScope for OnePanel {
    const IDENTITY: &'static str = "diamond-readiness.one-panel";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
pub struct Recutting;
impl ApplicationChangeShape for Recutting {
    const IDENTITY: &'static str = "diamond-readiness.recutting";
    const POSTURE: ApplicationChangePosture = ApplicationChangePosture::Reconstruct;
}

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = PanelSchema, identity = ENTRY,
    provides(PanelOutput),
    actions((ResizeBinding, PanelResized)),
    locality_and_change = (OnePanel, Recutting),
)]
pub struct PanelEntry;

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = PanelSchema, identity = SHEETS,
    inputs = ApplicationFeatureInputList<PanelInput, ApplicationFeatureInputLeaf>,
    queries(ReadPanelQuery, ReadSheetQuery),
    outputs = SheetGraph,
    required_pair(
        initial = (FirstCutProducer, BothOutputs<FirstCutProducer>),
        preserve = (RecutProducer, BothOutputs<RecutProducer>),
    ),
)]
pub struct SheetFeature;

pub struct PanelOutput;
impl ApplicationOutputPort<PanelSchema, PanelEntry> for PanelOutput {
    type Value = PanelView;
    const IDENTITY: &'static str = "panel-output";
}
pub struct PanelInput;
impl ApplicationInputPort<PanelSchema, SheetFeature> for PanelInput {
    type Value = PanelView;
    const IDENTITY: &'static str = "panel-input";
    const REQUIRED: bool = false;
}
pub struct CutPanel;
impl ApplicationConnectionIdentity for CutPanel {
    const IDENTITY: &'static str = "diamond-readiness.cut-panel.v1";
}
impl ApplicationOccurrenceConnectionBinding<PanelSchema, PanelEntry, SheetFeature> for CutPanel {}
impl WorthQueryApplicationRequiredOutputConnection<PanelSchema> for CutPanel {
    type Source = FirstCutBinding;
    type Demand = SheetDemand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        cut: &FirstCut,
    ) -> Result<SheetDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(SheetDemand(cut.panel))
    }
}
pub type SheetGraph = ApplicationDemandOutputGraph<
    ApplicationConnectionRef<
        PanelSchema,
        PanelEntry,
        PanelOutput,
        SheetFeature,
        PanelInput,
        CutPanel,
    >,
    ApplicationOutputLeaf,
>;

/// The features' operations, and the principal-only mode of its producers'.
pub struct Contracts;
impl Registration<PanelSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<PanelSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<PanelSchema>, ApplicationSchemaDeclarationDenial>
    {
        let (first, recut) = (FirstCutOp::reference(), RecutOp::reference());
        let schema = PanelEntry::declare_members(schema);
        Ok(SheetFeature::declare_members(schema)
            .declared_operation::<ResizeOp>(definition(ResizeOp::reference()))
            .application_mutation_binding::<ResizeBinding>()
            .declared_operation::<FirstCutOp>(definition(first))
            .application_mutation_binding::<FirstCutBinding>()
            .operation_requires_principal(first)
            .declared_operation::<RecutOp>(definition(recut))
            .application_mutation_binding::<RecutBinding>()
            .operation_requires_principal(recut))
    }
}

fn definition<Op, Input>(
    operation: ApplicationOperationRef<PanelSchema, Op, Input>,
) -> ApplicationOperationDefinition<PanelSchema, Op, Input> {
    operation
        .definition()
        .no_external_effect()
        .no_aftermath()
        .finish()
}

pub struct PanelContribution;
impl ApplicationSchemaContribution<PanelSchema> for PanelContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("diamond-readiness.contribution.v1");
    type Members = (Records, OwnerBinding, Contracts);
}
impl WorthQueryApplicationContribution<PanelSchema> for PanelContribution {
    type Configuration = ();
    fn contracts(
        contracts: &mut WorthQueryApplicationContributionContracts<PanelSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        contracts.feature::<SheetFeatureRequiredPair>()?;
        Ok(())
    }
    fn configure(
        (): (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, PanelSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<ResizeBinding, _>(PanelHandler)?;
        setup.feature::<SheetFeatureRequiredPair>(WorthQueryFeatureRuntime::new(
            WorthQueryFeatureRoleRuntime::new(Cutter, Cutter, ()),
            WorthQueryFeatureRoleRuntime::new(Cutter, Cutter, ()),
        ))
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = PanelSchema, identity = "diamond-readiness.program.v1",
    contributions = (PanelContribution,), features = (PanelEntry, SheetFeature), rules = ApplicationRuleLeaf,
)]
pub struct PanelProgram;
pub type PanelHome = WorthQueryApplicationHome<PanelSchema, PanelProgram>;

/// The one seeded panel, `WIDTH` wide.
pub const PANEL: u64 = 1;
pub const WIDTH: u64 = 4;

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(PanelIssuer, "owner").unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<PanelSchema>,
    installed: &WorthQueryInstalledApplicationSchema<PanelSchema>,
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
    graph.bind_entity(
        WorthQueryApplicationEntitySeed::new(
            Panel::reference(),
            WorthQueryApplicationEntityKey::new("panel").unwrap(),
        )
        .field(PanelRow::COL.id, PANEL)
        .field(PanelRow::COL.width, WIDTH),
    )?;
    Ok(())
}

pub fn open(clock: &WorthQueryAdmissionClock) -> PanelHome {
    let build = ApplicationBuildIdentity::parse("d1a0d1a0-d1a0-4d1a-8d1a-d1a0d1a0d1a0").unwrap();
    let config = WorthQueryHomeConfig::new(build, ((),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    PanelHome::open_memory(config).unwrap_or_else(|denial| panic!("panel Home opens: {denial}"))
}

pub fn local_owner() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        identity(),
        PanelAudience,
        PanelMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}
