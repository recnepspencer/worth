//! The independent merge operation computes the same area from authored inputs.
use super::measure::*;
use super::schema::*;
use super::{execution, Failure};
use serde::{Deserialize, Serialize};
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
    result = UnitApplicationValueBinding, decision = Target<Footprint>,
    outputs = FreshRemeasureOutputs, require_from_query = ReadPartQuery,
    access(
        read_entities: [Part, Footprint];
        read_fields: [FootprintRow::COL.area];
        writes: [FootprintRow::COL.area];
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
)]
pub struct FreshRemeasureProducer;

#[derive(Clone, Copy)]
pub enum ForbiddenRead {
    Predecessor,
    OutputField,
}

#[derive(Clone)]
pub struct FreshMeasurer {
    pub measure: Measurer,
    pub forbidden_read: Option<ForbiddenRead>,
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
    ) -> Result<Target<Footprint>, Failure> {
        measuring()?;
        self.measure.record(MeasureEvent::Fresh(input.part));
        let footprint = footprint_target(reader)?;
        match self.forbidden_read {
            Some(ForbiddenRead::Predecessor) => {
                let _ = reader.predecessor_observation(ReadOldPart::reference(), |_| ());
            }
            Some(ForbiddenRead::OutputField) => {
                let _ = reader.field(&footprint, FootprintRow::COL.area);
            }
            None => {}
        }
        reader.write_target(&footprint).map_err(execution)
    }
    fn build_candidate(
        &self,
        input: &FreshRemeasure,
        footprint: Target<Footprint>,
        writer: &mut CandidateWriter<'_, PartSchema, FreshRemeasureBinding>,
    ) -> Result<(), Failure> {
        let footprint = writer.projected_entity(&footprint).map_err(execution)?;
        let edit = FootprintArea {
            area: FieldEdit::Set(input.area),
        }
        .into_edit()
        .map_err(execution)?;
        writer
            .fragment(Records)
            .map_err(execution)?
            .apply_edit(&footprint.for_fragment(), FootprintFacts, edit)
            .map_err(execution)?;
        writer
            .preserve_output::<FreshlyKeptFootprint>(&footprint)
            .map_err(execution)
    }
}
