use super::*;

mod descendants;
mod disclosure;

#[derive(WorthSchema)]
#[worth(entity="schedule.task", disclosed_with=Track)]
pub struct Task {
    pub track: EntityRef<Track>,
    #[worth(weak_ref = "the rank binding checks parent presence and placement")]
    pub booking: EntityRef<Booking>,
    pub value: u64,
}
#[derive(WorthManagedIndex)]
#[worth(index="schedule.values",on=Task,ordered(value))]
pub struct Values;
#[derive(WorthAction)]
#[worth(action = "schedule.change", writes(Track, Booking, Task))]
pub struct Change {}
#[derive(WorthProducer)]
#[worth(producer="schedule.price",evaluation=fresh,output=Vec<u64>,reads(Task,Booking),required,emits(Marker),
 rank=Booking::POSITION,owner=Task::BOOKING,footprint=global("pricing can scan every earlier task on the track"))]
pub struct Price;

worth_program! {
    pub struct Tasks;
    name:"schedule.tasks",
    entities:[Track,Booking,Task,Marker],
    queries:[Markers],
    indexes:[Values],
    actions:[Change],
    producers:[Price],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

type Runs = Arc<Mutex<Vec<EntityRef<Task>>>>;
fn open_tasks(disk: &RamDisk, runs: Runs) -> Home<Tasks> {
    Home::<Tasks>::builder(
        RamMedia::new(disk),
        config().workers(ExecutionRequestPolicy::Automatic(1.try_into().unwrap())),
    )
    .produce_rows::<Price, Task>(move |r, id, rows| {
        runs.lock().unwrap().push(id);
        let value = r.field(id, Task::VALUE)?;
        rows.put(
            b"slot",
            Marker {
                track: r.field(id, Task::TRACK)?,
                time: value as i64,
            },
        )?;
        let mut result = vec![r.rank()?.unwrap(), value];
        if value == 1 {
            let parent = r.field(id, Task::BOOKING)?;
            result.push(r.field(parent, Booking::START)? as u64);
        }
        if value == 0 {
            for earlier in r.earlier::<Task>()? {
                result.push(r.field(earlier, Task::VALUE)?);
            }
        }
        if value == u64::MAX {
            let track = r.field(id, Task::TRACK)?;
            let probe = IndexProbe::pred([Value::UInt(100)]);
            for earlier in r.probe_earlier::<Values>(track, &probe)? {
                result.push(r.field(earlier, Task::VALUE)?);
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
    s.pin().unwrap().produced::<Price, _>(id).unwrap().unwrap()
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
    let ((parent, mut tasks), _) = s
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let booking = d.insert(marker(track, 2, 0.1))?;
            let mut tasks = Vec::new();
            for value in 1..=n {
                tasks.push(d.insert_class_child_keyed(
                    track,
                    &value.to_be_bytes(),
                    task(track, booking, value),
                )?);
            }
            Ok((booking, tasks))
        })?
        .executed()?;
    let reader = tasks[0];
    let edited = tasks[1];
    tasks.sort();
    assert_eq!(drain(&runs), tasks);
    s.act::<Change, _>(Run::Fresh, who, None, |d| d.set(edited, Task::VALUE, n + 1))?
        .executed()?;
    assert_eq!(drain(&runs), [edited]);
    assert_eq!(price(&s, edited), [2, n + 1]);
    s.act::<Change, _>(Run::Fresh, who, None, |d| d.set(parent, Booking::START, 42))?
        .executed()?;
    assert_eq!(drain(&runs), [reader]);
    assert_eq!(price(&s, reader), [2, 1, 42]);
    s.act::<Change, _>(Run::Fresh, who, None, |d| {
        d.set(parent, Booking::POSITION, 3)
    })?
    .executed()?;
    assert_eq!(drain(&runs), tasks);
    assert_eq!(price(&s, edited), [3, n + 1]);
    let markers = || {
        s.pin()
            .unwrap()
            .query_all(Markers)
            .unwrap()
            .iter()
            .map(|m| (m.decode().unwrap().time, m.id().unwrap()))
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let mut remaining = markers();
    assert_eq!(remaining.len(), n as usize);
    assert!(remaining.remove(&((n + 1) as i64)).is_some());
    s.act::<Change, _>(Run::Fresh, who, None, |d| d.delete(edited))?
        .executed()?;
    assert!(drain(&runs).is_empty());
    assert!(
        matches!(s.pin()?.produced::<Price, _>(edited),Err(Error::NotFound(id)) if id==edited.id())
    );
    assert_eq!(markers(), remaining);
    home.checkpoint()?;
    drop(s);
    drop(home);
    let home = open_tasks(&disk, runs.clone());
    let s = home.session(who)?;
    for id in tasks.into_iter().filter(|id| *id != edited) {
        assert_eq!(price(&s, id)[0], 3);
    }
    assert!(drain(&runs).is_empty());
    let (_, receipt) = s
        .act::<Change, _>(Run::Fresh, who, None, |d| d.set(reader, Task::VALUE, n + 2))?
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
    let ((track, parent, later, reader, a, b), _) = s
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let later = d.insert(marker(track, 4, 0.1))?;
            let reader = d.insert(task(track, later, 0))?;
            let parent = d.insert(marker(track, 6, 0.1))?;
            let a = d.insert_class_child_keyed(track, b"a", task(track, parent, 11))?;
            let b = d.insert_class_child_keyed(track, b"b", task(track, parent, 22))?;
            Ok((track, parent, later, reader, a, b))
        })?
        .executed()?;
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(drain(&runs), [reader, pair[0], pair[1]]);
    assert_eq!(price(&s, reader), [4, 0]);
    home.checkpoint()?;
    drop(s);
    drop(home);
    let home = open_tasks(&disk, runs.clone());
    let s = home.session(who)?;
    s.act::<Change, _>(Run::Fresh, who, None, |d| {
        d.set(parent, Booking::POSITION, 2)
    })?
    .executed()?;
    let expected = if a < b { [11, 22] } else { [22, 11] };
    assert_eq!(price(&s, reader), [4, 0, expected[0], expected[1]]);
    s.act::<Change, _>(Run::Fresh, who, None, |d| d.set(a, Task::BOOKING, later))?
        .executed()?;
    assert_eq!(price(&s, reader), [4, 0, 22]);
    s.act::<Change, _>(Run::Fresh, who, None, |d| {
        d.set(parent, Booking::POSITION, 5)
    })?
    .executed()?;
    assert_eq!(price(&s, reader), [4, 0]);
    let tied = s.act::<Change, _>(Run::Fresh, who, None, |d| d.insert(marker(track, 4, 0.1)));
    assert!(matches!(
        tied,
        Err(Error::Invariant {
            rule: "distinct_subject_ranks",
            ..
        })
    ));
    Ok(())
}

#[test]
fn concurrent_parent_move_into_an_empty_prefix_retries_the_reader() -> Result<(), Error> {
    let runs = Runs::default();
    let home = open_tasks(&RamDisk::new(), runs.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let ((parent, reader), _) = s
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let later = d.insert(marker(track, 4, 0.1))?;
            let parent = d.insert(marker(track, 6, 0.1))?;
            d.insert(task(track, parent, 11))?;
            Ok((parent, d.insert(task(track, later, 2))?))
        })?
        .executed()?;
    drain(&runs);
    let mut competitor = Some(home.session(who)?);
    s.act::<Change, _>(Run::Fresh, who, None, |d| {
        d.set(reader, Task::VALUE, 0)?;
        if let Some(other) = competitor.take() {
            std::thread::scope(|scope| {
                scope
                    .spawn(move || {
                        other
                            .act::<Change, _>(Run::Fresh, who, None, |draft| {
                                draft.set(parent, Booking::POSITION, 2)
                            })?
                            .executed()
                    })
                    .join()
                    .unwrap()
            })?;
        }
        Ok(())
    })?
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
    let before = s.pin()?.commit();
    let result = s.act::<Change, _>(Run::Fresh, who, None, |d| {
        let track = d.insert(Track {
            calendar: 1,
            support: 1,
        })?;
        let foreign = d.insert(Track {
            calendar: 2,
            support: 1,
        })?;
        let parent = d.insert(marker(foreign, 2, 0.1))?;
        d.insert(task(track, parent, 11))
    });
    assert!(
        matches!(result,Err(Error::Relational(e)) if matches!(*e,worth_relational::Error::Schema("rank parent outside disclosure partition")))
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
    let ((parent, reader), _) = s
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let later = d.insert(marker(track, 4, 0.1))?;
            let parent = d.insert(marker(track, 6, 0.1))?;
            d.insert(task(track, parent, 11))?;
            d.insert(task(track, parent, 11))?;
            d.insert(task(track, later, 99))?;
            Ok((parent, d.insert(task(track, later, u64::MAX))?))
        })?
        .executed()?;
    assert_eq!(price(&s, reader), [4, u64::MAX]);
    s.act::<Change, _>(Run::Fresh, who, None, |d| {
        d.set(parent, Booking::POSITION, 1)
    })?
    .executed()?;
    assert_eq!(price(&s, reader), [4, u64::MAX, 11, 11]);
    s.act::<Change, _>(Run::Fresh, who, None, |d| {
        d.set(parent, Booking::POSITION, 5)
    })?
    .executed()?;
    assert_eq!(price(&s, reader), [4, u64::MAX]);
    Ok(())
}

