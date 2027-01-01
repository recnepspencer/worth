//! Durable effects and schedules: an effect commits atomically with the
//! action that sends it and is driven through the home effect ledger; a
//! batch without an external action cannot send one; schedules fire on
//! the home's clock, each firing one commit as its definer, with no
//! sleeping anywhere.

use worth_query_ops::EffectState;
use worth_query_ops::OpsSessionExt;
mod posture;
mod worker;

use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    mpsc, Arc, Barrier, Mutex, OnceLock,
};
use std::time::Duration;
use worth_query_ops::OpsDraftExt;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    WorthAction, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{
    BranchId, Error, Grant, GrantTarget, Home, Occurrence, ScheduledAction, Session, Tick,
    TickSpan, MAIN,
};
use worth_query_open::{HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{EffectIntent, EffectPayload, MissedTicks, Temporal};

use super::fixture::{clock, rights_on, text, Interlude, EDITOR, HOME, SCOPE};

#[derive(WorthEntity)]
#[worth(name = "ops.ticket")]
pub struct Ticket {
    pub title: BoundedString<32>,
    pub sent: u32,
}

#[worth_query_decl::listing(name = "ops.all", from = Ticket, ability = Read, order_by(title))]
pub struct AllTickets;

#[derive(Clone, Copy, Debug, WorthBinaryValue)]
#[worth(name = "ops.schedule_kind")]
#[repr(u8)]
pub enum ScheduleActionKind {
    File = 1,
    Notify = 2,
}

#[derive(Clone, Copy, Debug, WorthBinaryValue)]
#[worth(name = "ops.missed")]
#[repr(u8)]
pub enum MissedSpec {
    CatchUpAll = 1,
    CollapseToOne = 2,
    Skip = 3,
}

impl MissedSpec {
    pub fn from_missed(m: MissedTicks) -> Self {
        match m {
            MissedTicks::CatchUpAll => Self::CatchUpAll,
            MissedTicks::CollapseToOne => Self::CollapseToOne,
            MissedTicks::SkipToLatest => Self::Skip,
        }
    }
    pub fn into_missed(self) -> MissedTicks {
        match self {
            Self::CatchUpAll => MissedTicks::CatchUpAll,
            Self::CollapseToOne => MissedTicks::CollapseToOne,
            Self::Skip => MissedTicks::SkipToLatest,
        }
    }
}

#[derive(Clone, Copy, Debug, WorthBinaryValue)]
#[worth(name = "ops.temporal")]
#[repr(u8)]
pub enum TemporalSpec {
    AtOrAfter {
        micros: u64,
    } = 1,
    Interval {
        period_micros: u64,
        missed: MissedSpec,
    } = 2,
}

impl TemporalSpec {
    pub fn from_temporal(t: Temporal) -> Self {
        match t {
            Temporal::AtOrAfter(tick) => Self::AtOrAfter { micros: tick.get() },
            Temporal::Interval { period, missed } => Self::Interval {
                period_micros: period.get(),
                missed: MissedSpec::from_missed(missed),
            },
            Temporal::After(_)
            | Temporal::Debounce(_)
            | Temporal::Throttle { .. }
            | Temporal::StaleAfter(_) => unreachable!("unused temporal variant in ops fixture"),
        }
    }
    pub fn into_temporal(self) -> Temporal {
        match self {
            Self::AtOrAfter { micros } => Temporal::AtOrAfter(Tick::new(micros)),
            Self::Interval {
                period_micros,
                missed,
            } => Temporal::Interval {
                period: TickSpan::new(period_micros).unwrap(),
                missed: missed.into_missed(),
            },
        }
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "ops.edit_op")]
#[repr(u8)]
pub enum OpsEditOp {
    Noop = 1,
    InsertTicket {
        title: BoundedString<32>,
        sent: u32,
    } = 2,
    SetTicketSent {
        ticket: EntityRef<Ticket>,
        sent: u32,
    } = 3,
    SendUndeclared {
        operation: u64,
    } = 4,
    DefineSchedule {
        kind: ScheduleActionKind,
        name: BoundedString<32>,
        temporal: TemporalSpec,
    } = 5,
    CancelSchedule {
        name: BoundedString<64>,
    } = 6,
    RequireCurrentEffect {
        effect: u64,
        branch: u64,
        pause: bool,
    } = 7,
    Panic = 8,
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "ops.notify_op")]
#[repr(u8)]
pub enum OpsNotifyOp {
    Noop = 1,
    InsertTicket {
        title: BoundedString<32>,
        sent: u32,
    } = 2,
    SetTicketSent {
        ticket: EntityRef<Ticket>,
        sent: u32,
    } = 3,
    SendOpsEffect {
        operation: u64,
    } = 4,
    SendNotice {
        ticket: u64,
    } = 5,
    SendLongEffect {
        len: u32,
        byte: u8,
    } = 6,
    SendBacklog {
        slot: u64,
    } = 7,
    FailNotFound {
        entity: EntityId,
    } = 8,
    DefineSchedule {
        kind: ScheduleActionKind,
        name: BoundedString<32>,
        temporal: TemporalSpec,
    } = 9,
    CancelSchedule {
        name: BoundedString<64>,
    } = 10,
    RequireCurrentEffect {
        effect: u64,
        branch: u64,
        pause: bool,
    } = 11,
    SendPatternedLongEffect {
        len: u32,
    } = 12,
    Pause = 13,
    Panic = 14,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.ops_out",version=1,life=owner)]
pub struct OpsOut {
    pub tickets: worth_query_decl::BoundedVec<EntityRef<Ticket>, 4096>,
    pub schedules: worth_query_decl::BoundedVec<ScheduleKey, 4096>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="ops.schedule_key",version=1,life=owner)]
