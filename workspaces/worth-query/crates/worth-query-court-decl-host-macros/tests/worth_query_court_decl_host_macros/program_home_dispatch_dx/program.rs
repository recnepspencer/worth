//! The desk program: buyers dispatch orders through the ERP gateway a `Home<P>`
//! is configured with.
use std::{path::Path, sync::Arc, time::Duration};

use worth_query_decl::facade::{
    application_program::*,
    application_schema::{fragment::Registration, *},
    authentication::*,
    WorthQueryFeature, WorthQueryProgram,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::*, application_contribution::*,
        application_installation::ApplicationBuildIdentity,
        domain::WorthQueryInstalledApplicationSchema, primary_graph::*, WorthQueryHomeConfig,
    },
    Home, InstallableProgram,
};

use super::dispatch::*;
use super::schema::*;

worth_query_decl::facade::worth_query_authentication_method!(DeskMethod);
worth_query_decl::facade::worth_query_authentication_audience!(DeskAudience);
worth_query_decl::facade::worth_query_principal_issuer!(DeskIssuer);

pub struct OneOrder;
impl ApplicationLocalityScope for OneOrder {
    const IDENTITY: &'static str = "program-home-dispatch.dx.one-order";
    const GRANULE: ApplicationLocalityGranule = ApplicationLocalityGranule::Root;
}
pub struct Dispatching;
impl ApplicationChangeShape for Dispatching {
    const IDENTITY: &'static str = "program-home-dispatch.dx.dispatching";
    const POSTURE: ApplicationChangePosture = ApplicationChangePosture::Reconstruct;
}

#[derive(WorthQueryFeature)]
#[worth_query(
    schema = DeskSchema, identity = "program-home-dispatch.dx.feature.v1",
    queries(ReadOrderQuery), actions((DispatchOrderBinding, OrderDispatched)),
    locality_and_change = (OneOrder, Dispatching),
)]
pub struct DeskFeature;

pub struct Contracts;
impl Registration<DeskSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<DeskSchema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<DeskSchema>, ApplicationSchemaDeclarationDenial>
    {
        Ok(DeskFeature::declare_members(schema)
            .declared_operation::<DispatchOrderOp>(dispatch_definition())
            .application_mutation_binding::<DispatchOrderBinding>())
    }
}

pub struct DeskContribution;
impl ApplicationSchemaContribution<DeskSchema> for DeskContribution {
    const IDENTITY: ApplicationSchemaContributionIdentity =
        ApplicationSchemaContributionIdentity::new("program-home-dispatch.dx.contribution.v1");
    type Members = (Records, BuyerBinding, ErpDispatch, Contracts);
}
impl WorthQueryApplicationContribution<DeskSchema> for DeskContribution {
    type Configuration = ();
    fn contracts(
        _: &mut WorthQueryApplicationContributionContracts<DeskSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        Ok(())
    }
    fn configure(
        (): (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, DeskSchema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<DispatchOrderBinding, _>(DeskHandler)
    }
}

#[derive(WorthQueryProgram)]
#[worth_query(
    schema = DeskSchema, identity = "program-home-dispatch.dx.program.v1",
    contributions = (DeskContribution,), features = DeskFeature, rules = ApplicationRuleLeaf,
)]
pub struct DeskProgram;
impl InstallableProgram for DeskProgram {
    type Schema = DeskSchema;
}
pub type DeskHome = Home<DeskProgram>;

/// Seeded orders, each drafted at its number's total.
pub const ORDERS: [(&str, u64); 3] = [("PO-1", 1_000), ("PO-2", 2_000), ("PO-3", 3_000)];
pub const DRAFTED: &str = "DRAFTED";

fn buyer() -> WorthQueryExternalPrincipalIdentity {
    WorthQueryExternalPrincipalIdentity::new(DeskIssuer, "buyer").unwrap()
}

fn seed(
    graph: &mut WorthQueryPrimaryGraphBootstrap<DeskSchema>,
    installed: &WorthQueryInstalledApplicationSchema<DeskSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let binding = installed
        .principal_binding(BuyerBinding::reference())
        .unwrap();
    graph.bind_principal(
        &binding,
        WorthQueryApplicationPrincipalKey::new("buyer").unwrap(),
        1_u64,
        buyer(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for (po_number, total_cents) in ORDERS {
        let key = WorthQueryApplicationEntityKey::new(po_number.to_owned()).unwrap();
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Order::reference(), key)
                .field(OrderRow::COL.po_number, po_number.to_owned())
                .field(OrderRow::COL.total_cents, total_cents)
                .field(OrderRow::COL.state, DRAFTED.to_owned()),
        )?;
    }
    Ok(())
}

/// Opens the desk on a Memory Home, or a Directory Home over `directory`,
/// with the ERP gateway `transport` when one is given.
pub fn open(
    directory: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
    transport: Option<Arc<dyn WorthQueryExternalEffectTransport>>,
) -> DeskHome {
    let build = ApplicationBuildIdentity::parse("0e0f0e0f-0e0f-4e0f-8e0f-0e0f0e0f0e21").unwrap();
    let config = WorthQueryHomeConfig::new(build, ((),))
        .with_clock(clock.clone())
        .with_initial_state(|_, graph, installed| seed(graph, installed));
    let config = match transport {
        Some(transport) => config.with_external_effect_transport(transport),
        None => config,
    };
    match directory {
        Some(path) => DeskHome::open_directory(path, config),
        None => DeskHome::open_memory(config),
    }
    .unwrap_or_else(|denial| panic!("desk Home opens: {denial}"))
}

pub fn local_buyer() -> WorthQueryLocalProcessPrincipal {
    WorthQueryLocalProcessPrincipal::new(
        buyer(),
        DeskAudience,
        DeskMethod,
        Duration::from_secs(600),
    )
    .unwrap()
}
