use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

mod descendants;
mod disclosure;

#[derive(WorthEntity)]
#[worth(name="schedule.task", disclosed_with=Track, keyed=crate::suite::fixture::TextKey)]
pub struct Task {
    pub track: EntityRef<Track>,
    #[worth(weak_ref = "the rank binding checks parent presence and placement")]
    pub booking: EntityRef<Booking>,
    pub value: u64,
}
#[derive(WorthIndex)]
#[worth(name="schedule.values",on=Task,ordered(value))]
pub struct Values;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "schedule.task_op")]
#[repr(u8)]
pub enum TaskOp {
    InScope {
        scope: worth_query_decl::ScopeKey,
    } = 1,
    InsertTrack {
        calendar: u64,
        support: u64,
    } = 2,
    InsertMarker {
        track: EntityRef<Track>,
        position: u64,
    } = 3,
    InsertMarkerOnLastTrack {
        position: u64,
    } = 4,
    InsertTask {
        track: EntityRef<Track>,
        booking: EntityRef<Booking>,
        value: u64,
    } = 5,
    InsertTaskOnLast {
        value: u64,
    } = 6,
    InsertTaskOnTrackLastBooking {
        track: EntityRef<Track>,
        value: u64,
    } = 7,
    InsertTaskRangeOnLast {
        start: u64,
        end: u64,
        keyed: bool,
    } = 8,
    InsertChildTaskOnLast {
        key: worth_query_decl::BoundedString<64>,
        value: u64,
    } = 9,
    SetTaskValue {
        task: EntityRef<Task>,
        value: u64,
    } = 10,
    SetTaskBooking {
        task: EntityRef<Task>,
        booking: EntityRef<Booking>,
    } = 11,
    SetBookingStart {
        booking: EntityRef<Booking>,
        start: i64,
    } = 12,
    SetBookingEnd {
        booking: EntityRef<Booking>,
        end: i64,
    } = 13,
    SetBookingPosition {
        booking: EntityRef<Booking>,
        position: u64,
    } = 14,
    DeleteTask {
        task: EntityRef<Task>,
    } = 15,
}

#[derive(Debug, Default)]
pub struct TaskOut {
    pub tracks: Vec<EntityRef<Track>>,
    pub bookings: Vec<EntityRef<Booking>>,
    pub tasks: Vec<EntityRef<Task>>,
}

#[derive(WorthAction)]
#[worth(name = "schedule.change", writes(Track, Booking, Task))]
pub struct Change {
    pub ops: worth_query_decl::BoundedVec<TaskOp, 4096>,
}

impl Change {
    pub fn ops(ops: impl Into<Vec<TaskOp>>) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Change
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Track>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Booking>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Task>,
{
    type Output = TaskOut;
    type Refusal = Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Output, Self::Refusal> {
        let mut out = TaskOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                TaskOp::InScope { scope } => {
                    d.in_scope(scope);
                }
                TaskOp::InsertTrack { calendar, support } => {
                    out.tracks.push(d.insert(Track { calendar, support })?);
                }
                TaskOp::InsertMarker { track, position } => {
                    out.bookings.push(d.insert(marker(track, position, 0.1))?);
                }
                TaskOp::InsertMarkerOnLastTrack { position } => {
                    let track = *out.tracks.last().unwrap();
                    out.bookings.push(d.insert(marker(track, position, 0.1))?);
                }
                TaskOp::InsertTask {
                    track,
                    booking,
                    value,
                } => {
                    out.tasks.push(d.insert(task(track, booking, value))?);
                }
                TaskOp::InsertTaskOnLast { value } => {
                    let track = *out.tracks.last().unwrap();
                    let booking = *out.bookings.last().unwrap();
                    out.tasks.push(d.insert(task(track, booking, value))?);
                }
                TaskOp::InsertTaskOnTrackLastBooking { track, value } => {
                    let booking = *out.bookings.last().unwrap();
                    out.tasks.push(d.insert(task(track, booking, value))?);
                }
                TaskOp::InsertTaskRangeOnLast { start, end, keyed } => {
                    let track = *out.tracks.last().unwrap();
                    let booking = *out.bookings.last().unwrap();
                    for value in start..=end {
                        if keyed {
                            let key = crate::suite::fixture::TextKey(crate::suite::fixture::text(
                                &format!("{value}"),
                            ));
                            out.tasks.push(d.insert_child(
                                track,
                                &key,
                                task(track, booking, value),
                            )?);
                        } else {
                            out.tasks.push(d.insert(task(track, booking, value))?);
                        }
                    }
                }
                TaskOp::InsertChildTaskOnLast { key, value } => {
                    let track = *out.tracks.last().unwrap();
                    let booking = *out.bookings.last().unwrap();
                    let key =
                        crate::suite::fixture::TextKey(crate::suite::fixture::text(key.as_str()));
                    out.tasks
                        .push(d.insert_child(track, &key, task(track, booking, value))?);
                }
                TaskOp::SetTaskValue { task, value } => d.set(task, Task::VALUE, value)?,
                TaskOp::SetTaskBooking { task, booking } => d.set(task, Task::BOOKING, booking)?,
                TaskOp::SetBookingStart { booking, start } => {
                    d.set(booking, Booking::START, start)?;
                }
                TaskOp::SetBookingEnd { booking, end } => d.set(booking, Booking::END, end)?,
                TaskOp::SetBookingPosition { booking, position } => {
                    d.set(booking, Booking::POSITION, position)?;
                }
                TaskOp::DeleteTask { task } => d.delete(task)?,
            }
        }
        Ok(out)
    }
}