pub struct ScheduleKey([u8; 16]);
impl ScheduleKey {
    pub fn id(self) -> EntityId {
        EntityId::from_le_bytes(self.0)
    }
}

pub type ScriptedScheduleFn =
    Arc<dyn Fn(&Occurrence) -> Result<Option<(String, String, Temporal)>, Error> + Send + Sync>;

#[derive(Default)]
pub enum FileScheduleMode {
    #[default]
    InsertTicket,
    Count(Arc<AtomicUsize>),
    Scripted(ScriptedScheduleFn),
    SetTargetSent {
        target: Arc<OnceLock<EntityRef<Ticket>>>,
        use_ordinal: bool,
    },
}

#[derive(Default)]
pub enum NotifyScheduleMode {
    #[default]
    SendIntent,
    SendNoticeOffset(u64),
    FailOnceThenNotice {
        failed: Arc<AtomicBool>,
        ticket: u64,
    },
    RecordOrdinal(mpsc::Sender<u64>),
    NestedWorkerDrain {
        home: Home<Ops>,
        sent: mpsc::Sender<Option<Tick>>,
    },
    PerSchedule {
        first: EntityId,
        third: EntityId,
        ran: mpsc::Sender<EntityId>,
    },
    PanicOnceThenRecord {
        first: Arc<AtomicBool>,
        ran: mpsc::Sender<u64>,
    },
    FailThenFatal {
        first: EntityId,
        started: mpsc::Sender<EntityId>,
    },
    ReturnObservationUnavailable,
    Crash {
        nested: Option<EntityId>,
        started: mpsc::Sender<EntityId>,
    },
    TickOtherBranch {
        home: Home<Ops>,
        branch: BranchId,
        sent: mpsc::Sender<Result<usize, Error>>,
    },
    SendIntentThenBarrierOnce {
        calls: Arc<AtomicUsize>,
        gate: Arc<Barrier>,
    },
    Noop,
}

#[derive(Clone)]
pub struct OpsHooks {
    pub file_schedule: Arc<Mutex<FileScheduleMode>>,
    pub notify_schedule: Arc<Mutex<NotifyScheduleMode>>,
    pub edit_pause: Interlude,
    pub notify_pause: Interlude,
    pub edit_runs: Arc<AtomicUsize>,
    pub notify_runs: Arc<AtomicUsize>,
    pub file_send_undeclared: Arc<AtomicBool>,
}

impl Default for OpsHooks {
    fn default() -> Self {
        Self {
            file_schedule: Arc::default(),
            notify_schedule: Arc::default(),
            edit_pause: Interlude::blocking(),
            notify_pause: Interlude::blocking(),
            edit_runs: Arc::default(),
            notify_runs: Arc::default(),
            file_send_undeclared: Arc::default(),
        }
    }
}

