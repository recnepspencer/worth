//! The independent merge operation computes the same area from authored inputs.
use super::frame_dependency::{ChildFrame, Frame, PlacedOn};
use super::measure::*;
use super::schema::*;
use super::settled_gauge::{Gauge, GaugeFamily, GaugePart, GaugeRow, UsesGauge};
use super::{execution, Failure};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};
use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, AspectValue, CanonicalFieldPath, EntityId, FieldKey,
    LocatorAuthority, PartitionId,
};
use worth_query_decl::facade::{
    application_operation::*,
    application_schema::{fragment::*, *},
    WorthQueryAction, WorthQueryProducer,
};
use worth_query_host::facade::{application_contribution::*, primary_graph::*};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = FreshRemeasureInput, operation = FreshRemeasureOp, binding = FreshRemeasureBinding,
    result = UnitApplicationValueBinding, decision = (Target<Footprint>, u64),
    outputs = FreshRemeasureOutputs, require_from_query = ReadPartQuery,
    access(
        read_entities: [Part, Frame, Footprint, Gauge];
        read_fields: [PartRow::COL.id, FootprintRow::COL.area, GaugeRow::COL.part, GaugeRow::COL.adjustment, PartRow::COL.depth, PartRow::COL.width];
        read_relations: [PlacedOn, ChildFrame, PartFootprint, UsesGauge, GaugePart];
        writes: [FootprintRow::COL.area];
        reads_one_of: [MeasureOutcomeCases];
        writes_one_of: [MeasureOutcomeCases];
    )
)]
pub struct FreshRemeasure {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
    pub area: u64,
}

impl ApplicationOperationAuthorization<PartSchema> for FreshRemeasureOp {
    type Mode = PrincipalOnly;
}

pub struct FreshRemeasureOutputs;
pub struct FreshlyKeptFootprint;
impl WorthQueryApplicationOutputRole for FreshlyKeptFootprint {
    type Schema = PartSchema;
    type Contract = FreshRemeasureOutputs;
    type Entity = Footprint;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "footprint";
}
impl ApplicationMutationOutputContract<PartSchema> for FreshRemeasureOutputs {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<FreshlyKeptFootprint as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

const FRESH: &str = "causal-merge.dx.fresh-remeasure.v1";
#[derive(WorthQueryProducer)]
#[worth_query(
    schema = PartSchema, identity = FRESH, operation = FreshRemeasureBinding,
    family = FootprintFamily, provider = FreshMeasurer, role = FreshlyKeptFootprint, reuse = "exact-source",
    applicability = &[WorthQueryProducerApplicability::new(
        FootprintFamily::IDENTITY, WorthQueryProducerLifecyclePosture::Preserve,
    )],
    ownership = ProducerPublicationOwnership::SourceScopeCascade,
    fresh_evaluation = true,
    merge_only = true,
    settled_upstream_families = &[FootprintFamily::IDENTITY, GaugeFamily::IDENTITY],
)]
pub struct FreshRemeasureProducer;

#[derive(Clone, Debug)]
pub enum ForbiddenRead {
    Predecessor,
    Original,
    OutputField,
    OpaqueOutputField,
    HistoricalOutput(Arc<OnceLock<EntityId>>),
    AbsentHistoricalOutput(Arc<OnceLock<EntityId>>),
    OwnScope,
    UnadmittedParent,
}

impl ForbiddenRead {
    pub(super) fn capture_historical_footprint(
        &self,
        seed: &WorthQueryApplicationCommitReceipt,
        part: u64,
    ) {
        let (Self::HistoricalOutput(entity) | Self::AbsentHistoricalOutput(entity)) = self else {
            return;
        };
        let part_column = FootprintRow::COL.part;
        let locator = AspectFieldLocator::new(
            LocatorAuthority::Authoritative,
            AspectKey::new(part_column.aspect()).unwrap(),
            CanonicalFieldPath::single(FieldKey::new(part_column.field()).unwrap()),
        );
        let outputs = seed
            .committed_changes()
            .created_entities_with_field_value(&locator, &AspectValue::UInt64(part));
        let [id] = outputs.as_slice() else {
            panic!("the seed published one footprint for part {part}: {outputs:?}");
        };
        // The seeded footprint stays live at this slot throughout settlement.
        let generation = match self {
            Self::AbsentHistoricalOutput(_) => id.generation_value().checked_add(1).unwrap(),
            _ => id.generation_value(),
        };
        entity
            .set(EntityId::new(
                PartitionId(id.partition_value()),
                id.local_slot_value(),
                generation,
            ))
            .unwrap();
    }
}

#[derive(Clone)]
pub struct FreshMeasurer {
    pub measure: Measurer,
    pub forbidden_read: Option<ForbiddenRead>,
    pub settled_inputs: bool,
}

impl WorthQueryApplicationProducerProvider<PartSchema, FreshRemeasureProducer> for FreshMeasurer {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = FRESH;
    fn operation_input(&self, part: &PartView) -> FreshRemeasure {
        FreshRemeasure {
            part: part.id,
            area: part.area(),
        }
    }
    fn idempotency_key(&self, _: &PartView, identity: &[u8; 32]) -> u64 {
        publication_key(identity)
    }
}

