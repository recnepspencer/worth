//! A principal-only handler replaces one nested record through installed field access.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::{
    application_schema::{fragment::*, UnitApplicationValueBinding},
    WorthQueryAction, WorthQueryEdit, WorthQueryRecord,
};
use worth_query_host::{
    facade::{
        admission::authenticated_principal::WorthQueryAdmissionClock,
        primary_graph::{
            CandidateWriter, DecisionReader, HandlerExecutionDenial, HandlerFailure,
            ObservedTarget, OperationHandler, WorthQueryOperationBodyDenial,
        },
        WorthQueryRefusalCategory, WorthQueryUserFacingRefusal,
    },
    Home,
};

use super::program::{config, local_principal, StockProgram};
use super::schema::{Codecs, Desktop, Lot, LotFacts, LotRow, ReadLot, Records, StockSchema, STOCK};

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryRecord)]
#[worth_query(bindings = Codecs, aspect = ScheduleFacts)]
pub struct Schedule {
    pub day: u64,
    pub hour: Option<u64>,
}

#[derive(WorthQueryEdit)]
#[worth_query(fragment = Records, entity = Lot, aspect = LotFacts)]
struct SchedulePatch {
    #[worth_query(optional_record = LotRow::COL.schedule)]
    schedule: FieldEdit<Schedule>,
}

#[derive(Clone, Debug, Deserialize, Serialize, WorthQueryAction)]
#[worth_query(
    schema = StockSchema, context = Desktop, namespace = STOCK, member,
    input = ReviseScheduleInput, operation = ReviseScheduleOp, binding = ReviseScheduleBinding,
    delivery = ScheduleRevised, result = UnitApplicationValueBinding,
    decision = ObservedTarget<Lot>, program, principal_only,
    access(
        read_entities: [Lot];
        read_fields: [LotRow::COL.lot_id];
        writes_optional_records: [LotRow::COL.schedule];
    )
)]
pub struct ReviseSchedule {
    #[worth_query(scope = LotRow::COL.lot_id)]
    pub lot: u64,
    pub day: Option<u64>,
    pub hour: Option<u64>,
}

pub struct ReviseScheduleHandler;

impl OperationHandler<StockSchema, ReviseScheduleBinding> for ReviseScheduleHandler {
    fn decide(
        &self,
        input: &ReviseSchedule,
        reader: &mut DecisionReader<'_, '_, '_, StockSchema, ReviseScheduleBinding>,
    ) -> Result<ObservedTarget<Lot>, HandlerFailure<WorthQueryOperationBodyDenial>> {
        let field = LotRow::COL.lot_id.checked().map_err(execution)?;
        let mut view = reader.fragment(Records).map_err(execution)?;
        let lot = view.resolve(field, input.lot).map_err(execution)?;
        // The installed reader records currentness for each column before any write.
        view.read(&lot, LotFacts, &mut |_, _| Ok(()))
            .map_err(execution)?;
        view.target(&lot).map_err(execution)
    }

    fn build_candidate(
        &self,
        input: &ReviseSchedule,
        decision: ObservedTarget<Lot>,
        writer: &mut CandidateWriter<'_, StockSchema, ReviseScheduleBinding>,
    ) -> Result<(), HandlerFailure<WorthQueryOperationBodyDenial>> {
        let schedule = match input.day {
            Some(day) => FieldEdit::Set(Schedule {
                day,
                hour: input.hour,
            }),
            None => FieldEdit::Clear,
        };
        let edit = SchedulePatch { schedule }.into_edit().map_err(execution)?;
        let mut view = writer.fragment(Records).map_err(execution)?;
        let target = view.target(&decision).map_err(execution)?;
        view.apply_edit(&target, LotFacts, edit).map_err(execution)
    }
}

fn execution(
    cause: impl std::error::Error + Send + Sync + 'static,
) -> HandlerFailure<WorthQueryOperationBodyDenial> {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

#[test]
fn an_installed_optional_record_replaces_and_clears_only_its_own_columns() {
    let clock = WorthQueryAdmissionClock::system();
    let home = Home::<StockProgram>::open_memory(config(&clock)).unwrap();
    let owner = home
        .local_session(local_principal("owner"), &clock)
        .unwrap();

    let read = || {
        owner
            .query(ReadLot { lot: 1 })
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
    };
    let revise = |day, hour| ReviseSchedule { lot: 1, day, hour };
    assert_eq!(read().schedule_day, None);
    owner.run(revise(Some(12), Some(9))).unwrap();
    let row = read();
    assert_eq!((row.schedule_day, row.schedule_hour), (Some(12), Some(9)));
    owner.run(revise(Some(13), None)).unwrap();
    let row = read();
    assert_eq!((row.schedule_day, row.schedule_hour), (Some(13), None));
    owner.run(revise(None, None)).unwrap();
    let row = read();
    assert_eq!((row.schedule_day, row.schedule_hour), (None, None));
    assert_eq!((row.id, row.state.as_str(), row.quantity), (1, "OK", 40));
}

#[test]
fn principal_only_refuses_a_disabled_mapping() {
    let clock = WorthQueryAdmissionClock::system();
    let home = Home::<StockProgram>::open_memory(config(&clock)).unwrap();
    let revoked = home
        .local_session(local_principal("revoked"), &clock)
        .unwrap();
    let denied = revoked
        .run(ReviseSchedule {
            lot: 1,
            day: Some(12),
            hour: None,
        })
        .unwrap_err();
    assert_eq!(
        denied.refusal_category(),
        WorthQueryRefusalCategory::PermissionDenied
    );

    let owner = home
        .local_session(local_principal("owner"), &clock)
        .unwrap();
    let rows = owner.query(ReadLot { lot: 1 }).unwrap();
    assert_eq!(rows[0].schedule_day, None);
}