fn apply_edit_ops<A>(
    d: &mut worth_query_host::Draft<'_, Ops, A>,
    hooks: &OpsHooks,
    ops: &[OpsEditOp],
) -> Result<OpsOut, Error>
where
    A: worth_query_decl::lowering::WorthAction
        + worth_query_decl::lowering::Writes<Ticket>
        + worth_query_decl::lowering::WritesField<
            Ticket,
            <Ticket as worth_query_decl::lowering::GroupField<1>>::Marker,
        >,
{
    hooks.edit_runs.fetch_add(1, Ordering::SeqCst);
    let mut out = OpsOut::default();
    for op in ops.iter().cloned() {
        match op {
            OpsEditOp::Noop => {}
            OpsEditOp::InsertTicket { title, sent } => {
                out.tickets.try_push(d.insert(Ticket { title, sent })?)?;
            }
            OpsEditOp::SetTicketSent { ticket, sent } => {
                d.set(ticket, Ticket::SENT, sent)?;
            }
            OpsEditOp::SendUndeclared { operation } => {
                d.send(&intent(operation))?;
            }
            OpsEditOp::DefineSchedule {
                kind,
                name,
                temporal,
            } => {
                let id = match kind {
                    ScheduleActionKind::File => {
                        d.schedule::<File>(name.as_str().as_bytes(), temporal.into_temporal())?
                    }
                    ScheduleActionKind::Notify => {
                        d.schedule::<Notify>(name.as_str().as_bytes(), temporal.into_temporal())?
                    }
                };
                out.schedules.try_push(ScheduleKey(id.to_le_bytes()))?;
            }
            OpsEditOp::CancelSchedule { name } => {
                d.unschedule(name.as_str().as_bytes())?;
            }
            OpsEditOp::RequireCurrentEffect {
                effect,
                branch,
                pause,
            } => {
                d.require_current_effect(effect, BranchId::new(branch))?;
                if pause {
                    hooks.edit_pause.pause();
                }
            }
            OpsEditOp::Panic => panic!("unexpected edit execution"),
        }
    }
    Ok(out)
}

fn apply_notify_ops<A>(
    d: &mut worth_query_host::Draft<'_, Ops, A>,
    hooks: &OpsHooks,
    ops: &[OpsNotifyOp],
) -> Result<OpsOut, Error>
where
    A: worth_query_decl::lowering::WorthAction
        + worth_query_decl::lowering::Writes<Ticket>
        + worth_query_decl::lowering::WritesField<
            Ticket,
            <Ticket as worth_query_decl::lowering::GroupField<1>>::Marker,
        >,
{
    hooks.notify_runs.fetch_add(1, Ordering::SeqCst);
    let mut out = OpsOut::default();
    for op in ops.iter().cloned() {
        match op {
            OpsNotifyOp::Noop => {}
            OpsNotifyOp::InsertTicket { title, sent } => {
                out.tickets.try_push(d.insert(Ticket { title, sent })?)?;
            }
            OpsNotifyOp::SetTicketSent { ticket, sent } => {
                d.set(ticket, Ticket::SENT, sent)?;
            }
            OpsNotifyOp::SendOpsEffect { operation } => {
                d.send(&intent(operation))?;
            }
            OpsNotifyOp::SendNotice { ticket } => {
                d.send(&worker::Notice { ticket })?;
            }
            OpsNotifyOp::SendLongEffect { len, byte } => {
                let body = worth_query_host::RawBytes::try_new(vec![byte; len as usize]).unwrap();
                d.send(&LongEffect { body })?;
            }
            OpsNotifyOp::SendBacklog { slot } => {
                d.send(&BacklogEffect { slot })?;
            }
            OpsNotifyOp::FailNotFound { entity } => {
                return Err(Error::not_found_entity(entity));
            }
            OpsNotifyOp::DefineSchedule {
                kind,
                name,
                temporal,
            } => {
                let id = match kind {
                    ScheduleActionKind::File => {
                        d.schedule::<File>(name.as_str().as_bytes(), temporal.into_temporal())?
                    }
                    ScheduleActionKind::Notify => {
                        d.schedule::<Notify>(name.as_str().as_bytes(), temporal.into_temporal())?
                    }
                };
                out.schedules.try_push(ScheduleKey(id.to_le_bytes()))?;
            }
            OpsNotifyOp::CancelSchedule { name } => {
                d.unschedule(name.as_str().as_bytes())?;
            }
            OpsNotifyOp::RequireCurrentEffect {
                effect,
                branch,
                pause,
            } => {
                d.require_current_effect(effect, BranchId::new(branch))?;
                if pause {
                    hooks.edit_pause.pause();
                }
            }
            OpsNotifyOp::SendPatternedLongEffect { len } => {
                let bytes = (0..len).map(|i| (i % 251) as u8).collect::<Vec<_>>();
                let body = worth_query_host::RawBytes::try_new(bytes).unwrap();
                d.send(&LongEffect { body })?;
            }
            OpsNotifyOp::Pause => {
                hooks.notify_pause.pause();
            }
            OpsNotifyOp::Panic => panic!("unexpected notify execution"),
        }
    }
    Ok(out)
}

