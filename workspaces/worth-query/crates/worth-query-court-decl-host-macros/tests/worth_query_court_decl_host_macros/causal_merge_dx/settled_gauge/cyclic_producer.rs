//! Installation-only consumer closes a cycle between the two output families.
use super::super::measure::FootprintFamily;
use super::super::Failure;
use super::*;
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_operation::*, WorthQueryAction, WorthQueryProducer};
use worth_query_host::facade::primary_graph::*;

const CYCLE: &str = "causal-merge.dx.cyclic-gauge";

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member, principal_only,
    input = CycleGaugeInput, operation = CycleGaugeOp, binding = CycleGaugeBinding,
    result = UnitApplicationValueBinding, decision = (),
    outputs = CyclicGaugeOutput, require_from_query = ReadPartQuery,
    access(read_entities: [Gauge]; read_fields: [GaugeRow::COL.adjustment]; writes: [GaugeRow::COL.adjustment];)
)]
pub struct CycleGauge {
    #[worth_query(scope = PartRow::COL.id)]
    pub part: u64,
}

pub struct CyclicGaugeOutput;
pub struct CyclicGaugeRole;
impl WorthQueryApplicationOutputRole for CyclicGaugeRole {
    type Schema = PartSchema;
    type Contract = CyclicGaugeOutput;
    type Entity = Gauge;
    type Action = WorthQueryPreserveOutput;
    type Cardinality = WorthQueryExactlyOneOutput;
    const NAME: &'static str = "gauge";
}
impl ApplicationMutationOutputContract<PartSchema> for CyclicGaugeOutput {
    const ROLES: &'static [ApplicationMutationOutputRoleDescriptor] =
        &[<CyclicGaugeRole as WorthQueryApplicationDeclaredOutputRole>::DESCRIPTOR];
}

#[derive(WorthQueryProducer)]
#[worth_query(
    schema = PartSchema, identity = CYCLE, operation = CycleGaugeBinding,
    family = GaugeFamily, provider = Calibrate, role = CyclicGaugeRole, reuse = "exact-source",
    applicability = &[WorthQueryProducerApplicability::new(GaugeFamily::IDENTITY, WorthQueryProducerLifecyclePosture::Preserve)],
    ownership = ProducerPublicationOwnership::SourceScopeCascade,
    fresh_evaluation = true, merge_only = true,
    settled_upstream_families = &[FootprintFamily::IDENTITY],
)]
pub struct CyclicGauge;

impl WorthQueryApplicationProducerProvider<PartSchema, CyclicGauge> for Calibrate {
    type DenialValue = WorthQueryUndeclaredProducerDenial;
    const SEMANTIC_IDENTITY: &'static str = CYCLE;
    fn operation_input(&self, part: &PartView) -> CycleGauge {
        CycleGauge { part: part.id }
    }
    fn idempotency_key(&self, _: &PartView, identity: &[u8; 32]) -> u64 {
        super::super::measure::publication_key(identity)
    }
}
impl OperationHandler<PartSchema, CycleGaugeBinding> for Calibrate {
    fn declared_durable_capabilities() -> Option<&'static [WorthQueryOperationDurableCapability]> {
        super::super::measure::RELATIONAL
    }
    fn decide(
        &self,
        _: &CycleGauge,
        _: &mut DecisionReader<'_, '_, '_, PartSchema, CycleGaugeBinding>,
    ) -> Result<(), Failure> {
        unreachable!("a cyclic producer inventory refuses installation")
    }
    fn build_candidate(
        &self,
        _: &CycleGauge,
        _: (),
        _: &mut CandidateWriter<'_, PartSchema, CycleGaugeBinding>,
    ) -> Result<(), Failure> {
        unreachable!("a cyclic producer inventory refuses installation")
    }
}
