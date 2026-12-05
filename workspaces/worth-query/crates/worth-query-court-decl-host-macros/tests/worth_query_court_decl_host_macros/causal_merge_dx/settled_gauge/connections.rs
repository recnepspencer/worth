//! Authored gauge dependencies close through the same synchronous output wave.
use super::super::frame_dependency::FramedPart;
use super::super::measure::FootprintDemand;
use super::super::program::{FootprintFeature, PartEntry, PartOutput};
use super::super::sizing::{WidenAndMeasure, WidenAndMeasureBinding};
use super::*;
use worth_query_decl::facade::application_query::ApplicationQueryBinding;
use worth_query_host::facade::primary_graph::*;

pub struct GaugeInput;
impl ApplicationInputPort<PartSchema, GaugeFeature> for GaugeInput {
    type Value = PartView;
    const IDENTITY: &'static str = "causal-merge.dx.gauge-input";
    const REQUIRED: bool = false;
}
pub struct GaugeOutput;
impl ApplicationOutputPort<PartSchema, GaugeFeature> for GaugeOutput {
    type Value = <ReadGaugeSourcesBinding as ApplicationQueryBinding<PartSchema>>::ResultBinding;
    const IDENTITY: &'static str = "causal-merge.dx.gauge-output";
}
pub struct GaugePrerequisite;
impl ApplicationInputPort<PartSchema, FootprintFeature> for GaugePrerequisite {
    type Value = <ReadGaugeSourcesBinding as ApplicationQueryBinding<PartSchema>>::ResultBinding;
    const IDENTITY: &'static str = "causal-merge.dx.gauge-prerequisite";
    const REQUIRED: bool = false;
}
pub struct SupplyGauge;
impl ApplicationConnectionIdentity for SupplyGauge {
    const IDENTITY: &'static str = "causal-merge.dx.supply-gauge.v1";
}
impl ApplicationOccurrenceConnectionBinding<PartSchema, GaugeFeature, FootprintFeature>
    for SupplyGauge
{
}

impl WorthQueryApplicationDependentOutputConnection<PartSchema> for SupplyGauge {
    type RootDemand = GaugeDemand;
    type Demand = FootprintDemand;
    type Discovery = ReadGaugeConsumers;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn discovery_from_root(
        root: &GaugeDemand,
    ) -> Result<ReadGaugeConsumers, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ReadGaugeConsumers { part: root.0 })
    }
    fn demands_from_discovery(
        row: &FramedPart,
    ) -> Result<Vec<FootprintDemand>, WorthQueryRequiredOutputConnectionDenial> {
        Ok(vec![FootprintDemand(row.id)])
    }
}
impl WorthQueryApplicationPrerequisiteOutputConnection<PartSchema> for SupplyGauge {
    type Prerequisites = ReadGaugeSources;
    type PrerequisiteRow =
        <ReadGaugeSourcesBinding as ApplicationQueryBinding<PartSchema>>::ResultBinding;
    type Selection = ();
    fn prerequisite_rows() -> Self::Selection {}
    fn prerequisites_from_target(
        target: &FootprintDemand,
    ) -> Result<ReadGaugeSources, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ReadGaugeSources { part: target.0 })
    }
    fn parent_from_prerequisite(
        row: &FramedPart,
    ) -> Result<GaugeDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(GaugeDemand(row.id))
    }
}

pub struct MeasureGauge;
impl ApplicationConnectionIdentity for MeasureGauge {
    const IDENTITY: &'static str = "causal-merge.dx.measure-gauge.v1";
}
impl ApplicationOccurrenceConnectionBinding<PartSchema, PartEntry, GaugeFeature> for MeasureGauge {}
impl WorthQueryApplicationRequiredOutputConnection<PartSchema> for MeasureGauge {
    type Source = WidenAndMeasureBinding;
    type Demand = GaugeDemand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        input: &WidenAndMeasure,
    ) -> Result<GaugeDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(GaugeDemand(input.part))
    }
}
impl WorthQueryApplicationRequiredOutputSource<PartSchema, MeasureGauge>
    for WidenAndMeasureBinding
{
    fn demand_from_source(
        input: &WidenAndMeasure,
    ) -> Result<GaugeDemand, WorthQueryRequiredOutputConnectionDenial> {
        <MeasureGauge as WorthQueryApplicationRequiredOutputConnection<PartSchema>>::demand_from_source(input)
    }
}
pub type GaugeGraph = ApplicationOutputGraph<
    ApplicationConnectionRef<
        PartSchema,
        PartEntry,
        PartOutput,
        GaugeFeature,
        GaugeInput,
        MeasureGauge,
    >,
    ApplicationOutputLeaf,
>;
