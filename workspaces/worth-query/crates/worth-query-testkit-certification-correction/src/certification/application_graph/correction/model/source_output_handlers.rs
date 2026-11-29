//! Real creation, current readback recording and retirement through ordinary owners.
use super::{
    edit::{Edited, MissingValue},
    schema::*,
    source_output_model::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_host::facade::primary_graph::*;
pub struct IssueHandler;
impl OperationHandler<NumericSchema, IssueBinding> for IssueHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Issue,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, IssueBinding>,
    ) -> Result<IssueDecision, HandlerFailure<MissingValue>> {
        let root = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(root) => root,
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        let serial = match reader.field(
            &root,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Secondary"),
        ) {
            Ok(Some(value)) => value,
            Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(cause) => return Err(HandlerFailure::Execution(cause)),
        };
        if serial.checked_add(1).is_none() {
            return Err(HandlerFailure::Domain(MissingValue));
        }
        match reader.mutation_target(&root) {
            Ok(target) => Ok(IssueDecision { target, serial }),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
    fn build_candidate(
        &self,
        _: &Issue,
        decision: IssueDecision,
        writer: &mut CandidateWriter<'_, NumericSchema, IssueBinding>,
    ) -> Result<Issued, HandlerFailure<MissingValue>> {
        match issue(decision, writer) {
            Ok(result) => Ok(result),
            Err(cause) => Err(HandlerFailure::Execution(cause)),
        }
    }
}
pub fn issue(
    decision: IssueDecision,
    writer: &mut CandidateWriter<'_, NumericSchema, IssueBinding>,
) -> Result<Issued, HandlerExecutionDenial> {
    let parent = writer
        .projected_entity(&decision.target)
        .map_err(HandlerExecutionDenial::new)?;
    let key = format!("issued-{}", decision.serial);
    let decoy = format!("decoy-{}", decision.serial);
    // The decoy is allocated first; source material must select the bound Actual role.
    let decoy_entity = create(writer, &parent, &decoy, 777)?;
    writer
        .create_output::<Decoy>(&decoy_entity)
        .map_err(HandlerExecutionDenial::new)?;
    let actual = create(writer, &parent, &key, 17)?;
    writer
        .create_output::<Actual>(&actual)
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .write_field(
            &parent,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Secondary"),
            decision.serial + 1,
        )
        .map_err(HandlerExecutionDenial::new)?;
    Ok(Issued { key, decoy })
}
pub fn create(
    writer: &mut CandidateWriter<'_, NumericSchema, IssueBinding>,
    parent: &WorthQueryApplicationEffectEntity<NumericSchema, Number>,
    key: &str,
    payload: u64,
) -> Result<WorthQueryApplicationEffectEntity<NumericSchema, Number>, HandlerExecutionDenial> {
    let entity = writer
        .create_entity_in_context(
            parent,
            Number::reference(),
            WorthQueryApplicationEntityKey::new(key).map_err(HandlerExecutionDenial::new)?,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &entity,
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            key.to_owned(),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &entity,
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
            Counter(payload),
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &entity,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Secondary"),
            0,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &entity,
            select_field::<_, _, _, bool, _, _>(NumericModel, Number, NumberFacts, "ReadEnabled"),
            true,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &entity,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Ceiling"),
            1000,
        )
        .map_err(HandlerExecutionDenial::new)?;
    writer
        .initialize_field(
            &entity,
            select_field::<_, _, _, u64, _, _>(NumericModel, Number, NumberFacts, "Calculated"),
            0,
        )
        .map_err(HandlerExecutionDenial::new)?;
    Ok(entity)
}
pub struct RecordHandler;
pub static RECORDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub fn record_contacts() -> usize {
    RECORDS.load(std::sync::atomic::Ordering::Relaxed)
}
impl OperationHandler<NumericSchema, RecordBinding> for RecordHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Record,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, RecordBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        HandlerFailure<MissingValue>,
    > {
        RECORDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let entity = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.key.clone(),
        ) {
            Ok(e) => e,
            Err(e) => return Err(HandlerFailure::Execution(e)),
        };
        match reader.field(
            &entity,
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
        ) {
            Ok(Some(_)) => {}
            Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
            Err(e) => return Err(HandlerFailure::Execution(e)),
        }
        match reader.mutation_target(&entity) {
            Ok(t) => Ok(t),
            Err(e) => Err(HandlerFailure::Execution(e)),
        }
    }
    fn build_candidate(
        &self,
        input: &Record,
        target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        writer: &mut CandidateWriter<'_, NumericSchema, RecordBinding>,
    ) -> Result<Recorded, HandlerFailure<MissingValue>> {
        let entity = match writer.projected_entity(&target) {
            Ok(e) => e,
            Err(e) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(e))),
        };
        match writer.write_field(
            &entity,
            select_field::<_, _, _, Counter, _, _>(NumericModel, Number, NumberFacts, "Primary"),
            Counter(input.payload),
        ) {
            Ok(()) => Ok(Recorded {
                original_key: input.original_key.clone(),
                payload: input.payload,
            }),
            Err(e) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(e))),
        }
    }
}
pub struct RetireHandler;
impl OperationHandler<NumericSchema, RetireBinding> for RetireHandler {
    fn declared_durable_capabilities() -> Option<
        &'static [worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability],
    > {
        Some(&[worth_query_host::facade::primary_graph::WorthQueryOperationDurableCapability::RelationalMutation])
    }

    fn decide(
        &self,
        input: &Retire,
        reader: &mut DecisionReader<'_, '_, '_, NumericSchema, RetireBinding>,
    ) -> Result<
        WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        HandlerFailure<MissingValue>,
    > {
        let entity = match reader.resolve_entity(
            select_field::<_, _, _, String, _, _>(NumericModel, Number, NumberFacts, "Key"),
            input.output_key.clone(),
        ) {
            Ok(e) => e,
            Err(e) => return Err(HandlerFailure::Execution(e)),
        };
        macro_rules! read {
            ($Field:ty) => {
                match reader.field(&entity, <$Field>::at(stringify!($Field))) {
                    Ok(Some(_)) => {}
                    Ok(None) => return Err(HandlerFailure::Domain(MissingValue)),
                    Err(e) => return Err(HandlerFailure::Execution(e)),
                }
            };
        }
        read!(Primary);
        read!(Secondary);
        read!(ReadEnabled);
        read!(Ceiling);
        read!(Calculated);
        if let Err(cause) = reader.entity(&entity, Number::reference()) {
            return Err(HandlerFailure::Execution(cause));
        }
        match reader.mutation_target(&entity) {
            Ok(t) => Ok(t),
            Err(e) => Err(HandlerFailure::Execution(e)),
        }
    }
    fn build_candidate(
        &self,
        _: &Retire,
        target: WorthQueryInvariantMutationTarget<NumericSchema, Number>,
        writer: &mut CandidateWriter<'_, NumericSchema, RetireBinding>,
    ) -> Result<Edited, HandlerFailure<MissingValue>> {
        let entity = match writer.projected_entity(&target) {
            Ok(e) => e,
            Err(e) => return Err(HandlerFailure::Execution(HandlerExecutionDenial::new(e))),
        };
        match writer
            .delete_entity(Number::reference(), &entity)
            .and_then(|()| writer.retire_output::<Retired>(&entity))
        {
            Ok(()) => Ok(Edited),
            Err(e) => Err(HandlerFailure::Execution(HandlerExecutionDenial::new(e))),
        }
    }
}

impl worth_query_decl::facade::application_schema::OperationWrites<IssueOperation> for Secondary {}

impl worth_query_decl::facade::application_schema::OperationWrites<RecordOperation> for Primary {}