#[derive(Clone, Default)]
pub struct TasksHooks {
    competitor: Arc<
        Mutex<
            Option<(
                Home<Tasks>,
                worth_query_decl::EntityId,
                EntityRef<Booking>,
                u64,
            )>,
        >,
    >,
}

#[worth_query_host::action(
    name = "schedule.move_and_compete",
    writes(Task::VALUE),
    with = TasksHooks
)]
pub fn move_and_compete(
    d: &mut worth_query_host::Draft<'_, Tasks, MoveAndCompete>,
    hooks: &TasksHooks,
    reader: EntityRef<Task>,
    value: u64,
) -> Result<(), Error> {
    d.set(reader, Task::VALUE, value)?;
    if let Some((home, who, parent, position)) = hooks.competitor.lock().unwrap().take() {
        std::thread::scope(|scope| {
            scope
                .spawn(move || {
                    let other = home.session(who)?;
                    other
                        .act(Run::fresh(Change::ops([TaskOp::SetBookingPosition {
                            booking: parent,
                            position,
                        }])))?
                        .executed()
                })
                .join()
                .unwrap()
        })?;
    }
    Ok(())
}

#[derive(WorthProducer)]
#[worth(name="schedule.price", subject = Task, output=Vec<u64>, emits(Marker), rank=Booking::POSITION, owner=Task::BOOKING, footprint=global("pricing can scan every earlier task on the track"), reads(Task::{BOOKING, TRACK, VALUE}, Booking::START), probes_earlier(Values))]
pub struct Price;

