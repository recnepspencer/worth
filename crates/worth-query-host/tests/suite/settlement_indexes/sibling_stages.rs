//! A booking either supplies a time window or schedules two independent checks.
//! Each check publishes a segment, then resolves its own event against segments.
use super::*;

#[derive(WorthSchema)]
#[worth(entity="schedule.check",disclosed_with=Track)]
pub struct Inspection {
    pub track: EntityRef<Track>,
    pub position: u64,
    pub time: i64,
}

#[derive(WorthSchema)]
#[worth(entity="schedule.segment",disclosed_with=Track)]
pub struct Segment {
    pub track: EntityRef<Track>,
    pub start: i64,
    pub end: i64,
}

#[derive(WorthManagedIndex)]
#[worth(index="schedule.cover",on=Segment,interval(start,end))]
pub struct Cover;
#[derive(WorthManagedIndex)]
#[worth(index="schedule.times",on=Segment,ordered(start))]
pub struct Times;

#[derive(WorthProducer)]
#[worth(producer="schedule.split",evaluation=fresh,output=u64,reads(Booking),required,
 emits(Inspection,Span),rank=Booking::POSITION,owner=Booking::TRACK,stage=0)]
pub struct Split;
#[derive(WorthProducer)]
#[worth(producer="schedule.inspect",evaluation=fresh,output=u64,reads(Inspection,Span,Segment),required,
 emits(Segment))]
pub struct Inspect;
#[derive(WorthProducer)]
#[worth(producer="schedule.resolve",evaluation=fresh,output=Vec<u64>,reads(Segment),required,
 emits(Marker))]
pub struct Event;
#[derive(WorthQuery)]
#[worth(query="schedule.checks",from=Inspection,public,order_by(time))]
pub struct Checks;
#[derive(WorthQuery)]
#[worth(query="schedule.segments",from=Segment,public,order_by(start))]
pub struct Segments;

