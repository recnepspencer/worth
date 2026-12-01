//! The panel program: an entry feature owns the owner's actions, and the sheet
//! feature its queries, readiness field and required producer pair.
use std::{path::Path, time::Duration};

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
use super::schema::*;
use super::standalone_operation::ScrapOp;

worth_query_decl::facade::worth_query_authentication_method!(PanelMethod);
worth_query_decl::facade::worth_query_authentication_audience!(PanelAudience);
worth_query_decl::facade::worth_query_principal_issuer!(PanelIssuer);

const ENTRY: &str = "coupled-feature.dx.entry.v1";
const SHEETS: &str = "coupled-feature.dx.sheets.v1";

pub struct OnePanel;
impl ApplicationLocalityScope for OnePanel {
    const IDENTITY: &'static str = "coupled-feature.dx.one-panel";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
pub struct Recutting;
impl ApplicationChangeShape for Recutting {
    const IDENTITY: &'static str = "coupled-feature.dx.recutting";
    const POSTURE: ApplicationChangePosture = ApplicationChangePosture::Reconstruct;
}

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = PanelSchema, identity = ENTRY,
    queries(ReadNeighboursQuery),
    provides(PanelOutput),
    actions((ResizeBinding, PanelResized), (InspectBinding, PanelInspected)),
    locality_and_change = (OnePanel, Recutting),
)]
pub struct PanelEntry;

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = PanelSchema, identity = SHEETS,
    inputs = ApplicationFeatureInputList<PanelInput, ApplicationFeatureInputLeaf>,
    queries(ReadPanelQuery, ReadSheetQuery),
    outputs = SheetGraph,
    readiness = SheetRow::COL.area,
    required_pair(initial = FirstCutProducer, preserve = RecutProducer),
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
    const IDENTITY: &'static str = "coupled-feature.dx.cut-panel.v1";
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
        let (resize, inspect) = (ResizeOp::reference(), InspectOp::reference());
        let schema = PanelEntry::declare_members(schema);
        Ok(SheetFeature::declare_members(schema)
            .declared_operation::<ResizeOp>(definition(resize))
            .application_mutation_binding::<ResizeBinding>()
            .declared_operation::<InspectOp>(definition(inspect))
            .application_mutation_binding::<InspectBinding>()
            .operation_read_derived_relation(inspect, PanelFaces::reference())
            .declared_operation::<FirstCutOp>(definition(first))
            .application_mutation_binding::<FirstCutBinding>()
            .operation_requires_principal(first)
            .declared_operation::<RecutOp>(definition(recut))
            .application_mutation_binding::<RecutBinding>()
            .operation_requires_principal(recut)
            .declared_operation::<ScrapOp>(definition(ScrapOp::reference())))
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
        ApplicationSchemaContributionIdentity::new("coupled-feature.dx.contribution.v1");
    type Members = (
        Records,
        OwnerBinding,
        PanelSides,
        Neighbours,
        PanelFaces,
        Contracts,
        super::branch_court::Governance,
    );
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
        setup.handler::<InspectBinding, _>(PanelHandler)?;
        setup.feature::<SheetFeatureRequiredPair>(WorthQueryFeatureRuntime::new(
            WorthQueryFeatureRoleRuntime::new(Cutter, Cutter, ()),
            WorthQueryFeatureRoleRuntime::new(Cutter, Cutter, ()),
        ))
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = PanelSchema, identity = "coupled-feature.dx.program.v1",
    contributions = (PanelContribution,), features = (PanelEntry, SheetFeature), rules = ApplicationRuleLeaf,
)]
pub struct PanelProgram;
pub type PanelHome = WorthQueryApplicationHome<PanelSchema, PanelProgram>;

/// Seeded panels, all `WIDTH` wide: the first abuts itself and the others.
pub const PANEL_IDS: [u64; 3] = [1, 2, 3];
pub const WIDTH: u64 = 4;

fn identity() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(PanelIssuer, "owner").unwrap()
}

fn panel_key(id: u64) -> WorthQueryApplicationEntityKey<PanelSchema, Panel> {
    WorthQueryApplicationEntityKey::new(format!("panel-{id}")).unwrap()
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
    for id in PANEL_IDS {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Panel::reference(), panel_key(id))
                .field(PanelRow::COL.id, id)
                .field(PanelRow::COL.width, WIDTH),
        )?;
    }
    for to in PANEL_IDS {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            Abuts::reference(),
            format!("abuts-{to}"),
            panel_key(PANEL_IDS[0]),
            panel_key(to),
        ))?;
    }
    Ok(())
}

pub fn open(directory: Option<&Path>, clock: &WorthQueryAdmissionClock) -> PanelHome {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e10").unwrap();
    let config = WorthQueryHomeConfig::new(build, ((),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    match directory {
        Some(path) => PanelHome::open_directory(path, config),
        None => PanelHome::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("panel Home opens: {denial}"))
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