/// Edits a ticket as no other action declares.
#[worth_query_host::action(name = "ops.edit", writes(Ticket), with = OpsHooks)]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Ops, Edit>,
    hooks: &OpsHooks,
    ops: worth_query_decl::BoundedVec<OpsEditOp, 4096>,
) -> Result<OpsOut, Error> {
    apply_edit_ops(d, hooks, ops.as_slice())
}

impl Edit {
    pub fn one(op: OpsEditOp) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(vec![op]).unwrap(),
        }
    }
}

#[worth_query_host::action(
    name = "ops.send_effect",
    writes(Ticket),
    effect = external,
    with = OpsHooks
)]
pub fn send_effect(
    d: &mut worth_query_host::Draft<'_, Ops, SendEffect>,
    hooks: &OpsHooks,
    ops: worth_query_decl::BoundedVec<OpsNotifyOp, 4096>,
) -> Result<OpsOut, Error> {
    apply_notify_ops(d, hooks, ops.as_slice())
}

impl SendEffect {
    pub fn one(op: OpsNotifyOp) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(vec![op]).unwrap(),
        }
    }
}

#[worth_query_host::action(
    name = "ops.notify",
    writes(Ticket),
    effect = external,
    with = OpsHooks
)]
pub fn notify_action(
    d: &mut worth_query_host::Draft<'_, Ops, NotifyAction>,
    _hooks: &OpsHooks,
) -> Result<(), Error> {
    d.send(&intent(1))
}

#[derive(WorthAction)]
#[worth(name = "ops.notify_sched", writes(Ticket), effect = external)]
pub struct Notify {}

impl worth_query_host::InstalledAction<Ops> for Notify {
    type Made = ();
    type Refusal = Error;
    fn apply(
        d: &mut worth_query_host::Draft<'_, Ops, Self>,
        _: Self,
        _: &<Ops as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<(), Error> {
        d.send(&intent(1))
    }
}

impl ScheduledAction<Ops> for Notify {
    fn apply_scheduled(
        w: &mut worth_query_host::Draft<'_, Ops, Self>,
        occurrence: &Occurrence,
        resources: &<Ops as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<(), Error> {
        let hooks: &OpsHooks = &resources.0;
        let mode = hooks.notify_schedule.lock().unwrap();
        match &*mode {
            NotifyScheduleMode::SendIntent => w.send(&intent(occurrence.ordinal())),
            NotifyScheduleMode::SendNoticeOffset(base) => w.send(&worker::Notice {
                ticket: base + occurrence.ordinal(),
            }),
            NotifyScheduleMode::FailOnceThenNotice { failed, ticket } => {
                if failed.swap(false, Ordering::SeqCst) {
                    return Err(Error::observation_unavailable());
                }
                w.send(&worker::Notice { ticket: *ticket })
            }
            NotifyScheduleMode::RecordOrdinal(tx) => {
                tx.send(occurrence.ordinal()).unwrap();
                Ok(())
            }
            NotifyScheduleMode::NestedWorkerDrain { home, sent } => {
                let (report, reported) = mpsc::sync_channel(1);
                let mut nested = worth_query_ops::HomeWorkerBuilder::new(home)
                    .on_error(move |error| {
                        assert!(matches!(error, e if e.code() == "HOST_CONTENDED"));
                        report.try_send(()).unwrap();
                    })
                    .build()?;
                assert_eq!(nested.drain_due()?, 1);
                reported.try_recv().unwrap();
                sent.send(nested.next_wake()).unwrap();
                Ok(())
            }
            NotifyScheduleMode::PerSchedule { first, third, ran } => {
                let id = occurrence.schedule();
                if id == *first {
                    return Err(Error::observation_unavailable());
                }
                if id == *third {
                    return Err(Error::invalid_report());
                }
                ran.send(id).unwrap();
                Ok(())
            }
            NotifyScheduleMode::PanicOnceThenRecord { first, ran } => {
                let first = Arc::clone(first);
                let ran = ran.clone();
                drop(mode);
                assert!(!first.swap(false, Ordering::SeqCst), "handler panic");
                ran.send(occurrence.ordinal()).unwrap();
                Ok(())
            }
            NotifyScheduleMode::FailThenFatal { first, started } => {
                let id = occurrence.schedule();
                started.send(id).unwrap();
                if id == *first {
                    return Err(Error::observation_unavailable());
                }
                Err(worth_store::Error::Crashed.into())
            }
            NotifyScheduleMode::ReturnObservationUnavailable => {
                Err(Error::observation_unavailable())
            }
            NotifyScheduleMode::Crash { nested, started } => {
                started.send(occurrence.schedule()).unwrap();
                let crash = Error::from(worth_store::Error::Crashed);
                Err(match nested {
                    Some(second) => worth_query_runtime::error_from_inner(
                        worth_query_runtime::ErrorInner::ScheduleFailures(vec![(*second, crash)]),
                    ),
                    None => crash,
                })
            }
            NotifyScheduleMode::TickOtherBranch { home, branch, sent } => {
                let fired = worth_query_ops::OpsHome::new(home)
                    .tick_schedules(*branch)
                    .map(|fired| fired.len());
                sent.send(fired).unwrap();
                Ok(())
            }
            NotifyScheduleMode::SendIntentThenBarrierOnce { calls, gate } => {
                w.send(&intent(occurrence.ordinal()))?;
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    gate.wait();
                    gate.wait();
                }
                Ok(())
            }
            NotifyScheduleMode::Noop => Ok(()),
        }
    }
}

#[worth_query_host::action(
    name = "ops.review_notify",
    subject = ticket,
    basis = reviewed,
    writes(Ticket),
    effect = external,
    with = OpsHooks
)]
pub fn review_notify(
    d: &mut worth_query_host::Draft<'_, Ops, ReviewNotify>,
    hooks: &OpsHooks,
    ticket: EntityRef<Ticket>,
    ops: worth_query_decl::BoundedVec<OpsNotifyOp, 4096>,
) -> Result<OpsOut, Error> {
    let _ = ticket;
    apply_notify_ops(d, hooks, ops.as_slice())
}