worth_program! {
    pub struct Schedule;
    name:"schedule",
    entities:[Track,Booking,Inspection,Span,Segment,Marker],
    indexes:[Windows,Starts,Cover,Times],
    actions:[Edit],
    producers:[Split,Inspect,Event],
    queries:[Checks,Segments,Markers],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn split(
    r: &mut worth_query_host::ProducerReads<'_, '_, '_>,
    id: EntityRef<Booking>,
    rows: &mut worth_query_host::RowSet<Split>,
) -> Result<u64, worth_query_host::Unproduced> {
    let track = r.field(id, Booking::TRACK)?;
    let position = r.field(id, Booking::POSITION)?;
    let start = r.field(id, Booking::START)?;
    if r.field(id, Booking::MARKER)? {
        for (key, time) in [(b"a", start), (b"b", start + 20)] {
            rows.put(
                key,
                Inspection {
                    track,
                    position,
                    time,
                },
            )?;
        }
    } else {
        rows.put(
            b"input",
            Span {
                track,
                start,
                end: r.field(id, Booking::END)?,
                label: position,
                area: area(0.1),
            },
        )?;
    }
    Ok(position)
}

fn schedule(
    disk: &RamDisk,
    workers: usize,
    checks: Calls,
    events: Calls,
    resolve: bool,
) -> Home<Schedule> {
    let policy = ExecutionRequestPolicy::Automatic(workers.try_into().unwrap());
    Home::<Schedule>::builder(RamMedia::new(disk), config().workers(policy))
        .produce_rows::<Split, Booking>(split)
        .produce_rows::<Inspect, Inspection>(move |r, id, rows| {
            let track = r.field(id, Inspection::TRACK)?;
            let time = r.field(id, Inspection::TIME)?;
            checks.lock().unwrap().push(time as u64);
            if time >= 50 {
                return Ok(r.earlier::<Inspection>()?.len() as u64);
            }
            if time < 0 {
                let _caught = r.probe_owned::<Cover>(track, &IndexProbe::Stab(Value::Int(time)));
            }
            let count = r
                .probe_owned::<Windows>(track, &IndexProbe::Stab(Value::Int(time)))?
                .len() as u64;
            rows.put(
                b"segment",
                Segment {
                    track,
                    start: time,
                    end: time + count as i64,
                },
            )?;
            Ok(count)
        })
        .produce_rows::<Event, Segment>(move |r, id, rows| {
            if !resolve {
                return Ok(Vec::new());
            }
            let track = r.field(id, Segment::TRACK)?;
            let time = r.field(id, Segment::START)?;
            events.lock().unwrap().push(time as u64);
            let mut result = vec![r.rank()?.unwrap()];
            for query in [
                IndexProbe::pred([Value::Int(time)]),
                IndexProbe::succ([Value::Int(time)]),
            ] {
                let hits = r.probe_owned::<Times>(track, &query)?;
                result.push(match hits.first() {
                    Some(row) => r.field(*row, Segment::START)? as u64,
                    None => 0,
                });
            }
            let hits = r.probe_owned::<Cover>(track, &IndexProbe::Stab(Value::Int(time + 1)))?;
            result.push(hits.len() as u64);
            rows.put(b"event", Marker { track, time })?;
            Ok(result)
        })
        .open()
        .unwrap()
        .0
}

fn take(calls: &Calls) -> Vec<u64> {
    let mut values = std::mem::take(&mut *calls.lock().unwrap());
    values.sort_unstable();
    values
}

fn start(home: &Home<Schedule>) -> (Session<Schedule>, EntityRef<Track>) {
    let who = principal(home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    let (track, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(marker(track, 1, 0.1))?;
            Ok(track)
        })
        .and_then(Acted::executed)
        .unwrap();
    (s, track)
}

#[test]
fn later_overlaps_never_wake_siblings_and_earlier_edits_wake_only_the_hit() {
    let calls = Calls::default();
    let home = schedule(&RamDisk::new(), 8, calls.clone(), Calls::default(), false);
    let (s, track) = start(&home);
    assert_eq!(take(&calls), [10, 30]);
    let add = |rank, start, end| {
        s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
            d.insert(booking(track, rank, start, end, 0.1))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0
    };
    let late = add(2, 9, 11);
    assert!(take(&calls).is_empty());
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(late, Booking::END, 31)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert!(take(&calls).is_empty());
    let early = add(0, 9, 11);
    assert_eq!(take(&calls), [10]);
    let pin = s.pin().unwrap();
    let checks = pin.query(Checks).unwrap();
    assert_eq!(checks.rows().len(), 2);
    for (row, count) in checks.rows().iter().zip([1, 0]) {
        assert_eq!(
            pin.produced::<Inspect, _>(row.id().unwrap()).unwrap(),
            Some(count)
        );
    }
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.set(early, Booking::END, 12)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert!(take(&calls).is_empty());
}

#[test]
fn keyed_siblings_track_prefix_gaps_after_reopen() {
    let disk = RamDisk::new();
    let open = || schedule(&disk, 1, Calls::default(), Calls::default(), false);
    let home = open();
    let (s, track) = start(&home);
    let who = s.principal();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(Booking {
            start: 50,
            ..marker(track, 3, 0.1)
        })
    })
    .and_then(Acted::executed)
    .unwrap();
    let count = |s: &Session<Schedule>| {
        let pin = s.pin().unwrap();
        let id = pin
            .query(Checks)
            .unwrap()
            .rows()
            .last()
            .unwrap()
            .id()
            .unwrap();
        pin.produced::<Inspect, _>(id).unwrap().unwrap()
    };
    assert_eq!(count(&s), 2);
    home.checkpoint().unwrap();
    drop(s);
    drop(home);
    let home = open();
    let s = home.session(who).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.insert(marker(track, 2, 0.1)))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(count(&s), 4);
}

#[test]
fn a_caught_same_stage_probe_cannot_publish_an_emitted_cycle() {
    let home = schedule(
        &RamDisk::new(),
        1,
        Calls::default(),
        Calls::default(),
        false,
    );
    let (s, track) = start(&home);
    let before = s.pin().unwrap().commit();
    let refused = s.act::<Edit, _>(Run::Fresh, s.principal(), None, |d| {
        d.insert(Booking {
            start: -1,
            ..marker(track, 3, 0.1)
        })
    });
    assert!(
        matches!(refused, Err(Error::ProducerRefused { .. })),
        "{refused:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), before);
}

mod events;
mod links;
mod prefix;
