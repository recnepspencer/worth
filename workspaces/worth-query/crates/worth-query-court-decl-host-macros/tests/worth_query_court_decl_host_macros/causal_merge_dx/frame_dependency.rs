//! A part's placement reads a frame that belongs to another part.
use super::fresh_index_installation_court::FramePeer;
use super::measure::FootprintDemand;
use super::program::{FootprintFeature, FootprintGraph, MeasurePart};
use super::schema::*;
use super::settled_gauge::{GaugeFeature, GaugeOutput, GaugePrerequisite, SupplyGauge};
use super::{execution, Failure};
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_operation::ApplicationMutationBinding,
    application_program::*,
    application_query::ApplicationQueryBinding,
    application_schema::{fragment::*, *},
    worth_query_structured_value_binding, WorthQuery, WorthQueryAction, WorthQueryDerivedRelation,
    WorthQueryProjection, WorthQueryRecord, WorthQueryRelation, WorthQueryRow, WorthQuerySchema,
};
use worth_query_host::facade::primary_graph::*;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(
    entity,
    aspects(FrameFacts),
    relations(FramePeer),
    reference(PartSchema, Records)
)]
pub struct Frame;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = FrameFacts, fragment = Records, entity = Frame)]
pub struct FrameRow {
    #[worth_query(equality, unique)]
    pub id: u64,
}

#[derive(WorthQueryRelation)]
#[worth_query(from = Part, to = Frame, reference(PartSchema, Records))]
pub struct ChildFrame;

#[derive(WorthQueryRelation)]
#[worth_query(from = Part, to = Frame, reference(PartSchema, Records))]
pub struct PlacedOn;

#[derive(WorthQueryDerivedRelation)]
#[worth_query(
    schema = PartSchema, id = "FrameSource", from = Part, to = Part,
    recipe = frame_sources, laws = frame_source_laws(),
)]
pub struct FrameSource;

#[derive(WorthQueryDerivedRelation)]
#[worth_query(
    schema = PartSchema, id = "FrameConsumer", from = Part, to = Part,
    recipe = frame_consumers,
)]
pub struct FrameConsumer;

fn frame_source_laws() -> ApplicationRelationGraphLaws {
    let laws = ApplicationRelationGraphLaws::unbounded();
    if super::settled_upstream_court::GAUGE_SETTLEMENT.get() {
        laws
    } else {
        laws.acyclic()
    }
}

fn frame_sources() -> ApplicationDerivedRelation<PartSchema, Part, Part> {
    ApplicationDerivedRelation::relation(PlacedOn::reference())
        .then(ApplicationDerivedRelation::relation(ChildFrame::reference()).reversed())
}

fn frame_consumers() -> ApplicationDerivedRelation<PartSchema, Part, Part> {
    frame_sources().reversed()
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Part, namespace = PARTS, member)]
pub struct FramedPart {
    #[worth_query(field = PartRow::COL.id)]
    pub id: u64,
}

worth_query_structured_value_binding!(pub FrameRowBinding for () {
    identity: "causal-merge.dx.frame-row.v1"
});

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryProjection)]
#[worth_query(schema = PartSchema, root = Frame, namespace = PARTS)]
pub struct PlacementFrame {
    #[worth_query(relation = ChildFrame, reverse_from = Part, nested = FrameRowBinding)]
    pub owner: FrameOwner,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthQueryProjection)]
#[worth_query(schema = PartSchema, root = Part, namespace = PARTS)]
pub struct FrameOwner {
    #[worth_query(field = PartRow::COL.width)]
    pub width: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = FramedPart, public = true, root = Part, scope = PartRow::COL.id,
    root_path(derived(FrameSource)),
    cardinality = Many, limits = 8,
)]
pub struct ReadFrameSources {
    #[worth_query(scope)]
    pub part: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = FramedPart, public = true, root = Part, scope = PartRow::COL.id,
    root_path(derived(FrameConsumer)),
    cardinality = Many, limits = 8,
)]
pub struct ReadFrameConsumers {
    #[worth_query(scope)]
    pub part: u64,
}

pub struct FramePrerequisite;
impl ApplicationInputPort<PartSchema, FootprintFeature> for FramePrerequisite {
    type Value = <ReadFrameSourcesBinding as ApplicationQueryBinding<PartSchema>>::ResultBinding;
    const IDENTITY: &'static str = "frame-prerequisite";
    const REQUIRED: bool = false;
}
pub struct FrameOutput;
impl ApplicationOutputPort<PartSchema, FootprintFeature> for FrameOutput {
    type Value = <ReadFrameSourcesBinding as ApplicationQueryBinding<PartSchema>>::ResultBinding;
    const IDENTITY: &'static str = "frame-output";
}
pub struct FrameDependency;
impl ApplicationConnectionIdentity for FrameDependency {
    const IDENTITY: &'static str = "causal-merge.dx.frame-dependency.v1";
}
impl ApplicationOccurrenceConnectionBinding<PartSchema, FootprintFeature, FootprintFeature>
    for FrameDependency
{
}
impl WorthQueryApplicationDependentOutputConnection<PartSchema> for FrameDependency {
    type RootDemand = FootprintDemand;
    type Demand = FootprintDemand;
    type Discovery = ReadFrameConsumers;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn discovery_from_root(
        root: &FootprintDemand,
    ) -> Result<ReadFrameConsumers, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ReadFrameConsumers { part: root.0 })
    }
    fn demands_from_discovery(
        row: &FramedPart,
    ) -> Result<Vec<FootprintDemand>, WorthQueryRequiredOutputConnectionDenial> {
        Ok(vec![FootprintDemand(row.id)])
    }
}
impl WorthQueryApplicationPrerequisiteOutputConnection<PartSchema> for FrameDependency {
    type Prerequisites = ReadFrameSources;
    type PrerequisiteRow =
        <ReadFrameSourcesBinding as ApplicationQueryBinding<PartSchema>>::ResultBinding;
    type Selection = ();
    fn prerequisite_rows() -> Self::Selection {}
    fn prerequisites_from_target(
        target: &FootprintDemand,
    ) -> Result<ReadFrameSources, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ReadFrameSources { part: target.0 })
    }
    fn parent_from_prerequisite(
        row: &FramedPart,
    ) -> Result<FootprintDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(FootprintDemand(row.id))
    }
}

