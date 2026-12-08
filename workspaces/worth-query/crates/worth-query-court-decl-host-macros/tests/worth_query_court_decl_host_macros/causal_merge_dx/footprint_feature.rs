//! Program registration of the ordinary and fresh footprint operations.
use super::frame_dependency::*;
use super::fresh_measure::FreshRemeasureBinding;
use super::measure::{FirstMeasureProducer, RemeasureProducer};
use super::program::{FootprintGraph, PartInput};
use super::schema::*;
use super::settled_gauge::GaugePrerequisite;
use worth_query_decl::facade::{application_program::*, application_schema::*};
use worth_query_host::facade::application_contribution::*;

pub struct FootprintFeature;
impl ApplicationFeature<PartSchema> for FootprintFeature {
    type Inputs = ApplicationFeatureInputList<
        PartInput,
        ApplicationFeatureInputList<
            FramePrerequisite,
            ApplicationFeatureInputList<GaugePrerequisite, ApplicationFeatureInputLeaf>,
        >,
    >;
    const IDENTITY: &'static str = "causal-merge.dx.footprints.v1";
}

impl WorthQueryFeatureReadiness<PartSchema> for FootprintFeature {
    fn delivery() -> impl worth_query_decl::facade::application_schema::fragment::RecordSelection {
        FootprintRow::COL.area
    }
}

pub(super) type FootprintFeatureRequiredPair = WorthQueryRequiredFeaturePair<
    PartSchema,
    FootprintFeature,
    FirstMeasureProducer,
    WorthQueryProducerReadiness<FootprintFeature, FirstMeasureProducer>,
    RemeasureProducer,
    WorthQueryProducerReadiness<FootprintFeature, RemeasureProducer>,
>;

impl ApplicationFeatureDefinition<PartSchema> for FootprintFeature {
    type Outputs = FootprintGraph;

    fn declare_members(
        schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
        schema.in_feature(Self::IDENTITY, Self::members)
    }

    fn members(
        schema: ApplicationSchemaDeclarationBuilder<PartSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<PartSchema> {
        schema
            .query::<ReadPartQuery>()
            .query::<ReadFootprintQuery>()
            .query::<ReadFrameSourcesQuery>()
            .query::<ReadFrameConsumersQuery>()
    }

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        use super::spatial_settlement_court::incremental::{active, RequiredPair};
        let spec = ApplicationFeatureSpec::root::<PartSchema, Self>().provides::<FrameOutput>();
        let spec = if active() {
            spec.required_pair::<RequiredPair>()
        } else {
            spec.required_pair::<FootprintFeatureRequiredPair>()
        };
        vec![spec
            .conditional_mutation::<FreshRemeasureBinding>()
            .finish()]
    }
}