impl OperationHandler<PartSchema, FreshRemeasureBinding> for FreshMeasurer {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        RELATIONAL
    }
    fn decide(
        &self,
        input: &FreshRemeasure,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, FreshRemeasureBinding>,
    ) -> Result<(Target<Footprint>, u64), Failure> {
        measuring()?;
        self.measure.record(MeasureEvent::Fresh(input.part));
        let footprint = footprint_target(reader)?;
        match &self.forbidden_read {
            Some(ForbiddenRead::Predecessor) => {
                let _ = reader.predecessor_observation(ReadOldPart::reference(), |_| ());
            }
            Some(ForbiddenRead::Original) => {
                assert!(reader
                    .original_observation(ReadOldPart::reference(), |_| ())
                    .is_err());
            }
            Some(ForbiddenRead::OutputField) => {
                let _ = reader.field(&footprint, FootprintRow::COL.area);
            }
            Some(ForbiddenRead::OpaqueOutputField) => {
                let _ = reader.reader().field(&footprint, FootprintRow::COL.area);
            }
            Some(
                ForbiddenRead::HistoricalOutput(entity)
                | ForbiddenRead::AbsentHistoricalOutput(entity),
            ) => {
                let _ = reader
                    .resolve_historical_entity(Footprint::reference(), *entity.get().unwrap());
            }
            Some(ForbiddenRead::OwnScope) => {
                let part = reader
                    .resolve_entity(PartRow::COL.id, input.part)
                    .map_err(execution)?;
                assert!(reader.current_output::<FootprintFamily, _>(&part).is_err());
            }
            Some(ForbiddenRead::UnadmittedParent) => {
                let part = reader
                    .resolve_entity(PartRow::COL.id, 1)
                    .map_err(execution)?;
                assert!(reader
                    .relations_from(PartFootprint::reference(), &part)
                    .is_err());
            }
            None => {}
        }
        let mut area = input.area;
        if let Some(prior_area) = super::spatial_settlement_court::probe(input.part, reader)? {
            let item = reader.resolve_entity(PartRow::COL.id, input.part).map_err(execution)?;
            let depth = reader.field(&item, PartRow::COL.depth).map_err(execution)?.unwrap();
            // The target retained its original depth. The side changed only depth.
            area = (prior_area / super::program::DEPTH) * depth;
        }
        if self.settled_inputs {
            let part = reader
                .resolve_entity(PartRow::COL.id, input.part)
                .map_err(execution)?;
            for calibration in reader
                .relations_from(UsesGauge::reference(), &part)
                .map_err(execution)?
            {
                let parent = calibration.to();
                let key = reader
                    .field(parent, PartRow::COL.id)
                    .map_err(execution)?
                    .unwrap();
                let WorthQueryCurrentOutputSelection::Unique(gauge) = reader
                    .current_output::<GaugeFamily, _>(parent)
                    .map_err(execution)?
                else {
                    panic!("the prerequisite has one gauge")
                };
                let found = reader
                    .owned_child_by_key(GaugePart, parent, &key)
                    .map_err(execution)?
                    .unwrap();
                assert_eq!(found, gauge);
                area += reader
                    .field(&gauge, GaugeRow::COL.adjustment)
                    .map_err(execution)?
                    .unwrap();
            }
            for placement in reader
                .relations_from(PlacedOn::reference(), &part)
                .map_err(execution)?
            {
                let owners = reader
                    .relations_to(ChildFrame::reference(), placement.to())
                    .map_err(execution)?;
                let [owner] = owners.as_slice() else {
                    panic!("the fixture gives each frame one owner");
                };
                let parent = owner.from();
                let expected_at_seed =
                    if reader.field(parent, PartRow::COL.id).map_err(execution)? == Some(3) {
                        6
                    } else {
                        8
                    };
                let WorthQueryCurrentOutputSelection::Unique(output) = reader
                    .current_output::<FootprintFamily, _>(parent)
                    .map_err(execution)?
                else {
                    panic!("the prerequisite has one footprint")
                };
                reader
                    .entity(&output, Footprint::reference())
                    .map_err(execution)?;
                let edges = reader
                    .relations_from(PartFootprint::reference(), parent)
                    .map_err(execution)?;
                let [edge] = edges.as_slice() else {
                    panic!("the fixture gives each part one footprint");
                };
                assert_eq!(edge.to(), &output);
                area += reader
                    .field(&output, FootprintRow::COL.area)
                    .map_err(execution)?
                    .unwrap()
                    .saturating_sub(expected_at_seed);
            }
        }
        Ok((reader.write_target(&footprint).map_err(execution)?, area))
    }
    fn build_candidate(
        &self,
        _: &FreshRemeasure,
        (footprint, area): (Target<Footprint>, u64),
        writer: &mut CandidateWriter<'_, PartSchema, FreshRemeasureBinding>,
    ) -> Result<(), Failure> {
        let footprint = writer.projected_entity(&footprint).map_err(execution)?;
        let edit = FootprintArea {
            area: FieldEdit::Set(area),
        }
        .into_edit()
        .map_err(execution)?;
        let mut view = writer.fragment(Records).map_err(execution)?;
        let target = footprint.for_fragment();
        view.apply_edit(&target, FootprintFacts, edit)
            .map_err(execution)?;
        if self.measure.publish_outcome {
            view.write_one_of(
                &target,
                &super::published_outcome_court::outcome(area),
                &mut |_, _| Ok(()),
            )
            .map_err(execution)?;
        }
        writer
            .preserve_output::<FreshlyKeptFootprint>(&footprint)
            .map_err(execution)
    }
}