pub struct FrameDependencies;
impl ApplicationOccurrenceComponent<PartSchema> for FrameDependencies {
    type Connections = (
        ApplicationConnectionRef<
            PartSchema,
            FootprintFeature,
            FrameOutput,
            FootprintFeature,
            FramePrerequisite,
            FrameDependency,
        >,
        ApplicationConnectionRef<
            PartSchema,
            GaugeFeature,
            GaugeOutput,
            FootprintFeature,
            GaugePrerequisite,
            SupplyGauge,
        >,
    );
}

type PlacesAndMeasures = ApplicationFixedDeliveryMode<FootprintGraph, ApplicationNoProjection>;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = PlaceInput, operation = PlaceOp, binding = PlaceBinding,
    delivery = PartPlaced, delivery_mode = PlacesAndMeasures, result = UnitApplicationValueBinding,
    decision = Placement, program, principal_only,
    access(
        read_entities: [Part, Frame];
        read_fields: [PartRow::COL.id, FrameRow::COL.id];
        links: [PlacedOn];
    )
)]
pub struct Place {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub frame: u64,
}

impl ApplicationFixedActionDelivery<PartSchema, PlaceBinding> for PartPlaced {
    type Root = FootprintGraph;
    type Projection = ApplicationNoProjection;
}

impl WorthQueryApplicationRequiredOutputSource<PartSchema, MeasurePart> for PlaceBinding {
    fn demand_from_source(
        edit: &Place,
    ) -> Result<FootprintDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(FootprintDemand(edit.part))
    }
}

pub struct PlacePart;
pub struct Placement {
    part: WorthQueryInvariantMutationTarget<PartSchema, Part>,
    frame: WorthQueryInvariantMutationTarget<PartSchema, Frame>,
}
impl OperationHandler<PartSchema, PlaceBinding> for PlacePart {
    fn decide(
        &self,
        input: &Place,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, PlaceBinding>,
    ) -> Result<Placement, Failure> {
        placement_target(input.part, input.frame, reader)
    }

    fn build_candidate(
        &self,
        input: &Place,
        placement: Placement,
        writer: &mut CandidateWriter<'_, PartSchema, PlaceBinding>,
    ) -> Result<(), Failure> {
        link_placement(input.part, input.frame, placement, writer)
    }
}

pub(super) fn placement_target<B: ApplicationMutationBinding<PartSchema>>(
    part: u64,
    frame: u64,
    reader: &mut DecisionReader<'_, '_, '_, PartSchema, B>,
) -> Result<Placement, Failure> {
    let part = reader
        .resolve_entity(PartRow::COL.id, part)
        .map_err(execution)?;
    let frame = reader
        .resolve_entity(FrameRow::COL.id, frame)
        .map_err(execution)?;
    Ok(Placement {
        part: reader.mutation_target(&part).map_err(execution)?,
        frame: reader.mutation_target(&frame).map_err(execution)?,
    })
}

pub(super) fn link_placement<B: ApplicationMutationBinding<PartSchema>>(
    part: u64,
    frame: u64,
    placement: Placement,
    writer: &mut CandidateWriter<'_, PartSchema, B>,
) -> Result<(), Failure>
where
    PlacedOn: OperationLinks<B::Operation>,
{
    let placed = writer
        .projected_entity(&placement.part)
        .map_err(execution)?;
    let target = writer
        .projected_entity(&placement.frame)
        .map_err(execution)?;
    writer
        .link(
            PlacedOn::reference(),
            format!("placement-{part}-{frame}"),
            &placed,
            &target,
        )
        .map_err(execution)
}

pub fn seed_frames(
    graph: &mut WorthQueryPrimaryGraphBootstrap<PartSchema>,
) -> Result<(), WorthQueryPrimaryGraphInstallationDenial> {
    let part = |id| WorthQueryApplicationEntityKey::new(format!("part-{id}")).unwrap();
    let frame = |id| WorthQueryApplicationEntityKey::new(format!("frame-{id}")).unwrap();
    for id in [1_u64, 2, 3] {
        graph.bind_entity(
            WorthQueryApplicationEntitySeed::new(Frame::reference(), frame(id))
                .field(FrameRow::COL.id, id),
        )?;
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            ChildFrame::reference(),
            format!("child-frame-{id}"),
            part(id),
            frame(id),
        ))?;
    }
    for (consumer, source) in [(1, 3), (2, 1)] {
        graph.bind_relation(WorthQueryApplicationRelationSeed::new(
            PlacedOn::reference(),
            format!("placement-{consumer}-{source}"),
            part(consumer),
            frame(source),
        ))?;
    }
    Ok(())
}