#[worth_query_host::action(
    name = "ops.review_edit",
    basis = reviewed,
    writes(Ticket),
    with = OpsHooks
)]
pub fn review_edit(
    d: &mut worth_query_host::Draft<'_, Ops, ReviewEdit>,
    hooks: &OpsHooks,
    ops: worth_query_decl::BoundedVec<OpsEditOp, 4096>,
) -> Result<OpsOut, Error> {
    apply_edit_ops(d, hooks, ops.as_slice())
}

/// Files a ticket: a pure action (and scheduled action).
#[derive(WorthAction)]
#[worth(name = "ops.file", writes(Ticket))]
pub struct File {}

impl worth_query_host::InstalledAction<Ops> for File {
    type Made = ();
    type Refusal = Error;
    fn apply(
        w: &mut worth_query_host::Draft<'_, Ops, Self>,
        _: Self,
        resources: &<Ops as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<(), Error> {
        let hooks: &OpsHooks = &resources.0;
        if hooks.file_send_undeclared.load(Ordering::SeqCst) {
            return w.send(&intent(2));
        }
        Ok(())
    }
}

impl ScheduledAction<Ops> for File {
    fn apply_scheduled(
        w: &mut worth_query_host::Draft<'_, Ops, Self>,
        occurrence: &Occurrence,
        resources: &<Ops as worth_query_decl::lowering::ProgramScope>::Resources,
    ) -> Result<(), Error> {
        let hooks: &OpsHooks = &resources.0;
        let mut mode = hooks.file_schedule.lock().unwrap();
        match &mut *mode {
            FileScheduleMode::InsertTicket => {
                let title = format!("filed #{}", occurrence.ordinal());
                w.insert(Ticket {
                    title: text(&title),
                    sent: 0,
                })
                .map(|_| ())
            }
            FileScheduleMode::Count(calls) => {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
            FileScheduleMode::Scripted(f) => {
                let f = Arc::clone(f);
                drop(mode);
                let next = f(occurrence)?;
                if let Some((title, name, temporal)) = next {
                    w.insert(Ticket {
                        title: text(&title),
                        sent: 0,
                    })?;
                    w.schedule::<File>(name.as_bytes(), temporal)?;
                }
                Ok(())
            }
            FileScheduleMode::SetTargetSent {
                target,
                use_ordinal,
            } => {
                let row = *target.get().expect("the target is set before any firing");
                let sent = if *use_ordinal {
                    u32::try_from(occurrence.ordinal()).unwrap_or(u32::MAX)
                } else {
                    1
                };
                w.set(row, Ticket::SENT, sent)
            }
        }
    }
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue, worth_query_decl::WorthEffect)]
#[worth(name = "ops.effect", destination = 7, operation = 12)]
pub struct OpsEffect {
    pub operation: u64,
    pub body: worth_query_host::RawBytes,
}

impl OpsEffect {
    pub fn to_intent(&self) -> EffectIntent {
        let bytes = worth_query_host::RawBytes::try_new(
            worth_query_decl::lowering::encode_column(self)
                .unwrap()
                .into_vec(),
        )
        .unwrap();
        EffectIntent {
            destination: <Self as worth_query_decl::lowering::WorthEffect>::DESTINATION,
            operation: <Self as worth_query_decl::lowering::WorthEffect>::OPERATION,
            payload: EffectPayload::Inline(bytes),
            max_sends: None,
        }
    }
    pub fn key(&self, home: worth_query_host::HomeId) -> worth_relational::IdempotencyKey {
        self.to_intent().key(home)
    }
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue, worth_query_decl::WorthEffect)]
#[worth(name = "ops.long_effect", destination = 7, operation = 1)]
pub struct LongEffect {
    pub body: worth_query_host::RawBytes,
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue, worth_query_decl::WorthEffect)]
#[worth(name = "ops.backlog_effect", destination = 500, operation = 500)]
pub struct BacklogEffect {
    pub slot: u64,
}

