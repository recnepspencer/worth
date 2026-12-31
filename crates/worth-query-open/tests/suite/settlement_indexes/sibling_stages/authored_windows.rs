//! The authored index is complete before settlement. Its readers still
//! see only hits whose parent booking is strictly earlier.
use super::*;
use worth_query_host::SnapshotRead;

#[derive(WorthEntity)]
#[worth(name="schedule.task", disclosed_with=Track)]
pub struct Task {
    pub track: EntityRef<Track>,
    #[worth(weak_ref = "the rank binding checks parent presence and placement")]
    pub booking: EntityRef<Booking>,
    pub start: i64,
    pub end: i64,
}

#[derive(WorthIndex)]
#[worth(name="schedule.task_windows", on=Task, interval(start,end))]
pub struct TaskWindows;

#[worth_query_host::action(name = "schedule.plan", writes(Track, Booking, Task))]
pub fn plan(
    d: &mut worth_query_host::Draft<'_, Calendar, Plan>,
) -> Result<([EntityRef<Booking>; 3], EntityRef<Task>), Error> {
    let track = d.insert(Track {
        calendar: 1,
        support: 1,
    })?;
    let last = d.insert(marker(track, 3, 0.1))?;
    let first = d.insert(marker(track, 1, 0.1))?;
    let second = d.insert(marker(track, 2, 0.1))?;
    for booking in [last, second, first, second] {
        d.insert(Task {
            track,
            booking,
            start: 1,
            end: 9,
        })?;
    }
    let outside = d.insert(Task {
        track,
        booking: first,
        start: 7,
        end: 9,
    })?;
    Ok(([first, second, last], outside))
}

#[derive(WorthProducer)]
#[worth(name="schedule.units", subject=Task, output=u64,
    rank=Booking::POSITION, owner=Task::BOOKING, footprint=global("all tasks share the track"))]
pub struct Units;

#[derive(WorthProducer)]
#[worth(name="schedule.hits", subject=Booking, output=u64,
    rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::TRACK),
    probes_earlier(TaskWindows), footprint=global("all earlier windows can match"))]
pub struct Hits;

#[derive(WorthProducer)]
#[worth(name="schedule.total", subject=Booking, output=u64,
    rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::TRACK),
    probes_earlier(TaskWindows), uses_earlier(Units), footprint=global("all earlier windows can match"))]
pub struct TotalUnits;

#[worth_query_host::action(name = "schedule.calendar.set_task_start", writes(Task::START))]
pub fn set_task_start(
    d: &mut worth_query_host::Draft<'_, Calendar, SetTaskStart>,
    row: worth_query_decl::EntityRef<Task>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Task::START, value)
}

worth_program! {
    pub struct Calendar;
    name:"schedule.calendar",



    declare: [TaskWindows, Track,Booking,Task, Units,Hits,TotalUnits, Plan, SetTaskStart],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_authored_interval_settles_before_counting_earlier_tasks_and_their_outputs(
) -> Result<(), Error> {
    let home =
        worth_query_open::HomeBuilder::<Calendar>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<Units>(|_, _| Ok(1))
            .bind_producer::<Hits>(|r, id| {
                let owner = r.read_field(id, Booking::TRACK)?;
                Ok(r.earlier().probe::<TaskWindows>(owner, 5)?.len() as u64)
            })
            .bind_producer::<TotalUnits>(|r, id| {
                let owner = r.read_field(id, Booking::TRACK)?;
                let mut units = 0;
                for task in r.earlier().probe::<TaskWindows>(owner, 5)? {
                    units += r.earlier().output::<Units>(task)?.unwrap();
                }
                Ok(units)
            })
            .open()?
            .0;
    let who = principal(&home, "planner", EDITOR);
    let s = home.session(who)?;
    let ((bookings, outside), _) = s.act(Run::fresh(Plan {}))?.executed()?;
    let counts = || {
        let pin = s.pin().unwrap();
        bookings.map(|id| {
            (
                pin.output::<Hits>(id).unwrap(),
                pin.output::<TotalUnits>(id).unwrap(),
            )
        })
    };
    assert_eq!(counts(), [0, 1, 3].map(|n| (Some(n), Some(n))));
    s.act(Run::fresh(SetTaskStart {
        row: outside,
        value: 1,
    }))?
    .executed()?;
    assert_eq!(counts(), [0, 2, 4].map(|n| (Some(n), Some(n))));
    Ok(())
}