worth_program! {
    pub struct Tasks;
    name:"schedule.tasks",
    resources: [TasksHooks],
    declare: [Values, Track,Booking,Task,Marker, Price, Change, MoveAndCompete, Markers],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

type Runs = Arc<Mutex<Vec<EntityRef<Task>>>>;
fn open_tasks(disk: &RamDisk, runs: Runs) -> Home<Tasks> {
    open_tasks_with_hooks(disk, runs, TasksHooks::default())
}
fn open_tasks_with_hooks(disk: &RamDisk, runs: Runs, hooks: TasksHooks) -> Home<Tasks> {
    worth_query_open::HomeBuilder::<Tasks>::new(
        RamMedia::new(disk),
        config().workers(ExecutionRequestPolicy::Automatic(1.try_into().unwrap())),
    )
    .provide(hooks)
    .bind_row_producer::<Price>(move |r, id, rows| {
        runs.lock().unwrap().push(id);
        let value = r.read_field(id, Task::VALUE)?;
        rows.put(Ordinal(0), NewMarker { time: value as i64 })?;
        let mut result = vec![r.rank()?.unwrap(), value];
        if value == 1 {
            let parent = r.read_field(id, Task::BOOKING)?;
            result.push(r.read_field(parent, Booking::START)? as u64);
        }
        if value == 0 {
            for earlier in r.earlier().subjects()? {
                result.push(r.read_field(earlier, Task::VALUE)?);
            }
        }
        if value == u64::MAX {
            let track = r.read_field(id, Task::TRACK)?;
            let probe = worth_query_host::OrderedProbe::pred(100);
            for earlier in r.earlier().probe::<Values>(track, probe)? {
                result.push(r.read_field(earlier, Task::VALUE)?);
            }
        }
        Ok(result)
    })
    .open()
    .unwrap()
    .0
}
fn drain(runs: &Runs) -> Vec<EntityRef<Task>> {
    std::mem::take(&mut *runs.lock().unwrap())
}
fn price(s: &Session<Tasks>, id: EntityRef<Task>) -> Vec<u64> {
    s.pin().unwrap().output::<Price>(id).unwrap().unwrap()
}
#[test]
fn one_edit_among_200_children_runs_only_its_own_producer() -> Result<(), Error> {
    single_edit(200)
}

#[test]
fn one_edit_among_2000_children_runs_only_its_own_producer() -> Result<(), Error> {
    single_edit(2000)
}

fn single_edit(n: u64) -> Result<(), Error> {
    let disk = RamDisk::new();
    let runs = Runs::default();
    let home = open_tasks(&disk, runs.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Change::ops([
            TaskOp::InsertTrack {
                calendar: 1,
                support: 1,
            },
            TaskOp::InsertMarkerOnLastTrack { position: 2 },
            TaskOp::InsertTaskRangeOnLast {
                start: 1,
                end: n,
                keyed: true,
            },
        ])))?
        .executed()?;
    let parent = seeded.bookings[0];
    let mut tasks = seeded.tasks;
    let reader = tasks[0];
    let edited = tasks[1];
    tasks.sort();
    assert_eq!(drain(&runs), tasks);
    s.act(Run::fresh(Change::ops([TaskOp::SetTaskValue {
        task: edited,
        value: n + 1,
    }])))?
    .executed()?;
    assert_eq!(drain(&runs), [edited]);
    assert_eq!(price(&s, edited), [2, n + 1]);
    s.act(Run::fresh(Change::ops([TaskOp::SetBookingStart {
        booking: parent,
        start: 42,
    }])))?
    .executed()?;
    assert_eq!(drain(&runs), [reader]);
    assert_eq!(price(&s, reader), [2, 1, 42]);
    s.act(Run::fresh(Change::ops([TaskOp::SetBookingPosition {
        booking: parent,
        position: 3,
    }])))?
    .executed()?;
    assert_eq!(drain(&runs), tasks);
    assert_eq!(price(&s, edited), [3, n + 1]);
    let markers = || {
        s.pin()
            .unwrap()
            .query_with(Markers, worth_query_host::QueryOptions::All)
            .unwrap()
            .rows()
            .iter()
            .map(|m| (m.decode().unwrap().time, m.id().unwrap()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let mut remaining = markers();
    assert_eq!(remaining.len(), n as usize);
    assert!(remaining.remove(&((n + 1) as i64)).is_some());
    s.act(Run::fresh(Change::ops([TaskOp::DeleteTask {
        task: edited,
    }])))?
    .executed()?;
    assert!(drain(&runs).is_empty());
    assert!(
        matches!(s.pin()?.output::<Price>(edited),Err(ref __e) if __e.not_found() == Some(edited.id()))
    );
    assert_eq!(markers(), remaining);
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    let home = open_tasks(&disk, runs.clone());
    let s = home.session(who)?;
    for id in tasks.into_iter().filter(|id| *id != edited) {
        assert_eq!(price(&s, id)[0], 3);
    }
    assert!(drain(&runs).is_empty());
    let (_, receipt) = s
        .act(Run::fresh(Change::ops([TaskOp::SetTaskValue {
            task: reader,
            value: n + 2,
        }])))?
        .executed()?;
    assert_eq!(drain(&runs), [reader]);
    assert_eq!(receipt.derived().evaluated, 1);
    assert_eq!(receipt.derived().loaded_targets, 1);
    Ok(())
}

fn task(track: EntityRef<Track>, booking: EntityRef<Booking>, value: u64) -> Task {
    Task {
        track,
        booking,
        value,
    }
}

#[test]
fn earlier_tracks_both_sides_of_parent_moves_and_child_reassignment() -> Result<(), Error> {
    let disk = RamDisk::new();
    let runs = Runs::default();
    let home = open_tasks(&disk, runs.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Change::ops([
            TaskOp::InsertTrack {
                calendar: 1,
                support: 1,
            },
            TaskOp::InsertMarkerOnLastTrack { position: 4 },
            TaskOp::InsertTaskOnLast { value: 0 },
            TaskOp::InsertMarkerOnLastTrack { position: 6 },
            TaskOp::InsertChildTaskOnLast {
                key: worth_query_decl::BoundedString::new("a").unwrap(),
                value: 11,
            },
            TaskOp::InsertChildTaskOnLast {
                key: worth_query_decl::BoundedString::new("b").unwrap(),
                value: 22,
            },
        ])))?
        .executed()?;
    let (track, later, parent) = (seeded.tracks[0], seeded.bookings[0], seeded.bookings[1]);
    let (reader, a, b) = (seeded.tasks[0], seeded.tasks[1], seeded.tasks[2]);
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(drain(&runs), [reader, pair[0], pair[1]]);
    assert_eq!(price(&s, reader), [4, 0]);
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(s);
    drop(home);
    let home = open_tasks(&disk, runs.clone());
    let s = home.session(who)?;
    s.act(Run::fresh(Change::ops([TaskOp::SetBookingPosition {
        booking: parent,
        position: 2,
    }])))?
    .executed()?;
    let expected = if a < b { [11, 22] } else { [22, 11] };
    assert_eq!(price(&s, reader), [4, 0, expected[0], expected[1]]);
    s.act(Run::fresh(Change::ops([TaskOp::SetTaskBooking {
        task: a,
        booking: later,
    }])))?
    .executed()?;
    assert_eq!(price(&s, reader), [4, 0, 22]);
    s.act(Run::fresh(Change::ops([TaskOp::SetBookingPosition {
        booking: parent,
        position: 5,
    }])))?
    .executed()?;
    assert_eq!(price(&s, reader), [4, 0]);
    let tied = s.act(Run::fresh(Change::ops([TaskOp::InsertMarker {
        track,
        position: 4,
    }])));
    assert!(matches!(
        tied,
        Err(ref __e) if __e.invariant().map(|v| v.rule()) == Some("distinct_subject_ranks")
    ));
    Ok(())
}

#[test]
fn concurrent_parent_move_into_an_empty_prefix_retries_the_reader() -> Result<(), Error> {
    let runs = Runs::default();
    let hooks = TasksHooks::default();
    let home = open_tasks_with_hooks(&RamDisk::new(), runs.clone(), hooks.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Change::ops([
            TaskOp::InsertTrack {
                calendar: 1,
                support: 1,
            },
            TaskOp::InsertMarkerOnLastTrack { position: 4 },
            TaskOp::InsertTaskOnLast { value: 2 },
            TaskOp::InsertMarkerOnLastTrack { position: 6 },
            TaskOp::InsertTaskOnLast { value: 11 },
        ])))?
        .executed()?;
    let (parent, reader) = (seeded.bookings[1], seeded.tasks[0]);
    drain(&runs);
    *hooks.competitor.lock().unwrap() = Some((home.clone(), who, parent, 2));
    s.act(Run::fresh(MoveAndCompete { reader, value: 0 }))?
        .executed()?;
    assert_eq!(price(&s, reader), [4, 0, 11]);
    assert_eq!(drain(&runs).iter().filter(|&&id| id == reader).count(), 2);
    Ok(())
}

#[test]
fn a_child_cannot_take_its_rank_from_another_track() -> Result<(), Error> {
    let runs = Runs::default();
    let home = open_tasks(&RamDisk::new(), runs.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let _before = s.pin()?.commit();
    let (seeded, _) = s
        .act(Run::fresh(Change::ops([TaskOp::InsertTrack {
            calendar: 1,
            support: 1,
        }])))?
        .executed()?;
    let track = seeded.tracks[0];
    let before = s.pin()?.commit();
    let _ = before;
    let result = s.act(Run::fresh(Change::ops([
        TaskOp::InsertTrack {
            calendar: 2,
            support: 1,
        },
        TaskOp::InsertMarkerOnLastTrack { position: 2 },
        TaskOp::InsertTaskOnTrackLastBooking { track, value: 11 },
    ])));
    assert!(
        matches!(result, Err(ref __e) if __e.code() == "REL_SCHEMA" && __e.to_string().contains("rank parent outside disclosure partition"))
    );
    assert_eq!(s.pin()?.commit(), before);
    assert!(drain(&runs).is_empty());
    Ok(())
}

#[test]
fn a_parent_move_alone_crosses_the_indexed_prefix() -> Result<(), Error> {
    let runs = Runs::default();
    let home = open_tasks(&RamDisk::new(), runs.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Change::ops([
            TaskOp::InsertTrack {
                calendar: 1,
                support: 1,
            },
            TaskOp::InsertMarkerOnLastTrack { position: 4 },
            TaskOp::InsertTaskOnLast { value: 99 },
            TaskOp::InsertTaskOnLast { value: u64::MAX },
            TaskOp::InsertMarkerOnLastTrack { position: 6 },
            TaskOp::InsertTaskOnLast { value: 11 },
            TaskOp::InsertTaskOnLast { value: 11 },
        ])))?
        .executed()?;
    let (parent, reader) = (seeded.bookings[1], seeded.tasks[1]);
    assert_eq!(price(&s, reader), [4, u64::MAX]);
    s.act(Run::fresh(Change::ops([TaskOp::SetBookingPosition {
        booking: parent,
        position: 1,
    }])))?
    .executed()?;
    assert_eq!(price(&s, reader), [4, u64::MAX, 11, 11]);
    s.act(Run::fresh(Change::ops([TaskOp::SetBookingPosition {
        booking: parent,
        position: 5,
    }])))?
    .executed()?;
    assert_eq!(price(&s, reader), [4, u64::MAX]);
    Ok(())
}

#[derive(WorthProducer)]
#[worth(name="schedule.bounds", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::END))]
pub struct Bounds;
#[derive(WorthProducer)]
#[worth(name="schedule.charge", subject = Task, output=u64, rank=Booking::POSITION, owner=Task::BOOKING, footprint=Bounds, reads(Task::VALUE, Booking::{END, START}))]
pub struct Charge;
worth_program! {
    pub struct Charges;
    name:"schedule.charges",



    declare: [Track,Booking,Task, Charge,Bounds, Change],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn child_projects_the_earlier_output_of_its_ranked_parent() -> Result<(), Error> {
    use worth_query_decl::lowering::Footprint;
    let images = Arc::new(Mutex::new(Vec::new()));
    let observed = images.clone();
    let runs = Runs::default();
    let charged = runs.clone();
    let home =
        worth_query_open::HomeBuilder::<Charges>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |p| Footprint::Keys(vec![p]))
            .bind_stage_footprint::<Charge>(1, move |at| {
                observed.lock().unwrap().push(at);
                Footprint::Keys(vec![at]).into()
            })
            .bind_producer::<Bounds>(|r, id| Ok(r.read_field(id, Booking::END)? as u64))
            .bind_producer::<Charge>(move |r, id| {
                charged.lock().unwrap().push(id);
                Ok(r.read_field(id, Task::VALUE)?)
            })
            .open()?
            .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let (seeded, _) = s
        .act(Run::fresh(Change::ops([
            TaskOp::InsertTrack {
                calendar: 1,
                support: 1,
            },
            TaskOp::InsertMarkerOnLastTrack { position: 2 },
            TaskOp::InsertTaskOnLast { value: 9 },
        ])))?
        .executed()?;
    let (parent, child) = (seeded.bookings[0], seeded.tasks[0]);
    assert_eq!(drain(&runs), [child]);
    assert!(images.lock().unwrap().contains(&10));
    s.act(Run::fresh(Change::ops([TaskOp::SetBookingEnd {
        booking: parent,
        end: 42,
    }])))?
    .executed()?;
    assert!(images.lock().unwrap().contains(&42));
    assert_eq!(drain(&runs), [child]);
    assert_eq!(s.pin()?.output::<Charge>(child)?, Some(9));
    Ok(())
}