worth_program! {
    pub struct Ops;
    name: "ops.core",
    version: 1,
    resources: [OpsHooks],
    declare: [
        Ticket,
        Edit,
        SendEffect,
        Notify,
        NotifyAction,
        ReviewNotify,
        ReviewEdit,
        File,
        AllTickets,
        worker::Notice,
        OpsEffect,
        LongEffect,
        BacklogEffect,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) fn intent(operation: u64) -> OpsEffect {
    let body = worth_query_host::RawBytes::try_new(b"page the owner".to_vec()).unwrap();
    OpsEffect { operation, body }
}

pub(super) fn expected_intent(operation: u64) -> EffectIntent {
    let bytes = worth_query_decl::lowering::encode_column(&intent(operation)).unwrap();
    EffectIntent {
        destination: <OpsEffect as worth_query_decl::lowering::WorthEffect>::DESTINATION,
        operation: <OpsEffect as worth_query_decl::lowering::WorthEffect>::OPERATION,
        payload: EffectPayload::Inline(
            worth_query_host::RawBytes::try_new(bytes.into_vec()).unwrap(),
        ),
        max_sends: None,
    }
}

pub(super) fn builder(clock: &Arc<ManualClock>) -> HomeBuilder<Ops> {
    builder_with_hooks(clock, OpsHooks::default())
}

pub(super) fn builder_with_hooks(clock: &Arc<ManualClock>, hooks: OpsHooks) -> HomeBuilder<Ops> {
    let config = HomeConfig::new(
        HOME,
        clock.clone(),
        worth_query_open::CursorKey::new([7; 32]),
    );
    worth_query_open::HomeBuilder::<Ops>::new(RamMedia::new(&RamDisk::new()), config)
        .provide(hooks)
        .bind_schedule::<File>()
        .bind_schedule::<Notify>()
}

/// Registers `name` as an editor of the shared scope and of `MAIN`.
pub(super) fn enroll(home: &Home<Ops>, name: &str) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    let main = format!("{name}@main");
    for (label, target) in [
        (name, GrantTarget::Scope(SCOPE)),
        (main.as_str(), GrantTarget::Branch(MAIN)),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(id, who, rights_on(target, EDITOR), target)))
            .unwrap();
    }
    who
}

pub(super) fn ops(clock: &Arc<ManualClock>) -> (Home<Ops>, Session<Ops>, EntityId) {
    let (home, _) = builder(clock).open().unwrap();
    let who = enroll(&home, "oncall");
    let session = home.session(who).unwrap();
    (home, session, who)
}

