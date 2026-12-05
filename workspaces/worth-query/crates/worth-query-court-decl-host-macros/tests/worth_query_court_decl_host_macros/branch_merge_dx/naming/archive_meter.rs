//! An ordinary scalar record in the same Home as the named group fixture.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{application_operation::*, WorthQueryAction};

use super::*;

#[derive(Clone, Copy, WorthQuerySchema)]
#[worth_query(entity, aspects(MeterFacts), reference(PartSchema, Records))]
pub struct Meter;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = MeterFacts, fragment = Records, entity = Meter)]
pub struct MeterRow {
    #[worth_query(equality, unique)]
    pub meter_id: u64,
    pub level: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    input = SetMeterInput, operation = SetMeterOp, binding = SetMeterBinding,
    scope = OwnerRow::COL.owner_id, scope_const = 1, delivery = MeterSet,
    result = UnitApplicationValueBinding, decision = MeterDecision, program, principal_only,
    access(
        read_entities: [Meter];
        read_fields: [MeterRow::COL.meter_id, MeterRow::COL.level];
        writes: [MeterRow::COL.meter_id, MeterRow::COL.level];
        creates: [Meter];
    )
)]
pub struct SetMeter {
    pub value: u64,
    pub initialize: bool,
}

pub type MeterDecision = Option<WorthQueryInvariantMutationTarget<PartSchema, Meter>>;

pub struct MeterEditor;
impl OperationHandler<PartSchema, SetMeterBinding> for MeterEditor {
    fn decide(
        &self,
        input: &SetMeter,
        reader: &mut DecisionReader<'_, '_, '_, PartSchema, SetMeterBinding>,
    ) -> Result<MeterDecision, HandlerFailure<WorthQueryOperationBodyDenial>> {
        if input.initialize {
            return Ok(None);
        }
        let meter = reader.resolve_entity(MeterRow::COL.meter_id, 1)?;
        reader.entity(&meter, Meter::reference())?;
        reader.field(&meter, MeterRow::COL.level)?;
        Ok(Some(reader.mutation_target(&meter)?))
    }

    fn build_candidate(
        &self,
        input: &SetMeter,
        decision: MeterDecision,
        writer: &mut CandidateWriter<'_, PartSchema, SetMeterBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        author(input, decision, writer)
            .map_err(|cause| HandlerFailure::Execution(HandlerExecutionDenial::new(cause)))
    }
}

fn author(
    input: &SetMeter,
    decision: MeterDecision,
    writer: &mut CandidateWriter<'_, PartSchema, SetMeterBinding>,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    if let Some(target) = decision {
        let meter = writer.projected_entity(&target)?;
        return writer.write_field(&meter, MeterRow::COL.level, input.value);
    }
    let key = WorthQueryApplicationEntityKey::new("archive-meter").unwrap();
    let meter = writer.create_entity(Meter::reference(), key)?;
    writer.initialize_field(&meter, MeterRow::COL.meter_id, 1)?;
    writer.initialize_field(&meter, MeterRow::COL.level, input.value)
}

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = PartSchema, root = Meter, namespace = PARTS, member)]
pub struct MeterValue {
    #[worth_query(field = MeterRow::COL.level)]
    pub level: u64,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = PartSchema, context = Desktop, namespace = PARTS, member,
    result = MeterValue, public = true, root = Meter, scope = MeterRow::COL.meter_id, limits = 1,
)]
pub struct ReadMeter {
    #[worth_query(scope)]
    pub meter_id: u64,
}
