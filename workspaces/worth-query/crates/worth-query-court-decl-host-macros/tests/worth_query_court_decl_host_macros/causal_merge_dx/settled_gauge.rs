//! A separate output family supplies a keyed calibration to a footprint.
mod connections;
mod cyclic_producer;
mod installation_court;
pub(super) use cyclic_producer::*;
mod producer;

pub(super) use connections::*;
pub(super) use producer::*;

use super::schema::*;
use worth_query_decl::facade::{
    application_program::*,
    application_schema::{fragment::*, *},
    WorthQuery, WorthQueryRecord, WorthQueryRelation, WorthQuerySchema,
};

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(GaugeFacts),
    relations(GaugePart),
    reference(PartSchema, Records)
)]
pub struct Gauge;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = GaugeFacts, fragment = Records, entity = Gauge)]
pub struct GaugeRow {
    #[worth_query(equality)]
    pub part: u64,
    pub adjustment: u64,
}

#[derive(WorthQueryRelation)]
#[worth_query(
    from = Gauge, to = Part, reference(PartSchema, Records),
    cardinality = ApplicationRelationCardinality::exactly_one_target(),
    owned(key = GaugeRow::COL.part, cascade_delete = false),
)]
pub struct GaugePart;

#[derive(WorthQueryRelation)]
#[worth_query(from = Part, to = Part, reference(PartSchema, Records))]
pub struct UsesGauge;

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = super::frame_dependency::FramedPart, public = true, root = Part, scope = PartRow::COL.id,
    root_path(forward(UsesGauge)), cardinality = Many, limits = 8,
)]
pub struct ReadGaugeSources {
    #[worth_query(scope)]
    pub part: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = super::frame_dependency::FramedPart, public = true, root = Part, scope = PartRow::COL.id,
    root_path(reverse(UsesGauge)), cardinality = Many, limits = 8,
)]
pub struct ReadGaugeConsumers {
    #[worth_query(scope)]
    pub part: u64,
}

pub struct GaugeFeature;
impl ApplicationFeature<PartSchema> for GaugeFeature {
    type Inputs = ApplicationFeatureInputList<GaugeInput, ApplicationFeatureInputLeaf>;
    const IDENTITY: &'static str = "causal-merge.dx.gauges.v1";
}

impl worth_query_host::facade::application_contribution::WorthQueryFeatureReadiness<PartSchema>
    for GaugeFeature
{
    fn delivery() -> impl RecordSelection {
        GaugeRow::COL.adjustment
    }
}

impl ApplicationFeatureDefinition<PartSchema> for GaugeFeature {
    type Outputs = GaugeGraph;

    fn declare_members(
        schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
        schema.in_feature(Self::IDENTITY, Self::members)
    }

    fn members(
        schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
        schema
            .query::<ReadGaugeSourcesQuery>()
            .query::<ReadGaugeConsumersQuery>()
    }

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        let root = ApplicationFeatureSpec::root::<PartSchema, Self>().provides::<GaugeOutput>();
        vec![match GAUGE_FRESHNESS.get() {
            CYCLIC => root
                .required_pair::<GaugePair<UNCERTIFIED>>()
                .conditional_mutation::<CycleGaugeBinding>(),
            UNCERTIFIED => root.required_pair::<GaugePair<UNCERTIFIED>>(),
            _ => root.required_pair::<GaugePair<CANONICAL>>(),
        }
        .finish()]
    }
}

const CANONICAL: u8 = 0;
const UNCERTIFIED: u8 = 1;
const CYCLIC: u8 = 2;
thread_local! {
    static GAUGE_FRESHNESS: std::cell::Cell<u8> = const { std::cell::Cell::new(CANONICAL) };
}

use worth_query_host::facade::{
    application_contribution::*,
    primary_graph::{
        WorthQueryApplicationEntityKey, WorthQueryApplicationRelationSeed,
        WorthQueryPrimaryGraphBootstrap, WorthQueryPrimaryGraphInstallationDenial,
    },
};

pub(super) fn declare_gauge(
    contracts: &mut WorthQueryApplicationContributionContracts<PartSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    match GAUGE_FRESHNESS.get() {
        CYCLIC => {
            contracts.producer::<CyclicGauge>()?;
            contracts.conditional::<WorthQueryProducerReadiness<GaugeFeature, CyclicGauge>>()?;
            contracts.feature::<GaugePair<UNCERTIFIED>>()
        }
        UNCERTIFIED => contracts.feature::<GaugePair<UNCERTIFIED>>(),
        _ => contracts.feature::<GaugePair<CANONICAL>>(),
    }
    .map(|_| ())
}

pub(super) fn install_gauge(
    setup: &mut WorthQueryApplicationContributionSetup<'_, PartSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let bindings = || {
        WorthQueryFeatureRuntime::new(
            WorthQueryFeatureRoleRuntime::new(Calibrate, Calibrate, ()),
            WorthQueryFeatureRoleRuntime::new(Calibrate, Calibrate, ()),
        )
    };
    match GAUGE_FRESHNESS.get() {
        CYCLIC => {
            setup.handler::<CycleGaugeBinding, _>(Calibrate)?;
            setup.producer::<CyclicGauge>(Calibrate)?;
            setup.conditional::<WorthQueryProducerReadiness<GaugeFeature, CyclicGauge>>(())?;
            setup.feature::<GaugePair<UNCERTIFIED>>(bindings())
        }
        UNCERTIFIED => setup.feature::<GaugePair<UNCERTIFIED>>(bindings()),
        _ => setup.feature::<GaugePair<CANONICAL>>(bindings()),
    }
}

pub(super) fn gauge_cycle_operation(
    schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
    if GAUGE_FRESHNESS.get() != CYCLIC {
        return schema;
    }
    let operation = CycleGaugeOp::reference();
    schema
        .declared_operation::<CycleGaugeOp>(
            operation
                .definition()
                .no_external_effect()
                .no_aftermath()
                .finish(),
        )
        .application_mutation_binding::<CycleGaugeBinding>()
}

pub(super) fn seed_gauge(
    graph: &mut worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphBootstrap<
        PartSchema,
    >,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    graph.bind_relation(WorthQueryApplicationRelationSeed::new(
        UsesGauge::reference(),
        "calibration",
        WorthQueryApplicationEntityKey::new("part-1").unwrap(),
        WorthQueryApplicationEntityKey::new("part-3").unwrap(),
    ))
}