pub(super) fn ops_with_hooks(
    clock: &Arc<ManualClock>,
    hooks: OpsHooks,
) -> (Home<Ops>, Session<Ops>, EntityId) {
    let (home, _) = builder_with_hooks(clock, hooks).open().unwrap();
    let who = enroll(&home, "oncall");
    let session = home.session(who).unwrap();
    (home, session, who)
}

pub(super) fn ticket(session: &Session<Ops>) -> EntityRef<Ticket> {
    session
        .act(Edit::one(OpsEditOp::InsertTicket {
            title: text("disk full"),
            sent: 0,
        }))
        .unwrap()
        .tickets[0]
}

pub(super) fn tickets(session: &Session<Ops>) -> usize {
    session
        .pin()
        .unwrap()
        .query(AllTickets)
        .unwrap()
        .rows()
        .len()
}

#[test]
fn an_effect_commits_with_its_action_and_is_driven_through_the_ledger() {
    let (home, session, _) = ops(&clock());
    let id = ticket(&session);
    let ledger = &home;
    assert!(worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap()
        .is_empty());
    // A refused batch enqueues nothing: the effect is part of the commit.
    let refused = session
        .act(SendEffect {
            ops: worth_query_decl::BoundedVec::new(vec![
                OpsNotifyOp::SendOpsEffect { operation: 1 },
                OpsNotifyOp::SetTicketSent {
                    ticket: id,
                    sent: 1,
                },
                OpsNotifyOp::FailNotFound { entity: id.id() },
            ])
            .unwrap(),
        })
        .err();
    assert!(
        matches!(refused, Some(ref __e) if __e.category() == worth_query_host::ErrorKind::NotFound)
    );
    assert!(worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap()
        .is_empty());
    session
        .act(SendEffect {
            ops: worth_query_decl::BoundedVec::new(vec![
                OpsNotifyOp::SendOpsEffect { operation: 1 },
                OpsNotifyOp::SetTicketSent {
                    ticket: id,
                    sent: 1,
                },
            ])
            .unwrap(),
        })
        .unwrap();
    assert_eq!(session.pin().unwrap().row(id).unwrap().sent, 1);
    let due = worth_query_ops::OpsHome::new(ledger)
        .due_effects(8)
        .unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].state(), EffectState::Pending);
    assert_eq!(due[0].intent(), &intent(1).to_intent());
    super::effect_dispatch::dispatch_one(ledger, worth_query_ops::DriverOutcome::Completed);
    assert_eq!(
        worth_query_ops::OpsHome::new(ledger)
            .effect(due[0].id())
            .unwrap()
            .state(),
        EffectState::Completed
    );
}

#[test]
fn a_batch_without_an_external_action_cannot_send_an_effect() {
    let hooks = OpsHooks::default();
    hooks.file_send_undeclared.store(true, Ordering::SeqCst);
    let (home, session, _) = ops_with_hooks(&clock(), hooks);
    let _id = ticket(&session);
    let head = session.pin().unwrap().commit();
    let bare = session
        .act(Edit::one(OpsEditOp::SendUndeclared { operation: 1 }))
        .err()
        .unwrap();
    assert!(
        matches!(bare, ref e if e.code() == "HOST_UNDECLARED_EFFECT"),
        "{bare}"
    );
    assert_eq!(bare.spec().code, "HOST_UNDECLARED_EFFECT");
    let pure = session.act(File {}).err().unwrap();
    assert!(
        matches!(pure, ref e if e.code() == "HOST_UNDECLARED_EFFECT"),
        "{pure}"
    );
    assert_eq!(session.pin().unwrap().commit(), head);
    assert!(worth_query_ops::OpsHome::new(&home)
        .due_effects(8)
        .unwrap()
        .is_empty());
}

