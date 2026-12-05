//! An independent outline producer retains its decision through final support.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_program::*,
    application_schema::{
        fragment::RecordSelection, ApplicationSchemaDeclarationBuilder, UnitApplicationValueBinding,
    },
    WorthQueryAction, WorthQueryProducer,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

use super::super::{
    element::{Draw, DrawBinding},
    execution,
    operation::{CreatedOutline, FirstOutputs},
    program::{definition, OneSketch, SketchEntry, SketchOutput},
    schema::*,
    Failure,
};
use super::{weight, OutlineLink, PEER};

const PROFILE: &str = "peer-outline";
const IDENTITY: &str = "producer-fragment.dx.observe-peer.v1";
const INITIAL: WorthQueryProducerApplicability =
    WorthQueryProducerApplicability::new(PROFILE, WorthQueryProducerLifecyclePosture::Initial);

pub struct PeerFeature;
impl ApplicationFeature<SketchSchema> for PeerFeature {
    type Inputs = ApplicationFeatureInputList<PeerInput, ApplicationFeatureInputLeaf>;
    const IDENTITY: &'static str = "producer-fragment.dx.peer-reader";
}
impl WorthQueryFeatureReadiness<SketchSchema> for PeerFeature {
    fn delivery() -> impl RecordSelection {
        OutlineRow::COL.runs
    }
}
impl ApplicationFeatureDefinition<SketchSchema> for PeerFeature {
    type Outputs = PeerTree;

    fn declare_members(
        schema: ApplicationSchemaDeclarationBuilder<SketchSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<SketchSchema> {
        schema.in_feature(Self::IDENTITY, Self::members)
    }

    fn members(
        schema: ApplicationSchemaDeclarationBuilder<SketchSchema>,
    ) -> ApplicationSchemaDeclarationBuilder<SketchSchema> {
        schema
            .declared_operation::<ObservePeerOp>(definition(ObservePeerOp::reference()))
            .application_mutation_binding::<ObservePeerBinding>()
    }

    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        vec![ApplicationFeatureSpec::root::<SketchSchema, Self>()
            .derived_artifact::<PeerArtifact>()
            .conditional_mutation::<ObservePeerBinding>()
            .finish()]
    }
}

pub struct PeerInput;
impl ApplicationInputPort<SketchSchema, PeerFeature> for PeerInput {
    type Value = SketchView;
    const IDENTITY: &'static str = "peer-sketch";
    const REQUIRED: bool = false;
}
pub struct PeerOutput;
impl ApplicationOutputPort<SketchSchema, PeerFeature> for PeerOutput {
    type Value = SketchView;
    const IDENTITY: &'static str = "peer-outline";
}
pub struct PeerArtifact;
impl ApplicationDerivedArtifact<SketchSchema, PeerFeature> for PeerArtifact {
    type Output = PeerOutput;
    type Locality = OneSketch;
    const IDENTITY: &'static str = "peer-artifact";
    const RETENTION: ApplicationArtifactRetention = ApplicationArtifactRetention::Reconstructive;
    const SUCCESSION: ApplicationArtifactSuccession = ApplicationArtifactSuccession::Replace;
    const REQUIRED: bool = true;
    const PRODUCER_FAMILY: &'static str = PROFILE;
    const DEPENDENCIES: &'static [ApplicationArtifactDependency] = &[];
    const REUSE_RULE: &'static str = "exact-source";
    const STOPPED_OUTCOME: &'static str = "producer-fragment.dx.refused";
}

pub struct PeerFamily;
impl WorthQueryProducerOutputFamily<SketchSchema> for PeerFamily {
    type Source = ReadSketchBinding;
    type Entity = Outline;
    const IDENTITY: &'static str = PROFILE;
    const SUPPORTED: &'static [WorthQueryProducerApplicability] = &[INITIAL];
    fn profile_kind(_: &SketchView) -> &'static str {
        PROFILE
    }
}

#[derive(Clone)]

pub struct ObservePeerDemand(u64);
impl WorthQueryApplicationOutputDemand<SketchSchema> for ObservePeerDemand {
    type OutputFamily = PeerFamily;
    fn source_intent(&self) -> ReadSketch {
        ReadSketch { sketch: self.0 }
    }
}