#[derive(WorthProducer)]
#[worth(producer="schedule.bounds",evaluation=fresh,output=u64,reads(Booking),required,
 rank=Booking::POSITION,owner=Booking::TRACK)]
pub struct Bounds;
#[derive(WorthProducer)]
#[worth(producer="schedule.charge",evaluation=fresh,output=u64,reads(Task,Booking),required,
 rank=Booking::POSITION,owner=Task::BOOKING,footprint=Bounds)]
pub struct Charge;
worth_program! {
    pub struct Charges;
    name:"schedule.charges",
    entities:[Track,Booking,Task],
    actions:[Change],
    producers:[Charge,Bounds],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn child_projects_the_earlier_output_of_its_ranked_parent() -> Result<(), Error> {
    use worth_query_decl::Footprint;
    let images = Arc::new(Mutex::new(Vec::new()));
    let observed = images.clone();
    let runs = Runs::default();
    let charged = runs.clone();
    let home = Home::<Charges>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Booking::POSITION, |p| Footprint::Keys(vec![p]))
        .stage_footprint::<Charge>(1, move |at| {
            observed.lock().unwrap().push(at);
            Footprint::Keys(vec![at]).into()
        })
        .produce::<Bounds, Booking>(|r, id| Ok(r.field(id, Booking::END)? as u64))
        .produce::<Charge, Task>(move |r, id| {
            charged.lock().unwrap().push(id);
            r.field(id, Task::VALUE)
        })
        .open()?
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let ((parent, child), _) = s
        .act::<Change, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let parent = d.insert(marker(track, 2, 0.1))?;
            Ok((parent, d.insert(task(track, parent, 9))?))
        })?
        .executed()?;
    assert_eq!(drain(&runs), [child]);
    assert!(images.lock().unwrap().contains(&10));
    s.act::<Change, _>(Run::Fresh, who, None, |d| d.set(parent, Booking::END, 42))?
        .executed()?;
    assert!(images.lock().unwrap().contains(&42));
    assert_eq!(drain(&runs), [child]);
    assert_eq!(s.pin()?.produced::<Charge, _>(child)?, Some(9));
    Ok(())
}