#[test]
fn schedules_fire_on_the_home_clock_one_commit_per_occurrence() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let _id = ticket(&session);
    let second = TickSpan::new(1_000_000).unwrap();
    let interval = Temporal::Interval {
        period: second,
        missed: MissedTicks::CatchUpAll,
    };
    session
        .act(Edit::one(OpsEditOp::DefineSchedule {
            kind: ScheduleActionKind::File,
            name: text("filing"),
            temporal: TemporalSpec::from_temporal(interval),
        }))
        .unwrap();
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .is_empty(),
        "nothing is due before its period"
    );
    let wake = worth_query_ops::OpsHome::new(&home)
        .next_wake(MAIN)
        .unwrap()
        .unwrap();
    assert_eq!(wake.get(), 2_000_000);
    clock.advance(Duration::from_secs(3)).unwrap();
    let feed = worth_query_ops::OpsHome::new(&home)
        .diagnostics()
        .subscribe_transactions()
        .unwrap();
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    let events = feed.poll().unwrap().unwrap();
    assert_eq!(events.len(), 3);
    assert!(events.windows(2).all(|pair| pair[0].lsn < pair[1].lsn));
    assert!(events
        .iter()
        .all(|event| event.actor == Some(session.principal()) && event.commit.is_some()));
    assert_eq!(
        fired.len(),
        3,
        "every missed period fires, each its own commit"
    );
    assert!(fired.iter().all(|f| f.refused.is_none()));
    assert_eq!(tickets(&session), 4);
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .is_empty(),
        "an occurrence fires once"
    );
}

#[test]
fn a_firing_runs_as_its_definer_and_sends_effects_atomically() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let _id = ticket(&session);
    let every = Temporal::Interval {
        period: TickSpan::new(1_000_000).unwrap(),
        missed: MissedTicks::CollapseToOne,
    };
    session
        .act(SendEffect::one(OpsNotifyOp::DefineSchedule {
            kind: ScheduleActionKind::Notify,
            name: text("page"),
            temporal: TemporalSpec::from_temporal(every),
        }))
        .unwrap();
    // The first tick activates the schedule; its first period ends 1s on.
    assert!(worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
    clock.advance(Duration::from_secs(1)).unwrap();
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    let due = worth_query_ops::OpsHome::new(&home).due_effects(8).unwrap();
    assert_eq!(due.len(), 1, "the firing's effect landed in its commit");
    assert_eq!(
        due[0].intent(),
        &expected_intent(fired[0].occurrence.ordinal())
    );
}

#[test]
fn a_firing_its_definer_may_no_longer_write_is_refused_terminally() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let _id = ticket(&session);
    let second = TickSpan::new(1_000_000).unwrap();
    let interval = Temporal::Interval {
        period: second,
        missed: MissedTicks::CollapseToOne,
    };
    session
        .act(Edit::one(OpsEditOp::DefineSchedule {
            kind: ScheduleActionKind::File,
            name: text("filing"),
            temporal: TemporalSpec::from_temporal(interval),
        }))
        .unwrap();
    assert!(worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap()
        .is_empty());
    for (label, target) in [
        ("oncall", GrantTarget::Scope(SCOPE)),
        ("oncall@main", GrantTarget::Branch(MAIN)),
    ] {
        home.govern(|tx| tx.revoke(target, worth_query_host::grant_named(label.as_bytes())))
            .unwrap();
    }
    clock.advance(Duration::from_secs(2)).unwrap();
    let fired = worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    assert_eq!(fired.len(), 1);
    assert!(
        fired[0].refused.is_some(),
        "the revoked definer's firing writes nothing"
    );
    assert!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .is_empty(),
        "the refused occurrence is spent"
    );
    let auditor = enroll(&home, "auditor");
    assert_eq!(
        tickets(&home.session(auditor).unwrap()),
        1,
        "only the first ticket exists"
    );
}

#[test]
fn every_schedule_firing_is_journaled_as_a_commit_of_its_definer() {
    let clock = clock();
    let (home, session, _) = ops(&clock);
    let _id = ticket(&session);
    let interval = Temporal::Interval {
        period: TickSpan::new(1_000).unwrap(),
        missed: MissedTicks::CatchUpAll,
    };
    session
        .act(Edit::one(OpsEditOp::DefineSchedule {
            kind: ScheduleActionKind::File,
            name: text("filing"),
            temporal: TemporalSpec::from_temporal(interval),
        }))
        .unwrap();
    worth_query_ops::OpsHome::new(&home)
        .tick_schedules(MAIN)
        .unwrap();
    clock.advance(Duration::from_millis(300)).unwrap();
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .tick_schedules(MAIN)
            .unwrap()
            .len(),
        300
    );
    // A firing runs as its schedule's definer, so the spine records its
    // account: every page is full while firings remain.
    let mut cursor = None;
    for _ in 0..30 {
        let page = session.commit_log(cursor, 10).unwrap();
        assert_eq!(page.records().len(), 10, "a page of journaled firings");
        cursor = page.next();
        assert!(
            cursor.is_some(),
            "the ticket and the schedule's batch remain"
        );
    }
}
