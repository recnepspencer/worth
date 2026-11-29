//! The cell model uses the ordinary program, bootstrap and authentication owners.
use super::{edit, lifecycle, schema::*};
use crate::facade::{
    document_retention_model::operator_identity::operator_identity,
    document_world_resources::world_resources,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::{application_program::*, authentication::*};
use worth_query_host::facade::runtime::WorthQueryApplicationQueryResourceProfile;
use worth_query_host::facade::{
    application_contribution::*, application_installation::*, primary_graph::*,
};

pub struct Program;
pub struct CellAuthoring;
impl ApplicationFeature<Schema> for CellAuthoring {
    type Inputs = ApplicationFeatureInputLeaf;
    const IDENTITY: &'static str = "cell-history.feature.v1";
}
impl ApplicationProgramDefinition<Schema> for Program {
    type Contributions = (Contribution,);
    type Outputs = ApplicationProgramOutputs<ApplicationNoOutputGraph>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("cell-history.program.v1");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<Schema, CellAuthoring>()
            .native_action::<edit::Binding>()
            .finish_action()
            .native_action::<lifecycle::Binding>()
            .finish_action()
            .finish()]
    }
}
impl WorthQueryApplicationContribution<Schema> for Contribution {
    type Configuration = ();
    fn configure(
        _: (),
        setup: &mut WorthQueryApplicationContributionSetup<'_, Schema>,
    ) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
        setup.handler::<edit::Binding, _>(edit::Handler)?;
        setup.handler::<lifecycle::Binding, _>(lifecycle::Handler)
    }
}
pub type Host = WorthQueryProgramApplicationRuntime<Schema, Program>;

pub fn install() -> Host {
    install_cells(&[(10, 1, 7), (11, 1, 13), (20, 2, 29)], 64)
}

/// Domain seed rows and history capacity vary independently for the cost court.
pub fn install_cells(cells: &[(u64, u64, u64)], retained_steps: u64) -> Host {
    in_memory_program(
        ApplicationProgramAuthoring::<Schema, Program>::begin()
            .validated_program()
            .unwrap(),
        Schema::declaration().unwrap(),
        ((),),
        ApplicationBuildIdentity::parse("16161616-1616-1616-1616-161616161616").unwrap(),
        limits(retained_steps),
        |_, graph, installed| seed_cells(graph, installed, cells),
    )
    .expect("the ordinary cell-bearing application installs")
}

pub(super) fn seed_cells(
    graph: &mut WorthQueryPrimaryGraphBootstrap<Schema>,
    installed: &worth_query_host::facade::domain::WorthQueryInstalledApplicationSchema<Schema>,
    cells: &[(u64, u64, u64)],
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_principal(
        &installed
            .principal_binding(PrincipalBinding::reference())
            .unwrap(),
        WorthQueryApplicationPrincipalKey::new("cell-author").unwrap(),
        1_u64,
        operator_identity(),
        WorthQueryPrincipalMappingStatus::Enabled,
    )?;
    for feature in [1_u64, 2] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Feature::reference(),
                WorthQueryApplicationEntityKey::new(format!("feature-{feature}")).unwrap(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(CellModel, Feature, FeatureFacts, "FeatureKey"),
                feature,
            ),
        )?;
    }
    for &(cell, feature, value) in cells {
        let cell_key = WorthQueryApplicationEntityKey::new(format!("cell-{cell}")).unwrap();
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(
                Cell::reference(),
                WorthQueryApplicationEntityKey::new(format!("cell-{cell}")).unwrap(),
            )
            .field(
                select_field::<_, _, _, u64, _, _>(CellModel, Cell, CellFacts, "CellKey"),
                cell,
            )
            .field(
                select_field::<_, _, _, u64, _, _>(CellModel, Cell, CellFacts, "CellValue"),
                value,
            ),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            OwnsCell::reference(),
            format!("owns-{cell}"),
            WorthQueryApplicationEntityKey::new(format!("feature-{feature}")).unwrap(),
            cell_key,
        ))?;
    }
    Ok(())
}

pub(super) fn limits(retained_steps: u64) -> WorthQueryApplicationLimits {
    WorthQueryApplicationLimits::new(
        world_resources(
            retained_steps + 64,
            64 * 1024 * 1024,
            retained_steps * 2 + 128,
            worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock::system(),
        ),
        WorthQueryApplicationQueryResourceProfile::new(std::num::NonZeroUsize::new(32).unwrap()),
        SignalConditionalEvaluationBudget::development(),
    )
}