pub struct StartPeerObserver;
impl ApplicationConnectionIdentity for StartPeerObserver {
    const IDENTITY: &'static str = "producer-fragment.dx.start-peer-observer";
}
impl ApplicationOccurrenceConnectionBinding<SketchSchema, SketchEntry, PeerFeature>
    for StartPeerObserver
{
}
impl WorthQueryApplicationRequiredOutputConnection<SketchSchema> for StartPeerObserver {
    type Source = DrawBinding;
    type Demand = ObservePeerDemand;
    const IDENTITY: &'static str = <Self as ApplicationConnectionIdentity>::IDENTITY;
    fn demand_from_source(
        draw: &Draw,
    ) -> Result<Self::Demand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ObservePeerDemand(draw.sketch))
    }
}
impl WorthQueryApplicationRequiredOutputSource<SketchSchema, StartPeerObserver> for DrawBinding {
    fn demand_from_source(
        draw: &Draw,
    ) -> Result<ObservePeerDemand, WorthQueryRequiredOutputConnectionDenial> {
        Ok(ObservePeerDemand(draw.sketch))
    }
}
pub type PeerTree = ApplicationOutputGraph<
    ApplicationConnectionRef<
        SketchSchema,
        SketchEntry,
        SketchOutput,
        PeerFeature,
        PeerInput,
        StartPeerObserver,
    >,
    ApplicationOutputLeaf,
>;

pub type PeerReadiness = WorthQueryProducerReadiness<PeerFeature, PeerObserver>;

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = SketchSchema, context = Desktop, namespace = OUTLINES, member,
    input = ObservePeerInput, operation = ObservePeerOp, binding = ObservePeerBinding,
    result = UnitApplicationValueBinding, decision = PeerObservation, outputs = FirstOutputs,
    require_from_query = ReadSketchQuery, program, principal_only,
    access(
        read_entities: [Sketch, Outline];
        read_fields: [SketchRow::COL.id];
        read_relations: [OutlineLink];
        creates: [Outline];
        links: [OutlineOf];
        writes_records: [OutlineFacts];
        reads_one_of: [OutlineMarkCases];
        writes_one_of: [OutlineMarkCases];
    )
)]
pub struct ObservePeer {
    #[worth_query(scope = SketchRow::COL.id)]
    pub sketch: u64,
}

#[derive(WorthQueryProducer)]
#[worth_query(
    schema = SketchSchema, identity = IDENTITY, operation = ObservePeerBinding,
    family = PeerFamily, provider = PeerReader, role = CreatedOutline, reuse = "exact-source",
    applicability = &[INITIAL],
)]
pub struct PeerObserver;

#[derive(Clone)]
pub struct PeerReader;
impl WorthQueryApplicationProducerProvider<SketchSchema, PeerObserver> for PeerReader {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = IDENTITY;
    fn operation_input(&self, sketch: &SketchView) -> ObservePeer {
        ObservePeer { sketch: sketch.id }
    }
    fn idempotency_key(&self, _: &SketchView, identity: &[u8; 32]) -> u64 {
        u64::from_le_bytes(*identity.first_chunk().unwrap())
    }
}

pub struct PeerObservation {
    sketch: WorthQueryInvariantMutationTarget<SketchSchema, Sketch>,
    weight: u64,
}

impl OperationHandler<SketchSchema, ObservePeerBinding> for PeerReader {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        Some(&[WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &ObservePeer,
        reader: &mut DecisionReader<'_, '_, '_, SketchSchema, ObservePeerBinding>,
    ) -> Result<PeerObservation, Failure> {
        let sketch = reader
            .resolve_entity(SketchRow::COL.id, input.sketch)
            .map_err(execution)?;
        let peer = reader
            .resolve_entity(SketchRow::COL.id, PEER)
            .map_err(execution)?;
        let edges = reader
            .relations_to(OutlineLink::reference(), &peer)
            .map_err(execution)?;
        let [edge] = edges.as_slice() else {
            panic!("the peer's first producer created one link");
        };
        Ok(PeerObservation {
            sketch: reader.mutation_target(&sketch).map_err(execution)?,
            weight: reader
                .relation_field(edge, weight())
                .map_err(execution)?
                .unwrap(),
        })
    }

    fn build_candidate(
        &self,
        input: &ObservePeer,
        decision: PeerObservation,
        writer: &mut CandidateWriter<'_, SketchSchema, ObservePeerBinding>,
    ) -> Result<(), Failure> {
        let sketch = writer
            .projected_entity(&decision.sketch)
            .map_err(execution)?;
        let key = WorthQueryApplicationEntityKey::new(format!("outline-{}", input.sketch))
            .map_err(execution)?;
        let outline = writer
            .create_entity_in_context(&sketch, Outline::reference(), key)
            .map_err(execution)?;
        let (outline_ref, sketch_ref) = (outline.for_fragment(), sketch.for_fragment());
        let mut view = writer.fragment(Records).map_err(execution)?;
        view.write(
            &outline_ref,
            OutlineFacts,
            &OutlineRow {
                sketch: input.sketch,
                runs: 1,
                captured: decision.weight.to_string(),
                predecessor: String::new(),
            },
            &mut |_, _| Ok(()),
        )
        .map_err(execution)?;
        view.write_one_of(&outline_ref, &OutlineMark::for_run(1), &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.link(&outline_ref, OutlineOf, &sketch_ref)
            .map_err(execution)?;
        writer
            .create_output::<CreatedOutline>(&outline)
            .map_err(execution)
    }
}
